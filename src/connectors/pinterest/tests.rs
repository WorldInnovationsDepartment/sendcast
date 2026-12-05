//! Pinterest against a stand-in serving www.pinterest.com (login), api.pinterest.com and the
//! media storage.

use std::sync::Arc;

use base64::Engine;
use serde_json::{Value, json};

use super::*;
use crate::core::validation::{Candidate, MediaRef, PartInput, validate_targets};
use crate::testing::{Reply, Standin};

async fn pinterest() -> Standin {
    let s = Standin::start().await;
    s.on("POST", "/v5/oauth/token", |r| {
        let f = r.form();
        if f.get("grant_type").map(String::as_str) == Some("refresh_token") {
            Reply::ok(json!({"access_token": "pina_new", "expires_in": 2_592_000, "token_type": "bearer"}))
        } else {
            Reply::ok(json!({"access_token": "pina_1", "refresh_token": "pinr_1", "expires_in": 2_592_000,
                "refresh_token_expires_in": 5_184_000, "token_type": "bearer",
                "scope": "boards:read,boards:write,pins:read,pins:write,user_accounts:read"}))
        }
    });
    s.on("GET", "/v5/user_account", |_| {
        Reply::ok(json!({"id": "549755885175", "username": "danylo", "business_name": "Danylo Studio",
            "profile_image": "https://i.pinimg.com/p.jpg", "account_type": "BUSINESS"}))
    });
    s.on("GET", "/v5/boards", |r| match r.query.get("bookmark").map(String::as_str) {
        None => Reply::ok(json!({"items": [{"id": "1001", "name": "Recipes"}, {"id": "1002", "name": "Travel"}], "bookmark": "b2"})),
        Some(_) => Reply::ok(json!({"items": [{"id": "1003", "name": "Workshop"}], "bookmark": null})),
    });
    s.on("POST", "/v5/pins", |_| Reply::json(201, json!({"id": "813744226420795884", "board_id": "1001"})));
    s
}

fn connector(s: &Standin) -> Pinterest {
    Pinterest::new(&s.base, &s.base)
}

fn keys() -> AppKeys {
    AppKeys { client_id: "1234567".into(), client_secret: "appsecret".into() }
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
    bytes: &[u8],
    alt: Option<&str>,
) -> MediaFile {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    MediaFile {
        id: format!("med_{name}"),
        name: name.into(),
        kind,
        mime: mime.into(),
        size: bytes.len() as u64,
        width: None,
        height: None,
        duration_ms: (kind == MediaKind::Video).then_some(12_000),
        alt: alt.map(String::from),
        path: Some(path),
    }
}

fn cx(text: &str, media: Vec<MediaFile>, options: Value) -> PublishCx {
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "549755885175".into(),
            name: "Danylo Studio".into(),
            handle: Some("danylo".into()),
            settings: json!({}),
        },
        secret: json!({"access_token": "pina_1"}),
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

async fn instance(s: &Standin) -> (Arc<crate::app::App>, tempfile::TempDir, String) {
    let found =
        connector(s).complete_login(&http_client(), &keys(), "https://me/cb", "code", "v").await.unwrap();
    let (app, d) = crate::testing::test_app_using(vec![Arc::new(connector(s))]).await;
    let acc = crate::core::accounts::save_new(&app, "pinterest", found).unwrap()[0].id.clone();
    (app, d, acc)
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

// ---------------------------------------------------------------------------------------------
// Login and renewal

#[tokio::test]
async fn login_uses_basic_auth_and_names_the_account() {
    let s = pinterest().await;
    let c = connector(&s);
    let url = c.authorize_url(&keys(), "https://me.example/connect/pinterest/callback", "st", "ch").unwrap();
    assert!(url.starts_with(&format!("{}/oauth/?client_id=1234567", s.base)), "{url}");
    assert!(
        url.contains(
            "scope=boards%3Aread%2Cboards%3Awrite%2Cpins%3Aread%2Cpins%3Awrite%2Cuser_accounts%3Aread"
        ),
        "{url}"
    );
    let a = &c.complete_login(&http_client(), &keys(), "https://me/cb", "code-1", "v").await.unwrap()[0];
    assert_eq!(
        (a.name.as_str(), a.handle.as_deref(), a.external_id.as_str()),
        ("Danylo Studio", Some("danylo"), "549755885175")
    );
    assert!(a.has_refresh);
    let tok = &s.calls("POST", "/v5/oauth/token")[0];
    assert_eq!(tok.headers["authorization"], format!("Basic {}", b64(b"1234567:appsecret")));
    assert_eq!(tok.form()["grant_type"], "authorization_code");
}

#[tokio::test]
async fn renewal_keeps_the_refresh_token_and_a_refusal_needs_reconnecting() {
    let s = pinterest().await;
    let c = connector(&s);
    let r = c
        .refresh(&http_client(), Some(&keys()), &json!({"access_token": "old", "refresh_token": "pinr_1"}))
        .await;
    let r = r.unwrap().unwrap();
    assert_eq!(
        (r.secret["access_token"].as_str(), r.secret["refresh_token"].as_str()),
        (Some("pina_new"), Some("pinr_1"))
    );
    s.on("POST", "/v5/oauth/token", |_| {
        Reply::json(400, json!({"code": 1, "message": "Invalid refresh token"}))
    });
    let e = c.refresh(&http_client(), Some(&keys()), &json!({"refresh_token": "pinr_1"})).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("Invalid refresh token"), "{}", e.message);
}

#[tokio::test]
async fn trial_access_says_pins_stay_in_the_sandbox_and_links_the_guide() {
    let s = pinterest().await;
    s.on("POST", "/v5/pins", |_| {
        Reply::json(403, json!({"code": 29, "message": "Apps with Trial access may not create Pins in production https://api.pinterest.com - use API Sandbox https://api-sandbox.pinterest.com instead."}))
    });
    let dir = tempfile::tempdir().unwrap();
    let img = file(dir.path(), "a.jpg", MediaKind::Image, "image/jpeg", b"jpeg-bytes", None);
    let c = connector(&s);
    let mut cx = cx("Hi", vec![img], json!({"board": "1001"}));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("Trial access"), "{}", e.message);
    let hint = e.hint.unwrap();
    assert!(hint.contains("sandbox") && hint.contains("pinterest.md#apply-for-standard-access"), "{hint}");
    // Refused, so nothing was pinned.
    assert!(c.nothing_sent(&cx.progress));
}

// ---------------------------------------------------------------------------------------------
// Boards

#[tokio::test]
async fn boards_are_listed_by_name() {
    let s = pinterest().await;
    let (app, _d, acc) = instance(&s).await;
    let view = crate::core::accounts::view(&app, &acc).unwrap();
    let secret = crate::core::accounts::secret(&app, &acc).unwrap();
    let vcx = ValidateCx { http: &app.http, account: &view, secret: Some(&secret) };
    let boards = connector(&s).choices(&vcx, "boards", &json!({})).await.unwrap();
    assert_eq!(
        boards,
        vec![Choice::new("1001", "Recipes"), Choice::new("1002", "Travel"), Choice::new("1003", "Workshop")]
    );
    assert_eq!(s.calls("GET", "/v5/boards")[1].query["bookmark"], "b2");

    // A board that is not the account's is refused with the list.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.png"), crate::media::tests::sample_png(4, 3)).unwrap();
    let png = app.media.ingest_path(&app.store, &dir.path().join("a.png")).await.unwrap();
    let shared = PartInput { text: "Hi".into(), media: vec![MediaRef { id: png.id, alt: None }] };
    let c = Candidate { account_id: acc, target_id: None, own: None, options: json!({"board": "999"}) };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    let p = r.problems.iter().find(|p| p.code == "option_not_allowed").expect("unknown board");
    assert!(p.hint.as_ref().unwrap().contains("1002 (Travel)"));
}

#[tokio::test]
async fn no_board_fails_validation_naming_the_option() {
    let s = pinterest().await;
    let (app, _d, acc) = instance(&s).await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.png"), crate::media::tests::sample_png(4, 3)).unwrap();
    let png = app.media.ingest_path(&app.store, &dir.path().join("a.png")).await.unwrap();
    let shared = PartInput { text: "Hi".into(), media: vec![MediaRef { id: png.id, alt: None }] };
    let c = Candidate { account_id: acc, target_id: None, own: None, options: json!({}) };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    let p = r.problems.iter().find(|p| p.code == "missing_option").expect("board required");
    assert_eq!(p.path.as_deref(), Some(format!("targets[{}].options.board", r.account_id).as_str()));
    assert!(p.message.contains("board"), "{}", p.message);
}

// ---------------------------------------------------------------------------------------------
// Pins

#[tokio::test]
async fn text_only_fails_validation() {
    let s = pinterest().await;
    let (app, _d, acc) = instance(&s).await;
    let shared = PartInput { text: "Words only".into(), media: vec![] };
    let c = Candidate { account_id: acc, target_id: None, own: None, options: json!({"board": "1001"}) };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    let p = r.problems.iter().find(|p| p.code == "media_required").expect("media required");
    assert!(p.message.contains("needs an image or a video"), "{}", p.message);
}

#[tokio::test]
async fn image_pin_sends_the_image_inline_with_its_details() {
    let s = pinterest().await;
    let dir = tempfile::tempdir().unwrap();
    let bytes: Vec<u8> = (0..1_000_000u32).map(|i| (i % 251) as u8).collect();
    let img = file(dir.path(), "a.jpg", MediaKind::Image, "image/jpeg", &bytes, Some("A bowl of ramen"));
    let c = connector(&s);
    let options = json!({"board": "1001", "title": "Ramen at home", "link": "https://danylo.example/ramen"});
    let mut cx = cx("Ten-minute ramen.", vec![img], options);
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "813744226420795884".into(),
            url: Some("https://www.pinterest.com/pin/813744226420795884/".into())
        }
    );
    let req = &s.calls("POST", "/v5/pins")[0];
    assert_eq!(req.headers["authorization"], "Bearer pina_1");
    assert_eq!(req.body_len.to_string(), req.headers["content-length"]);
    // The stand-in keeps the first 64 KiB, so check the start of the body and its full size.
    let head = String::from_utf8_lossy(&req.body).to_string();
    assert!(head.starts_with("{\"alt_text\":\"A bowl of ramen\",\"board_id\":\"1001\""), "{}", &head[..200]);
    let expected = json!({
        "alt_text": "A bowl of ramen", "board_id": "1001", "description": "Ten-minute ramen.",
        "link": "https://danylo.example/ramen",
        "media_source": {"content_type": "image/jpeg", "data": b64(&bytes), "source_type": "image_base64"},
        "title": "Ramen at home",
    });
    assert_eq!(req.body_len, expected.to_string().len());
    assert!(head.contains(&b64(&bytes)[..1000]));
}

#[tokio::test]
async fn carousel_of_three_images() {
    let s = pinterest().await;
    let dir = tempfile::tempdir().unwrap();
    let imgs: Vec<MediaFile> = (1..=3)
        .map(|i| {
            file(
                dir.path(),
                &format!("{i}.png"),
                MediaKind::Image,
                "image/png",
                format!("png-{i}").as_bytes(),
                None,
            )
        })
        .collect();
    let c = connector(&s);
    let mut cx = cx("Three looks", imgs, json!({"board": "1002"}));
    c.publish(&mut cx).await.unwrap();
    let b = s.calls("POST", "/v5/pins")[0].json();
    assert_eq!(b["media_source"]["source_type"], "multiple_image_base64");
    let items = b["media_source"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[2], json!({"content_type": "image/png", "data": b64(b"png-3")}));
}

#[tokio::test]
async fn video_pin_waits_for_processing_then_pins_with_its_cover() {
    let s = pinterest().await;
    s.on("POST", "/v5/media", |r| {
        assert_eq!(r.json(), json!({"media_type": "video"}));
        let base = r.headers["host"].clone();
        Reply::json(201, json!({"media_id": "12345", "media_type": "video", "upload_url": format!("http://{base}/s3-upload"),
            "upload_parameters": {"key": "uploads/11/aa/v", "policy": "eyJ", "x-amz-signature": "sig"}}))
    });
    s.on("POST", "/s3-upload", |_| Reply::json(204, Value::Null));
    s.on_seq(
        "GET",
        "/v5/media/12345",
        vec![
            Reply::ok(json!({"media_id": "12345", "status": "processing"})),
            Reply::ok(json!({"media_id": "12345", "status": "succeeded"})),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let video = file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", &[7u8; 50_000], None);
    let cover =
        file(dir.path(), "cover.jpg", MediaKind::Image, "image/jpeg", b"cover-bytes", Some("Our studio"));
    let c = connector(&s);
    let mut cx =
        cx("Behind the scenes", vec![video, cover], json!({"board": "1001", "title": "Studio tour"}));
    assert_eq!(c.publish(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 10 });
    let up = &s.calls("POST", "/s3-upload")[0];
    assert!(up.headers["content-type"].starts_with("multipart/form-data"));
    let form = String::from_utf8_lossy(&up.body).to_string();
    assert!(form.contains("name=\"key\"\r\n\r\nuploads/11/aa/v"), "{form:.300}");
    assert!(form.contains("name=\"x-amz-signature\"\r\n\r\nsig"));
    assert!(form.contains("name=\"file\"; filename=\"v.mp4\""));
    assert!(up.body_len > 50_000);
    assert!(s.calls("POST", "/v5/pins").is_empty(), "no pin while Pinterest processes the video");
    assert_eq!(c.poll(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 10 });
    assert!(matches!(c.poll(&mut cx).await.unwrap(), Outcome::Published { .. }));
    let b = s.calls("POST", "/v5/pins")[0].json();
    assert_eq!(
        b["media_source"],
        json!({"source_type": "video_id", "media_id": "12345", "cover_image_content_type": "image/jpeg", "cover_image_data": b64(b"cover-bytes")})
    );
    assert_eq!(b["alt_text"], "Our studio");
    assert_eq!(s.calls("POST", "/v5/media").len(), 1);
}

#[tokio::test]
async fn video_processing_failure_fails_without_a_pin() {
    let s = pinterest().await;
    let dir = tempfile::tempdir().unwrap();
    let video = file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", &[7u8; 100], None);
    s.on("GET", "/v5/media/9", |_| Reply::ok(json!({"status": "failed"})));
    let c = connector(&s);
    let mut cx = cx("x", vec![video], json!({"board": "1001"}));
    cx.progress = json!({"media_id": "9", "uploaded": true});
    let e = c.poll(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(s.calls("POST", "/v5/pins").is_empty());
}

#[tokio::test]
async fn a_lost_pin_answer_is_never_repeated() {
    let s = pinterest().await;
    let c = connector(&s);
    assert!(c.nothing_sent(&json!({"media_id": "1", "uploaded": true})));
    let progress = json!({"pinning": true});
    assert!(!c.nothing_sent(&progress));
    let dir = tempfile::tempdir().unwrap();
    let img = file(dir.path(), "a.jpg", MediaKind::Image, "image/jpeg", b"x", None);
    let mut cx = cx("x", vec![img], json!({"board": "1001"}));
    cx.progress = progress;
    assert_eq!(c.publish(&mut cx).await.unwrap_err().class, ErrorClass::Unknown);
    assert_eq!(c.poll(&mut cx).await.unwrap_err().class, ErrorClass::Unknown);
    assert!(s.calls("POST", "/v5/pins").is_empty());
}

#[tokio::test]
async fn a_video_takes_at_most_one_cover() {
    let s = pinterest().await;
    let dir = tempfile::tempdir().unwrap();
    let media = vec![
        file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", b"v", None),
        file(dir.path(), "1.jpg", MediaKind::Image, "image/jpeg", b"1", None),
        file(dir.path(), "2.jpg", MediaKind::Image, "image/jpeg", b"2", None),
    ];
    let cx = cx("x", media, json!({"board": "1001"}));
    let vcx = ValidateCx { http: &cx.http, account: &cx.account, secret: None };
    let p = connector(&s).validate(&vcx, &cx.content).await;
    assert!(p.iter().any(|p| p.code == "too_many_covers"), "{p:?}");
}

#[test]
fn declaration_is_complete() {
    let d = Pinterest::default().descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert_eq!(d.choice_options(), vec![("board".to_string(), "boards".to_string())]);
    assert!(d.before_you_start[0].contains("Trial access"));
}
