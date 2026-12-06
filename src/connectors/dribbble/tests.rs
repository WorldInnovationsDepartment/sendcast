//! Dribbble against a stand-in serving both dribbble.com (login) and api.dribbble.com.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::media::MediaKind;
use crate::testing::{Reply, Standin};

async fn dribbble() -> Standin {
    let s = Standin::start().await;
    s.on("POST", "/oauth/token", |_| {
        Reply::ok(json!({"access_token": "dr-at", "token_type": "bearer", "scope": "public upload"}))
    });
    s.on("GET", "/v2/user", |r| {
        if r.headers.get("authorization").map(String::as_str) != Some("Bearer dr-at") {
            return Reply::json(401, json!({"message": "Bad credentials."}));
        }
        Reply::ok(json!({
            "id": 1234, "name": "Ada Designer", "login": "ada",
            "avatar_url": "https://cdn.dribbble.com/ada.png", "can_upload_shot": true
        }))
    });
    s.on("POST", "/v2/shots", |_| {
        Reply::json(202, Value::Null).header("location", "https://api.dribbble.com/v2/shots/471756")
    });
    s
}

fn connector(s: &Standin) -> Dribbble {
    Dribbble::new(&s.base, &s.base)
}

fn keys() -> AppKeys {
    AppKeys { client_id: "cid".into(), client_secret: "csecret".into() }
}

#[derive(Default)]
struct Sink(Mutex<Vec<Value>>);
impl ProgressSink for Sink {
    fn save(&self, p: &Value) -> Result<(), ConnectorError> {
        self.0.lock().unwrap().push(p.clone());
        Ok(())
    }
}

fn image(dir: &std::path::Path, w: u32, h: u32) -> MediaFile {
    let path = dir.join("shot.png");
    std::fs::write(&path, vec![7u8; 5000]).unwrap();
    MediaFile {
        id: "med_1".into(),
        name: "shot.png".into(),
        kind: MediaKind::Image,
        mime: "image/png".into(),
        size: 5000,
        width: Some(w),
        height: Some(h),
        duration_ms: None,
        alt: None,
        path: Some(path),
    }
}

fn account() -> AccountView {
    AccountView {
        id: "acc_1".into(),
        external_id: "1234".into(),
        name: "Ada".into(),
        handle: Some("ada".into()),
        settings: json!({"can_upload_shot": true}),
    }
}

fn content(text: &str, media: Vec<MediaFile>, options: Value) -> TargetContent {
    TargetContent {
        target_id: "tgt_1".into(),
        parts: vec![Part { text: text.into(), media }],
        options,
        publish_at: None,
        utc_offset_secs: 0,
    }
}

fn cx(content: TargetContent, sink: Arc<Sink>) -> PublishCx {
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: account(),
        secret: json!({"access_token": "dr-at"}),
        app: None,
        content,
        progress: json!({}),
        sink,
    }
}

async fn problems(c: &Dribbble, content: &TargetContent) -> Vec<Problem> {
    let http = http_client();
    let acc = account();
    c.validate(&ValidateCx { http: &http, account: &acc, secret: None }, content).await
}

#[test]
fn declaration_is_complete() {
    let d = Dribbble::default().descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert_eq!(d.media.max_images, 1);
    assert_eq!(d.media.max_videos, 0);
    assert_eq!(d.oauth.unwrap().scopes, vec!["public", "upload"]);
}

#[tokio::test]
async fn login_asks_for_upload_and_saves_the_profile() {
    let s = dribbble().await;
    let c = connector(&s);
    let url = c.authorize_url(&keys(), "https://me.example/connect/dribbble/callback", "st", "ch").unwrap();
    assert!(url.starts_with(&format!("{}/oauth/authorize?", s.base)), "{url}");
    assert!(url.contains("scope=public+upload"), "{url}");
    assert!(url.contains("state=st"), "{url}");
    let accounts = c.complete_login(&http_client(), &keys(), "https://me/cb", "code-1", "v").await.unwrap();
    let a = &accounts[0];
    assert_eq!(
        (a.external_id.as_str(), a.name.as_str(), a.handle.as_deref()),
        ("1234", "Ada Designer", Some("ada"))
    );
    assert!(!a.has_refresh);
    assert_eq!(a.expires_in, None);
    assert_eq!(a.secret, json!({"access_token": "dr-at"}));
    let form = s.calls("POST", "/oauth/token")[0].form();
    assert_eq!(form["code"], "code-1");
    assert_eq!(form["client_secret"], "csecret");
}

#[tokio::test]
async fn login_without_upload_scope_points_to_upload_access() {
    let s = dribbble().await;
    s.on("POST", "/oauth/token", |_| Reply::ok(json!({"access_token": "dr-at", "scope": "public"})));
    let e =
        connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.hint.unwrap().contains("dribbble.md#upload-access"));
}

#[tokio::test]
async fn refused_code_is_a_credentials_error() {
    let s = dribbble().await;
    s.on("POST", "/oauth/token", |_| {
        Reply::json(400, json!({"error": "invalid_grant", "error_description": "The code has expired"}))
    });
    let e =
        connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("The code has expired"), "{}", e.message);
}

#[tokio::test]
async fn no_refresh_token_means_no_renewal() {
    let c = Dribbble::default();
    let r = c.refresh(&http_client(), Some(&keys()), &json!({"access_token": "dr-at"})).await.unwrap();
    assert!(r.is_none());
}

#[tokio::test]
async fn no_image_fails_validation() {
    let c = Dribbble::default();
    let p = problems(&c, &content("A description", vec![], json!({"title": "Logo"}))).await;
    assert_eq!(p.len(), 1, "{p:?}");
    assert_eq!(p[0].code, "image_required");
    assert!(p[0].message.contains("needs one image"));
}

#[tokio::test]
async fn title_size_and_tags_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    let c = Dribbble::default();
    let tags: Vec<String> = (0..13).map(|i| format!("t{i}")).collect();
    let p = problems(&c, &content("", vec![image(dir.path(), 1024, 768)], json!({"tags": tags}))).await;
    let codes: Vec<&str> = p.iter().map(|p| p.code.as_str()).collect();
    assert_eq!(codes, vec!["title_required", "too_many_tags", "image_size"]);
    let ok = problems(&c, &content("", vec![image(dir.path(), 800, 600)], json!({"title": "Logo"}))).await;
    assert!(ok.is_empty(), "{ok:?}");
}

#[test]
fn account_that_cannot_upload_is_warned() {
    let c = Dribbble::default();
    let mut acc = account();
    acc.settings = json!({"can_upload_shot": false});
    let w = c.warnings(&acc, &content("", vec![], json!({})));
    assert_eq!(w[0].code, "dribbble_cannot_upload");
    assert!(c.warnings(&account(), &content("", vec![], json!({}))).is_empty());
}

#[tokio::test]
async fn shot_is_published_with_title_image_description_and_tags() {
    let s = dribbble().await;
    let c = connector(&s);
    let dir = tempfile::tempdir().unwrap();
    let sink = Arc::new(Sink::default());
    let mut cx = cx(
        content(
            "New logo for a bakery",
            vec![image(dir.path(), 800, 600)],
            json!({"title": "Bakery logo", "tags": ["logo", "branding"], "low_profile": true}),
        ),
        sink.clone(),
    );
    assert!(c.nothing_sent(&cx.progress));
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published { id: "471756".into(), url: Some("https://dribbble.com/shots/471756".into()) }
    );
    let req = &s.calls("POST", "/v2/shots")[0];
    assert_eq!(req.headers["authorization"], "Bearer dr-at");
    let body = String::from_utf8_lossy(&req.body);
    for want in [
        "name=\"title\"\r\n\r\nBakery logo",
        "name=\"description\"\r\n\r\nNew logo for a bakery",
        "name=\"tags[]\"\r\n\r\nlogo",
        "name=\"tags[]\"\r\n\r\nbranding",
        "name=\"low_profile\"\r\n\r\ntrue",
        "name=\"image\"; filename=\"shot.png\"",
    ] {
        assert!(body.contains(want), "missing {want:?} in {body}");
    }
    assert!(req.body_len > 5000);
    // Progress said "posting" before the request, then the shot.
    let saved = sink.0.lock().unwrap().clone();
    assert_eq!(saved[0]["posting"], true);
    assert_eq!(saved.last().unwrap()["shot"], "471756");

    // A retry publishes nothing new.
    c.publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/v2/shots").len(), 1);
    assert!(!c.nothing_sent(&cx.progress));
}

#[tokio::test]
async fn upload_refused_links_to_upload_access() {
    let s = dribbble().await;
    s.on("POST", "/v2/shots", |_| Reply::json(403, json!({"message": "You do not have upload access."})));
    let c = connector(&s);
    let dir = tempfile::tempdir().unwrap();
    let mut cx = cx(
        content("", vec![image(dir.path(), 400, 300)], json!({"title": "Logo"})),
        Arc::new(Sink::default()),
    );
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("You do not have upload access."), "{}", e.message);
    let hint = e.hint.unwrap();
    assert!(
        hint.contains("https://github.com/") && hint.contains("docs/connectors/dribbble.md#upload-access"),
        "{hint}"
    );
    // Refused, so nothing reached Dribbble and a retry may send again.
    assert!(c.nothing_sent(&cx.progress));
}

#[tokio::test]
async fn validation_errors_carry_dribbbles_words_and_rate_limits_wait() {
    let s = dribbble().await;
    s.on("POST", "/v2/shots", |_| {
        Reply::json(422, json!({"message": "Validation failed.", "errors": [{"attribute": "image", "message": "must be 400x300 or 800x600"}]}))
    });
    let c = connector(&s);
    let dir = tempfile::tempdir().unwrap();
    let mut cx = cx(
        content("", vec![image(dir.path(), 400, 300)], json!({"title": "Logo"})),
        Arc::new(Sink::default()),
    );
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("Validation failed. image must be 400x300 or 800x600"), "{}", e.message);

    s.on("POST", "/v2/shots", |_| {
        Reply::json(429, json!({"message": "API rate limit exceeded."})).header("retry-after", "30")
    });
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    assert_eq!(e.retry_after, Some(30));
}

#[tokio::test]
async fn lost_answer_is_unknown_and_never_resent() {
    let s = dribbble().await;
    let c = connector(&s);
    let dir = tempfile::tempdir().unwrap();
    let mut cx = cx(
        content("", vec![image(dir.path(), 400, 300)], json!({"title": "Logo"})),
        Arc::new(Sink::default()),
    );
    // A restart finds "posting" saved without a shot: the request may have arrived.
    cx.progress = json!({"posting": true});
    assert!(!c.nothing_sent(&cx.progress));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Unknown);
    assert!(s.calls("POST", "/v2/shots").is_empty());
}

#[tokio::test]
async fn revoked_token_is_a_credentials_error_on_check() {
    let s = dribbble().await;
    let e =
        connector(&s).check(&http_client(), &account(), &json!({"access_token": "old"})).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
}
