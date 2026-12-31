//! Lemmy against a stand-in server (API v3, Lemmy 0.19).

use std::sync::Arc;

use serde_json::{Value, json};

use super::*;
use crate::core::validation::{Candidate, PartInput, validate_targets};
use crate::media::MediaKind;
use crate::testing::{Reply, Standin};

async fn server() -> Standin {
    let s = Standin::start().await;
    s.on("POST", "/api/v3/user/login", |r| {
        let b = r.json();
        if b["username_or_email"] == "dan" && b["password"] == "pw" {
            Reply::ok(json!({"jwt": "jwt-1", "registration_created": false, "verify_email_sent": false}))
        } else {
            Reply::json(400, json!({"error": "incorrect_login"}))
        }
    });
    s.on("GET", "/api/v3/site", |r| {
        if r.headers.get("authorization").map(String::as_str) == Some("Bearer jwt-1") {
            Reply::ok(json!({"version": "0.19.13", "my_user": {"local_user_view": {"person": {
                "id": 42, "name": "dan", "display_name": "Danylo", "avatar": "https://lemmy.example/pictrs/image/a.png",
                "actor_id": "https://lemmy.example/u/dan",
            }}}}))
        } else {
            Reply::ok(json!({"version": "0.19.13"}))
        }
    });
    s.on("GET", "/api/v3/community", |r| match r.query.get("name").map(String::as_str) {
        Some("rust") | Some("rust@lemmy.ml") => {
            Reply::ok(json!({"community_view": {"community": {"id": 7, "name": "rust"}}}))
        }
        _ => Reply::json(404, json!({"error": "couldnt_find_community"})),
    });
    s.on("GET", "/api/v3/community/list", |r| {
        assert_eq!(r.headers["authorization"], "Bearer jwt-1");
        match r.query.get("type_").map(String::as_str) {
            Some("Subscribed") => Reply::ok(json!({"communities": [
                {"community": {"id": 9, "name": "rust", "title": "Rust", "local": false, "actor_id": "https://lemmy.ml/c/rust"}},
                {"community": {"id": 3, "name": "meta", "title": "Meta", "local": true, "actor_id": "https://lemmy.example/c/meta"}},
            ]})),
            Some("Local") => Reply::ok(json!({"communities": [
                {"community": {"id": 3, "name": "meta", "title": "Meta", "local": true, "actor_id": "https://lemmy.example/c/meta"}},
                {"community": {"id": 4, "name": "photos", "title": "", "local": true, "actor_id": "https://lemmy.example/c/photos"}},
            ]})),
            _ => Reply::json(400, json!({"error": "bad type"})),
        }
    });
    s.on("POST", "/api/v3/post", |_| {
        Reply::ok(json!({"post_view": {"post": {"id": 901, "ap_id": "https://lemmy.example/post/901"}}}))
    });
    s.on("POST", "/pictrs/image", |_| {
        Reply::json(201, json!({"msg": "ok", "files": [{"file": "abc.jpg", "delete_token": "d"}]}))
    });
    s
}

fn fields(s: &Standin) -> Value {
    json!({"server": s.base, "username": "dan", "password": "pw"})
}

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

fn image(dir: &std::path::Path, alt: Option<&str>) -> MediaFile {
    let path = dir.join("cat.jpg");
    std::fs::write(&path, vec![1u8; 4000]).unwrap();
    MediaFile {
        id: "med_cat".into(),
        name: "cat.jpg".into(),
        kind: MediaKind::Image,
        mime: "image/jpeg".into(),
        size: 4000,
        width: None,
        height: None,
        duration_ms: None,
        alt: alt.map(String::from),
        path: Some(path),
    }
}

fn account() -> AccountView {
    AccountView {
        id: "acc_1".into(),
        external_id: "https://lemmy.example/u/dan".into(),
        name: "Danylo".into(),
        handle: Some("dan@lemmy.example".into()),
        settings: json!({}),
    }
}

fn cx(s: &Standin, part: Part, options: Value) -> PublishCx {
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: account(),
        secret: json!({"server": s.base, "access_token": "jwt-1"}),
        app: None,
        content: TargetContent {
            target_id: "tgt_1".into(),
            parts: vec![part],
            options,
            publish_at: None,
            utc_offset_secs: 0,
        },
        progress: json!({}),
        sink: Arc::new(Sink),
    }
}

fn text(t: &str) -> Part {
    Part { text: t.into(), media: vec![] }
}

async fn app_with_account(s: &Standin) -> (Arc<crate::app::App>, tempfile::TempDir, String) {
    let (app, d) = crate::testing::test_app_using(vec![Arc::new(Lemmy)]).await;
    let new = Lemmy.connect_credentials(&http_client(), &fields(s)).await.unwrap();
    let id = crate::core::accounts::save_new(&app, "lemmy", new).unwrap()[0].id.clone();
    (app, d, id)
}

async fn report(
    app: &crate::app::App,
    acc: &str,
    t: &str,
    options: Value,
) -> crate::core::validation::TargetReport {
    let shared = PartInput { text: t.into(), media: vec![] };
    let c = Candidate { account_id: acc.into(), target_id: None, own: None, options };
    validate_targets(app, &shared, &[c], None).await.remove(0)
}

// ---------------------------------------------------------------------------------------------
// Connecting

#[tokio::test]
async fn account_connected_keeps_the_token_not_the_password() {
    let s = server().await;
    let a = Lemmy.connect_credentials(&http_client(), &fields(&s)).await.unwrap();
    let a = &a[0];
    let host = s.base.trim_start_matches("http://");
    // The stand-in says the person lives on another server, so its word is not taken for it.
    assert_eq!(a.external_id, format!("{host}:42"));
    assert_eq!((a.name.as_str(), a.handle.as_deref()), ("Danylo", Some(format!("dan@{host}").as_str())));
    assert_eq!(a.secret, json!({"server": s.base, "access_token": "jwt-1"}));
    assert!(!a.secret.to_string().contains("pw"));
    assert_eq!(s.calls("GET", "/api/v3/site")[0].headers["authorization"], "Bearer jwt-1");
}

#[tokio::test]
async fn wrong_password_is_a_credentials_error_with_lemmys_code() {
    let s = server().await;
    let e = Lemmy
        .connect_credentials(
            &http_client(),
            &json!({"server": s.base, "username": "dan", "password": "nope"}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("incorrect_login"), "{}", e.message);
    assert!(!e.message.contains("nope"), "the password never appears in an error");
}

#[tokio::test]
async fn two_factor_code_is_sent_and_a_missing_one_is_explained() {
    let s = server().await;
    s.on("POST", "/api/v3/user/login", |r| {
        if r.json()["totp_2fa_token"] == "123456" {
            Reply::ok(json!({"jwt": "jwt-1"}))
        } else {
            Reply::json(400, json!({"error": "missing_totp_token"}))
        }
    });
    let e = Lemmy.connect_credentials(&http_client(), &fields(&s)).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.hint.unwrap().contains("two-factor"));
    let mut f = fields(&s);
    f["two_factor_code"] = json!(" 123456 ");
    Lemmy.connect_credentials(&http_client(), &f).await.unwrap();
}

#[tokio::test]
async fn addresses_other_than_http_are_refused_before_any_request() {
    let e = Lemmy
        .connect_credentials(
            &http_client(),
            &json!({"server": "gopher://lemmy.example", "username": "dan", "password": "pw"}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert_eq!(normalise_address("lemmy.world/").unwrap(), "https://lemmy.world");
}

#[tokio::test]
async fn a_token_the_server_no_longer_accepts_needs_reconnecting() {
    let s = server().await;
    let e = Lemmy
        .check(&http_client(), &account(), &json!({"server": s.base, "access_token": "old"}))
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    Lemmy
        .check(&http_client(), &account(), &json!({"server": s.base, "access_token": "jwt-1"}))
        .await
        .unwrap();
}

// ---------------------------------------------------------------------------------------------
// Validation

#[tokio::test]
async fn no_title_fails_validation_naming_the_title_option() {
    let s = server().await;
    let (app, _d, acc) = app_with_account(&s).await;
    let r = report(&app, &acc, "Body text", json!({"community": "rust"})).await;
    let p = r.problems.iter().find(|p| p.code == "missing_option").expect("missing title");
    assert_eq!(p.path.as_deref(), Some(format!("targets[{acc}].options.title").as_str()));
    // A blank title is no title either.
    let r = report(&app, &acc, "Body text", json!({"community": "rust", "title": "   "})).await;
    assert!(
        r.problems
            .iter()
            .any(|p| p.path.as_deref() == Some(format!("targets[{acc}].options.title").as_str()))
    );
    // With a title, the target passes.
    let r = report(&app, &acc, "Body text", json!({"community": "rust", "title": "Hello"})).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
}

#[tokio::test]
async fn community_is_checked_against_the_accounts_server() {
    let s = server().await;
    let (app, _d, acc) = app_with_account(&s).await;
    let r = report(&app, &acc, "x", json!({"community": "!nosuch", "title": "T"})).await;
    let p = r.problems.iter().find(|p| p.code == "unknown_community").expect("unknown community");
    assert!(p.message.contains("nosuch"));
    let r = report(&app, &acc, "x", json!({"community": "!rust@lemmy.ml", "title": "T"})).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(r.options["community"], "rust@lemmy.ml", "the leading ! is dropped");
}

#[tokio::test]
async fn communities_are_listed_from_subscriptions_and_the_server() {
    let s = server().await;
    let (app, _d, acc) = app_with_account(&s).await;
    let values = crate::core::accounts::option_values(&app, &acc, "community", &json!({})).await.unwrap();
    let pairs: Vec<(&str, &str)> = values.iter().map(|c| (c.value.as_str(), c.label.as_str())).collect();
    assert_eq!(
        pairs,
        [("rust@lemmy.ml", "Rust (rust@lemmy.ml)"), ("meta", "Meta (meta)"), ("photos", "photos (photos)")]
    );
    // The list is open: a community missing from it is still accepted when the server knows it.
    let d = Lemmy.descriptor();
    assert!(d.choices_open("community"));
    let r = report(&app, &acc, "x", json!({"community": "rust", "title": "T"})).await;
    assert!(r.problems.is_empty() && r.warnings.iter().all(|w| w.code != "option_unchecked"), "{r:?}");
}

#[tokio::test]
async fn long_titles_and_bad_links_are_refused() {
    let s = server().await;
    let (app, _d, acc) = app_with_account(&s).await;
    let r =
        report(&app, &acc, "x", json!({"community": "rust", "title": "t".repeat(201), "link": "ftp://x"}))
            .await;
    let codes: Vec<&str> = r.problems.iter().map(|p| p.code.as_str()).collect();
    assert!(codes.contains(&"title_too_long") && codes.contains(&"bad_option"), "{codes:?}");
}

// ---------------------------------------------------------------------------------------------
// Publishing

#[tokio::test]
async fn published_post_with_title_body_and_link() {
    let s = server().await;
    let opts = json!({"title": "Rust 2027", "community": "rust", "link": "https://blog.rust-lang.org/", "nsfw": false});
    let mut cx = cx(&s, text("What changed this year."), opts);
    assert!(Lemmy.nothing_sent(&cx.progress));
    let out = Lemmy.publish(&mut cx).await.unwrap();
    assert_eq!(out, Outcome::Published { id: "901".into(), url: Some(format!("{}/post/901", s.base)) });
    let call = &s.calls("POST", "/api/v3/post")[0];
    assert_eq!(call.headers["authorization"], "Bearer jwt-1");
    assert_eq!(
        call.json(),
        json!({"name": "Rust 2027", "community_id": 7, "body": "What changed this year.",
               "url": "https://blog.rust-lang.org/", "nsfw": false})
    );
    // A retry after a crash publishes nothing new.
    Lemmy.publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/api/v3/post").len(), 1);
    assert!(!Lemmy.nothing_sent(&cx.progress));
}

#[tokio::test]
async fn an_image_is_uploaded_and_becomes_the_post_or_the_links_thumbnail() {
    let s = server().await;
    let dir = tempfile::tempdir().unwrap();
    let part = Part { text: "".into(), media: vec![image(dir.path(), Some("A sleeping cat"))] };
    Lemmy.publish(&mut cx(&s, part.clone(), json!({"title": "Cat", "community": "rust"}))).await.unwrap();
    let up = &s.calls("POST", "/pictrs/image")[0];
    let body = String::from_utf8_lossy(&up.body);
    assert!(body.contains("name=\"images[]\"; filename=\"cat.jpg\""), "{body}");
    assert_eq!(up.headers["authorization"], "Bearer jwt-1");
    assert_eq!(up.headers["cookie"], "jwt=jwt-1");
    let post = s.calls("POST", "/api/v3/post")[0].json();
    assert_eq!(post["url"], format!("{}/pictrs/image/abc.jpg", s.base));
    assert_eq!(post["alt_text"], "A sleeping cat");
    assert!(post.get("body").is_none(), "no body for empty text");
    // With a link, the image is the link's thumbnail; a server that returns the address is used as is.
    s.on("POST", "/pictrs/image", |_| {
        Reply::ok(json!({"msg": "ok", "url": "https://img.example/x.jpg", "files": []}))
    });
    let opts = json!({"title": "Cat", "community": "rust", "link": "https://cats.example"});
    Lemmy.publish(&mut cx(&s, part, opts)).await.unwrap();
    let post = s.calls("POST", "/api/v3/post")[1].json();
    assert_eq!(
        (post["url"].as_str(), post["custom_thumbnail"].as_str()),
        (Some("https://cats.example"), Some("https://img.example/x.jpg"))
    );
}

#[tokio::test]
async fn a_refused_post_keeps_the_upload_and_a_retry_does_not_upload_again() {
    let s = server().await;
    s.on_seq(
        "POST",
        "/api/v3/post",
        vec![
            Reply::json(400, json!({"error": "rate_limit_error"})),
            Reply::ok(json!({"post_view": {"post": {"id": 902}}})),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let mut cx = cx(
        &s,
        Part { text: "x".into(), media: vec![image(dir.path(), None)] },
        json!({"title": "T", "community": "rust"}),
    );
    let e = Lemmy.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    assert!(Lemmy.nothing_sent(&cx.progress), "the image alone is not a post");
    Lemmy.publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/pictrs/image").len(), 1);
}

#[tokio::test]
async fn a_community_that_is_gone_fails_with_lemmys_reason() {
    let s = server().await;
    let e =
        Lemmy.publish(&mut cx(&s, text("x"), json!({"title": "T", "community": "gone"}))).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("couldnt_find_community"));
    assert!(s.calls("POST", "/api/v3/post").is_empty());
}

#[tokio::test]
async fn a_lost_answer_while_posting_is_not_retried_blindly() {
    assert!(!Lemmy.nothing_sent(&json!({"posting": true})));
    assert!(Lemmy.nothing_sent(&json!({"image": "https://lemmy.example/pictrs/image/a.jpg"})));
}

#[test]
fn declaration_is_complete() {
    let d = Lemmy.descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert_eq!(d.hosts, vec![ENTERED_ADDRESS.to_string()]);
    let req: Vec<&str> =
        d.options_schema["required"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(req.contains(&"title") && req.contains(&"community"), "{req:?}");
}

#[tokio::test]
async fn a_persons_address_on_the_same_server_identifies_the_account() {
    let s = server().await;
    let actor = format!("{}/u/dan", s.base);
    let a2 = actor.clone();
    s.on("GET", "/api/v3/site", move |_| {
        Reply::ok(
            json!({"my_user": {"local_user_view": {"person": {"id": 42, "name": "dan", "actor_id": a2}}}}),
        )
    });
    let a = Lemmy.connect_credentials(&http_client(), &fields(&s)).await.unwrap().remove(0);
    assert_eq!(a.external_id, actor);
}

#[test]
fn plain_http_is_refused_beyond_this_machine() {
    assert_eq!(normalise_address("http://lemmy.example").unwrap_err().class, ErrorClass::Invalid);
    let e = Lemmy::base(&json!({"server": "http://lemmy.example"})).unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
}
