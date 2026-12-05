//! MeWe against a stand-in serving mewe.com's developer API.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::core::validation::{Candidate, PartInput, validate_targets};
use crate::testing::{Reply, Standin};

async fn mewe() -> Standin {
    let s = Standin::start().await;
    s.on("GET", "/api/dev/token", |r| {
        if r.headers.get("x-api-key").map(String::as_str) != Some("mewe-key") {
            return Reply::json(400, Value::String("Invalid value for: header X-Api-Key".into()));
        }
        match r.query.get("loginRequestToken").map(String::as_str) {
            Some("lrt-pending") => Reply::ok(json!({"pending": true})),
            _ => Reply::ok(json!({"apiToken": "mewe-api-token", "expiresAt": "2099-03-30T21:07:40.253Z"})),
        }
    });
    s.on("GET", "/api/dev/me", |r| {
        if r.headers.get("x-app-id").map(String::as_str) != Some("mewe-app")
            || r.headers.get("authorization").map(String::as_str) != Some("Bearer mewe-api-token")
        {
            return Reply::json(401, json!({"id": 401, "message": "Unauthorized"}));
        }
        Reply::ok(json!({
            "userId": "58358a6596ee3576d7d947d0", "name": "Danylo V", "firstName": "Danylo", "lastName": "V",
            "profilePhoto": {"href": "/api/v2/photo/p/full", "small": "/api/v2/photo/p/small"},
            "handle": "danylo.v", "timezone": "Europe/Kyiv", "locale": "en",
        }))
    });
    s.on("GET", "/api/dev/groups", |r| {
        if r.query.get("nextId").map(String::as_str) == Some("p2") {
            return Reply::ok(json!({"groups": [{"groupId": "g3", "name": "Third", "ownerId": "o"}]}));
        }
        Reply::ok(json!({
            "groups": [{"groupId": "g1", "name": "Hikers", "ownerId": "o"}, {"groupId": "g2", "name": "Readers", "ownerId": "o"}],
            "nextPage": "/api/dev/groups?nextId=p2",
        }))
    });
    let n = Arc::new(Mutex::new(0));
    s.on("POST", "/api/dev/photo/upload", move |_| {
        let mut n = n.lock().unwrap();
        *n += 1;
        Reply::ok(json!({"id": format!("ph{n}"), "name": "a.png", "type": "image/png", "size": 10}))
    });
    s.on("POST", "/api/dev/group/{}/post", |_| Reply::json(204, Value::Null));
    s.on("POST", "/api/dev/me/post", |_| Reply::json(204, Value::Null));
    s
}

fn connector(s: &Standin) -> MeWe {
    MeWe::new(&s.base)
}

fn keys() -> AppKeys {
    AppKeys { client_id: "mewe-app".into(), client_secret: "mewe-key".into() }
}

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

fn image(dir: &std::path::Path, name: &str) -> MediaFile {
    let path = dir.join(name);
    std::fs::write(&path, crate::media::tests::sample_png(4, 3)).unwrap();
    MediaFile {
        id: format!("med_{name}"),
        name: name.into(),
        kind: MediaKind::Image,
        mime: "image/png".into(),
        size: std::fs::metadata(&path).unwrap().len(),
        width: Some(4),
        height: Some(3),
        duration_ms: None,
        alt: None,
        path: Some(path),
    }
}

fn cx(text: &str, media: Vec<MediaFile>, options: Value) -> PublishCx {
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "58358a6596ee3576d7d947d0".into(),
            name: "Danylo V".into(),
            handle: Some("danylo.v".into()),
            settings: json!({}),
        },
        secret: json!({"access_token": "mewe-api-token", "app_id": "mewe-app"}),
        app: None,
        content: TargetContent {
            target_id: "tgt_1".into(),
            parts: vec![Part { text: text.into(), media }],
            options,
            publish_at: None,
            utc_offset_secs: 0,
        },
        progress: json!({}),
        sink: Arc::new(Sink),
    }
}

async fn serve(app: Arc<crate::app::App>) -> (String, String) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = crate::server::router(app.clone());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let link = crate::core::auth::setup_link(&app).unwrap().unwrap();
    let token = link.split("token=").nth(1).unwrap();
    let session =
        crate::core::auth::complete_setup(&app, token, "correct horse battery", "Europe/Kyiv").unwrap();
    (base, format!("{}={session}", crate::api::SESSION_COOKIE))
}

async fn start(app: &crate::app::App) -> (String, String) {
    let started = crate::core::oauth::start(app, "mewe", None).await.unwrap();
    let crate::core::oauth::Started::Browser { url, .. } = started else { panic!("a browser login") };
    let state =
        reqwest::Url::parse(&url).unwrap().query_pairs().find(|(k, _)| k == "state").unwrap().1.to_string();
    (url, state)
}

// ---------------------------------------------------------------------------------------------
// Connect MeWe with the person's MeWe app

#[tokio::test]
async fn login_still_pending_does_not_fail_and_says_to_approve_on_mewe() {
    let s = mewe().await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    crate::core::accounts::save_app_keys(&app, "mewe", "mewe-app", "mewe-key").unwrap();
    let (base, cookie) = serve(app.clone()).await;
    let (url, state) = start(&app).await;
    assert!(url.starts_with(&format!("{}/login?client_id=mewe-app", s.base)), "{url}");

    // MeWe sends the browser back with `loginRequestToken` before the person approved.
    let page = reqwest::Client::new()
        .get(format!("{base}/connect/mewe/callback?loginRequestToken=lrt-pending&state={state}"))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(page.contains("still waiting for your approval in MeWe"), "{page}");
    assert!(page.contains("connect again"), "{page}");
    assert_eq!(s.calls("GET", "/api/dev/token")[0].query["loginRequestToken"], "lrt-pending");
    assert!(crate::core::accounts::list(&app).unwrap().is_empty(), "nothing is saved");

    // After approving, connecting again saves the account.
    let (_, state) = start(&app).await;
    let r = reqwest::Client::new()
        .get(format!("{base}/connect/mewe/callback?loginRequestToken=lrt-ok&state={state}"))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap();
    let page = r.text().await.unwrap();
    assert!(page.contains("Connected: Danylo V"), "{page}");
}

#[tokio::test]
async fn connected_with_the_api_token_and_app_id_only() {
    let s = mewe().await;
    let a =
        connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "lrt-ok", "v").await.unwrap();
    assert_eq!(a[0].external_id, "58358a6596ee3576d7d947d0");
    assert_eq!(a[0].name, "Danylo V");
    assert_eq!(a[0].handle.as_deref(), Some("danylo.v"));
    assert_eq!(a[0].secret["access_token"], "mewe-api-token");
    assert_eq!(a[0].secret["app_id"], "mewe-app");
    assert!(!a[0].secret.to_string().contains("mewe-key"), "the API key is not copied into the account");
    assert!(!a[0].has_refresh);
    assert!(a[0].expires_in.unwrap() > 86_400 * 365);
    // No renewal: the account shows "reconnect" when the token runs out.
    assert!(connector(&s).refresh(&http_client(), Some(&keys()), &a[0].secret).await.unwrap().is_none());

    let wrong = AppKeys { client_id: "mewe-app".into(), client_secret: "other".into() };
    let e = connector(&s)
        .complete_login(&http_client(), &wrong, "https://me/cb", "lrt-ok", "v")
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("X-Api-Key"), "{}", e.message);
}

// ---------------------------------------------------------------------------------------------
// Publish to MeWe

#[tokio::test]
async fn the_groups_are_listed_and_a_group_not_among_them_fails_validation() {
    let s = mewe().await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    let new =
        connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "lrt-ok", "v").await.unwrap();
    let acc = crate::core::accounts::save_new(&app, "mewe", new).unwrap()[0].id.clone();
    let v =
        crate::ops::call(app.clone(), "list-option-values", json!({"account_id": acc, "option": "group"}))
            .await
            .unwrap();
    assert_eq!(
        v,
        json!([{"value": "g1", "label": "Hikers"}, {"value": "g2", "label": "Readers"}, {"value": "g3", "label": "Third"}])
    );
    assert_eq!(s.calls("GET", "/api/dev/groups")[0].headers["x-app-id"], "mewe-app");

    let shared = PartInput { text: "hi".into(), media: vec![] };
    let c = Candidate { account_id: acc, target_id: None, own: None, options: json!({"group": "g9"}) };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    assert!(r.problems.iter().any(|p| p.code == "option_not_allowed"), "{:?}", r.problems);
}

#[tokio::test]
async fn group_post_with_photos_records_the_groups_address() {
    let s = mewe().await;
    let dir = tempfile::tempdir().unwrap();
    let mut cx = cx(
        "Trail report",
        vec![image(dir.path(), "a.png"), image(dir.path(), "b.png")],
        json!({"group": "g1"}),
    );
    let out = connector(&s).publish(&mut cx).await.unwrap();
    let Outcome::Published { url, .. } = out else { panic!() };
    assert_eq!(url.as_deref(), Some("https://mewe.com/group/g1"));
    let uploads = s.calls("POST", "/api/dev/photo/upload");
    assert_eq!(uploads.len(), 2);
    assert!(String::from_utf8_lossy(&uploads[0].body).contains("name=\"file\"; filename=\"a.png\""));
    let post = &s.calls("POST", "/api/dev/group/g1/post")[0];
    assert_eq!(post.json(), json!({"text": "Trail report", "uploadedPhotoIds": "ph1,ph2"}));
    assert_eq!(post.headers["authorization"], "Bearer mewe-api-token");
    assert_eq!(post.headers["x-app-id"], "mewe-app");

    connector(&s).publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/api/dev/group/g1/post").len(), 1, "a retry posts nothing new");
}

#[tokio::test]
async fn timeline_post_without_a_group() {
    let s = mewe().await;
    let mut cx = cx("Hello MeWe", vec![], json!({}));
    let out = connector(&s).publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "timeline:tgt_1".into(),
            url: Some("https://mewe.com/danylo.v/posts".into())
        }
    );
    assert_eq!(s.calls("POST", "/api/dev/me/post")[0].json(), json!({"text": "Hello MeWe"}));
}

#[tokio::test]
async fn a_retry_after_a_refused_post_reuses_the_uploaded_photos() {
    let s = mewe().await;
    s.on_seq(
        "POST",
        "/api/dev/group/{}/post",
        vec![
            Reply::json(420, json!({"id": 420, "message": "Enhance Your Calm"})),
            Reply::json(
                403,
                json!({"id": 403, "message": "Forbidden", "requiredPermissions": ["post_content"]}),
            ),
            Reply::json(204, Value::Null),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let mut cx = cx("x", vec![image(dir.path(), "a.png")], json!({"group": "g2"}));
    let e = connector(&s).publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary, "420 is MeWe's rate limit");
    assert!(e.retry_after.is_some());
    assert!(connector(&s).nothing_sent(&cx.progress));

    let e = connector(&s).publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.hint.unwrap().contains("post_content"));

    connector(&s).publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/api/dev/photo/upload").len(), 1, "the photo was uploaded once");
}

#[tokio::test]
async fn an_expired_token_asks_to_reconnect() {
    let s = mewe().await;
    s.on("POST", "/api/dev/me/post", |_| Reply::json(401, json!({"id": 401, "message": "Unauthorized"})));
    let mut cx = cx("x", vec![], json!({}));
    let e = connector(&s).publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(connector(&s).nothing_sent(&cx.progress));
}
