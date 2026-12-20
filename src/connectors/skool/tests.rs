//! Skool against a stand-in serving api2.skool.com and the file storage address.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::core::accounts::{self, Health};
use crate::core::posts::{self, Mode, PostInput, State, TargetInput};
use crate::core::validation::{Candidate, PartInput, validate_targets};
use crate::media::MediaKind;
use crate::testing::{Reply, Standin};

const TOKEN: &str = "tok-SECRET-1234";
const CLIENT: &str = "cid-SECRET-5678";

async fn skool() -> Standin {
    let s = Standin::start().await;
    s.on("GET", "/self", |r| {
        let cookie = r.headers.get("cookie").cloned().unwrap_or_default();
        if cookie == format!("auth_token={TOKEN}; client_id={CLIENT}") {
            Reply::ok(json!({
                "id": "u-42", "name": "danylo-vorvul", "first_name": "Danylo", "last_name": "Vorvul",
                "metadata": {"picture_profile": "https://assets.skool.com/p.jpg"},
            }))
        } else {
            Reply::json(401, json!({"error": "unauthorized"}))
        }
    });
    s.on("GET", "/users/u-42/groups", |r| {
        assert_eq!(r.headers["cookie"], format!("auth_token={TOKEN}; client_id={CLIENT}"));
        Reply::ok(json!({"groups": [
            {"id": "g-7", "name": "makers", "metadata": {"display_name": "Makers"}},
            {"id": 9, "name": "readers", "metadata": {"display_name": "Readers"}},
        ]}))
    });
    s.on("GET", "/groups/{}", |r| {
        let labels = if r.path.ends_with("/g-7") { "lab-3,lab-4" } else { "" };
        Reply::ok(json!({"id": "g-7", "metadata": {"labels": labels}}))
    });
    s.on("GET", "/labels/{}", |r| {
        let id = r.path.rsplit('/').next().unwrap().to_string();
        let name = if id == "lab-3" { "Wins" } else { "Questions" };
        Reply::ok(json!({"id": id, "metadata": {"display_name": name}}))
    });
    let base = s.base.clone();
    let n = Arc::new(Mutex::new(0));
    s.on("POST", "/files", move |_| {
        let mut n = n.lock().unwrap();
        *n += 1;
        Reply::ok(json!({
            "file": {"id": format!("f{n}")},
            "write_url": format!("{base}/storage/f{n}?sig=abc"),
            "content_type": "image/jpeg",
            "acl": "public-read",
        }))
    });
    s.on("PUT", "/storage/{}", |_| Reply::json(200, Value::Null));
    s.on("POST", "/posts", |_| Reply::ok(json!({"id": "p-1", "name": "hello-world-1234"})));
    s
}

fn connector(s: &Standin) -> Skool {
    Skool::new(&s.base, "https://www.skool.com")
}

fn fields() -> Value {
    json!({"auth_token": TOKEN, "client_id": CLIENT})
}

struct Sink(Arc<Mutex<Vec<Value>>>);
impl ProgressSink for Sink {
    fn save(&self, p: &Value) -> Result<(), ConnectorError> {
        self.0.lock().unwrap().push(p.clone());
        Ok(())
    }
}

fn cx(part: Part, options: Value) -> (PublishCx, Arc<Mutex<Vec<Value>>>) {
    let saved = Arc::new(Mutex::new(vec![]));
    let cx = PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "u-42".into(),
            name: "Danylo Vorvul".into(),
            handle: Some("danylo-vorvul".into()),
            settings: json!({}),
        },
        secret: fields(),
        app: None,
        content: TargetContent {
            target_id: "tgt_1".into(),
            parts: vec![part],
            options,
            publish_at: None,
            utc_offset_secs: 0,
        },
        progress: json!({}),
        sink: Arc::new(Sink(saved.clone())),
    };
    (cx, saved)
}

fn opts() -> Value {
    json!({"title": "Hello world", "group": "g-7", "category": "lab-3"})
}

fn text(t: &str) -> Part {
    Part { text: t.into(), media: vec![] }
}

fn image(dir: &std::path::Path, name: &str, size: usize) -> MediaFile {
    let path = dir.join(name);
    std::fs::write(&path, vec![7u8; size]).unwrap();
    MediaFile {
        id: format!("med_{name}"),
        name: name.into(),
        kind: MediaKind::Image,
        mime: "image/jpeg".into(),
        size: size as u64,
        width: None,
        height: None,
        duration_ms: None,
        alt: None,
        path: Some(path),
    }
}

fn no_secret_in(s: &str) {
    assert!(!s.contains(TOKEN) && !s.contains(CLIENT), "a cookie value leaked: {s}");
}

// ---------------------------------------------------------------------------------------------
// Connecting

#[tokio::test]
async fn cookie_values_are_checked_with_skool_and_kept_only_in_the_secret() {
    let s = skool().await;
    let a = connector(&s).connect_credentials(&http_client(), &fields()).await.unwrap();
    let a = &a[0];
    assert_eq!((a.external_id.as_str(), a.name.as_str()), ("u-42", "Danylo Vorvul"));
    assert_eq!(a.handle.as_deref(), Some("danylo-vorvul"));
    assert_eq!(a.picture.as_deref(), Some("https://assets.skool.com/p.jpg"));
    assert_eq!(a.secret, fields());
    no_secret_in(&a.settings.to_string());
    assert_eq!(s.calls("GET", "/self").len(), 1);
}

#[tokio::test]
async fn missing_cookie_value_is_named_and_nothing_is_sent() {
    let s = skool().await;
    let c = connector(&s);
    let e = c.connect_credentials(&http_client(), &json!({"auth_token": TOKEN})).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("client_id"), "{}", e.message);
    no_secret_in(&e.to_string());
    let e = c
        .connect_credentials(&http_client(), &json!({"auth_token": " ", "client_id": CLIENT}))
        .await
        .unwrap_err();
    assert!(e.message.contains("auth_token"), "{}", e.message);
    assert!(s.requests().is_empty(), "no request without both values");
}

#[tokio::test]
async fn refused_cookie_at_connect_is_a_credentials_error() {
    let s = skool().await;
    let e = connector(&s)
        .connect_credentials(&http_client(), &json!({"auth_token": "old", "client_id": CLIENT}))
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.hint.unwrap().contains("fresh"));
    no_secret_in(&e.message);
}

#[tokio::test]
async fn check_reads_the_account_with_the_stored_cookie() {
    let s = skool().await;
    let c = connector(&s);
    let view = AccountView {
        id: "a".into(),
        external_id: "u-42".into(),
        name: "D".into(),
        handle: None,
        settings: json!({}),
    };
    c.check(&http_client(), &view, &fields()).await.unwrap();
    s.on("GET", "/self", |_| Reply::json(403, json!({"error": "forbidden"})));
    assert_eq!(c.check(&http_client(), &view, &fields()).await.unwrap_err().class, ErrorClass::Credentials);
}

// ---------------------------------------------------------------------------------------------
// Publishing

#[tokio::test]
async fn post_with_title_text_and_images_goes_to_the_group_and_category() {
    let s = skool().await;
    let dir = tempfile::tempdir().unwrap();
    let part = Part {
        text: "Body text".into(),
        media: vec![image(dir.path(), "a.jpg", 3000), image(dir.path(), "b.jpg", 500)],
    };
    let (mut cx, saved) = cx(part, opts());
    let c = connector(&s);
    assert!(c.nothing_sent(&cx.progress));
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "p-1".into(),
            url: Some("https://www.skool.com/g-7/hello-world-1234".into())
        }
    );
    let files: Vec<Value> = s.calls("POST", "/files").iter().map(|r| r.json()).collect();
    assert_eq!(files[0]["file_name"], "a.jpg");
    assert_eq!(files[0]["content_length"], 3000);
    assert_eq!(files[0]["owner_id"], "u-42");
    let puts = s.calls("PUT", "/storage/{}");
    assert_eq!(puts.len(), 2);
    assert_eq!(puts[0].body_len, 3000);
    assert_eq!(puts[0].headers["x-amz-acl"], "public-read");
    assert!(!puts[0].headers.contains_key("cookie"), "the cookie never goes to the storage address");
    let post = &s.calls("POST", "/posts")[0];
    assert_eq!(post.query["follow"], "true");
    assert_eq!(post.headers["cookie"], format!("auth_token={TOKEN}; client_id={CLIENT}"));
    let body = post.json();
    assert_eq!(body["post_type"], "generic");
    assert_eq!(body["group_id"], "g-7");
    assert_eq!(body["metadata"]["title"], "Hello world");
    assert_eq!(body["metadata"]["content"], "Body text");
    assert_eq!(body["metadata"]["attachments"], "f1,f2");
    assert_eq!(body["metadata"]["labels"], "lab-3");
    // Progress after each file record, each upload, before and after the post; no cookie in it.
    let saved = saved.lock().unwrap().clone();
    assert_eq!(saved.len(), 6);
    for p in saved.iter() {
        no_secret_in(&p.to_string());
    }
    assert!(!c.nothing_sent(&cx.progress));
    // Called again, nothing new is sent.
    c.publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/posts").len(), 1);
}

#[tokio::test]
async fn without_a_category_the_group_default_is_used() {
    let s = skool().await;
    let (mut cx, _) = cx(text("Hi"), json!({"title": "T", "group": "g-7"}));
    connector(&s).publish(&mut cx).await.unwrap();
    let body = s.calls("POST", "/posts")[0].json();
    assert!(body["metadata"].get("labels").is_none());
    assert_eq!(body["metadata"]["attachments"], "");
}

#[tokio::test]
async fn an_interrupted_upload_continues_without_repeating_finished_files() {
    let s = skool().await;
    s.on_seq(
        "PUT",
        "/storage/{}",
        vec![Reply::json(200, Value::Null), Reply::json(503, json!({})), Reply::json(200, Value::Null)],
    );
    let dir = tempfile::tempdir().unwrap();
    let part = Part {
        text: "Body".into(),
        media: vec![image(dir.path(), "a.jpg", 10), image(dir.path(), "b.jpg", 10)],
    };
    let (mut cx, _) = cx(part, opts());
    let c = connector(&s);
    assert_eq!(c.publish(&mut cx).await.unwrap_err().class, ErrorClass::Temporary);
    assert!(c.nothing_sent(&cx.progress), "files are not public");
    c.publish(&mut cx).await.unwrap();
    // a.jpg once; b.jpg got a fresh file record after its upload failed.
    assert_eq!(s.calls("POST", "/files").len(), 3);
    assert_eq!(s.calls("POST", "/posts")[0].json()["metadata"]["attachments"], "f1,f3");
}

#[tokio::test]
async fn cookie_expired_while_publishing_is_a_credentials_error() {
    let s = skool().await;
    s.on("POST", "/posts", |_| Reply::json(401, json!({"error": "session expired"})));
    let (mut cx, _) = cx(text("Hi"), opts());
    let c = connector(&s);
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("session expired"), "Skool's own message: {}", e.message);
    assert!(e.hint.as_ref().unwrap().contains("fresh auth_token and client_id"));
    no_secret_in(&e.to_string());
    assert!(c.nothing_sent(&cx.progress), "a refused post may be sent again");
}

#[tokio::test]
async fn cookie_expired_marks_the_account_for_reconnecting() {
    let s = skool().await;
    s.on("POST", "/posts", |_| Reply::json(401, json!({"error": "unauthorized"})));
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    let new = connector(&s).connect_credentials(&http_client(), &fields()).await.unwrap();
    let acc = accounts::save_new(&app, "skool", new).unwrap()[0].id.clone();
    let input = PostInput {
        text: "Hello".into(),
        targets: vec![TargetInput {
            account: acc.clone(),
            parts: None,
            options: Some(opts()),
            comment: None,
        }],
        ..Default::default()
    };
    let post = posts::save(&app, None, &input, Mode::Now).await.unwrap().post.id;
    crate::scheduler::Scheduler::new(app.clone()).step().await;
    let t = posts::get(&app, &post).unwrap().targets.remove(0);
    assert_eq!(t.state, State::NeedsAttention, "{:?}", t.reason);
    no_secret_in(t.reason.as_deref().unwrap_or_default());
    assert_eq!(accounts::get(&app, &acc).unwrap().state, Health::ReconnectRequired);
}

#[tokio::test]
async fn category_closed_to_members_is_an_invalid_error_that_says_so() {
    let s = skool().await;
    s.on("POST", "/posts", |_| Reply::json(403, json!({"error": "must be admin or level 3 to post here"})));
    let (mut cx, _) = cx(text("Hi"), opts());
    let e = connector(&s).publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("members cannot post in this category"), "{}", e.message);
    assert!(e.message.contains("must be admin or level 3"), "Skool's own words: {}", e.message);
    s.on("POST", "/posts", |_| Reply::json(400, json!({"error": "cannot post to this label"})));
    let e = connector(&s).publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.hint.unwrap().contains("another category"));
}

#[tokio::test]
async fn a_lost_answer_to_the_post_is_unknown_and_not_sent_again_blindly() {
    let s = skool().await;
    let c = connector(&s);
    assert!(!c.nothing_sent(&json!({"posting": true})));
    assert!(c.nothing_sent(&json!({"files": {"med_a": {"id": "f1", "uploaded": true}}})));
    // A dead address after the request was sent: the connection is refused, so nothing arrived.
    let dead = Skool::new("http://127.0.0.1:9", "https://www.skool.com");
    let (mut cx, _) = cx(text("Hi"), opts());
    assert_eq!(dead.publish(&mut cx).await.unwrap_err().class, ErrorClass::Temporary);
}

// ---------------------------------------------------------------------------------------------
// Validation

async fn report(s: &Standin, options: Value) -> crate::core::validation::TargetReport {
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(s))]).await;
    let new = connector(s).connect_credentials(&http_client(), &fields()).await.unwrap();
    let acc = accounts::save_new(&app, "skool", new).unwrap()[0].id.clone();
    let shared = PartInput { text: "Body".into(), media: vec![] };
    let c = Candidate { account_id: acc, target_id: None, own: None, options };
    validate_targets(&app, &shared, &[c], None).await.remove(0)
}

#[tokio::test]
async fn title_and_group_are_required() {
    let s = skool().await;
    let r = report(&s, json!({"group": "g-7"})).await;
    let p = r.problems.iter().find(|p| p.code == "missing_option").expect("missing title");
    assert!(p.path.as_deref().unwrap().ends_with("options.title"), "{:?}", p.path);
    let r = report(&s, json!({"title": "T"})).await;
    assert!(r.problems.iter().any(|p| p.path.as_deref().is_some_and(|x| x.ends_with("options.group"))));
    let r = report(&s, json!({"title": "T", "group": "g-7", "category": "lab-3"})).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
}

#[tokio::test]
async fn groups_and_the_chosen_groups_categories_are_listed() {
    let s = skool().await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    let new = connector(&s).connect_credentials(&http_client(), &fields()).await.unwrap();
    let acc = accounts::save_new(&app, "skool", new).unwrap()[0].id.clone();
    let groups = accounts::option_values(&app, &acc, "group", &json!({})).await.unwrap();
    assert_eq!(groups, [Choice::new("g-7", "Makers"), Choice::new("9", "Readers")]);
    let cats = accounts::option_values(&app, &acc, "category", &json!({"group": "g-7"})).await.unwrap();
    assert_eq!(cats, [Choice::new("lab-3", "Wins"), Choice::new("lab-4", "Questions")]);
    let e = accounts::option_values(&app, &acc, "category", &json!({})).await.unwrap_err();
    assert!(format!("{e:?}").contains("Choose the group first"), "{e:?}");
}

#[tokio::test]
async fn a_group_or_category_the_account_lacks_is_refused_with_the_valid_values() {
    let s = skool().await;
    let r = report(&s, json!({"title": "T", "group": "g-0"})).await;
    let p = r.problems.iter().find(|p| p.code == "option_not_allowed").expect("unknown group");
    assert!(p.hint.as_deref().unwrap().contains("g-7 (Makers)"), "{:?}", p.hint);
    let r = report(&s, json!({"title": "T", "group": "g-7", "category": "lab-9"})).await;
    let p = r.problems.iter().find(|p| p.code == "option_not_allowed").expect("unknown category");
    assert!(p.path.as_deref().unwrap().ends_with("options.category"), "{:?}", p.path);
}

#[test]
fn declaration_is_complete() {
    let d = Skool::default().descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert_eq!(d.media.max_documents, 0);
    assert!(d.before_you_start.iter().any(|b| b.contains("no public API")));
    assert!(d.before_you_start.iter().any(|b| b.contains("terms")));
}
