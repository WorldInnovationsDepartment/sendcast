//! Tumblr against a stand-in serving both www.tumblr.com (login) and api.tumblr.com.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::core::{accounts, oauth};
use crate::media::MediaKind;
use crate::testing::{Reply, Standin};

fn three_blogs() -> Value {
    json!({"meta": {"status": 200, "msg": "OK"}, "response": {"user": {"name": "ada", "blogs": [
        {"name": "ada", "title": "Ada's blog", "url": "https://ada.tumblr.com/", "primary": true, "uuid": "t:AAA"},
        {"name": "ada-art", "title": "Ada draws", "url": "https://ada-art.tumblr.com/", "primary": false, "uuid": "t:BBB"},
        {"name": "ada-notes", "title": "", "url": "https://ada-notes.tumblr.com/", "primary": false}
    ]}}})
}

async fn tumblr() -> Standin {
    let s = Standin::start().await;
    s.on("POST", "/v2/oauth2/token", |r| {
        let form = r.form();
        let n = form.get("refresh_token").map(|t| format!("{t}+")).unwrap_or_else(|| "rt-1".into());
        Reply::ok(json!({"access_token": format!("at-{n}"), "refresh_token": n, "expires_in": 2520, "token_type": "bearer", "scope": "basic write offline_access"}))
    });
    s.on("GET", "/v2/user/info", |_| Reply::ok(three_blogs()));
    s.on("POST", "/v2/blog/{}/posts", |_| {
        Reply::json(
            201,
            json!({"meta": {"status": 201, "msg": "Created"}, "response": {"id": "1234567891234567"}}),
        )
    });
    s
}

fn connector(s: &Standin) -> Tumblr {
    Tumblr::new(&s.base, &s.base)
}

fn keys() -> AppKeys {
    AppKeys { client_id: "ck".into(), client_secret: "cs".into() }
}

#[derive(Default)]
struct Sink(Mutex<Vec<Value>>);
impl ProgressSink for Sink {
    fn save(&self, p: &Value) -> Result<(), ConnectorError> {
        self.0.lock().unwrap().push(p.clone());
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
    std::fs::write(&path, vec![3u8; size]).unwrap();
    MediaFile {
        id: format!("med_{name}"),
        name: name.into(),
        kind,
        mime: mime.into(),
        size: size as u64,
        width: Some(1280),
        height: Some(720),
        duration_ms: (kind == MediaKind::Video).then_some(9000),
        alt: alt.map(String::from),
        path: Some(path),
    }
}

fn cx(text: &str, media: Vec<MediaFile>, options: Value, sink: Arc<Sink>) -> PublishCx {
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "t:BBB".into(),
            name: "Ada draws".into(),
            handle: Some("ada-art".into()),
            settings: json!({"blog": "ada-art"}),
        },
        secret: json!({"access_token": "at-rt-1", "refresh_token": "rt-1"}),
        app: None,
        content: TargetContent {
            target_id: "tgt_1".into(),
            parts: vec![Part { text: text.into(), media }],
            options,
            publish_at: None,
            utc_offset_secs: 0,
        },
        progress: json!({}),
        sink,
    }
}

/// The JSON part of a multipart body.
fn json_part(body: &[u8]) -> Value {
    let s = String::from_utf8_lossy(body);
    let start = s.find("name=\"json\"").expect("a json part");
    let rest = &s[start..];
    let begin = rest.find("\r\n\r\n").unwrap() + 4;
    let end = rest[begin..].find("\r\n--").unwrap();
    serde_json::from_str(&rest[begin..begin + end]).unwrap()
}

#[test]
fn declaration_is_complete_and_lets_the_person_choose_blogs() {
    let d = Tumblr::default().descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert!(d.choose_accounts);
    assert_eq!(d.oauth.unwrap().scopes, vec!["basic", "write", "offline_access"]);
}

#[tokio::test]
async fn login_finds_every_blog() {
    let s = tumblr().await;
    let c = connector(&s);
    let url = c.authorize_url(&keys(), "https://me.example/connect/tumblr/callback", "st", "ch").unwrap();
    assert!(url.starts_with(&format!("{}/oauth2/authorize?", s.base)), "{url}");
    assert!(url.contains("scope=basic+write+offline_access") && url.contains("response_type=code"), "{url}");
    let found = c.complete_login(&http_client(), &keys(), "https://me/cb", "code-1", "v").await.unwrap();
    let ids: Vec<&str> = found.iter().map(|a| a.external_id.as_str()).collect();
    assert_eq!(ids, vec!["t:AAA", "t:BBB", "ada-notes"]);
    assert_eq!(found[2].name, "ada-notes", "a blog without a title shows its name");
    assert_eq!(found[1].settings["blog"], "ada-art");
    assert!(found.iter().all(|a| a.has_refresh && a.expires_in == Some(2520)));
    assert_eq!(found[0].secret, json!({"access_token": "at-rt-1", "refresh_token": "rt-1"}));
    let form = s.calls("POST", "/v2/oauth2/token")[0].form();
    assert_eq!((form["grant_type"].as_str(), form["code"].as_str()), ("authorization_code", "code-1"));
    assert_eq!(form["client_secret"], "cs");
}

#[tokio::test]
async fn several_blogs_are_chosen_and_each_becomes_an_account() {
    let s = tumblr().await;
    let (app, _dir) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    accounts::save_app_keys(&app, "tumblr", "ck", "cs").unwrap();
    let oauth::Started::Browser { url, .. } = oauth::start(&app, "tumblr", None).await.unwrap() else {
        panic!("expected a browser login")
    };
    let state = crate::testing::parse_query(url.split('?').nth(1).unwrap())["state"].clone();
    let done = oauth::finish(
        &app,
        "tumblr",
        &oauth::Callback { code: Some("c".into()), state: Some(state), ..Default::default() },
    )
    .await
    .unwrap();
    let oauth::Completed::Choose { pending } = done else { panic!("expected a choice of blogs") };
    assert_eq!(pending.accounts.len(), 3);
    assert!(accounts::list(&app).unwrap().is_empty());
    let saved = oauth::pick(&app, &pending.token, &["t:AAA".into(), "ada-notes".into()]).unwrap();
    let names: Vec<&str> = saved.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, vec!["Ada's blog", "ada-notes"]);
    assert_eq!(accounts::list(&app).unwrap().len(), 2);
}

#[tokio::test]
async fn login_without_write_is_refused() {
    let s = tumblr().await;
    s.on("POST", "/v2/oauth2/token", |_| Reply::ok(json!({"access_token": "a", "scope": "basic"})));
    let e =
        connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("write"));
}

#[tokio::test]
async fn renewal_saves_the_new_refresh_token() {
    let s = tumblr().await;
    let r = connector(&s)
        .refresh(&http_client(), Some(&keys()), &json!({"access_token": "old", "refresh_token": "rt-1"}))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(r.secret, json!({"access_token": "at-rt-1+", "refresh_token": "rt-1+"}));
    assert_eq!(r.expires_in, Some(2520));
    let form = s.calls("POST", "/v2/oauth2/token")[0].form();
    assert_eq!(form["grant_type"], "refresh_token");
    assert_eq!(form["client_id"], "ck");
}

#[tokio::test]
async fn refused_renewal_is_a_credentials_error_with_the_reason() {
    let s = tumblr().await;
    s.on("POST", "/v2/oauth2/token", |_| {
        Reply::json(400, json!({"error": "invalid_grant", "error_description": "Refresh token is invalid"}))
    });
    let e = connector(&s)
        .refresh(&http_client(), Some(&keys()), &json!({"refresh_token": "spent"}))
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("Refresh token is invalid"), "{}", e.message);
    assert!(e.hint.unwrap().contains("reconnect"));
}

#[tokio::test]
async fn text_post_with_title_and_tags() {
    let s = tumblr().await;
    let c = connector(&s);
    let sink = Arc::new(Sink::default());
    let long = "x".repeat(TEXT_BLOCK + 10);
    let mut cx = cx(
        &format!("First paragraph.\n\n{long}"),
        vec![],
        json!({"title": "Hello", "tags": ["art", "#sketch"], "state": "draft"}),
        sink.clone(),
    );
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "1234567891234567".into(),
            url: Some("https://www.tumblr.com/ada-art/1234567891234567".into())
        }
    );
    let req = &s.calls("POST", "/v2/blog/{}/posts")[0];
    assert_eq!(req.path, "/v2/blog/t:BBB/posts");
    assert_eq!(req.headers["authorization"], "Bearer at-rt-1");
    let body = req.json();
    assert_eq!(body["state"], "draft");
    assert_eq!(body["tags"], "art,sketch");
    let blocks = body["content"].as_array().unwrap();
    assert_eq!(blocks[0], json!({"type": "text", "subtype": "heading1", "text": "Hello"}));
    assert_eq!(blocks[1]["text"], "First paragraph.");
    assert_eq!(blocks[2]["text"].as_str().unwrap().chars().count(), TEXT_BLOCK);
    assert_eq!(blocks[3]["text"].as_str().unwrap().chars().count(), 10);
    assert_eq!(sink.0.lock().unwrap()[0]["posting"], true);

    // A retry publishes nothing new.
    c.publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/v2/blog/{}/posts").len(), 1);
}

#[tokio::test]
async fn images_and_video_travel_in_one_multipart_request() {
    let s = tumblr().await;
    let c = connector(&s);
    let dir = tempfile::tempdir().unwrap();
    let media = vec![
        file(dir.path(), "a.jpg", MediaKind::Image, "image/jpeg", 2000, Some("A cat")),
        file(dir.path(), "b.png", MediaKind::Image, "image/png", 3000, None),
        file(dir.path(), "c.mp4", MediaKind::Video, "video/mp4", 9000, None),
    ];
    let mut cx = cx("Look", media, json!({"tags": ["cats"]}), Arc::new(Sink::default()));
    c.publish(&mut cx).await.unwrap();
    let req = &s.calls("POST", "/v2/blog/{}/posts")[0];
    assert!(req.headers["content-type"].starts_with("multipart/form-data"));
    let body = json_part(&req.body);
    assert_eq!(body["state"], "published");
    assert_eq!(body["tags"], "cats");
    let blocks = body["content"].as_array().unwrap();
    assert_eq!(blocks[0]["text"], "Look");
    assert_eq!(
        blocks[1],
        json!({"type": "image", "alt_text": "A cat", "media": [{"type": "image/jpeg", "identifier": "media-0", "width": 1280, "height": 720}]})
    );
    assert_eq!(blocks[2]["media"][0]["identifier"], "media-1");
    assert_eq!(
        blocks[3],
        json!({"type": "video", "provider": "tumblr", "media": {"type": "video/mp4", "identifier": "media-2", "width": 1280, "height": 720}})
    );
    let raw = String::from_utf8_lossy(&req.body);
    for want in [
        "name=\"media-0\"; filename=\"a.jpg\"",
        "name=\"media-1\"; filename=\"b.png\"",
        "name=\"media-2\"; filename=\"c.mp4\"",
    ] {
        assert!(raw.contains(want), "missing {want}");
    }
    assert!(req.body_len > 14_000);
}

#[tokio::test]
async fn refusals_carry_tumblrs_words() {
    let s = tumblr().await;
    s.on("POST", "/v2/blog/{}/posts", |_| {
        Reply::json(403, json!({"meta": {"status": 403, "msg": "Forbidden"}, "errors": [{"title": "Daily posting limit reached", "code": 8023}]}))
    });
    let c = connector(&s);
    let mut cx = cx("Hi", vec![], json!({}), Arc::new(Sink::default()));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("Daily posting limit reached (8023)"), "{}", e.message);
    assert!(e.hint.unwrap().contains("tomorrow"));
    assert!(c.nothing_sent(&cx.progress), "a refusal leaves nothing on the blog");

    s.on("POST", "/v2/blog/{}/posts", |_| {
        Reply::json(403, json!({"errors": [{"title": "Video still transcoding", "code": 8010}]}))
    });
    assert_eq!(c.publish(&mut cx).await.unwrap_err().class, ErrorClass::Temporary);

    s.on("POST", "/v2/blog/{}/posts", |_| {
        Reply::json(429, json!({"meta": {"status": 429, "msg": "Limit Exceeded"}}))
            .header("retry-after", "60")
    });
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!((e.class, e.retry_after), (ErrorClass::Temporary, Some(60)));

    s.on("POST", "/v2/blog/{}/posts", |_| {
        Reply::json(401, json!({"meta": {"status": 401, "msg": "Unauthorized"}}))
    });
    assert_eq!(c.publish(&mut cx).await.unwrap_err().class, ErrorClass::Credentials);
}

#[tokio::test]
async fn lost_answer_is_unknown_and_never_resent() {
    let s = tumblr().await;
    let c = connector(&s);
    let mut cx = cx("Hi", vec![], json!({}), Arc::new(Sink::default()));
    cx.progress = json!({"posting": true});
    assert!(!c.nothing_sent(&cx.progress));
    assert_eq!(c.publish(&mut cx).await.unwrap_err().class, ErrorClass::Unknown);
    assert!(s.calls("POST", "/v2/blog/{}/posts").is_empty());
}

#[tokio::test]
async fn tags_with_commas_and_empty_posts_fail_validation() {
    let c = Tumblr::default();
    let http = http_client();
    let acc = AccountView {
        id: "a".into(),
        external_id: "t:B".into(),
        name: "B".into(),
        handle: None,
        settings: json!({}),
    };
    let vcx = ValidateCx { http: &http, account: &acc, secret: None };
    let content = |text: &str, options: Value| TargetContent {
        target_id: "t".into(),
        parts: vec![Part { text: text.into(), media: vec![] }],
        options,
        publish_at: None,
        utc_offset_secs: 0,
    };
    let p = c.validate(&vcx, &content("Hi", json!({"tags": ["ok", "a,b"]}))).await;
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].path.as_deref(), Some("options.tags[1]"));
    let p = c.validate(&vcx, &content(" ", json!({}))).await;
    assert_eq!(p[0].code, "empty_post");
    assert!(c.validate(&vcx, &content("", json!({"title": "Only a title"}))).await.is_empty());
}
