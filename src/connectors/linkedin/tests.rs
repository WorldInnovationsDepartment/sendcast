//! LinkedIn against a stand-in serving both www.linkedin.com (login) and api.linkedin.com.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::core::validation::{Candidate, PartInput, validate_targets};
use crate::media::MediaKind;
use crate::testing::{Reply, Standin};

async fn linkedin() -> Standin {
    let s = Standin::start().await;
    s.on("POST", "/oauth/v2/accessToken", |_| {
        Reply::ok(json!({"access_token": "li-at", "expires_in": 5_184_000, "scope": "openid,profile,w_member_social"}))
    });
    s.on("GET", "/v2/userinfo", |_| {
        Reply::ok(
            json!({"sub": "782bbtaQ", "name": "Danylo Vorvul", "picture": "https://media.licdn.com/p.jpg"}),
        )
    });
    let n = Arc::new(Mutex::new(0));
    s.on("POST", "/rest/images", move |r| {
        assert_eq!(r.query.get("action").map(String::as_str), Some("initializeUpload"));
        let mut n = n.lock().unwrap();
        *n += 1;
        let base = r.headers["host"].clone();
        Reply::ok(json!({"value": {
            "uploadUrl": format!("http://{base}/upload/image/{n}"),
            "image": format!("urn:li:image:I{n}"),
        }}))
    });
    s.on("PUT", "/upload/image/{}", |_| Reply::json(201, Value::Null));
    s.on("POST", "/rest/posts", |_| Reply::json(201, Value::Null).header("x-restli-id", "urn:li:share:7000"));
    s
}

/// Video routes: two parts, ETags per part, then the given processing states in turn.
fn video_routes(s: &Standin, states: Vec<Value>) {
    s.on("POST", "/rest/videos", |r| {
        let base = r.headers["host"].clone();
        match r.query.get("action").map(String::as_str) {
            Some("initializeUpload") => Reply::ok(json!({"value": {
                "video": "urn:li:video:V1",
                "uploadToken": "",
                "uploadInstructions": [
                    {"uploadUrl": format!("http://{base}/upload/video/1"), "firstByte": 0, "lastByte": 4_194_303},
                    {"uploadUrl": format!("http://{base}/upload/video/2"), "firstByte": 4_194_304, "lastByte": 5_999_999},
                ],
            }})),
            Some("finalizeUpload") => Reply::ok(Value::Null),
            _ => Reply::json(400, json!({"message": "unknown action"})),
        }
    });
    s.on("PUT", "/upload/video/{}", |r| {
        let part = r.path.rsplit('/').next().unwrap().to_string();
        Reply::json(200, Value::Null).header("etag", &format!("etag-{part}"))
    });
    s.on_seq("GET", "/rest/videos/{}", states.into_iter().map(Reply::ok).collect());
}

fn connector(s: &Standin) -> LinkedIn {
    LinkedIn::new(&s.base, &s.base)
}

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

fn file(
    dir: &std::path::Path,
    name: &str,
    kind: MediaKind,
    mime: &str,
    size: usize,
    alt: Option<&str>,
) -> MediaFile {
    let path = dir.join(name);
    std::fs::write(&path, vec![1u8; size]).unwrap();
    MediaFile {
        id: format!("med_{name}"),
        name: name.into(),
        kind,
        mime: mime.into(),
        size: size as u64,
        width: None,
        height: None,
        duration_ms: (kind == MediaKind::Video).then_some(12_000),
        alt: alt.map(String::from),
        path: Some(path),
    }
}

fn cx(text: &str, media: Vec<MediaFile>) -> PublishCx {
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "782bbtaQ".into(),
            name: "Danylo".into(),
            handle: None,
            settings: json!({}),
        },
        secret: json!({"access_token": "li-at"}),
        app: None,
        content: TargetContent {
            target_id: "tgt_1".into(),
            parts: vec![Part { text: text.into(), media }],
            options: json!({}),
            publish_at: None,
            utc_offset_secs: 0,
        },
        progress: json!({}),
        sink: Arc::new(Sink),
    }
}

fn keys() -> AppKeys {
    AppKeys { client_id: "cid".into(), client_secret: "secret".into() }
}

// ---------------------------------------------------------------------------------------------
// Login

#[tokio::test]
async fn profile_connected_with_name_and_picture() {
    let s = linkedin().await;
    let c = connector(&s);
    let url = c.authorize_url(&keys(), "https://me.example/connect/linkedin/callback", "st", "ch").unwrap();
    assert!(url.starts_with(&format!("{}/oauth/v2/authorization?", s.base)), "{url}");
    assert!(url.contains("scope=openid+profile+w_member_social"), "{url}");
    let accounts = c.complete_login(&http_client(), &keys(), "https://me/cb", "code-1", "v").await.unwrap();
    let a = &accounts[0];
    assert_eq!((a.name.as_str(), a.external_id.as_str()), ("Danylo Vorvul", "782bbtaQ"));
    assert_eq!(a.picture.as_deref(), Some("https://media.licdn.com/p.jpg"));
    let form = s.calls("POST", "/oauth/v2/accessToken")[0].form();
    assert_eq!(form["grant_type"], "authorization_code");
    assert_eq!(form["client_secret"], "secret");
    // No refresh token: the account relies on the reconnect-soon warning.
    assert!(!a.has_refresh);
    assert_eq!(a.expires_in, Some(5_184_000));
}

#[tokio::test]
async fn app_without_the_posting_product_names_the_product() {
    let s = linkedin().await;
    let c = connector(&s);
    // LinkedIn sends the browser back with an error when the app lacks a product.
    let hint = c
        .login_error_hint(
            "unauthorized_scope_error",
            "Scope \"w_member_social\" is not authorized for your application",
        )
        .unwrap();
    assert!(hint.contains("Share on LinkedIn"), "{hint}");
    // Or it grants the login without the posting scope.
    s.on("POST", "/oauth/v2/accessToken", |_| {
        Reply::ok(json!({"access_token": "li-at", "expires_in": 100, "scope": "openid,profile"}))
    });
    let e = c.complete_login(&http_client(), &keys(), "https://me/cb", "code-1", "v").await.unwrap_err();
    assert!(e.hint.unwrap().contains("Share on LinkedIn"));
}

#[tokio::test]
async fn the_callback_error_reaches_the_person_with_the_product_to_add() {
    let s = linkedin().await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    crate::core::accounts::save_app_keys(&app, "linkedin", "cid", "secret").unwrap();
    let started = crate::core::oauth::start(&app, "linkedin", None).await.unwrap();
    let crate::core::oauth::Started::Browser { url, .. } = started else { panic!("a browser login") };
    let state =
        reqwest::Url::parse(&url).unwrap().query_pairs().find(|(k, _)| k == "state").unwrap().1.to_string();
    let cb = crate::core::oauth::Callback {
        state: Some(state),
        error: Some("unauthorized_scope_error".into()),
        error_description: Some("Scope \"w_member_social\" is not authorized for your application".into()),
        ..Default::default()
    };
    let e = crate::core::oauth::complete(&app, "linkedin", &cb).await.unwrap_err();
    assert!(e.errors[0].hint.as_ref().unwrap().contains("Share on LinkedIn"), "{:?}", e.errors[0]);
}

#[tokio::test]
async fn no_refresh_token_shows_reconnect_soon_with_the_date() {
    let s = linkedin().await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    let mut accounts =
        connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap();
    accounts[0].expires_in = Some(5 * 86_400);
    let saved = crate::core::accounts::save_new(&app, "linkedin", accounts).unwrap();
    let a = crate::core::accounts::get(&app, &saved[0].id).unwrap();
    let v = serde_json::to_value(&a).unwrap();
    assert_eq!(v["state"], "reconnect_soon", "{v}");
    assert!(v["expires_at"].as_str().is_some_and(|d| d.starts_with("2027-01-20")), "{v}");
    // With no refresh token, refreshing is not possible.
    assert!(
        connector(&s)
            .refresh(&http_client(), Some(&keys()), &json!({"access_token": "x"}))
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn a_refresh_token_is_used_when_linkedin_issues_one() {
    let s = linkedin().await;
    s.on("POST", "/oauth/v2/accessToken", |_| {
        Reply::ok(json!({"access_token": "new", "expires_in": 5_184_000}))
    });
    let r = connector(&s)
        .refresh(&http_client(), Some(&keys()), &json!({"access_token": "old", "refresh_token": "rt"}))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(r.secret["access_token"], "new");
    assert_eq!(r.secret["refresh_token"], "rt", "the old refresh token is kept");
    assert_eq!(s.calls("POST", "/oauth/v2/accessToken")[0].form()["grant_type"], "refresh_token");
}

// ---------------------------------------------------------------------------------------------
// Text and images

#[tokio::test]
async fn text_post_records_its_address() {
    let s = linkedin().await;
    let text = format!("{} #rust (and #1)", "a".repeat(480));
    let out = connector(&s).publish(&mut cx(&text, vec![])).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "urn:li:share:7000".into(),
            url: Some("https://www.linkedin.com/feed/update/urn:li:share:7000/".into())
        }
    );
    let post = &s.calls("POST", "/rest/posts")[0];
    assert_eq!(post.headers["linkedin-version"], VERSION);
    assert_eq!(post.headers["x-restli-protocol-version"], "2.0.0");
    let b = post.json();
    assert_eq!(b["author"], "urn:li:person:782bbtaQ");
    assert_eq!(b["visibility"], "PUBLIC");
    assert!(
        b["commentary"].as_str().unwrap().ends_with(" {hashtag|\\#|rust} \\(and \\#1\\)"),
        "{}",
        b["commentary"]
    );
    assert!(b.get("content").is_none());
}

#[tokio::test]
async fn text_over_3000_fails_validation_with_limit_and_length() {
    let s = linkedin().await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    let new = connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap();
    let acc = crate::core::accounts::save_new(&app, "linkedin", new).unwrap()[0].id.clone();
    let shared = PartInput { text: "x".repeat(3200), media: vec![] };
    let c = Candidate { account_id: acc, target_id: None, own: None, options: json!({}) };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    let p = r.problems.iter().find(|p| p.code == "text_too_long").unwrap();
    assert!(p.message.contains("3000") && p.message.contains("3200"), "{}", p.message);
}

#[tokio::test]
async fn single_image_post_carries_its_alternative_text() {
    let s = linkedin().await;
    let dir = tempfile::tempdir().unwrap();
    let img = file(dir.path(), "a.png", MediaKind::Image, "image/png", 3000, Some("A red guitar"));
    let c = connector(&s);
    let mut cx = cx("Out Friday", vec![img]);
    // The image is uploaded, then the post waits one interval for LinkedIn to process it.
    assert_eq!(c.publish(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 5 });
    assert!(s.calls("POST", "/rest/posts").is_empty());
    let put = &s.calls("PUT", "/upload/image/1")[0];
    assert_eq!((put.body_len, put.headers["authorization"].as_str()), (3000, "Bearer li-at"));
    assert_eq!(
        s.calls("POST", "/rest/images")[0].json()["initializeUploadRequest"]["owner"],
        "urn:li:person:782bbtaQ"
    );
    assert!(matches!(c.poll(&mut cx).await.unwrap(), Outcome::Published { .. }));
    let b = s.calls("POST", "/rest/posts")[0].json();
    assert_eq!(b["content"], json!({"media": {"id": "urn:li:image:I1", "altText": "A red guitar"}}));
}

#[tokio::test]
async fn four_images_keep_their_order() {
    let s = linkedin().await;
    let dir = tempfile::tempdir().unwrap();
    let imgs: Vec<MediaFile> = (1..=4)
        .map(|i| {
            file(
                dir.path(),
                &format!("{i}.jpg"),
                MediaKind::Image,
                "image/jpeg",
                100,
                Some(&format!("Photo {i}")),
            )
        })
        .collect();
    let c = connector(&s);
    let mut cx = cx("Four", imgs);
    c.publish(&mut cx).await.unwrap();
    c.poll(&mut cx).await.unwrap();
    let b = s.calls("POST", "/rest/posts")[0].json();
    let images = b["content"]["multiImage"]["images"].as_array().unwrap();
    let ids: Vec<&str> = images.iter().map(|i| i["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["urn:li:image:I1", "urn:li:image:I2", "urn:li:image:I3", "urn:li:image:I4"]);
    assert_eq!(images[3]["altText"], "Photo 4");
}

#[tokio::test]
async fn video_and_image_together_fail_validation() {
    let s = linkedin().await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    let new = connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap();
    let acc = crate::core::accounts::save_new(&app, "linkedin", new).unwrap()[0].id.clone();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.png"), crate::media::tests::sample_png(4, 3)).unwrap();
    std::fs::write(dir.path().join("v.mp4"), crate::media::tests::sample_mp4(b"isom", 640, 360, 10, 1000))
        .unwrap();
    let png = app.media.ingest_path(&app.store, &dir.path().join("a.png")).await.unwrap();
    let mp4 = app.media.ingest_path(&app.store, &dir.path().join("v.mp4")).await.unwrap();
    let shared = PartInput {
        text: "Both".into(),
        media: vec![
            crate::core::validation::MediaRef { id: png.id, alt: None },
            crate::core::validation::MediaRef { id: mp4.id, alt: None },
        ],
    };
    let c = Candidate { account_id: acc, target_id: None, own: None, options: json!({}) };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    let p = r.problems.iter().find(|p| p.code == "mixed_media").expect("mixed media");
    assert!(p.message.contains("either images or one video"), "{}", p.message);
}

// ---------------------------------------------------------------------------------------------
// Documents

fn document_routes(s: &Standin, states: Vec<Value>) {
    s.on("POST", "/rest/documents", |r| {
        assert_eq!(r.query.get("action").map(String::as_str), Some("initializeUpload"));
        assert_eq!(r.json()["initializeUploadRequest"]["owner"], "urn:li:person:782bbtaQ");
        let base = r.headers["host"].clone();
        Reply::ok(json!({"value": {
            "uploadUrl": format!("http://{base}/upload/document/1"),
            "document": "urn:li:document:D1",
        }}))
    });
    s.on("PUT", "/upload/document/{}", |_| Reply::json(201, Value::Null));
    s.on_seq("GET", "/rest/documents/{}", states.into_iter().map(Reply::ok).collect());
}

#[tokio::test]
async fn document_post_carries_its_title_after_processing() {
    let s = linkedin().await;
    document_routes(&s, vec![json!({"status": "PROCESSING"}), json!({"status": "AVAILABLE"})]);
    let dir = tempfile::tempdir().unwrap();
    let pdf = file(dir.path(), "deck.pdf", MediaKind::Document, "application/pdf", 2048, None);
    let c = connector(&s);
    let mut cx = cx("Our plan", vec![pdf]);
    cx.content.options = json!({"document_title": "Plan for 2027"});
    assert!(matches!(c.publish(&mut cx).await.unwrap(), Outcome::Processing { .. }));
    assert_eq!(s.calls("PUT", "/upload/document/1")[0].headers["content-type"], "application/pdf");
    assert!(s.calls("POST", "/rest/posts").is_empty(), "posted before LinkedIn processed the document");
    cx.progress = json!({"document": "urn:li:document:D1"});
    assert!(matches!(c.poll(&mut cx).await.unwrap(), Outcome::Processing { .. }));
    let done = c.poll(&mut cx).await.unwrap();
    assert!(matches!(done, Outcome::Published { .. }), "{done:?}");
    let b = s.calls("POST", "/rest/posts")[0].json();
    assert_eq!(b["content"]["media"], json!({"title": "Plan for 2027", "id": "urn:li:document:D1"}));
    assert_eq!(b["commentary"], "Our plan");
}

#[tokio::test]
async fn document_title_defaults_to_the_file_name() {
    let s = linkedin().await;
    document_routes(&s, vec![json!({"status": "AVAILABLE"})]);
    let dir = tempfile::tempdir().unwrap();
    let pdf = file(dir.path(), "deck.pdf", MediaKind::Document, "application/pdf", 2048, None);
    let c = connector(&s);
    let mut cx = cx("Deck", vec![pdf]);
    c.publish(&mut cx).await.unwrap();
    cx.progress = json!({"document": "urn:li:document:D1"});
    c.poll(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/rest/posts")[0].json()["content"]["media"]["title"], "deck.pdf");
}

#[tokio::test]
async fn document_linkedin_cannot_process_fails_without_posting() {
    let s = linkedin().await;
    document_routes(&s, vec![json!({"status": "PROCESSING_FAILED"})]);
    let dir = tempfile::tempdir().unwrap();
    let pdf = file(dir.path(), "deck.pdf", MediaKind::Document, "application/pdf", 2048, None);
    let c = connector(&s);
    let mut cx = cx("Deck", vec![pdf]);
    cx.progress = json!({"document": "urn:li:document:D1"});
    let e = c.poll(&mut cx).await.unwrap_err();
    assert!(e.message.contains("could not process the document"), "{}", e.message);
    assert!(s.calls("POST", "/rest/posts").is_empty());
}

#[tokio::test]
async fn document_and_video_together_fail_validation() {
    let s = linkedin().await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    let new = connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap();
    let acc = crate::core::accounts::save_new(&app, "linkedin", new).unwrap()[0].id.clone();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("deck.pdf"), b"%PDF-1.4\n%fake\n").unwrap();
    std::fs::write(dir.path().join("v.mp4"), crate::media::tests::sample_mp4(b"isom", 640, 360, 10, 1000))
        .unwrap();
    let pdf = app.media.ingest_path(&app.store, &dir.path().join("deck.pdf")).await.unwrap();
    let mp4 = app.media.ingest_path(&app.store, &dir.path().join("v.mp4")).await.unwrap();
    let shared = PartInput {
        text: "Both".into(),
        media: vec![
            crate::core::validation::MediaRef { id: pdf.id, alt: None },
            crate::core::validation::MediaRef { id: mp4.id, alt: None },
        ],
    };
    let c = Candidate { account_id: acc, target_id: None, own: None, options: json!({}) };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    let p = r.problems.iter().find(|p| p.code == "mixed_media").expect("mixed media");
    assert!(p.message.contains("either one document, images or one video"), "{}", p.message);
}

// ---------------------------------------------------------------------------------------------
// Video

#[tokio::test]
async fn video_is_uploaded_in_parts_processed_then_posted() {
    let s = linkedin().await;
    video_routes(&s, vec![json!({"status": "PROCESSING"}), json!({"status": "AVAILABLE"})]);
    let dir = tempfile::tempdir().unwrap();
    let video = file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", 6_000_000, None);
    let c = connector(&s);
    let mut cx = cx("Watch", vec![video]);
    cx.content.options = json!({"video_title": "Launch"});
    assert_eq!(c.publish(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 10 });
    let init = s.calls("POST", "/rest/videos")[0].json();
    assert_eq!(init["initializeUploadRequest"]["fileSizeBytes"], 6_000_000);
    let parts: Vec<usize> = s.calls("PUT", "/upload/video/{}").iter().map(|r| r.body_len).collect();
    assert_eq!(parts, [4_194_304, 6_000_000 - 4_194_304]);
    let fin = s.calls("POST", "/rest/videos")[1].json();
    assert_eq!(fin["finalizeUploadRequest"]["uploadedPartIds"], json!(["etag-1", "etag-2"]));
    assert!(s.calls("POST", "/rest/posts").is_empty(), "no post while LinkedIn processes the video");
    assert_eq!(c.poll(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 10 });
    assert!(matches!(c.poll(&mut cx).await.unwrap(), Outcome::Published { .. }));
    assert_eq!(s.calls("GET", "/rest/videos/{}")[0].path, "/rest/videos/urn%3Ali%3Avideo%3AV1");
    let b = s.calls("POST", "/rest/posts")[0].json();
    assert_eq!(b["content"], json!({"media": {"id": "urn:li:video:V1", "title": "Launch"}}));
}

#[tokio::test]
async fn video_rejected_by_linkedin_fails_with_its_reason() {
    let s = linkedin().await;
    video_routes(
        &s,
        vec![json!({"status": "PROCESSING_FAILED", "processingFailureReason": "Video too short"})],
    );
    let dir = tempfile::tempdir().unwrap();
    let video = file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", 6_000_000, None);
    let c = connector(&s);
    let mut cx = cx("Watch", vec![video]);
    c.publish(&mut cx).await.unwrap();
    let e = c.poll(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("Video too short"), "{}", e.message);
    assert!(s.calls("POST", "/rest/posts").is_empty());
}

#[tokio::test]
async fn a_restart_during_the_upload_continues_from_the_next_part() {
    let s = linkedin().await;
    video_routes(&s, vec![json!({"status": "AVAILABLE"})]);
    s.on_seq(
        "PUT",
        "/upload/video/2",
        vec![
            Reply::json(503, json!({"message": "busy"})),
            Reply::json(200, Value::Null).header("etag", "etag-2"),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let video = file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", 6_000_000, None);
    let c = connector(&s);
    let mut first = cx("Watch", vec![video.clone()]);
    let e = c.publish(&mut first).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    // Nothing is public yet, so a restart may continue the upload.
    assert!(c.nothing_sent(&first.progress));
    let mut again = cx("Watch", vec![video]);
    again.progress = first.progress.clone();
    c.publish(&mut again).await.unwrap();
    assert_eq!(s.calls("PUT", "/upload/video/1").len(), 1, "the first part is not sent again");
    assert_eq!(
        s.calls("POST", "/rest/videos").iter().filter(|r| r.query["action"] == "initializeUpload").count(),
        1
    );
    c.poll(&mut again).await.unwrap();
    // Once the post request is under way, a restart must not assume nothing was sent.
    assert!(!c.nothing_sent(&json!({"posting": true})));
}

#[test]
fn little_text_escapes_reserved_characters() {
    assert_eq!(
        little_text("a_b*c (d) [e] <f> @g ~h |i {j} \\k"),
        "a\\_b\\*c \\(d\\) \\[e\\] \\<f\\> \\@g \\~h \\|i \\{j\\} \\\\k"
    );
    assert_eq!(little_text("#Music and #2024 #"), "{hashtag|\\#|Music} and \\#2024 \\#");
    assert_eq!(little_text("C# is not a tag"), "C\\# is not a tag");
}
