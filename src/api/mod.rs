//! The HTTP API, generated from the operation registry: `POST /api/v1/<operation>` with a JSON
//! body, `GET /api/v1/openapi.json`, streamed uploads at `POST /api/v1/media/upload`, and stored
//! media at `GET /media/<id>` for the signed-in owner.
//!
//! Every request needs an API token (`Authorization: Bearer`) or a signed-in session. Requests
//! with a session that change anything must come from the instance's own pages (Origin check).

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use futures_util::TryStreamExt;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::App;
use crate::core::auth;
use crate::error::{Error, ErrorKind, Problem};

pub const SESSION_COOKIE: &str = "sendcast_session";

/// Who is calling.
#[derive(Debug, Clone, PartialEq)]
pub enum Caller {
    Token(String),
    Session(String),
}

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/api/v1/openapi.json", get(|| async { axum::Json(crate::ops::openapi()) }))
        .route("/api/v1/media/upload", post(upload))
        .route("/api/v1/media/upload/link/{token}", put(upload_by_link).post(upload_by_link))
        .route("/api/v1/media/upload/link/{token}/", put(upload_by_link).post(upload_by_link))
        .route(
            "/api/v1/media/upload/link/{token}/{name}",
            put(upload_by_link_named).post(upload_by_link_named),
        )
        .route("/api/v1/analytics/import", post(import_upload))
        .route("/api/v1/{op}", post(call_op))
        .route("/media/{id}", get(serve_media))
        .route(crate::links::ROUTE, get(serve_public_media))
        .with_state(app)
}

/// An error as an HTTP response: the status from its kind, `{"errors": [...]}` as the body.
pub struct ApiError(pub Error);

impl From<Error> for ApiError {
    fn from(e: Error) -> Self {
        ApiError(e)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status =
            StatusCode::from_u16(self.0.kind.http_status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (status, axum::Json(json!({ "errors": self.0.errors }))).into_response()
    }
}

pub fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|kv| {
            let (k, v) = kv.trim().split_once('=')?;
            (k == name).then(|| v.to_string())
        })
}

/// Whether a request's `Host` may name this instance besides its public address. A page on
/// another site can point its own domain name at this machine (DNS rebinding), so only names that
/// no outsider can own count: IP addresses, `localhost` and names of the local network.
fn local_host(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => host.rsplit_once(':').map_or(host, |(name, _)| name),
    };
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    name.parse::<std::net::IpAddr>().is_ok()
        || (!name.is_empty() && !name.contains('.'))
        || [".localhost", ".local", ".home.arpa", ".internal"].iter().any(|s| name.ends_with(s))
}

/// Whether a browser request comes from this instance's own pages.
pub fn same_origin(app: &App, headers: &HeaderMap) -> bool {
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()).map(String::from).or_else(|| {
        // Fall back to the Referer's origin.
        let r = headers.get(header::REFERER)?.to_str().ok()?;
        let (scheme, rest) = r.split_once("://")?;
        Some(format!("{scheme}://{}", rest.split('/').next()?))
    });
    let Some(origin) = origin else { return false };
    if origin == app.config.public_url {
        return true;
    }
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    local_host(host) && (origin == format!("http://{host}") || origin == format!("https://{host}"))
}

pub fn authenticate(app: &App, headers: &HeaderMap, method: &Method) -> Result<Caller, Error> {
    if let Some(v) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        let token = v.strip_prefix("Bearer ").unwrap_or("").trim();
        return match auth::check_token(app, token)? {
            Some(id) => Ok(Caller::Token(id)),
            None => Err(Error::new(
                ErrorKind::Unauthorized,
                Problem::new("token_invalid", "The API token is not valid or was revoked").hint(
                    "Create a new token in Settings, or with `sendcast token create <name>` on the instance.",
                ),
            )),
        };
    }
    if let Some(s) = cookie_value(headers, SESSION_COOKIE)
        && auth::session_valid(app, &s)?
    {
        if method != Method::GET && method != Method::HEAD && !same_origin(app, headers) {
            return Err(Error::new(
                ErrorKind::Unauthorized,
                Problem::new(
                    "cross_site_request",
                    "This request did not come from Sendcast's own pages and was refused",
                ),
            ));
        }
        return Ok(Caller::Session(s));
    }
    Err(Error::new(
        ErrorKind::Unauthorized,
        Problem::new("not_authenticated", "Sign in, or send an API token")
            .hint("Send `Authorization: Bearer <token>`; create a token in Settings or with `sendcast token create <name>`."),
    ))
}

async fn call_op(State(app): State<Arc<App>>, Path(name): Path<String>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let token = match authenticate(&app, &parts.headers, &parts.method) {
        Ok(Caller::Token(id)) => Some(id),
        Ok(Caller::Session(_)) => None,
        Err(e) => return ApiError(e).into_response(),
    };
    let bytes = match axum::body::to_bytes(body, 4 * 1024 * 1024).await {
        Ok(b) => b,
        Err(_) => {
            return ApiError(Error::invalid(vec![
                Problem::new("body_too_large", "The request body is over 4 MB")
                    .hint("Upload media with POST /api/v1/media/upload and use its id."),
            ]))
            .into_response();
        }
    };
    let input: Value = if bytes.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice(&bytes) {
            Ok(v) => v,
            Err(e) => {
                return ApiError(Error::invalid(vec![Problem::new(
                    "bad_json",
                    format!("The body is not JSON: {e}"),
                )]))
                .into_response();
            }
        }
    };
    match crate::core::upload_links::called_with(token, crate::ops::call(app, &name, input)).await {
        Ok(v) => axum::Json(v).into_response(),
        Err(e) => ApiError(e).into_response(),
    }
}

#[derive(Deserialize)]
struct UploadQuery {
    name: Option<String>,
    alt: Option<String>,
}

#[derive(Deserialize)]
struct LinkQuery {
    name: Option<String>,
}

async fn upload(State(app): State<Arc<App>>, Query(q): Query<UploadQuery>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    if let Err(e) = authenticate(&app, &parts.headers, &parts.method) {
        return ApiError(e).into_response();
    }
    store_body(&app, &parts.headers, body, q.name, q.alt, false).await
}

/// An upload signed in by a one-time link (`core::upload_links`) instead of a token or session.
async fn upload_by_link(
    State(app): State<Arc<App>>,
    Path(token): Path<String>,
    Query(q): Query<LinkQuery>,
    req: Request,
) -> Response {
    link_upload(app, token, None, q, req).await
}

/// The same, with the file name as the last path segment, as `curl -T <file> <url>/` sends it.
async fn upload_by_link_named(
    State(app): State<Arc<App>>,
    Path((token, name)): Path<(String, String)>,
    Query(q): Query<LinkQuery>,
    req: Request,
) -> Response {
    link_upload(app, token, Some(name), q, req).await
}

async fn link_upload(
    app: Arc<App>,
    token: String,
    name: Option<String>,
    q: LinkQuery,
    req: Request,
) -> Response {
    // The link is spent before the body is read, so two uploads can never share it. Unknown, used
    // and expired links all answer the same.
    let alt = match crate::core::upload_links::take(&app, &token) {
        Ok(Some(alt)) => alt,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                axum::Json(json!({"errors": [Problem::new(
                    "upload_link_invalid",
                    "This upload link is unknown, already used or expired",
                )
                .hint("Make a new one with create-upload-link.")]})),
            )
                .into_response();
        }
        Err(e) => return ApiError(e).into_response(),
    };
    // The alt text is the one the signed-in caller gave when making the link; the uploader, who
    // holds only the link, cannot change it.
    let (parts, body) = req.into_parts();
    store_body(&app, &parts.headers, body, q.name.or(name), alt, true).await
}

/// Stream a request body into media, then set its alternative text. `by_link`: the sender holds
/// only an upload link. When the file was stored before, its text is not replaced, and the answer
/// describes the upload, not the stored file, so it does not tell what the instance already has.
async fn store_body(
    app: &App,
    headers: &HeaderMap,
    body: Body,
    name: Option<String>,
    alt: Option<String>,
    by_link: bool,
) -> Response {
    let len = headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
    let name = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| "upload".into());
    let stream = body.into_data_stream().map_err(|e| e.to_string());
    let result = app.media.ingest(&app.store, &name, len, Box::pin(stream)).await;
    let alt = alt.map(|a| a.trim().to_string()).filter(|a| !a.is_empty());
    let result = match (result, alt) {
        (Ok(rec), alt) if by_link => {
            let kept = match &alt {
                Some(a) if rec.alt.is_none() => app.media.set_alt(&app.store, &rec.id, Some(a)).map(|_| ()),
                _ => Ok(()),
            };
            kept.map(|_| crate::media::MediaRecord {
                name: crate::media::name_for(&name, &rec),
                alt,
                created_at: crate::core::time::to_rfc3339(crate::now()),
                ..rec
            })
        }
        (Ok(rec), Some(alt)) => app.media.set_alt(&app.store, &rec.id, Some(&alt)),
        (r, _) => r,
    };
    match result {
        Ok(rec) => axum::Json(rec).into_response(),
        Err(e) => ApiError(e).into_response(),
    }
}

#[derive(Deserialize)]
struct ImportQuery {
    account: String,
    name: Option<String>,
}

/// An analytics export as the raw request body (the CLI streams a local file here in remote mode).
async fn import_upload(State(app): State<Arc<App>>, Query(q): Query<ImportQuery>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    if let Err(e) = authenticate(&app, &parts.headers, &parts.method) {
        return ApiError(e).into_response();
    }
    let stream = body.into_data_stream();
    let file = match crate::analytics::import::spool(&app, stream).await {
        Ok(f) => f,
        Err(e) => return ApiError(e).into_response(),
    };
    let name = q.name.unwrap_or_else(|| "export.xlsx".into());
    match crate::analytics::import::import_file(&app, &q.account, file.path(), &name).await {
        Ok(r) => axum::Json(r).into_response(),
        Err(e) => ApiError(e).into_response(),
    }
}

async fn serve_media(State(app): State<Arc<App>>, Path(id): Path<String>, headers: HeaderMap) -> Response {
    if authenticate(&app, &headers, &Method::GET).is_err() {
        return (StatusCode::UNAUTHORIZED, "Sign in to see media").into_response();
    }
    send_file(&app, &id, "private, max-age=86400").await
}

/// A stored file through a signed public link (`crate::links`), for platforms that fetch media.
/// Anything wrong with the link answers 404, so a link says nothing about which files exist.
async fn serve_public_media(
    State(app): State<Arc<App>>,
    Path((expires, signature, file)): Path<(String, String, String)>,
) -> Response {
    let Some(id) = app.media_links().check(&expires, &signature, &file, app.now()) else {
        return (StatusCode::NOT_FOUND, "No such file").into_response();
    };
    send_file(&app, &id, "public, max-age=3600").await
}

async fn send_file(app: &App, id: &str, cache: &'static str) -> Response {
    let Ok(Some((path, mime))) = app.media.file_of(&app.store, id) else {
        return (StatusCode::NOT_FOUND, "No such file").into_response();
    };
    match crate::media::ChunkReader::open(&path, 256 * 1024).await {
        Ok(r) => {
            let len = r.size;
            Response::builder()
                .header(header::CONTENT_TYPE, mime)
                .header(header::CONTENT_LENGTH, len)
                .header(header::CACHE_CONTROL, cache)
                .body(Body::from_stream(r.into_stream()))
                .unwrap()
        }
        Err(_) => (StatusCode::NOT_FOUND, "No such file").into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{connect_fake, test_app};

    pub async fn serve(app: Arc<App>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = router(app);
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        base
    }

    #[tokio::test]
    async fn every_operation_has_a_route_and_appears_in_the_document() {
        let (app, _d) = test_app().await;
        let base = serve(app.clone()).await;
        let (_, token) = auth::create_token(&app, "t").unwrap();
        let doc: Value =
            reqwest::get(format!("{base}/api/v1/openapi.json")).await.unwrap().json().await.unwrap();
        let http = reqwest::Client::new();
        for op in crate::ops::registry() {
            let path = format!("/api/v1/{}", op.name);
            assert!(doc["paths"][&path]["post"].is_object(), "{} missing from the OpenAPI document", op.name);
            // The route exists: a wrong body gives a structured error, never 404 or 405.
            let r = http
                .post(format!("{base}{path}"))
                .bearer_auth(&token)
                .json(&json!({"__nope": 1}))
                .send()
                .await
                .unwrap();
            assert!(r.status() != 404 && r.status() != 405, "{} has no route ({})", op.name, r.status());
            let body: Value = r.json().await.unwrap();
            assert!(body.get("errors").is_some() || body.is_array() || body.is_object(), "{}", op.name);
        }
    }

    #[tokio::test]
    async fn no_token_revoked_token_and_forged_request() {
        let (app, _d) = test_app().await;
        let base = serve(app.clone()).await;
        let http = reqwest::Client::new();
        let r = http.post(format!("{base}/api/v1/list-accounts")).json(&json!({})).send().await.unwrap();
        assert_eq!(r.status(), 401);
        let body: Value = r.json().await.unwrap();
        assert!(body["errors"][0]["hint"].as_str().unwrap().contains("Bearer"));

        let (t, token) = auth::create_token(&app, "agent").unwrap();
        let ok = http.post(format!("{base}/api/v1/list-accounts")).bearer_auth(&token).send().await.unwrap();
        assert_eq!(ok.status(), 200);
        auth::revoke_token(&app, &t.id).unwrap();
        let r = http.post(format!("{base}/api/v1/list-accounts")).bearer_auth(&token).send().await.unwrap();
        assert_eq!(r.status(), 401);

        // A signed-in browser tricked by another site.
        let session = auth::new_session(&app).unwrap();
        let cookie = format!("{SESSION_COOKIE}={session}");
        let forged = http
            .post(format!("{base}/api/v1/create-group"))
            .header("cookie", &cookie)
            .header("origin", "https://evil.example")
            .json(&json!({"name": "Pwned"}))
            .send()
            .await
            .unwrap();
        assert_eq!(forged.status(), 401);
        assert_eq!(crate::core::groups::list(&app).unwrap().len(), 0);
        let own = http
            .post(format!("{base}/api/v1/create-group"))
            .header("cookie", &cookie)
            .header("origin", &base)
            .json(&json!({"name": "Mine"}))
            .send()
            .await
            .unwrap();
        assert_eq!(own.status(), 200);
    }

    #[test]
    fn only_names_no_outsider_owns_count_as_this_instance() {
        for h in [
            "localhost:8484",
            "127.0.0.1:8484",
            "[::1]:8484",
            "[::1]",
            "192.168.1.5",
            "raspberrypi:8484",
            "pi.local:8484",
            "app.localhost",
        ] {
            assert!(local_host(h), "{h}");
        }
        for h in ["", ":8484", "evil.example:8484", "127.0.0.1.evil.example", "pi.local.evil.example"] {
            assert!(!local_host(h), "{h}");
        }
    }

    #[tokio::test]
    async fn a_page_that_points_its_name_here_is_refused() {
        let (app, _d) = test_app().await;
        let headers = |host: &str, origin: &str| {
            let mut h = HeaderMap::new();
            h.insert(header::HOST, host.parse().unwrap());
            h.insert(header::ORIGIN, origin.parse().unwrap());
            h
        };
        assert!(same_origin(&app, &headers("localhost:8484", "http://localhost:8484")));
        assert!(same_origin(&app, &headers("anything", &app.config.public_url)));
        assert!(!same_origin(&app, &headers("evil.example:8484", "http://evil.example:8484")));
        assert!(!same_origin(&app, &headers("localhost:8484", "http://evil.example")));
    }

    #[tokio::test]
    async fn a_link_does_not_tell_what_is_already_stored() {
        let (app, _d) = test_app().await;
        let base = serve(app.clone()).await;
        let png = crate::media::tests::sample_png(4, 3);
        let body = futures_util::stream::iter([Ok::<_, String>(axum::body::Bytes::from(png.clone()))]);
        let own = app.media.ingest(&app.store, "private-name.png", None, Box::pin(body)).await.unwrap();
        app.media.set_alt(&app.store, &own.id, Some("Mine")).unwrap();
        let url = link_on(&app, &base, Some("Theirs"));
        let rec: Value = reqwest::Client::new()
            .put(format!("{url}Up load.png"))
            .body(png)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(rec["id"], own.id, "the same file is stored once");
        assert_eq!((rec["name"].as_str(), rec["alt"].as_str()), (Some("up-load.png"), Some("Theirs")));
        let kept = app.media.get(&app.store, &own.id).unwrap();
        assert_eq!((kept.name.as_str(), kept.alt.as_deref()), ("private-name.png", Some("Mine")));
    }

    /// A fresh upload link's address on the test server.
    fn link_on(app: &App, base: &str, alt: Option<&str>) -> String {
        let link = crate::core::upload_links::create(app, alt, 1).unwrap();
        format!("{base}{}", link.url.strip_prefix(&app.config.public_url).unwrap())
    }

    #[tokio::test]
    async fn an_upload_link_stores_one_file_without_a_token() {
        let (app, _d) = test_app().await;
        let base = serve(app.clone()).await;
        let http = reqwest::Client::new();
        let png = crate::media::tests::sample_png(4, 3);
        let url = link_on(&app, &base, Some("A cover"));
        let first = http.put(format!("{url}cover.png")).body(png.clone()).send().await.unwrap();
        assert_eq!(first.status(), 200);
        let rec: Value = first.json().await.unwrap();
        assert_eq!(rec["mime"], "image/png");
        assert_eq!(rec["name"], "cover.png");
        assert_eq!(rec["alt"], "A cover");
        let again = http.put(format!("{url}other.png")).body(png.clone()).send().await.unwrap();
        assert_eq!(again.status(), 404, "a link works once");
        let body: Value = again.json().await.unwrap();
        assert_eq!(body["errors"][0]["code"], "upload_link_invalid");
        assert_eq!(app.media.list(&app.store).unwrap().len(), 1, "nothing more stored");

        // POST without a name in the path, with ?name= instead.
        let url = link_on(&app, &base, None);
        let named: Value = http
            .post(format!("{url}?name=poster.png"))
            .body(crate::media::tests::sample_png(5, 2))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(named["name"], "poster.png");
        // The uploader cannot set or change the alt text: only the link's maker can.
        let url = link_on(&app, &base, Some("Kept"));
        let rec: Value = http
            .put(format!("{url}x.png?alt=Changed"))
            .body(crate::media::tests::sample_png(6, 2))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(rec["alt"], "Kept");
        assert!(named.get("alt").is_none_or(Value::is_null));
    }

    #[tokio::test]
    async fn expired_and_failed_upload_links_are_spent() {
        let (app, _d) = test_app().await;
        let base = serve(app.clone()).await;
        let http = reqwest::Client::new();
        let png = crate::media::tests::sample_png(4, 3);
        let url = link_on(&app, &base, None);
        crate::testing::manual_clock(&app).advance(crate::core::upload_links::LIFETIME_SECS + 60);
        let late = http.put(format!("{url}x.png")).body(png.clone()).send().await.unwrap();
        assert_eq!(late.status(), 404, "expired");

        let url = link_on(&app, &base, None);
        let bad = http.put(format!("{url}notes.txt")).body("just text").send().await.unwrap();
        assert_eq!(bad.status(), 422);
        let body: Value = bad.json().await.unwrap();
        assert_eq!(body["errors"][0]["code"], "unsupported_file", "{body}");
        let retry = http.put(format!("{url}x.png")).body(png).send().await.unwrap();
        assert_eq!(retry.status(), 404, "a failed upload spends the link");
        assert!(app.media.list(&app.store).unwrap().is_empty());
    }

    #[tokio::test]
    async fn making_an_upload_link_needs_a_token() {
        let (app, _d) = test_app().await;
        let base = serve(app.clone()).await;
        let resp = reqwest::Client::new()
            .post(format!("{base}/api/v1/create-upload-link"))
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 401);
    }

    #[tokio::test]
    async fn media_needs_sign_in_and_upload_streams() {
        let (app, _d) = test_app().await;
        let base = serve(app.clone()).await;
        let (_, token) = auth::create_token(&app, "t").unwrap();
        let http = reqwest::Client::new();
        let png = crate::media::tests::sample_png(4, 3);
        let rec: Value = http
            .post(format!("{base}/api/v1/media/upload?name=x.jpg&alt=Tiny"))
            .bearer_auth(&token)
            .body(png.clone())
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(rec["mime"], "image/png");
        assert_eq!(rec["alt"], "Tiny");
        let id = rec["id"].as_str().unwrap();
        let anon = http.get(format!("{base}/media/{id}")).send().await.unwrap();
        assert_eq!(anon.status(), 401);
        let session = auth::new_session(&app).unwrap();
        let got = http
            .get(format!("{base}/media/{id}"))
            .header("cookie", format!("{SESSION_COOKIE}={session}"))
            .send()
            .await
            .unwrap();
        assert_eq!(got.status(), 200);
        assert_eq!(got.bytes().await.unwrap().to_vec(), png);
        auth::sign_out(&app, &session).unwrap();
        let after = http
            .get(format!("{base}/media/{id}"))
            .header("cookie", format!("{SESSION_COOKIE}={session}"))
            .send()
            .await
            .unwrap();
        assert_eq!(after.status(), 401, "signed out: media is closed");
    }

    #[tokio::test]
    async fn a_signed_link_serves_one_file_without_sign_in_until_it_expires() {
        let (app, _d) = test_app().await;
        let base = serve(app.clone()).await;
        let png = crate::media::tests::sample_png(4, 3);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.png");
        std::fs::write(&path, &png).unwrap();
        let rec = app.media.ingest_path(&app.store, &path).await.unwrap();
        let file = crate::connectors::MediaFile {
            id: rec.id.clone(),
            name: "x.png".into(),
            kind: crate::media::MediaKind::Image,
            mime: "image/png".into(),
            size: png.len() as u64,
            width: None,
            height: None,
            duration_ms: None,
            alt: None,
            path: None,
        };
        // The test instance's public address is http, so it makes no links of its own; sign one
        // with its key under the test server's address.
        assert!(!app.media_links().available());
        let links = crate::links::MediaLinks::new("https://pi.example.net", app.vault.link_key());
        let url = links.url_at(&file, app.now()).unwrap().replace("https://pi.example.net", &base);
        assert!(url.ends_with(&format!("/{}.png", rec.id)), "{url}");
        let http = reqwest::Client::new();
        let got = http.get(&url).send().await.unwrap();
        assert_eq!(got.status(), 200);
        assert_eq!(got.headers()["content-type"], "image/png");
        assert_eq!(got.bytes().await.unwrap().to_vec(), png);

        let forged = url.replace(&format!("/{}.png", rec.id), "/other.png");
        assert_eq!(http.get(&forged).send().await.unwrap().status(), 404);
        let old = links.url_at(&file, app.now() - crate::links::LIFETIME_SECS - 10).unwrap();
        let old = old.replace("https://pi.example.net", &base);
        assert_eq!(http.get(&old).send().await.unwrap().status(), 404, "expired");
    }

    #[tokio::test]
    async fn same_result_through_api_and_direct_call() {
        let (app, _d) = test_app().await;
        let base = serve(app.clone()).await;
        let (_, token) = auth::create_token(&app, "t").unwrap();
        let acc = connect_fake(&app, "a").await;
        let input = json!({"text": "x".repeat(210), "accounts": [acc]});
        let direct = crate::ops::call(app.clone(), "validate-post", input.clone()).await.unwrap();
        let via_api: Value = reqwest::Client::new()
            .post(format!("{base}/api/v1/validate-post"))
            .bearer_auth(&token)
            .json(&input)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(direct["problems"], via_api["problems"]);
        assert_eq!(via_api["ok"], false);
    }
}
