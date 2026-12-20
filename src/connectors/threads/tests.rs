//! Threads against a stand-in serving threads.com (login) and graph.threads.com.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::media::MediaKind;
use crate::testing::{Reply, Standin};

const V: &str = "/v1.0";

async fn threads() -> Standin {
    let s = Standin::start().await;
    s.on("GET", &format!("{V}/{{}}"), |r| {
        let id = r.path.rsplit('/').next().unwrap().to_string();
        if r.query.get("fields").is_some_and(|f| f.contains("status")) {
            Reply::ok(json!({"id": id, "status": "FINISHED"}))
        } else {
            Reply::ok(json!({"id": id, "permalink": format!("https://www.threads.com/@studio/post/{id}")}))
        }
    });
    s.on("GET", &format!("{V}/me"), |_| {
        Reply::ok(json!({"id": "4242", "username": "studio", "name": "Studio", "threads_profile_picture_url": "https://cdn/t.jpg"}))
    });
    s.on("POST", "/oauth/access_token", |r| {
        let f = r.form();
        assert_eq!((f["grant_type"].as_str(), f["client_id"].as_str()), ("authorization_code", "th-app"));
        Reply::ok(json!({"access_token": "short-th", "user_id": 4242}))
    });
    s.on("GET", "/access_token", |r| {
        assert_eq!(
            (r.query["grant_type"].as_str(), r.query["client_secret"].as_str()),
            ("th_exchange_token", "th-secret")
        );
        Reply::ok(json!({"access_token": "long-th", "token_type": "bearer", "expires_in": 5_183_944}))
    });
    s.on("GET", "/refresh_access_token", |r| {
        assert_eq!(r.query["grant_type"], "th_refresh_token");
        Reply::ok(json!({"access_token": format!("{}+", r.query["access_token"]), "token_type": "bearer", "expires_in": 5_184_000}))
    });
    let n = Arc::new(Mutex::new(0));
    s.on("POST", &format!("{V}/{{}}/threads"), move |_| {
        let mut n = n.lock().unwrap();
        *n += 1;
        Reply::ok(json!({"id": format!("t{n}")}))
    });
    let p = Arc::new(Mutex::new(0));
    s.on("POST", &format!("{V}/{{}}/threads_publish"), move |_| {
        let mut p = p.lock().unwrap();
        *p += 1;
        Reply::ok(json!({"id": format!("P{p}")}))
    });
    s
}

fn connector(s: &Standin) -> Threads {
    Threads::new(&s.base, &s.base)
}

fn keys() -> AppKeys {
    AppKeys { client_id: "th-app".into(), client_secret: "th-secret".into() }
}

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

fn file(dir: &std::path::Path, name: &str, kind: MediaKind) -> MediaFile {
    let path = dir.join(name);
    std::fs::write(&path, b"x").unwrap();
    MediaFile {
        id: format!("med_{name}"),
        name: name.into(),
        kind,
        mime: if kind == MediaKind::Video { "video/mp4".into() } else { "image/jpeg".into() },
        size: 1,
        width: None,
        height: None,
        duration_ms: None,
        alt: None,
        path: Some(path),
    }
}

/// The public address the test links are made under.
const LINKS: &str = "https://sendcast.example";

/// Whether `url` is a signed public link to `f`.
fn is_link_to(url: &str, f: &MediaFile) -> bool {
    let ext = crate::links::extension(&f.mime);
    url.starts_with(&format!("{LINKS}/public/media/")) && url.ends_with(&format!("/{}.{ext}", f.id))
}

fn cx(parts: Vec<Part>, options: Value) -> PublishCx {
    PublishCx {
        links: crate::links::MediaLinks::for_tests(LINKS),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "4242".into(),
            name: "Studio".into(),
            handle: Some("studio".into()),
            settings: json!({}),
        },
        secret: json!({"access_token": "long-th", "user_id": "4242"}),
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

fn creates(s: &Standin) -> Vec<std::collections::HashMap<String, String>> {
    s.calls("POST", &format!("{V}/4242/threads")).iter().map(|r| r.form()).collect()
}

// ---------------------------------------------------------------------------------------------
// Login and renewal

#[tokio::test]
async fn login_exchanges_for_a_long_lived_token() {
    let s = threads().await;
    let c = connector(&s);
    let url = c.authorize_url(&keys(), "https://me/connect/threads/callback", "st", "ch").unwrap();
    assert!(url.starts_with(&format!("{}/oauth/authorize?", s.base)), "{url}");
    assert!(url.contains("scope=threads_basic%2Cthreads_content_publish%2Cthreads_manage_replies"), "{url}");
    let a = c.complete_login(&http_client(), &keys(), "https://me/cb", "code", "v").await.unwrap().remove(0);
    assert_eq!((a.external_id.as_str(), a.handle.as_deref()), ("4242", Some("studio")));
    assert_eq!(a.secret, json!({"access_token": "long-th", "user_id": "4242"}));
    assert!(a.has_refresh);
    assert_eq!(a.expires_in, Some(5_183_944 - meta::RENEW_EARLY_SECS));
    assert!(c.descriptor().app_family.is_none(), "Threads has its own app id and secret");
}

#[tokio::test]
async fn threads_access_is_renewed_when_50_days_old() {
    let s = threads().await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    crate::core::accounts::save_app_keys(&app, "threads", "th-app", "th-secret").unwrap();
    let new = connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap();
    let acc = crate::core::accounts::save_new(&app, "threads", new).unwrap()[0].id.clone();
    let sched = crate::scheduler::Scheduler::new(app.clone());
    crate::testing::manual_clock(&app).advance(49 * 86_400);
    sched.clone().dispatch().await.unwrap();
    assert!(s.calls("GET", "/refresh_access_token").is_empty(), "49 days: not yet");
    crate::testing::manual_clock(&app).advance(86_400);
    sched.clone().dispatch().await.unwrap();
    assert_eq!(s.calls("GET", "/refresh_access_token").len(), 1, "renewed at 50 days without the person");
    assert_eq!(crate::core::accounts::secret(&app, &acc).unwrap()["access_token"], "long-th+");
    // The renewed token is renewed again about 50 days later.
    crate::testing::manual_clock(&app).advance(50 * 86_400);
    sched.clone().dispatch().await.unwrap();
    assert_eq!(s.calls("GET", "/refresh_access_token")[1].query["access_token"], "long-th+");
}

#[tokio::test]
async fn a_refused_renewal_asks_for_reconnecting() {
    let s = threads().await;
    s.on("GET", "/refresh_access_token", |_| {
        Reply::json(400, json!({"error": {"message": "Error validating access token: Session has expired", "type": "OAuthException", "code": 190}}))
    });
    let e = connector(&s).refresh(&http_client(), None, &json!({"access_token": "old"})).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("Session has expired"));
}

// ---------------------------------------------------------------------------------------------
// Publishing

#[tokio::test]
async fn text_post_with_reply_control() {
    let s = threads().await;
    let c = connector(&s);
    let mut cx = cx(vec![text("Hello Threads")], json!({"reply_control": "accounts_you_follow"}));
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published { id: "P1".into(), url: Some("https://www.threads.com/@studio/post/P1".into()) }
    );
    let f = &creates(&s)[0];
    assert_eq!((f["media_type"].as_str(), f["text"].as_str()), ("TEXT", "Hello Threads"));
    assert_eq!(f["reply_control"], "accounts_you_follow");
    let publish = &s.calls("POST", &format!("{V}/4242/threads_publish"))[0];
    assert_eq!(publish.form()["creation_id"], "t1");
    assert_eq!(publish.headers["authorization"], "Bearer long-th");
}

#[tokio::test]
async fn image_and_carousel_are_fetched_from_public_links() {
    let s = threads().await;
    let dir = tempfile::tempdir().unwrap();
    let c = connector(&s);
    let mut one = file(dir.path(), "a.jpg", MediaKind::Image);
    one.alt = Some("A view".into());
    let mut cx1 = cx(vec![Part { text: "One".into(), media: vec![one.clone()] }], json!({}));
    c.publish(&mut cx1).await.unwrap();
    let f = &creates(&s)[0];
    assert_eq!(f["media_type"], "IMAGE");
    assert!(is_link_to(&f["image_url"], &one), "{}", f["image_url"]);
    assert_eq!(f["alt_text"], "A view");
    s.clear_log();
    let media = vec![
        file(dir.path(), "b.jpg", MediaKind::Image),
        file(dir.path(), "c.png", MediaKind::Image),
        file(dir.path(), "d.mp4", MediaKind::Video),
    ];
    let video = media[2].clone();
    let mut cx2 = cx(vec![Part { text: "Three".into(), media }], json!({}));
    c.publish(&mut cx2).await.unwrap();
    let f = creates(&s);
    assert_eq!(f.len(), 4);
    assert!(f[..3].iter().all(|x| x["is_carousel_item"] == "true"));
    assert_eq!(f[2]["media_type"], "VIDEO");
    assert!(is_link_to(&f[2]["video_url"], &video), "{}", f[2]["video_url"]);
    assert_eq!((f[3]["media_type"].as_str(), f[3]["children"].as_str()), ("CAROUSEL", "t2,t3,t4"));
    assert_eq!(f[3]["text"], "Three");
}

#[test]
fn images_and_video_are_fetched_from_public_links() {
    // The core refuses such media unless SENDCAST_PUBLIC_URL is https (`public_address_needed`).
    let d = Threads::default().descriptor();
    assert_eq!(d.media.public_links, vec![MediaKind::Image, MediaKind::Video]);
    assert!(d.account_settings.is_empty(), "no media address setting any more");
}

#[tokio::test]
async fn three_part_thread_is_a_reply_chain() {
    let s = threads().await;
    let c = connector(&s);
    let mut cx = cx(vec![text("one"), text("two"), text("three")], json!({"reply_control": "everyone"}));
    let out = c.publish(&mut cx).await.unwrap();
    assert!(matches!(out, Outcome::Published { ref id, .. } if id == "P1"));
    let f = creates(&s);
    assert_eq!(f.iter().map(|x| x["text"].as_str()).collect::<Vec<_>>(), ["one", "two", "three"]);
    assert!(!f[0].contains_key("reply_to_id"));
    assert_eq!(f[1]["reply_to_id"], "P1");
    assert_eq!(f[2]["reply_to_id"], "P2");
    assert!(f.iter().all(|x| x["reply_control"] == "everyone"));
}

#[tokio::test]
async fn a_stop_midway_makes_the_target_partial_and_a_retry_continues() {
    let s = threads().await;
    s.on_seq(
        "POST",
        &format!("{V}/{{}}/threads_publish"),
        vec![
            Reply::ok(json!({"id": "P1"})),
            Reply::json(400, json!({"error": {"message": "The user is not allowed to reply", "code": 10}})),
            Reply::ok(json!({"id": "P2"})),
            Reply::ok(json!({"id": "P3"})),
        ],
    );
    let c = connector(&s);
    let mut cx = cx(vec![text("one"), text("two"), text("three")], json!({}));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert!(e.message.starts_with("part 2 of 3:"), "{}", e.message);
    assert!(c.published_partly(&cx.progress));
    assert!(!c.nothing_sent(&cx.progress));
    let out = c.publish(&mut cx).await.unwrap();
    assert!(matches!(out, Outcome::Published { ref id, .. } if id == "P1"));
    let f = creates(&s);
    assert_eq!(f.len(), 3, "the second part's container is reused on retry");
    assert_eq!(f[2]["reply_to_id"], "P2");
    let published: Vec<String> = s
        .calls("POST", &format!("{V}/4242/threads_publish"))
        .iter()
        .map(|r| r.form()["creation_id"].clone())
        .collect();
    assert_eq!(published, ["t1", "t2", "t2", "t3"]);
}

#[tokio::test]
async fn a_scheduled_three_part_thread_stopped_midway_is_partial() {
    let s = threads().await;
    s.on_seq(
        "POST",
        &format!("{V}/{{}}/threads_publish"),
        vec![
            Reply::ok(json!({"id": "P1"})),
            Reply::json(400, json!({"error": {"message": "Invalid parameter", "code": 100}})),
        ],
    );
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    crate::core::accounts::save_app_keys(&app, "threads", "th-app", "th-secret").unwrap();
    let mut new =
        connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap();
    new[0].settings = json!({});
    let acc = crate::core::accounts::save_new(&app, "threads", new).unwrap()[0].id.clone();
    let input = crate::core::posts::PostInput {
        accounts: vec![acc.clone()],
        targets: vec![crate::core::posts::TargetInput {
            account: acc.clone(),
            parts: Some(
                ["one", "two", "three"]
                    .iter()
                    .map(|t| crate::core::validation::PartInput { text: t.to_string(), media: vec![] })
                    .collect(),
            ),
            options: None,
            comment: None,
        }],
        ..Default::default()
    };
    let at = app.now() + 60;
    let post =
        crate::core::posts::save(&app, None, &input, crate::core::posts::Mode::Schedule(at)).await.unwrap();
    crate::testing::manual_clock(&app).advance(61);
    let sched = crate::scheduler::Scheduler::new(app.clone());
    for t in sched.clone().dispatch().await.unwrap() {
        t.await.unwrap();
    }
    let state: String = app
        .store
        .read(|c| {
            Ok(c.query_row("SELECT state FROM targets WHERE post_id = ?1", [&post.post.id], |r| r.get(0))?)
        })
        .unwrap();
    assert_eq!(state, "partial");
}

#[tokio::test]
async fn a_container_threads_cannot_process_fails_with_its_reason() {
    let s = threads().await;
    s.on("GET", &format!("{V}/t1"), |_| {
        Reply::ok(json!({"status": "ERROR", "error_message": "FAILED_PROCESSING_VIDEO"}))
    });
    let dir = tempfile::tempdir().unwrap();
    let c = connector(&s);
    let mut cx = cx(
        vec![Part { text: "v".into(), media: vec![file(dir.path(), "v.mp4", MediaKind::Video)] }],
        json!({}),
    );
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("FAILED_PROCESSING_VIDEO"));
    assert!(s.calls("POST", &format!("{V}/4242/threads_publish")).is_empty());
}

#[tokio::test]
async fn a_container_still_processing_is_polled_before_publishing() {
    let s = threads().await;
    s.on_seq(
        "GET",
        &format!("{V}/t1"),
        vec![Reply::ok(json!({"status": "IN_PROGRESS"})), Reply::ok(json!({"status": "FINISHED"}))],
    );
    let dir = tempfile::tempdir().unwrap();
    let c = connector(&s);
    let mut cx = cx(
        vec![Part { text: "v".into(), media: vec![file(dir.path(), "v.mp4", MediaKind::Video)] }],
        json!({}),
    );
    assert_eq!(c.publish(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 30 });
    assert!(c.nothing_sent(&cx.progress));
    assert!(matches!(c.poll(&mut cx).await.unwrap(), Outcome::Published { .. }));
    assert_eq!(creates(&s).len(), 1);
}

#[tokio::test]
async fn a_lost_publish_answer_is_not_retried_blindly() {
    let s = threads().await;
    s.on("POST", &format!("{V}/{{}}/threads_publish"), |_| Reply::json(502, Value::Null));
    let c = connector(&s);
    let mut cx = cx(vec![text("one")], json!({}));
    assert_eq!(c.publish(&mut cx).await.unwrap_err().class, ErrorClass::Unknown);
    assert!(!c.nothing_sent(&cx.progress));
    assert_eq!(c.publish(&mut cx).await.unwrap_err().class, ErrorClass::Unknown);
    assert_eq!(s.calls("POST", &format!("{V}/4242/threads_publish")).len(), 1);
}

#[test]
fn emojis_count_as_their_utf8_bytes() {
    assert_eq!(threads_length("hello"), 5);
    assert_eq!(threads_length("héllo"), 5);
    assert_eq!(threads_length("hi 👋"), 3 + 4);
    let c = Threads::default();
    let acc = AccountView {
        id: "a".into(),
        external_id: "1".into(),
        name: "n".into(),
        handle: None,
        settings: json!({}),
    };
    assert_eq!(c.count(&"😀".repeat(126), &acc), Count { length: 504, limit: 500 });
}
