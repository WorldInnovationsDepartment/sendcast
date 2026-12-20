//! Test support: a stand-in HTTP server for platform tests, a stand-in for the fake connector's
//! platform, and helpers to build an instance in a temporary directory.
//!
//! The stand-in records every request (method, path, query, headers and the first 64 KiB of the
//! body, plus the body's full size) and answers from scripted routes. Large bodies are read and
//! counted, never kept, so a test can stream hundreds of megabytes through it.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use futures_util::StreamExt;
use serde_json::{Value, json};

use crate::app::App;
use crate::config::Config;
use crate::connectors::Registry;
use crate::core::time::{Clock, ManualClock};

const KEEP_BODY: usize = 64 * 1024;

#[derive(Debug, Clone)]
pub struct Recorded {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub headers: HashMap<String, String>,
    /// The first 64 KiB of the body.
    pub body: Bytes,
    pub body_len: usize,
}

impl Recorded {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
    pub fn form(&self) -> HashMap<String, String> {
        parse_query(std::str::from_utf8(&self.body).unwrap_or(""))
    }
}

#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    pub body: Value,
    pub headers: Vec<(String, String)>,
    /// A raw body instead of JSON.
    pub raw: Option<Bytes>,
}

impl Reply {
    pub fn json(status: u16, body: Value) -> Reply {
        Reply { status, body, headers: vec![], raw: None }
    }
    pub fn bytes(status: u16, content_type: &str, data: Vec<u8>) -> Reply {
        Reply {
            status,
            body: Value::Null,
            headers: vec![("content-type".into(), content_type.into())],
            raw: Some(Bytes::from(data)),
        }
    }
    pub fn ok(body: Value) -> Reply {
        Reply::json(200, body)
    }
    pub fn header(mut self, k: &str, v: &str) -> Reply {
        self.headers.push((k.into(), v.into()));
        self
    }
    pub fn redirect(to: &str) -> Reply {
        Reply::json(302, Value::Null).header("location", to)
    }
}

type Handler = Arc<dyn Fn(&Recorded) -> Reply + Send + Sync>;

struct Route {
    method: String,
    pattern: String,
    handler: Handler,
}

#[derive(Default)]
struct State {
    routes: Mutex<Vec<Route>>,
    log: Mutex<Vec<Recorded>>,
}

/// A local HTTP server standing in for a platform.
#[derive(Clone)]
pub struct Standin {
    pub base: String,
    state: Arc<State>,
}

impl Standin {
    pub async fn start() -> Standin {
        let state = Arc::new(State::default());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind stand-in");
        let base = format!("http://{}", listener.local_addr().unwrap());
        let s2 = state.clone();
        let app = axum::Router::new().fallback(move |req: Request| {
            let s = s2.clone();
            async move { handle(s, req).await }
        });
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Standin { base, state }
    }

    /// Answer `method pattern` with `f`. A `{}` segment in the pattern matches any one segment.
    /// Later routes win over earlier ones, so a test can override a default.
    pub fn on(&self, method: &str, pattern: &str, f: impl Fn(&Recorded) -> Reply + Send + Sync + 'static) {
        self.state.routes.lock().unwrap().insert(
            0,
            Route { method: method.to_uppercase(), pattern: pattern.into(), handler: Arc::new(f) },
        );
    }

    /// Answer with these replies in order; the last one repeats.
    pub fn on_seq(&self, method: &str, pattern: &str, replies: Vec<Reply>) {
        let q = Arc::new(Mutex::new(VecDeque::from(replies)));
        self.on(method, pattern, move |_| {
            let mut q = q.lock().unwrap();
            if q.len() > 1 {
                q.pop_front().unwrap()
            } else {
                q.front().cloned().unwrap_or(Reply::json(500, json!({})))
            }
        });
    }

    pub fn requests(&self) -> Vec<Recorded> {
        self.state.log.lock().unwrap().clone()
    }

    pub fn calls(&self, method: &str, pattern: &str) -> Vec<Recorded> {
        self.requests()
            .into_iter()
            .filter(|r| r.method == method.to_uppercase() && matches(pattern, &r.path))
            .collect()
    }

    pub fn clear_log(&self) {
        self.state.log.lock().unwrap().clear();
    }
}

fn matches(pattern: &str, path: &str) -> bool {
    let p: Vec<&str> = pattern.trim_matches('/').split('/').collect();
    let a: Vec<&str> = path.trim_matches('/').split('/').collect();
    if p.last() == Some(&"*") {
        return a.len() >= p.len() - 1 && p[..p.len() - 1].iter().zip(&a).all(|(x, y)| *x == "{}" || x == y);
    }
    p.len() == a.len() && p.iter().zip(&a).all(|(x, y)| *x == "{}" || x == y)
}

pub fn parse_query(q: &str) -> HashMap<String, String> {
    q.split('&')
        .filter(|s| !s.is_empty())
        .filter_map(|kv| {
            let mut it = kv.splitn(2, '=');
            let k = it.next()?;
            let v = it.next().unwrap_or("");
            Some((pct_decode(k), pct_decode(v)))
        })
        .collect()
}

fn pct_decode(s: &str) -> String {
    let b = s.replace('+', " ");
    let bytes = b.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 3 <= bytes.len()
            && let Ok(v) = u8::from_str_radix(&b[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

async fn handle(state: Arc<State>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let headers: HashMap<String, String> = parts
        .headers
        .iter()
        .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    let mut kept = Vec::new();
    let mut len = 0usize;
    let mut stream = body.into_data_stream();
    while let Some(Ok(chunk)) = stream.next().await {
        len += chunk.len();
        if kept.len() < KEEP_BODY {
            let take = (KEEP_BODY - kept.len()).min(chunk.len());
            kept.extend_from_slice(&chunk[..take]);
        }
    }
    let rec = Recorded {
        method: parts.method.as_str().to_string(),
        path: parts.uri.path().to_string(),
        query: parse_query(parts.uri.query().unwrap_or("")),
        headers,
        body: Bytes::from(kept),
        body_len: len,
    };
    state.log.lock().unwrap().push(rec.clone());
    let handler = {
        let routes = state.routes.lock().unwrap();
        routes
            .iter()
            .find(|r| r.method == rec.method && matches(&r.pattern, &rec.path))
            .map(|r| r.handler.clone())
    };
    let reply = match handler {
        Some(h) => h(&rec),
        None => Reply::json(
            404,
            json!({"error": format!("stand-in has no route for {} {}", rec.method, rec.path)}),
        ),
    };
    let mut resp = Response::builder()
        .status(StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR));
    let mut hm = HeaderMap::new();
    for (k, v) in &reply.headers {
        if let (Ok(k), Ok(v)) = (k.parse::<axum::http::HeaderName>(), v.parse()) {
            hm.insert(k, v);
        }
    }
    let body = match (&reply.raw, reply.body.is_null()) {
        (Some(raw), _) => Body::from(raw.clone()),
        (None, true) => Body::empty(),
        (None, false) => Body::from(reply.body.to_string()),
    };
    if reply.raw.is_none() && !reply.body.is_null() {
        resp = resp.header("content-type", "application/json");
    }
    let mut r = resp.body(body).unwrap();
    r.headers_mut().extend(hm);
    r
}

// ---------------------------------------------------------------------------------------------
// The fake connector's platform

/// A stand-in for the fake connector's platform with working defaults: OAuth, profile, posts,
/// media uploads (video goes through processing once).
pub async fn fake_platform() -> Standin {
    let s = Standin::start().await;
    s.on("GET", "/oauth/authorize", |r| {
        let redirect = r.query.get("redirect_uri").cloned().unwrap_or_default();
        let state = r.query.get("state").cloned().unwrap_or_default();
        Reply::redirect(&format!("{redirect}?code=code-1&state={state}"))
    });
    s.on("POST", "/oauth/token", |r| {
        let form = r.form();
        let n = form.get("refresh_token").map(|t| format!("{t}+")).unwrap_or_else(|| "rt-1".into());
        Reply::ok(json!({"access_token": format!("at-{n}"), "refresh_token": n, "expires_in": 3600}))
    });
    s.on("GET", "/me", |_| {
        Reply::ok(json!({"id": "u-1", "name": "Fake Person", "handle": "fake", "picture": null}))
    });
    let counter = Arc::new(Mutex::new(0u32));
    let c2 = counter.clone();
    s.on("POST", "/posts", move |r| {
        let mut n = c2.lock().unwrap();
        *n += 1;
        let body = r.json();
        Reply::json(
            201,
            json!({"id": format!("p{}", *n), "url": format!("https://fake.example/p{}", *n), "echo": body}),
        )
    });
    let comments = Arc::new(Mutex::new(0u32));
    s.on("POST", "/posts/{}/comments", move |r| {
        let mut n = comments.lock().unwrap();
        *n += 1;
        let post = r.path.split('/').nth(2).unwrap_or_default().to_string();
        Reply::json(201, json!({"id": format!("c{}", *n), "url": format!("https://fake.example/{post}#c{}", *n), "echo": r.json()}))
    });
    let media_counter = Arc::new(Mutex::new(0u32));
    s.on("POST", "/media", move |r| {
        let mut n = media_counter.lock().unwrap();
        *n += 1;
        let video = r.headers.get("content-type").is_some_and(|t| t.starts_with("video/"));
        Reply::json(201, json!({"id": format!("m{}", *n), "status": if video { "processing" } else { "ready" }, "bytes": r.body_len}))
    });
    s.on("GET", "/media/{}", |_| Reply::ok(json!({"status": "ready"})));
    s.on("GET", "/analytics/posts", |_| Reply::ok(json!({"posts": [], "next": null})));
    s.on("GET", "/analytics/numbers", |r| {
        let ids = r.query.get("ids").cloned().unwrap_or_default();
        let numbers: serde_json::Map<String, Value> = ids
            .split(',')
            .filter(|i| !i.is_empty())
            .map(|i| (i.to_string(), json!({"views": 100, "reactions": 5, "comments": 1})))
            .collect();
        Reply::ok(json!({"numbers": numbers}))
    });
    s.on("GET", "/analytics/account", |r| {
        let to = r.query.get("to").cloned().unwrap_or_default();
        Reply::ok(json!({"days": [{"day": to, "followers": 42}]}))
    });
    s.on("GET", "/boards", |_| {
        Reply::ok(json!([{"id": "b-1", "name": "Recipes"}, {"id": "b-2", "name": "Travel"}]))
    });
    s
}

/// A stand-in for GitHub serving one empty repository, `octo/site` on `main`, that accepts every
/// commit (demos and browser tests; the connector's own tests use a stricter one).
pub async fn github_site() -> Standin {
    let s = Standin::start().await;
    let repo = "/repos/octo/site";
    let head = Arc::new(Mutex::new("c0".to_string()));
    s.on("GET", repo, |_| Reply::ok(json!({"full_name": "octo/site"})));
    let h = head.clone();
    s.on("GET", &format!("{repo}/git/ref/heads/main"), move |_| {
        Reply::ok(json!({"object": {"sha": h.lock().unwrap().clone()}}))
    });
    s.on("GET", &format!("{repo}/git/commits/{{}}"), |r| {
        Reply::ok(json!({"tree": {"sha": format!("t-{}", r.path.rsplit('/').next().unwrap_or(""))}}))
    });
    s.on("GET", &format!("{repo}/contents/*"), |_| Reply::json(404, json!({"message": "Not Found"})));
    let n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for kind in ["blobs", "trees", "commits"] {
        let n = n.clone();
        s.on("POST", &format!("{repo}/git/{kind}"), move |_| {
            let i = n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Reply::json(201, json!({"sha": format!("{kind}-{i}")}))
        });
    }
    s.on("PATCH", &format!("{repo}/git/refs/heads/main"), move |r| {
        let sha = r.json()["sha"].as_str().unwrap_or("").to_string();
        *head.lock().unwrap() = sha.clone();
        Reply::ok(json!({"object": {"sha": sha}}))
    });
    s
}

// ---------------------------------------------------------------------------------------------
// Instances for tests

pub const T0: i64 = 1_800_000_000; // 2027-01-15T08:00:00Z

/// An instance in a temporary directory with only the fake connector, pointed at a dead address.
/// The clock is a [`ManualClock`] at [`T0`].
pub async fn test_app() -> (Arc<App>, tempfile::TempDir) {
    test_app_with("http://127.0.0.1:9").await
}

pub async fn test_app_with(fake_base: &str) -> (Arc<App>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::with(vec![Arc::new(crate::connectors::fake::Fake::new(fake_base))]);
    let app = App::open_with(Config::for_dir(dir.path()), registry, Arc::new(ManualClock::at(T0))).unwrap();
    (app, dir)
}

/// Like [`test_app`], with two-step sign-in on, as it is by default outside tests.
pub async fn test_app_two_factor() -> (Arc<App>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::with(vec![Arc::new(crate::connectors::fake::Fake::new("http://127.0.0.1:9"))]);
    let mut config = Config::for_dir(dir.path());
    config.two_factor = true;
    let app = App::open_with(config, registry, Arc::new(ManualClock::at(T0))).unwrap();
    (app, dir)
}

/// An instance with the given connectors instead of the fake one.
pub async fn test_app_using(
    connectors: Vec<Arc<dyn crate::connectors::Connector>>,
) -> (Arc<App>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let app = App::open_with(
        Config::for_dir(dir.path()),
        Registry::with(connectors),
        Arc::new(ManualClock::at(T0)),
    )
    .unwrap();
    (app, dir)
}

/// The manual clock of a test instance.
pub fn manual_clock(app: &App) -> &ManualClock {
    let c: &dyn Clock = app.clock.as_ref();
    c.as_any().downcast_ref::<ManualClock>().expect("test instances use a ManualClock")
}

/// Connect an account of the fake connector without a login.
pub async fn connect_fake(app: &App, ext: &str) -> String {
    let accounts = crate::core::accounts::save_new(
        app,
        "fake",
        vec![crate::connectors::NewAccount {
            external_id: ext.into(),
            name: format!("Fake {ext}"),
            handle: Some(ext.into()),
            picture: None,
            secret: json!({"access_token": format!("at-{ext}"), "refresh_token": format!("rt-{ext}")}),
            expires_in: Some(30 * 86_400),
            has_refresh: true,
            settings: json!({}),
        }],
    )
    .unwrap();
    accounts[0].id.clone()
}

/// Schedule a text post to accounts; returns the post id.
pub async fn schedule_simple(app: &App, accounts: &[&String], text: &str, at: i64) -> String {
    let input = crate::core::posts::PostInput {
        text: text.into(),
        accounts: accounts.iter().map(|a| a.to_string()).collect(),
        ..Default::default()
    };
    crate::core::posts::save(app, None, &input, crate::core::posts::Mode::Schedule(at)).await.unwrap().post.id
}

pub async fn schedule_to_group(app: &App, group: &str, text: &str) -> String {
    let input =
        crate::core::posts::PostInput { text: text.into(), groups: vec![group.into()], ..Default::default() };
    crate::core::posts::save(app, None, &input, crate::core::posts::Mode::Schedule(app.now() + 3600))
        .await
        .unwrap()
        .post
        .id
}

/// A connector (`pages`) whose browser login finds `n` Pages and lets the person choose which to
/// save; everything else is the fake connector.
pub struct Pages {
    pub n: usize,
    inner: crate::connectors::fake::Fake,
}

impl Pages {
    pub fn new(n: usize, fake_base: &str) -> Pages {
        Pages { n, inner: crate::connectors::fake::Fake::new(fake_base) }
    }
}

#[async_trait::async_trait]
impl crate::connectors::Connector for Pages {
    fn descriptor(&self) -> crate::connectors::Descriptor {
        let mut d = self.inner.descriptor();
        d.id = "pages".into();
        d.name = "Pages".into();
        d.choose_accounts = true;
        d
    }
    fn authorize_url(
        &self,
        app: &crate::connectors::AppKeys,
        redirect_uri: &str,
        state: &str,
        challenge: &str,
    ) -> std::result::Result<String, crate::connectors::ConnectorError> {
        self.inner.authorize_url(app, redirect_uri, state, challenge)
    }
    async fn complete_login(
        &self,
        _: &reqwest::Client,
        _: &crate::connectors::AppKeys,
        _: &str,
        _: &str,
        _: &str,
    ) -> std::result::Result<Vec<crate::connectors::NewAccount>, crate::connectors::ConnectorError> {
        Ok((1..=self.n)
            .map(|i| crate::connectors::NewAccount {
                external_id: format!("page-{i}"),
                name: format!("Page {i}"),
                handle: None,
                picture: None,
                secret: serde_json::json!({"access_token": format!("PAGE-TOKEN-{i}")}),
                expires_in: None,
                has_refresh: false,
                settings: serde_json::json!({}),
            })
            .collect())
    }
    async fn check(
        &self,
        _: &reqwest::Client,
        _: &crate::connectors::AccountView,
        _: &Value,
    ) -> std::result::Result<(), crate::connectors::ConnectorError> {
        Ok(())
    }
    async fn publish(
        &self,
        cx: &mut crate::connectors::PublishCx,
    ) -> std::result::Result<crate::connectors::Outcome, crate::connectors::ConnectorError> {
        self.inner.publish(cx).await
    }
}

/// A small PDF on disk, as a connector receives it (document tests).
pub fn pdf_file(dir: &std::path::Path, name: &str) -> crate::connectors::MediaFile {
    let path = dir.join(name);
    std::fs::write(&path, b"%PDF-1.4\n1 0 obj << >> endobj\ntrailer << >>\n%%EOF\n").unwrap();
    let size = std::fs::metadata(&path).unwrap().len();
    crate::connectors::MediaFile {
        id: format!("med_{name}"),
        name: name.into(),
        kind: crate::media::MediaKind::Document,
        mime: "application/pdf".into(),
        size,
        width: None,
        height: None,
        duration_ms: None,
        alt: None,
        path: Some(path),
    }
}
