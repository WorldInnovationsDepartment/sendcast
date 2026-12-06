//! X against a stand-in serving both x.com (login) and api.x.com.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::core::validation::{Candidate, MediaRef, PartInput, validate_targets};
use crate::media::MediaKind;
use crate::testing::{Reply, Standin};

async fn x() -> Standin {
    let s = Standin::start().await;
    s.on("POST", "/2/oauth2/token", |_| {
        Reply::ok(json!({
            "token_type": "bearer", "access_token": "x-at", "refresh_token": "rt-0", "expires_in": 7200,
            "scope": "tweet.read tweet.write users.read offline.access media.write",
        }))
    });
    s.on("GET", "/2/users/me", |_| {
        Reply::ok(json!({"data": {
            "id": "1500", "name": "Danylo", "username": "danylo",
            "profile_image_url": "https://pbs.twimg.com/p.jpg", "subscription_type": "Premium",
        }}))
    });
    let n = Arc::new(Mutex::new(0));
    s.on("POST", "/2/tweets", move |_| {
        let mut n = n.lock().unwrap();
        *n += 1;
        Reply::json(201, json!({"data": {"id": format!("190{n}"), "text": "..."}}))
    });
    let m = Arc::new(Mutex::new(0));
    s.on("POST", "/2/media/upload/initialize", move |_| {
        let mut m = m.lock().unwrap();
        *m += 1;
        Reply::ok(json!({"data": {"id": format!("M{m}"), "media_key": format!("3_M{m}"), "expires_after_secs": 86400}}))
    });
    s.on("POST", "/2/media/upload/{}/append", |_| Reply::json(200, Value::Null));
    s.on("POST", "/2/media/upload/{}/finalize", |r| {
        let id = r.path.split('/').nth(4).unwrap().to_string();
        Reply::ok(json!({"data": {"id": id, "size": 1}}))
    });
    s.on("POST", "/2/media/metadata", |_| Reply::ok(json!({"data": {"associated_metadata": true}})));
    s
}

fn connector(s: &Standin) -> X {
    X::new(&s.base, &s.base)
}

fn keys() -> AppKeys {
    AppKeys { client_id: "cid".into(), client_secret: "secret".into() }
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

fn cx(parts: Vec<Part>) -> PublishCx {
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "1500".into(),
            name: "Danylo".into(),
            handle: Some("danylo".into()),
            settings: json!({}),
        },
        secret: json!({"access_token": "x-at"}),
        app: None,
        content: TargetContent {
            target_id: "tgt_1".into(),
            parts,
            options: json!({}),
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

/// An app with X and one connected account; `long` sets the long-posts flag.
async fn app_with_account(s: &Standin, long: bool) -> (Arc<crate::app::App>, tempfile::TempDir, String) {
    let (app, d) = crate::testing::test_app_using(vec![Arc::new(connector(s))]).await;
    crate::core::accounts::save_app_keys(&app, "x", "cid", "secret").unwrap();
    let mut new =
        connector(s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap();
    new[0].settings = json!({"long_posts": long});
    let id = crate::core::accounts::save_new(&app, "x", new).unwrap()[0].id.clone();
    (app, d, id)
}

async fn report(
    app: &crate::app::App,
    acc: &str,
    own: Option<Vec<PartInput>>,
    shared: &str,
) -> crate::core::validation::TargetReport {
    let shared = PartInput { text: shared.into(), media: vec![] };
    let c = Candidate { account_id: acc.into(), target_id: None, own, options: json!({}) };
    validate_targets(app, &shared, &[c], None).await.remove(0)
}

// ---------------------------------------------------------------------------------------------
// Login and renewal

#[tokio::test]
async fn account_connected_with_handle_and_picture() {
    let s = x().await;
    let c = connector(&s);
    let url = c.authorize_url(&keys(), "https://me.example/connect/x/callback", "st", "chal").unwrap();
    assert!(url.starts_with(&format!("{}/i/oauth2/authorize?", s.base)), "{url}");
    for p in ["code_challenge=chal", "code_challenge_method=S256", "response_type=code", "state=st"] {
        assert!(url.contains(p), "{p} in {url}");
    }
    assert!(url.contains("scope=tweet.read+tweet.write+users.read+offline.access+media.write"), "{url}");
    let a = c.complete_login(&http_client(), &keys(), "https://me/cb", "code-1", "verifier-1").await.unwrap();
    let a = &a[0];
    assert_eq!((a.external_id.as_str(), a.handle.as_deref()), ("1500", Some("danylo")));
    assert_eq!(a.picture.as_deref(), Some("https://pbs.twimg.com/p.jpg"));
    assert!(a.has_refresh);
    assert_eq!(a.settings["long_posts"], true, "a Premium account may post long text");
    let call = &s.calls("POST", "/2/oauth2/token")[0];
    let form = call.form();
    assert_eq!(
        (form["grant_type"].as_str(), form["code_verifier"].as_str()),
        ("authorization_code", "verifier-1")
    );
    // A confidential client authenticates with HTTP Basic.
    assert_eq!(call.headers["authorization"], "Basic Y2lkOnNlY3JldA==");
    assert_eq!(s.calls("GET", "/2/users/me")[0].headers["authorization"], "Bearer x-at");
}

#[tokio::test]
async fn app_without_write_permission_says_so() {
    let s = x().await;
    s.on("POST", "/2/oauth2/token", |_| {
        Reply::ok(json!({"access_token": "x-at", "expires_in": 7200, "scope": "tweet.read users.read"}))
    });
    let e =
        connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap_err();
    assert!(e.hint.unwrap().contains("Read and write"));
}

#[tokio::test]
async fn app_whose_access_level_cannot_post_names_the_cause() {
    let s = x().await;
    s.on("POST", "/2/tweets", |_| {
        Reply::json(
            403,
            json!({
                "title": "Client Forbidden",
                "type": "https://api.x.com/2/problems/client-forbidden",
                "detail": "App not enrolled or lacks required access",
                "status": 403,
            }),
        )
    });
    let e = connector(&s).publish(&mut cx(vec![text("Hello")])).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    let hint = e.hint.unwrap();
    assert!(hint.contains("access level") && hint.contains("docs/connectors/x.md"), "{hint}");
    // Out of credits is named too.
    s.on("POST", "/2/tweets", |_| {
        Reply::json(402, json!({"title": "Payment Required", "detail": "No credits"}))
    });
    let e = connector(&s).publish(&mut cx(vec![text("Hello")])).await.unwrap_err();
    assert!(e.hint.unwrap().contains("credits"));
}

#[tokio::test]
async fn token_renewed_twice_uses_the_refresh_token_from_the_first_renewal() {
    let s = x().await;
    let (app, _d, acc) = app_with_account(&s, false).await;
    s.on_seq(
        "POST",
        "/2/oauth2/token",
        vec![
            Reply::ok(json!({"access_token": "at-1", "refresh_token": "rt-1", "expires_in": 7200})),
            Reply::ok(json!({"access_token": "at-2", "refresh_token": "rt-2", "expires_in": 7200})),
        ],
    );
    s.clear_log();
    assert!(crate::scheduler::refresh_account(&app, &acc).await.unwrap());
    assert!(crate::scheduler::refresh_account(&app, &acc).await.unwrap());
    let sent: Vec<String> =
        s.calls("POST", "/2/oauth2/token").iter().map(|r| r.form()["refresh_token"].clone()).collect();
    assert_eq!(sent, ["rt-0", "rt-1"]);
    let secret = crate::core::accounts::secret(&app, &acc).unwrap();
    assert_eq!(
        (secret["access_token"].as_str(), secret["refresh_token"].as_str()),
        (Some("at-2"), Some("rt-2"))
    );
}

// ---------------------------------------------------------------------------------------------
// Counting

#[tokio::test]
async fn long_link_within_280_passes_and_carries_the_link_price_note() {
    let s = x().await;
    let (app, _d, acc) = app_with_account(&s, false).await;
    let t = format!("{} https://example.com/{}", "a".repeat(250), "p".repeat(200));
    assert!(t.chars().count() > 280);
    let r = report(&app, &acc, None, &t).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!((r.counts[0].length, r.counts[0].limit), (274, 280));
    assert_eq!(r.warnings[0].code, "x_link_price");
    assert_eq!(r.warnings[0].path.as_deref(), Some(format!("targets[{acc}].parts[0].text").as_str()));
    // Without a link there is no note.
    assert!(report(&app, &acc, None, "plain").await.warnings.is_empty());
}

#[tokio::test]
async fn too_long_names_the_limit_and_the_count_unless_long_posts_are_allowed() {
    let s = x().await;
    let (app, _d, acc) = app_with_account(&s, false).await;
    let r = report(&app, &acc, None, &"a".repeat(300)).await;
    let p = r.problems.iter().find(|p| p.code == "text_too_long").unwrap();
    assert!(p.message.contains("280") && p.message.contains("300"), "{}", p.message);
    let (app, _d, acc) = app_with_account(&s, true).await;
    let r = report(&app, &acc, None, &"a".repeat(300)).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(r.counts[0].limit, 25_000);
}

// ---------------------------------------------------------------------------------------------
// Threads

#[tokio::test]
async fn three_part_thread_is_a_reply_chain_recording_the_first_address() {
    let s = x().await;
    let out = connector(&s).publish(&mut cx(vec![text("one"), text("two"), text("three")])).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published { id: "1901".into(), url: Some("https://x.com/danylo/status/1901".into()) }
    );
    let posts: Vec<Value> = s.calls("POST", "/2/tweets").iter().map(|r| r.json()).collect();
    assert_eq!(
        posts.iter().map(|p| p["text"].as_str().unwrap()).collect::<Vec<_>>(),
        ["one", "two", "three"]
    );
    assert!(posts[0].get("reply").is_none());
    assert_eq!(posts[1]["reply"]["in_reply_to_tweet_id"], "1901");
    assert_eq!(posts[2]["reply"]["in_reply_to_tweet_id"], "1902");
}

#[tokio::test]
async fn second_part_too_long_is_named() {
    let s = x().await;
    let (app, _d, acc) = app_with_account(&s, false).await;
    let own = ["one".to_string(), "b".repeat(281), "three".into()]
        .into_iter()
        .map(|t| PartInput { text: t, media: vec![] })
        .collect();
    let r = report(&app, &acc, Some(own), "").await;
    let p = r.problems.iter().find(|p| p.code == "text_too_long").unwrap();
    assert_eq!(p.path.as_deref(), Some(format!("targets[{acc}].parts[1].text").as_str()));
}

#[tokio::test]
async fn third_of_five_fails_then_a_retry_continues_after_the_second() {
    let s = x().await;
    s.on_seq(
        "POST",
        "/2/tweets",
        vec![
            Reply::json(201, json!({"data": {"id": "1901"}})),
            Reply::json(201, json!({"data": {"id": "1902"}})),
            Reply::json(400, json!({"title": "Invalid Request", "detail": "duplicate content"})),
            Reply::json(201, json!({"data": {"id": "1903"}})),
            Reply::json(201, json!({"data": {"id": "1904"}})),
            Reply::json(201, json!({"data": {"id": "1905"}})),
        ],
    );
    let c = connector(&s);
    let mut cx = cx((1..=5).map(|i| text(&format!("part {i}"))).collect());
    let e = c.publish(&mut cx).await.unwrap_err();
    assert!(e.message.starts_with("part 3 of 5:"), "{}", e.message);
    assert!(c.published_partly(&cx.progress));
    assert!(!c.nothing_sent(&cx.progress));
    let urls: Vec<&str> =
        cx.progress["parts"].as_array().unwrap().iter().map(|p| p["url"].as_str().unwrap()).collect();
    assert_eq!(urls, ["https://x.com/danylo/status/1901", "https://x.com/danylo/status/1902"]);
    // Retry: parts 1 and 2 are not posted again; part 3 replies to part 2.
    let out = c.publish(&mut cx).await.unwrap();
    assert!(matches!(out, Outcome::Published { ref id, .. } if id == "1901"));
    let posts: Vec<Value> = s.calls("POST", "/2/tweets").iter().map(|r| r.json()).collect();
    assert_eq!(posts.len(), 6);
    assert_eq!(
        (posts[3]["text"].as_str(), posts[3]["reply"]["in_reply_to_tweet_id"].as_str()),
        (Some("part 3"), Some("1902"))
    );
    assert_eq!(posts[5]["reply"]["in_reply_to_tweet_id"], "1904");
}

#[tokio::test]
async fn a_lost_answer_while_posting_is_not_retried_blindly() {
    let s = x().await;
    let c = connector(&s);
    let progress = json!({"parts": [], "posting": 0});
    assert!(!c.nothing_sent(&progress), "a post may be public: the person decides");
    assert!(
        c.nothing_sent(&json!({"media": {"med_a": {"id": "M1", "segments": 1}}})),
        "uploads are not public"
    );
}

// ---------------------------------------------------------------------------------------------
// Media

#[tokio::test]
async fn four_images_with_their_alternative_text() {
    let s = x().await;
    let dir = tempfile::tempdir().unwrap();
    let imgs: Vec<MediaFile> = (1..=4)
        .map(|i| {
            file(
                dir.path(),
                &format!("{i}.jpg"),
                MediaKind::Image,
                "image/jpeg",
                2000,
                Some(&format!("Photo {i}")),
            )
        })
        .collect();
    let out = connector(&s).publish(&mut cx(vec![Part { text: "Four".into(), media: imgs }])).await.unwrap();
    assert!(matches!(out, Outcome::Published { .. }));
    let init: Vec<Value> = s.calls("POST", "/2/media/upload/initialize").iter().map(|r| r.json()).collect();
    assert_eq!(
        init[0],
        json!({"media_type": "image/jpeg", "total_bytes": 2000, "media_category": "tweet_image"})
    );
    let meta: Vec<Value> = s.calls("POST", "/2/media/metadata").iter().map(|r| r.json()).collect();
    assert_eq!(meta[3], json!({"id": "M4", "metadata": {"alt_text": {"text": "Photo 4"}}}));
    let post = s.calls("POST", "/2/tweets")[0].json();
    assert_eq!(post["media"]["media_ids"], json!(["M1", "M2", "M3", "M4"]));
}

#[tokio::test]
async fn video_is_appended_in_pieces_and_posted_once_processed() {
    let s = x().await;
    s.on("POST", "/2/media/upload/{}/finalize", |_| {
        Reply::ok(
            json!({"data": {"id": "M1", "processing_info": {"state": "pending", "check_after_secs": 2}}}),
        )
    });
    s.on_seq(
        "GET",
        "/2/media/upload",
        vec![
            Reply::ok(json!({"data": {"id": "M1", "processing_info": {"state": "in_progress", "check_after_secs": 3}}})),
            Reply::ok(json!({"data": {"id": "M1", "processing_info": {"state": "succeeded"}}})),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let video = file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", 6_000_000, None);
    let c = connector(&s);
    let mut cx = cx(vec![Part { text: "Watch".into(), media: vec![video] }]);
    assert_eq!(c.publish(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 5 });
    assert_eq!(s.calls("POST", "/2/media/upload/initialize")[0].json()["media_category"], "tweet_video");
    let appends = s.calls("POST", "/2/media/upload/{}/append");
    assert_eq!(appends.len(), 2);
    for (i, a) in appends.iter().enumerate() {
        let body = String::from_utf8_lossy(&a.body);
        assert!(body.contains(&format!("name=\"segment_index\"\r\n\r\n{i}\r\n")), "segment {i}");
        assert!(a.headers["content-type"].starts_with("multipart/form-data"));
    }
    assert!(appends[0].body_len > 4 * 1024 * 1024 && appends[1].body_len < 2_000_000);
    assert!(s.calls("POST", "/2/tweets").is_empty(), "no post while X processes the video");
    assert_eq!(c.poll(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 3 });
    let status = &s.calls("GET", "/2/media/upload")[0];
    assert_eq!((status.query["command"].as_str(), status.query["media_id"].as_str()), ("STATUS", "M1"));
    assert!(matches!(c.poll(&mut cx).await.unwrap(), Outcome::Published { .. }));
    assert_eq!(s.calls("POST", "/2/tweets")[0].json()["media"]["media_ids"], json!(["M1"]));
    assert_eq!(s.calls("POST", "/2/media/upload/initialize").len(), 1, "uploaded once");
}

#[tokio::test]
async fn video_x_cannot_process_fails_with_its_reason() {
    let s = x().await;
    s.on("POST", "/2/media/upload/{}/finalize", |_| {
        Reply::ok(json!({"data": {"id": "M1", "processing_info": {"state": "pending"}}}))
    });
    s.on("GET", "/2/media/upload", |_| {
        Reply::ok(json!({"data": {"processing_info": {"state": "failed", "error": {"message": "Unsupported codec"}}}}))
    });
    let dir = tempfile::tempdir().unwrap();
    let video = file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", 1000, None);
    let c = connector(&s);
    let mut cx = cx(vec![Part { text: "Watch".into(), media: vec![video] }]);
    c.publish(&mut cx).await.unwrap();
    let e = c.poll(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("Unsupported codec"));
}

#[tokio::test]
async fn an_interrupted_upload_continues_from_the_next_piece() {
    let s = x().await;
    s.on_seq(
        "POST",
        "/2/media/upload/{}/append",
        vec![
            Reply::json(200, Value::Null),
            Reply::json(503, json!({"title": "busy"})),
            Reply::json(200, Value::Null),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let video = file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", 6_000_000, None);
    let c = connector(&s);
    let mut cx = cx(vec![Part { text: "Watch".into(), media: vec![video] }]);
    assert_eq!(c.publish(&mut cx).await.unwrap_err().class, ErrorClass::Temporary);
    assert!(c.nothing_sent(&cx.progress));
    c.publish(&mut cx).await.unwrap();
    let appends = s.calls("POST", "/2/media/upload/{}/append");
    assert_eq!(appends.len(), 3);
    assert!(String::from_utf8_lossy(&appends[2].body).contains("name=\"segment_index\"\r\n\r\n1\r\n"));
    assert_eq!(s.calls("POST", "/2/media/upload/initialize").len(), 1);
}

#[tokio::test]
async fn five_images_fail_validation_with_the_limit_of_four() {
    let s = x().await;
    let (app, _d, acc) = app_with_account(&s, false).await;
    let dir = tempfile::tempdir().unwrap();
    let mut media = vec![];
    for i in 0..5 {
        let p = dir.path().join(format!("{i}.png"));
        std::fs::write(&p, crate::media::tests::sample_png(4 + i, 3)).unwrap();
        let m = app.media.ingest_path(&app.store, &p).await.unwrap();
        media.push(MediaRef { id: m.id, alt: None });
    }
    let shared = PartInput { text: "Five".into(), media };
    let c = Candidate { account_id: acc, target_id: None, own: None, options: json!({}) };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    let p = r.problems.iter().find(|p| p.code == "too_many_images").expect("too many images");
    assert!(p.message.contains("at most 4"), "{}", p.message);
}
