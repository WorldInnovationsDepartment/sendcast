//! Reddit against a stand-in serving www.reddit.com (login), oauth.reddit.com and the image storage.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::media::MediaKind;
use crate::testing::{Reply, Standin};

async fn reddit() -> Standin {
    let s = Standin::start().await;
    s.on("POST", "/api/v1/access_token", |r| {
        let form = r.form();
        if form.get("grant_type").map(String::as_str) == Some("refresh_token") {
            return Reply::ok(json!({"access_token": "rd-at-2", "token_type": "bearer", "expires_in": 86400, "scope": SCOPES}));
        }
        Reply::ok(json!({"access_token": "rd-at", "refresh_token": "rd-rt", "token_type": "bearer", "expires_in": 86400, "scope": SCOPES}))
    });
    s.on("GET", "/api/v1/me", |r| {
        if r.headers.get("authorization").map(String::as_str) == Some("Bearer expired") {
            return Reply::json(401, json!({"message": "Unauthorized", "error": 401}));
        }
        Reply::ok(json!({"id": "abc12", "name": "ada_lovelace", "icon_img": "https://styles.redditmedia.com/i.png?width=256&s=x"}))
    });
    s.on("GET", "/subreddits/mine/subscriber", |r| {
        if r.query.contains_key("after") {
            return Reply::ok(json!({"data": {"after": null, "children": [{"data": {"display_name": "pics", "title": "Pictures"}}]}}));
        }
        Reply::ok(json!({"data": {"after": "t5_x", "children": [
            {"data": {"display_name": "rust", "title": "The Rust Programming Language"}},
            {"data": {"display_name": "AskHistorians", "title": ""}}
        ]}}))
    });
    s.on("GET", "/subreddits/mine/moderator", |_| {
        Reply::ok(json!({"data": {"after": null, "children": [
            {"data": {"display_name": "rust", "title": "dup"}},
            {"data": {"display_name": "my_sub", "title": "Mine"}}
        ]}}))
    });
    s.on("GET", "/r/{}/api/link_flair_v2", |r| {
        if r.path.contains("/r/AskHistorians/") {
            return Reply::ok(json!([
                {"id": "f-1", "text": "Europe", "text_editable": false},
                {"id": "f-2", "text": "Asia", "text_editable": false}
            ]));
        }
        Reply::json(403, json!({"message": "Forbidden", "error": 403}))
    });
    s.on("GET", "/api/v1/{}/post_requirements", |r| {
        Reply::ok(json!({"is_flair_required": r.path.contains("AskHistorians")}))
    });
    s.on("POST", "/api/submit", |r| {
        let kind = r.form().get("kind").cloned().unwrap_or_default();
        if kind == "image" {
            return Reply::ok(json!({"json": {"errors": [], "data": {"websocket_url": "wss://ws.example/x", "user_submitted_page": "https://www.reddit.com/user/ada_lovelace/submitted/"}}}));
        }
        Reply::ok(json!({"json": {"errors": [], "data": {"url": "https://www.reddit.com/r/rust/comments/1x2y3z/hello/", "id": "1x2y3z", "name": "t3_1x2y3z"}}}))
    });
    s.on("POST", "/api/media/asset.json", |r| {
        let host = r.headers["host"].clone();
        Reply::ok(json!({
            "args": {"action": format!("http://{host}/storage"), "fields": [
                {"name": "key", "value": "rte_images/abc/cat.png"},
                {"name": "policy", "value": "p0l1cy"}
            ]},
            "asset": {"asset_id": "abc"}
        }))
    });
    s.on("POST", "/storage", |r| {
        let host = r.headers["host"].clone();
        Reply::bytes(
            201,
            "application/xml",
            format!("<PostResponse><Location>http://{host}/storage/rte_images%2Fabc%2Fcat.png</Location></PostResponse>").into_bytes(),
        )
    });
    s
}

fn connector(s: &Standin) -> Reddit {
    Reddit::new(&s.base, &s.base)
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

fn account() -> AccountView {
    AccountView {
        id: "acc_1".into(),
        external_id: "abc12".into(),
        name: "u/ada_lovelace".into(),
        handle: Some("ada_lovelace".into()),
        settings: json!({}),
    }
}

fn image(dir: &std::path::Path) -> MediaFile {
    let path = dir.join("cat.png");
    std::fs::write(&path, vec![9u8; 4000]).unwrap();
    MediaFile {
        id: "med_1".into(),
        name: "cat.png".into(),
        kind: MediaKind::Image,
        mime: "image/png".into(),
        size: 4000,
        width: Some(800),
        height: Some(600),
        duration_ms: None,
        alt: None,
        path: Some(path),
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
        secret: json!({"access_token": "rd-at", "refresh_token": "rd-rt"}),
        app: None,
        content,
        progress: json!({}),
        sink,
    }
}

#[test]
fn declaration_marks_subreddit_and_flair_as_platform_values() {
    let d = Reddit::default().descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert_eq!(
        d.choice_options(),
        vec![
            ("flair".to_string(), "flairs".to_string()),
            ("subreddit".to_string(), "subreddits".to_string())
        ]
    );
    assert!(d.choices_open("subreddit"), "any subreddit may be typed, the account's own are suggested");
    assert!(!d.choices_open("flair"), "a flair must be one of the subreddit's");
}

#[tokio::test]
async fn login_asks_for_permanent_access_and_saves_the_user() {
    let s = reddit().await;
    let c = connector(&s);
    let url = c.authorize_url(&keys(), "https://me.example/connect/reddit/callback", "st", "ch").unwrap();
    assert!(url.starts_with(&format!("{}/api/v1/authorize?", s.base)), "{url}");
    assert!(
        url.contains("duration=permanent") && url.contains("scope=identity+submit+read+flair+mysubreddits"),
        "{url}"
    );
    let a = &c.complete_login(&http_client(), &keys(), "https://me/cb", "code-1", "v").await.unwrap()[0];
    assert_eq!(
        (a.external_id.as_str(), a.name.as_str(), a.handle.as_deref()),
        ("abc12", "u/ada_lovelace", Some("ada_lovelace"))
    );
    assert_eq!(a.picture.as_deref(), Some("https://styles.redditmedia.com/i.png"));
    assert!(a.has_refresh);
    assert_eq!(a.secret, json!({"access_token": "rd-at", "refresh_token": "rd-rt"}));
    let req = &s.calls("POST", "/api/v1/access_token")[0];
    // HTTP Basic with the app keys, and a descriptive User-Agent.
    assert!(req.headers["authorization"].starts_with("Basic "));
    assert!(req.headers["user-agent"].starts_with("server:sendcast:"));
    assert_eq!(req.form()["grant_type"], "authorization_code");
}

#[tokio::test]
async fn renewal_keeps_the_refresh_token_and_a_refusal_needs_reconnecting() {
    let s = reddit().await;
    let c = connector(&s);
    let r = c
        .refresh(&http_client(), Some(&keys()), &json!({"access_token": "old", "refresh_token": "rd-rt"}))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(r.secret, json!({"access_token": "rd-at-2", "refresh_token": "rd-rt"}));

    s.on("POST", "/api/v1/access_token", |_| Reply::json(400, json!({"error": "invalid_grant"})));
    let e = c.refresh(&http_client(), Some(&keys()), &json!({"refresh_token": "revoked"})).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("invalid_grant"), "{}", e.message);
}

#[tokio::test]
async fn subreddits_are_the_accounts_own_list() {
    let s = reddit().await;
    let c = connector(&s);
    let http = http_client();
    let acc = account();
    let secret = json!({"access_token": "rd-at"});
    let vcx = ValidateCx { http: &http, account: &acc, secret: Some(&secret) };
    let list = c.choices(&vcx, "subreddits", &json!({})).await.unwrap();
    let names: Vec<&str> = list.iter().map(|c| c.value.as_str()).collect();
    assert_eq!(names, vec!["rust", "AskHistorians", "pics", "my_sub"]);
    assert_eq!(list[0].label, "r/rust: The Rust Programming Language");
    assert_eq!(list[1].label, "r/AskHistorians");
}

#[tokio::test]
async fn choose_flair_lists_the_chosen_subreddits_flairs() {
    let s = reddit().await;
    let c = connector(&s);
    let http = http_client();
    let acc = account();
    let secret = json!({"access_token": "rd-at"});
    let vcx = ValidateCx { http: &http, account: &acc, secret: Some(&secret) };
    let flairs = c.choices(&vcx, "flairs", &json!({"subreddit": "r/AskHistorians"})).await.unwrap();
    assert_eq!(flairs, vec![Choice::new("f-1", "Europe"), Choice::new("f-2", "Asia")]);
    assert_eq!(s.calls("GET", "/r/{}/api/link_flair_v2")[0].path, "/r/AskHistorians/api/link_flair_v2");
    // A subreddit without flair, and no subreddit chosen yet: nothing to choose.
    assert!(c.choices(&vcx, "flairs", &json!({"subreddit": "rust"})).await.unwrap().is_empty());
    assert!(c.choices(&vcx, "flairs", &json!({})).await.unwrap().is_empty());
}

#[tokio::test]
async fn subreddit_requiring_flair_fails_validation_and_lists_its_flairs() {
    let s = reddit().await;
    let c = connector(&s);
    let http = http_client();
    let acc = account();
    let secret = json!({"access_token": "rd-at"});
    let vcx = ValidateCx { http: &http, account: &acc, secret: Some(&secret) };
    let p = c
        .validate(&vcx, &content("Body", vec![], json!({"subreddit": "AskHistorians", "title": "Why?"})))
        .await;
    assert_eq!(p.len(), 1, "{p:?}");
    assert_eq!(p[0].code, "flair_required");
    assert_eq!(p[0].path.as_deref(), Some("options.flair"));
    let hint = p[0].hint.clone().unwrap();
    assert!(hint.contains("f-1 (Europe)") && hint.contains("f-2 (Asia)"), "{hint}");
    // With a flair, or in a subreddit that does not require one, it passes.
    let ok = c
        .validate(
            &vcx,
            &content("", vec![], json!({"subreddit": "AskHistorians", "title": "Why?", "flair": "f-1"})),
        )
        .await;
    assert!(ok.is_empty(), "{ok:?}");
    assert!(
        c.validate(&vcx, &content("", vec![], json!({"subreddit": "rust", "title": "Hi"}))).await.is_empty()
    );
}

#[tokio::test]
async fn title_subreddit_and_link_are_checked() {
    let c = Reddit::default();
    let http = http_client();
    let acc = account();
    let vcx = ValidateCx { http: &http, account: &acc, secret: None };
    let dir = tempfile::tempdir().unwrap();
    let p = c.validate(&vcx, &content("", vec![], json!({}))).await;
    let codes: Vec<&str> = p.iter().map(|p| p.code.as_str()).collect();
    assert_eq!(codes, vec!["subreddit_required", "title_required"]);
    let p = c
        .validate(
            &vcx,
            &content(
                "",
                vec![image(dir.path())],
                json!({"subreddit": "rust", "title": "x".repeat(301), "link": "ftp://x"}),
            ),
        )
        .await;
    let codes: Vec<&str> = p.iter().map(|p| p.code.as_str()).collect();
    assert_eq!(codes, vec!["title_too_long", "link_and_image", "link_invalid"]);
}

#[test]
fn subreddit_is_normalised() {
    let c = Reddit::default();
    let mut o = json!({"subreddit": "/r/rust/"});
    c.normalise_options(&mut o, &content("", vec![], json!({})));
    assert_eq!(o["subreddit"], "rust");
}

#[tokio::test]
async fn text_post_with_flair_and_marks() {
    let s = reddit().await;
    let c = connector(&s);
    let sink = Arc::new(Sink::default());
    let mut cx = cx(
        content(
            "**Hello** world",
            vec![],
            json!({"subreddit": "rust", "title": "Hello", "flair": "f-9", "nsfw": true, "spoiler": true}),
        ),
        sink.clone(),
    );
    assert!(c.nothing_sent(&cx.progress));
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "t3_1x2y3z".into(),
            url: Some("https://www.reddit.com/r/rust/comments/1x2y3z/hello/".into())
        }
    );
    let req = &s.calls("POST", "/api/submit")[0];
    let f = req.form();
    assert_eq!(f["kind"], "self");
    assert_eq!(f["sr"], "rust");
    assert_eq!(f["title"], "Hello");
    assert_eq!(f["text"], "**Hello** world");
    assert_eq!(f["flair_id"], "f-9");
    assert_eq!((f["nsfw"].as_str(), f["spoiler"].as_str(), f["api_type"].as_str()), ("true", "true", "json"));
    assert_eq!(
        req.headers["user-agent"],
        format!("server:sendcast:{} (by /u/ada_lovelace)", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(sink.0.lock().unwrap()[0]["submitting"], true);

    // A retry publishes nothing new.
    c.publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/api/submit").len(), 1);
    assert!(!c.nothing_sent(&cx.progress));
}

#[tokio::test]
async fn link_post() {
    let s = reddit().await;
    let c = connector(&s);
    let mut cx = cx(
        content(
            "",
            vec![],
            json!({"subreddit": "rust", "title": "Release", "link": "https://blog.rust-lang.org/"}),
        ),
        Arc::new(Sink::default()),
    );
    c.publish(&mut cx).await.unwrap();
    let f = s.calls("POST", "/api/submit")[0].form();
    assert_eq!(f["kind"], "link");
    assert_eq!(f["url"], "https://blog.rust-lang.org/");
    assert!(!f.contains_key("text"));
}

#[tokio::test]
async fn image_post_is_uploaded_then_found_in_the_listing() {
    let s = reddit().await;
    let since = now();
    s.on_seq(
        "GET",
        "/user/{}/submitted",
        vec![
            Reply::ok(json!({"data": {"children": []}})),
            Reply::ok(json!({"data": {"children": [
                {"data": {"subreddit": "pics", "title": "My cat", "created_utc": (since - 3600) as f64, "name": "t3_old", "permalink": "/r/pics/comments/old/"}},
                {"data": {"subreddit": "pics", "title": "My cat", "created_utc": since as f64, "name": "t3_new", "permalink": "/r/pics/comments/new/my_cat/"}}
            ]}})),
        ],
    );
    let c = connector(&s);
    let dir = tempfile::tempdir().unwrap();
    let mut cx = cx(
        content("", vec![image(dir.path())], json!({"subreddit": "pics", "title": "My cat"})),
        Arc::new(Sink::default()),
    );
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(out, Outcome::Processing { poll_after_secs: 10 });
    // The lease, then the storage form with Reddit's fields and the file, then the submit.
    let lease = s.calls("POST", "/api/media/asset.json")[0].form();
    assert_eq!((lease["filepath"].as_str(), lease["mimetype"].as_str()), ("cat.png", "image/png"));
    let upload = &s.calls("POST", "/storage")[0];
    let raw = String::from_utf8_lossy(&upload.body);
    assert!(raw.contains("name=\"policy\"\r\n\r\np0l1cy"));
    assert!(raw.contains("name=\"file\"; filename=\"cat.png\""));
    assert!(upload.body_len > 4000);
    let f = s.calls("POST", "/api/submit")[0].form();
    assert_eq!(f["kind"], "image");
    assert_eq!(f["url"], format!("{}/storage/rte_images/abc/cat.png", s.base));
    assert!(!c.nothing_sent(&cx.progress));

    // First lookup: not listed yet. Second: the new post, not the older one with the same title.
    assert_eq!(c.poll(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 10 });
    let out = c.poll(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "t3_new".into(),
            url: Some("https://www.reddit.com/r/pics/comments/new/my_cat/".into())
        }
    );
    assert_eq!(s.calls("POST", "/api/submit").len(), 1);
    assert_eq!(s.calls("POST", "/storage").len(), 1);
}

#[tokio::test]
async fn reddit_refusing_the_post_fails_with_reddits_message() {
    let s = reddit().await;
    s.on("POST", "/api/submit", |_| {
        Reply::ok(json!({"json": {"errors": [["SUBREDDIT_NOTALLOWED", "This community only allows trusted members to post here", "sr"]]}}))
    });
    let c = connector(&s);
    let mut cx =
        cx(content("Hi", vec![], json!({"subreddit": "rust", "title": "Hi"})), Arc::new(Sink::default()));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(
        e.message.contains("This community only allows trusted members to post here (SUBREDDIT_NOTALLOWED)"),
        "{}",
        e.message
    );
    assert!(c.nothing_sent(&cx.progress), "a refused post left nothing on Reddit");

    s.on("POST", "/api/submit", |_| {
        Reply::ok(json!({"json": {"errors": [["SUBMIT_VALIDATION_FLAIR_REQUIRED", "Your post must contain post flair.", "flair"]]}}))
    });
    let e = c.publish(&mut cx).await.unwrap_err();
    assert!(e.hint.unwrap().contains("flair"));
}

#[tokio::test]
async fn posting_too_often_waits_the_time_reddit_names() {
    let s = reddit().await;
    s.on("POST", "/api/submit", |_| {
        Reply::ok(json!({"json": {"ratelimit": 312.4, "errors": [["RATELIMIT", "Take a break for 5 minutes before trying that again.", "ratelimit"]]}}))
    });
    let c = connector(&s);
    let mut cx =
        cx(content("Hi", vec![], json!({"subreddit": "rust", "title": "Hi"})), Arc::new(Sink::default()));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!((e.class, e.retry_after), (ErrorClass::Temporary, Some(313)));
    assert!(e.message.contains("Take a break"));

    s.on("POST", "/api/submit", |_| {
        Reply::json(429, json!({"message": "Too Many Requests"})).header("retry-after", "7")
    });
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!((e.class, e.retry_after), (ErrorClass::Temporary, Some(7)));
}

#[tokio::test]
async fn lost_answer_is_looked_up_and_never_resubmitted() {
    let s = reddit().await;
    s.on("GET", "/user/{}/submitted", |_| Reply::ok(json!({"data": {"children": []}})));
    let c = connector(&s);
    let mut cx =
        cx(content("Hi", vec![], json!({"subreddit": "rust", "title": "Hi"})), Arc::new(Sink::default()));
    cx.progress = json!({"submitting": true, "submitted_at": now()});
    assert!(!c.nothing_sent(&cx.progress));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Unknown);
    assert!(s.calls("POST", "/api/submit").is_empty());

    // When the post is in the listing, it is recorded as published.
    let t = now();
    s.on("GET", "/user/{}/submitted", move |_| {
        Reply::ok(json!({"data": {"children": [{"data": {"subreddit": "rust", "title": "Hi", "created_utc": t as f64, "name": "t3_found", "permalink": "/r/rust/comments/found/hi/"}}]}}))
    });
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "t3_found".into(),
            url: Some("https://www.reddit.com/r/rust/comments/found/hi/".into())
        }
    );
    assert!(s.calls("POST", "/api/submit").is_empty());
}

#[tokio::test]
async fn expired_access_is_a_credentials_error() {
    let s = reddit().await;
    let e = connector(&s)
        .check(&http_client(), &account(), &json!({"access_token": "expired"}))
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
}
