//! Mastodon against a stand-in server.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::core::validation::{Candidate, PartInput, validate_targets};
use crate::media::MediaKind;
use crate::testing::{Reply, Standin};

fn instance(max_characters: u64) -> Value {
    json!({
        "domain": "social.example",
        "configuration": {
            "statuses": {"max_characters": max_characters, "max_media_attachments": 4, "characters_reserved_per_url": 23},
            "media_attachments": {
                "supported_mime_types": ["image/jpeg", "image/png", "image/gif", "video/mp4"],
                "description_limit": 1500,
                "image_size_limit": 16_777_216,
                "video_size_limit": 103_809_024,
            },
        },
    })
}

async fn server(max_characters: u64) -> Standin {
    let s = Standin::start().await;
    s.on("GET", "/api/v1/accounts/verify_credentials", |r| {
        if r.headers.get("authorization").map(String::as_str) == Some("Bearer tok") {
            Reply::ok(json!({
                "id": "109", "username": "dan", "acct": "dan", "display_name": "Danylo",
                "avatar": "https://files.example/a.png", "url": "https://social.example/@dan",
            }))
        } else {
            Reply::json(401, json!({"error": "The access token is invalid"}))
        }
    });
    s.on("GET", "/api/v2/instance", move |_| Reply::ok(instance(max_characters)));
    let n = Arc::new(Mutex::new(0));
    let base = s.base.clone();
    s.on("POST", "/api/v1/statuses", move |_| {
        let mut n = n.lock().unwrap();
        *n += 1;
        Reply::ok(json!({"id": format!("11{n}"), "url": format!("{base}/@dan/11{n}")}))
    });
    let m = Arc::new(Mutex::new(0));
    s.on("POST", "/api/v2/media", move |_| {
        let mut m = m.lock().unwrap();
        *m += 1;
        Reply::ok(
            json!({"id": format!("M{m}"), "type": "image", "url": format!("https://files.example/M{m}.jpg")}),
        )
    });
    s
}

fn fields(s: &Standin) -> Value {
    json!({"server": format!("{}/", s.base), "access_token": "tok"})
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
        duration_ms: None,
        alt: alt.map(String::from),
        path: Some(path),
    }
}

fn account(settings: Value) -> AccountView {
    AccountView {
        id: "acc_1".into(),
        external_id: "social.example:109".into(),
        name: "Danylo".into(),
        handle: Some("dan@social.example".into()),
        settings,
    }
}

fn cx(s: &Standin, parts: Vec<Part>, options: Value) -> PublishCx {
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: account(json!({})),
        secret: json!({"server": s.base, "access_token": "tok"}),
        app: None,
        content: TargetContent {
            target_id: "tgt_1".into(),
            parts,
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

fn content(parts: Vec<Part>, options: Value) -> TargetContent {
    TargetContent { target_id: "t".into(), parts, options, publish_at: None, utc_offset_secs: 0 }
}

async fn validate(settings: Value, content: &TargetContent) -> Vec<Problem> {
    let http = http_client();
    let acc = account(settings);
    Mastodon.validate(&ValidateCx { http: &http, account: &acc, secret: None }, content).await
}

/// An app with Mastodon and one account connected to `s`.
async fn app_with_account(s: &Standin) -> (Arc<crate::app::App>, tempfile::TempDir, String) {
    let (app, d) = crate::testing::test_app_using(vec![Arc::new(Mastodon)]).await;
    let new = Mastodon.connect_credentials(&http_client(), &fields(s)).await.unwrap();
    let id = crate::core::accounts::save_new(&app, "mastodon", new).unwrap()[0].id.clone();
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
async fn account_connected_with_the_servers_limits() {
    let s = server(500).await;
    let a = Mastodon.connect_credentials(&http_client(), &fields(&s)).await.unwrap();
    let a = &a[0];
    let host = s.base.trim_start_matches("http://");
    assert_eq!(a.external_id, format!("{host}:109"));
    assert_eq!(a.handle.as_deref(), Some(format!("dan@{host}").as_str()));
    assert_eq!((a.name.as_str(), a.picture.as_deref()), ("Danylo", Some("https://files.example/a.png")));
    // The address is normalised (no trailing slash) and the token stays in the secret only.
    assert_eq!(a.secret, json!({"server": s.base, "access_token": "tok"}));
    assert!(!a.settings.to_string().contains("tok"));
    assert_eq!(a.settings["max_characters"], 500);
    assert_eq!(a.settings["image_size_limit"], 16_777_216);
    assert_eq!(a.settings["supported_mime_types"][3], "video/mp4");
    assert_eq!(
        s.calls("GET", "/api/v1/accounts/verify_credentials")[0].headers["authorization"],
        "Bearer tok"
    );
}

#[tokio::test]
async fn refused_or_disabled_token_is_a_credentials_error_naming_the_scopes() {
    let s = server(500).await;
    let e = Mastodon
        .connect_credentials(&http_client(), &json!({"server": s.base, "access_token": "nope"}))
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("The access token is invalid"), "{}", e.message);
    assert!(e.hint.unwrap().contains("write:statuses"));
    s.on("GET", "/api/v1/accounts/verify_credentials", |_| {
        Reply::json(403, json!({"error": "Your login is currently disabled"}))
    });
    let e = Mastodon.connect_credentials(&http_client(), &fields(&s)).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("Your login is currently disabled"));
}

#[tokio::test]
async fn addresses_are_normalised_and_other_schemes_refused() {
    assert_eq!(normalise_address(" mastodon.social/ ").unwrap(), "https://mastodon.social");
    assert_eq!(
        normalise_address("https://social.example:8443/about").unwrap(),
        "https://social.example:8443"
    );
    for bad in ["ftp://social.example", "javascript:alert(1)", "", "file:///etc/passwd"] {
        assert_eq!(normalise_address(bad).unwrap_err().class, ErrorClass::Invalid, "{bad}");
    }
    // Nothing is requested for an address that is refused.
    let e = Mastodon
        .connect_credentials(&http_client(), &json!({"server": "ftp://x.example", "access_token": "tok"}))
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
}

#[tokio::test]
async fn an_older_server_is_read_through_the_v1_instance_api() {
    let s = server(500).await;
    s.on("GET", "/api/v2/instance", |_| Reply::json(404, json!({"error": "Not found"})));
    s.on("GET", "/api/v1/instance", |_| Reply::ok(json!({"uri": "old.example", "max_toot_chars": 5000})));
    let a = Mastodon.connect_credentials(&http_client(), &fields(&s)).await.unwrap();
    assert_eq!(a[0].settings["max_characters"], 5000);
    assert_eq!(a[0].settings["max_media_attachments"], 4, "defaults for what the server does not say");
}

#[tokio::test]
async fn check_confirms_the_token() {
    let s = server(500).await;
    let secret = json!({"server": s.base, "access_token": "tok"});
    Mastodon.check(&http_client(), &account(json!({})), &secret).await.unwrap();
    let bad = json!({"server": s.base, "access_token": "old"});
    assert_eq!(
        Mastodon.check(&http_client(), &account(json!({})), &bad).await.unwrap_err().class,
        ErrorClass::Credentials
    );
}

// ---------------------------------------------------------------------------------------------
// Limits and counting

#[tokio::test]
async fn server_with_a_longer_limit_validates_against_5000_not_500() {
    let s = server(5000).await;
    let (app, _d, acc) = app_with_account(&s).await;
    let r = report(&app, &acc, &"a".repeat(4000), json!({})).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!((r.counts[0].length, r.counts[0].limit), (4000, 5000));
    let r = report(&app, &acc, &"a".repeat(5001), json!({})).await;
    let p = r.problems.iter().find(|p| p.code == "text_too_long").unwrap();
    assert!(p.message.contains("5000") && p.message.contains("5001"), "{}", p.message);
}

#[tokio::test]
async fn a_default_server_allows_500() {
    let s = server(500).await;
    let (app, _d, acc) = app_with_account(&s).await;
    let r = report(&app, &acc, &"a".repeat(600), json!({})).await;
    let p = r.problems.iter().find(|p| p.code == "text_too_long").unwrap();
    assert!(p.message.contains("500") && p.message.contains("600"), "{}", p.message);
}

#[test]
fn links_count_as_23_and_remote_mentions_as_their_username() {
    let link = format!("https://example.com/{}", "p".repeat(100));
    assert_eq!(length(&format!("see {link}."), 23), 4 + 23 + 1);
    assert_eq!(length("hi @dan@social.example!", 23), "hi @dan!".chars().count());
    assert_eq!(length("mail me: a@b", 23), 12, "not a mention");
    assert_eq!(length("Привіт 👋", 23), 8);
}

// ---------------------------------------------------------------------------------------------
// Publishing

#[tokio::test]
async fn content_warning_visibility_and_language_are_sent() {
    let s = server(500).await;
    let opts =
        json!({"content_warning": "Spoilers for the finale", "visibility": "private", "language": "en"});
    let out = Mastodon.publish(&mut cx(&s, vec![text("He was dead all along")], opts)).await.unwrap();
    assert_eq!(out, Outcome::Published { id: "111".into(), url: Some(format!("{}/@dan/111", s.base)) });
    let call = &s.calls("POST", "/api/v1/statuses")[0];
    let body = call.json();
    assert_eq!(body["spoiler_text"], "Spoilers for the finale");
    assert_eq!(body["visibility"], "private");
    assert_eq!(body["language"], "en");
    assert_eq!(body["status"], "He was dead all along");
    assert!(call.headers["idempotency-key"].starts_with("sendcast-"));
}

#[tokio::test]
async fn the_content_warning_counts_toward_the_limit_and_language_must_be_a_code() {
    let settings = json!({"max_characters": 30});
    let c = content(vec![text(&"a".repeat(20))], json!({"content_warning": "a warning, long"}));
    let p = validate(settings.clone(), &c).await;
    assert_eq!(p[0].code, "text_too_long");
    assert!(p[0].message.contains("35"), "{}", p[0].message);
    let c = content(vec![text("hi")], json!({"language": "English"}));
    let p = validate(settings, &c).await;
    assert_eq!((p[0].code.as_str(), p[0].path.as_deref()), ("bad_option", Some("options.language")));
}

#[tokio::test]
async fn images_with_alternative_text_are_attached() {
    let s = server(500).await;
    let dir = tempfile::tempdir().unwrap();
    let imgs = vec![
        file(dir.path(), "1.jpg", MediaKind::Image, "image/jpeg", 3000, Some("A red door")),
        file(dir.path(), "2.png", MediaKind::Image, "image/png", 2000, None),
    ];
    Mastodon.publish(&mut cx(&s, vec![Part { text: "Doors".into(), media: imgs }], json!({}))).await.unwrap();
    let ups = s.calls("POST", "/api/v2/media");
    assert_eq!(ups.len(), 2);
    let first = String::from_utf8_lossy(&ups[0].body);
    assert!(first.contains("name=\"file\"; filename=\"1.jpg\""), "{first}");
    assert!(first.contains("name=\"description\"\r\n\r\nA red door"));
    assert!(!String::from_utf8_lossy(&ups[1].body).contains("name=\"description\""));
    assert!(ups[0].body_len > 3000);
    assert_eq!(s.calls("POST", "/api/v1/statuses")[0].json()["media_ids"], json!(["M1", "M2"]));
}

#[tokio::test]
async fn video_is_posted_only_after_the_server_processed_it() {
    let s = server(500).await;
    s.on("POST", "/api/v2/media", |_| Reply::json(202, json!({"id": "V1", "type": "video", "url": null})));
    s.on_seq(
        "GET",
        "/api/v1/media/V1",
        vec![
            Reply::json(206, json!({"id": "V1", "url": null})),
            Reply::ok(json!({"id": "V1", "url": "https://files.example/V1.mp4"})),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let video = file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", 500_000, None);
    let mut cx = cx(&s, vec![Part { text: "Watch".into(), media: vec![video] }], json!({}));
    assert_eq!(Mastodon.publish(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 5 });
    assert!(Mastodon.nothing_sent(&cx.progress), "an upload is not public");
    assert!(s.calls("POST", "/api/v1/statuses").is_empty());
    assert_eq!(Mastodon.poll(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 5 });
    assert!(s.calls("POST", "/api/v1/statuses").is_empty(), "no status while processing");
    assert!(matches!(Mastodon.poll(&mut cx).await.unwrap(), Outcome::Published { .. }));
    assert_eq!(s.calls("POST", "/api/v1/statuses")[0].json()["media_ids"], json!(["V1"]));
    assert_eq!(s.calls("POST", "/api/v2/media").len(), 1, "uploaded once");
}

#[tokio::test]
async fn a_video_the_server_cannot_process_fails_with_its_reason_and_is_uploaded_again_on_retry() {
    let s = server(500).await;
    s.on("POST", "/api/v2/media", |_| Reply::json(202, json!({"id": "V1", "url": null})));
    s.on("GET", "/api/v1/media/V1", |_| {
        Reply::json(422, json!({"error": "Validation failed: File content type is invalid"}))
    });
    let dir = tempfile::tempdir().unwrap();
    let video = file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", 1000, None);
    let mut cx = cx(&s, vec![Part { text: "Watch".into(), media: vec![video] }], json!({}));
    Mastodon.publish(&mut cx).await.unwrap();
    let e = Mastodon.poll(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("File content type is invalid"), "{}", e.message);
    assert!(cx.progress["media"].as_object().unwrap().is_empty());
    assert!(Mastodon.nothing_sent(&cx.progress));
}

#[tokio::test]
async fn three_part_thread_is_a_reply_chain_with_later_parts_unlisted() {
    let s = server(500).await;
    let out = Mastodon
        .publish(&mut cx(&s, vec![text("one"), text("two"), text("three")], json!({})))
        .await
        .unwrap();
    assert!(matches!(out, Outcome::Published { ref id, .. } if id == "111"));
    let calls = s.calls("POST", "/api/v1/statuses");
    let posts: Vec<Value> = calls.iter().map(|r| r.json()).collect();
    assert!(posts[0].get("in_reply_to_id").is_none());
    assert_eq!(posts[1]["in_reply_to_id"], "111");
    assert_eq!(posts[2]["in_reply_to_id"], "112");
    let vis: Vec<&str> = posts.iter().map(|p| p["visibility"].as_str().unwrap()).collect();
    assert_eq!(vis, ["public", "unlisted", "unlisted"]);
    let keys: std::collections::HashSet<&String> =
        calls.iter().map(|c| &c.headers["idempotency-key"]).collect();
    assert_eq!(keys.len(), 3, "each part has its own idempotency key");
    // A visibility the person chose applies to every part.
    let s = server(500).await;
    Mastodon.publish(&mut cx(&s, vec![text("a"), text("b")], json!({"visibility": "public"}))).await.unwrap();
    let vis: Vec<String> = s
        .calls("POST", "/api/v1/statuses")
        .iter()
        .map(|r| r.json()["visibility"].as_str().unwrap().into())
        .collect();
    assert_eq!(vis, ["public", "public"]);
}

#[tokio::test]
async fn a_thread_that_stops_midway_is_partial_and_a_retry_continues() {
    let s = server(500).await;
    s.on_seq(
        "POST",
        "/api/v1/statuses",
        vec![
            Reply::ok(json!({"id": "1", "url": "https://social.example/@dan/1"})),
            Reply::json(422, json!({"error": "Validation failed: Text character limit of 500 exceeded"})),
            Reply::ok(json!({"id": "2", "url": "https://social.example/@dan/2"})),
            Reply::ok(json!({"id": "3", "url": "https://social.example/@dan/3"})),
        ],
    );
    let mut cx = cx(&s, vec![text("one"), text("two"), text("three")], json!({}));
    let e = Mastodon.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.starts_with("part 2 of 3:") && e.message.contains("character limit"), "{}", e.message);
    assert!(Mastodon.published_partly(&cx.progress));
    assert!(!Mastodon.nothing_sent(&cx.progress));
    Mastodon.publish(&mut cx).await.unwrap();
    let posts: Vec<Value> = s.calls("POST", "/api/v1/statuses").iter().map(|r| r.json()).collect();
    assert_eq!(posts.len(), 4);
    assert_eq!((posts[2]["status"].as_str(), posts[2]["in_reply_to_id"].as_str()), (Some("two"), Some("1")));
    assert_eq!(posts[3]["in_reply_to_id"], "2");
}

#[tokio::test]
async fn a_lost_answer_while_posting_is_not_retried_blindly() {
    assert!(!Mastodon.nothing_sent(&json!({"parts": [], "posting": 0})));
    assert!(Mastodon.nothing_sent(&json!({"media": {"med_a": {"id": "M1", "ready": true}}})));
    // A dead server: the connection is refused, so nothing arrived and the error is temporary.
    let mut c = cx(&Standin::start().await, vec![text("x")], json!({}));
    c.secret["server"] = json!("http://127.0.0.1:9");
    let e = Mastodon.publish(&mut c).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    assert!(Mastodon.nothing_sent(&c.progress));
}

#[tokio::test]
async fn rate_limit_waits_until_the_reset_time() {
    let s = server(500).await;
    let reset = (chrono::Utc::now() + chrono::Duration::seconds(120)).to_rfc3339();
    s.on("POST", "/api/v1/statuses", move |_| {
        Reply::json(429, json!({"error": "Too many requests"})).header("x-ratelimit-reset", &reset)
    });
    let mut cx = cx(&s, vec![text("hi")], json!({}));
    let e = Mastodon.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    assert!(e.retry_after.is_some_and(|w| (100..=120).contains(&w)), "{:?}", e.retry_after);
    assert!(Mastodon.nothing_sent(&cx.progress));
}

#[tokio::test]
async fn the_servers_media_limits_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    let settings = json!({
        "max_media_attachments": 2, "image_size_limit": 1000, "description_limit": 10,
        "supported_mime_types": ["image/jpeg"],
    });
    let media = vec![
        file(dir.path(), "1.jpg", MediaKind::Image, "image/jpeg", 2000, Some("a long description")),
        file(dir.path(), "2.png", MediaKind::Image, "image/png", 10, None),
        file(dir.path(), "3.jpg", MediaKind::Image, "image/jpeg", 10, None),
    ];
    let p = validate(settings, &content(vec![Part { text: "x".into(), media }], json!({}))).await;
    let codes: Vec<&str> = p.iter().map(|p| p.code.as_str()).collect();
    for c in ["too_many_media", "media_too_large", "alt_too_long", "media_type_not_supported"] {
        assert!(codes.contains(&c), "{c} in {codes:?}");
    }
    assert_eq!(
        p.iter().find(|p| p.code == "media_too_large").unwrap().path.as_deref(),
        Some("parts[0].media[0]")
    );
}

#[test]
fn declaration_is_complete() {
    let d = Mastodon.descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert_eq!(d.hosts, vec![ENTERED_ADDRESS.to_string()]);
    assert_eq!(d.verification, Verification::Unverified);
    assert_eq!(d.option_names(), vec!["content_warning", "language", "visibility"]);
}

#[tokio::test]
async fn plain_http_is_refused_beyond_this_machine_and_strange_answers_are_not_quoted() {
    assert_eq!(normalise_address("http://social.example").unwrap_err().class, ErrorClass::Invalid);
    let e = Mastodon::base(&json!({"server": "http://social.example"})).unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    let s = Standin::start().await;
    s.on("GET", "/api/v1/accounts/verify_credentials", |_| {
        Reply::bytes(500, "text/plain", b"internal-detail".to_vec())
    });
    let e = Mastodon.connect_credentials(&http_client(), &fields(&s)).await.unwrap_err();
    assert!(!e.message.contains("internal-detail"), "{}", e.message);
}
