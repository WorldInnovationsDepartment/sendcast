//! Slack against a stand-in serving slack.com/api and the upload addresses.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::testing::{Reply, Standin};

const TOKEN: &str = "xoxb-1";

/// A workspace where the bot is in #general (C1) and every call succeeds.
async fn slack() -> Standin {
    let s = Standin::start().await;
    let base = s.base.clone();
    s.on("POST", "/auth.test", |r| {
        if r.headers.get("authorization").map(String::as_str) != Some("Bearer xoxb-1") {
            return Reply::ok(json!({"ok": false, "error": "invalid_auth"}));
        }
        Reply::ok(json!({"ok": true, "team": "Acme", "team_id": "T1", "user": "sendcast", "user_id": "U1", "bot_id": "B1"}))
            .header("x-oauth-scopes", "chat:write,files:write,files:read,channels:read,groups:read")
    });
    s.on("GET", "/conversations.info", |_| {
        Reply::ok(json!({"ok": true, "channel": {"id": "C1", "name": "general", "is_member": true, "is_archived": false}}))
    });
    s.on("POST", "/chat.postMessage", |_| {
        Reply::ok(json!({"ok": true, "channel": "C1", "ts": "1700000000.000100"}))
    });
    s.on("GET", "/chat.getPermalink", |r| {
        let ts = r.query["message_ts"].replace('.', "");
        Reply::ok(json!({"ok": true, "channel": "C1", "permalink": format!("https://acme.slack.com/archives/C1/p{ts}")}))
    });
    let n = Arc::new(Mutex::new(0));
    s.on("POST", "/files.getUploadURLExternal", move |_| {
        let mut n = n.lock().unwrap();
        *n += 1;
        Reply::ok(
            json!({"ok": true, "upload_url": format!("{base}/upload/v1/u{n}"), "file_id": format!("F{n}")}),
        )
    });
    s.on("POST", "/upload/v1/{}", |r| {
        Reply::bytes(200, "text/plain", format!("OK - {}", r.body_len).into_bytes())
    });
    s.on("POST", "/files.completeUploadExternal", |r| {
        let files: Vec<Value> = r.json()["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| json!({"id": f["id"], "title": f["title"], "permalink": format!("https://acme.slack.com/files/U1/{}", f["id"].as_str().unwrap())}))
            .collect();
        Reply::ok(json!({"ok": true, "files": files}))
    });
    s.on("GET", "/files.info", |_| {
        Reply::ok(json!({"ok": true, "file": {"id": "F1", "shares": {"public": {"C1": [{"ts": "1700000000.000200"}]}}}}))
    });
    s
}

fn connector(s: &Standin) -> Slack {
    Slack::new(&s.base)
}

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

fn cx(part: Part) -> PublishCx {
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "T1:C1".into(),
            name: "Acme #general".into(),
            handle: Some("#general".into()),
            settings: json!({}),
        },
        secret: json!({"bot_token": TOKEN, "channel": "C1"}),
        app: None,
        content: TargetContent {
            target_id: "tgt_1".into(),
            parts: vec![part],
            options: json!({}),
            publish_at: None,
            utc_offset_secs: 0,
        },
        progress: json!({}),
        sink: Arc::new(Sink),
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
        width: None,
        height: None,
        duration_ms: (kind == MediaKind::Video).then_some(5000),
        alt: alt.map(String::from),
        path: Some(path),
    }
}

fn fields() -> Value {
    json!({"bot_token": TOKEN, "channel": "C1"})
}

// ---------------------------------------------------------------------------------------------
// Connecting

#[tokio::test]
async fn bot_in_the_channel_is_saved_with_workspace_and_channel() {
    let s = slack().await;
    let a = connector(&s).connect_credentials(&http_client(), &fields()).await.unwrap();
    let a = &a[0];
    assert_eq!(
        (a.name.as_str(), a.handle.as_deref(), a.external_id.as_str()),
        ("Acme #general", Some("#general"), "T1:C1")
    );
    assert_eq!(a.secret, json!({"bot_token": TOKEN, "channel": "C1"}));
    assert_eq!(s.calls("GET", "/conversations.info")[0].query["channel"], "C1");
    assert_eq!(s.calls("GET", "/conversations.info")[0].headers["authorization"], "Bearer xoxb-1");
}

#[tokio::test]
async fn bot_not_in_the_channel_is_told_to_be_invited() {
    let s = slack().await;
    s.on("GET", "/conversations.info", |_| {
        Reply::ok(json!({"ok": true, "channel": {"id": "C1", "name": "general", "is_member": false}}))
    });
    let c = connector(&s);
    let e = c.connect_credentials(&http_client(), &fields()).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("not in #general"), "{}", e.message);
    assert!(e.hint.as_deref().unwrap().contains("/invite"));
    // A private channel the bot is not in is not visible to it at all.
    s.on("GET", "/conversations.info", |_| Reply::ok(json!({"ok": false, "error": "channel_not_found"})));
    let e = c.connect_credentials(&http_client(), &fields()).await.unwrap_err();
    assert!(e.message.contains("not in it") && e.hint.as_deref().unwrap().contains("/invite"), "{e:?}");
    assert!(s.calls("POST", "/chat.postMessage").is_empty());
}

#[tokio::test]
async fn token_without_posting_scopes_or_wrong_token_is_refused() {
    let s = slack().await;
    s.on("POST", "/auth.test", |_| {
        Reply::ok(json!({"ok": true, "team": "Acme", "team_id": "T1"}))
            .header("x-oauth-scopes", "channels:read")
    });
    let e = connector(&s).connect_credentials(&http_client(), &fields()).await.unwrap_err();
    assert!(e.message.contains("chat:write and files:write"), "{}", e.message);
    let s = slack().await;
    let e = connector(&s)
        .connect_credentials(&http_client(), &json!({"bot_token": "xoxb-bad", "channel": "C1"}))
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("invalid_auth") && !e.message.contains("xoxb-bad"));
}

// ---------------------------------------------------------------------------------------------
// Publishing

#[tokio::test]
async fn text_message_records_its_permalink() {
    let s = slack().await;
    let c = connector(&s);
    let mut cx = cx(Part { text: "Hello team".into(), media: vec![] });
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "1700000000.000100".into(),
            url: Some("https://acme.slack.com/archives/C1/p1700000000000100".into())
        }
    );
    assert_eq!(
        s.calls("POST", "/chat.postMessage")[0].json(),
        json!({"channel": "C1", "text": "Hello team"})
    );
    c.publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/chat.postMessage").len(), 1, "a retry after success sends nothing");
}

#[tokio::test]
async fn message_with_a_video_goes_through_the_external_upload_and_records_its_permalink() {
    let s = slack().await;
    let dir = tempfile::tempdir().unwrap();
    let video = file(dir.path(), "clip.mp4", MediaKind::Video, "video/mp4", 2_500_000, None);
    let c = connector(&s);
    let mut cx = cx(Part { text: "Watch this".into(), media: vec![video] });
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "1700000000.000200".into(),
            url: Some("https://acme.slack.com/archives/C1/p1700000000000200".into())
        }
    );
    let get = s.calls("POST", "/files.getUploadURLExternal");
    assert_eq!(get.len(), 1);
    let form = get[0].form();
    assert_eq!((form["filename"].as_str(), form["length"].as_str()), ("clip.mp4", "2500000"));
    let up = &s.calls("POST", "/upload/v1/{}")[0];
    assert_eq!(up.body_len, 2_500_000, "the whole file, streamed");
    assert_eq!(up.headers["content-type"], "application/octet-stream");
    assert!(!up.headers.contains_key("authorization"), "the token never goes to the upload address");
    let done = s.calls("POST", "/files.completeUploadExternal");
    assert_eq!(done.len(), 1, "one message");
    assert_eq!(
        done[0].json(),
        json!({"files": [{"id": "F1", "title": "clip.mp4"}], "channel_id": "C1", "initial_comment": "Watch this"})
    );
    assert!(s.calls("POST", "/chat.postMessage").is_empty());
}

#[tokio::test]
async fn a_pdf_goes_through_the_external_upload_like_any_file() {
    let s = slack().await;
    let dir = tempfile::tempdir().unwrap();
    let pdf = crate::testing::pdf_file(dir.path(), "minutes.pdf");
    let size = pdf.size;
    let mut cx = cx(Part { text: "Minutes".into(), media: vec![pdf] });
    let out = connector(&s).publish(&mut cx).await.unwrap();
    assert!(matches!(out, Outcome::Published { .. }), "{out:?}");
    let form = s.calls("POST", "/files.getUploadURLExternal")[0].form();
    assert_eq!(form["filename"], "minutes.pdf");
    assert_eq!(form["length"], size.to_string());
    assert_eq!(s.calls("POST", "/upload/v1/{}")[0].body_len as u64, size);
    assert_eq!(
        s.calls("POST", "/files.completeUploadExternal")[0].json()["files"][0]["title"],
        "minutes.pdf"
    );
}

#[tokio::test]
async fn shares_that_appear_later_are_polled_for() {
    let s = slack().await;
    s.on_seq(
        "GET",
        "/files.info",
        vec![
            Reply::ok(json!({"ok": true, "file": {"id": "F1", "shares": {}}})),
            Reply::ok(json!({"ok": true, "file": {"id": "F1", "shares": {"private": {"C1": [{"ts": "1700000000.000300"}]}}}})),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let img = file(dir.path(), "a.png", MediaKind::Image, "image/png", 1000, Some("A chart"));
    let c = connector(&s);
    let mut cx = cx(Part { text: "".into(), media: vec![img] });
    assert_eq!(c.publish(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 3 });
    assert_eq!(s.calls("POST", "/files.getUploadURLExternal")[0].form()["alt_txt"], "A chart");
    assert!(s.calls("POST", "/files.completeUploadExternal")[0].json().get("initial_comment").is_none());
    assert!(!c.nothing_sent(&cx.progress), "the files are shared");
    let out = c.poll(&mut cx).await.unwrap();
    assert!(matches!(out, Outcome::Published { ref id, .. } if id == "1700000000.000300"), "{out:?}");
    assert_eq!(s.calls("POST", "/files.completeUploadExternal").len(), 1, "shared once");
    assert_eq!(s.calls("POST", "/upload/v1/{}").len(), 1, "uploaded once");
}

#[tokio::test]
async fn shares_that_never_appear_settle_on_the_file_address() {
    let s = slack().await;
    s.on("GET", "/files.info", |_| Reply::ok(json!({"ok": true, "file": {"id": "F1"}})));
    let dir = tempfile::tempdir().unwrap();
    let c = connector(&s);
    let mut cx = cx(Part {
        text: "x".into(),
        media: vec![file(dir.path(), "a.png", MediaKind::Image, "image/png", 10, None)],
    });
    let mut out = c.publish(&mut cx).await.unwrap();
    assert_eq!(out, Outcome::Processing { poll_after_secs: 3 });
    for _ in 0..SHARE_POLLS {
        if matches!(out, Outcome::Published { .. }) {
            break;
        }
        out = c.poll(&mut cx).await.unwrap();
    }
    assert_eq!(
        out,
        Outcome::Published { id: "F1".into(), url: Some("https://acme.slack.com/files/U1/F1".into()) }
    );
}

#[tokio::test]
async fn an_upload_that_fails_continues_with_the_next_file_on_retry() {
    let s = slack().await;
    let dir = tempfile::tempdir().unwrap();
    let media = vec![
        file(dir.path(), "a.png", MediaKind::Image, "image/png", 100, None),
        file(dir.path(), "b.png", MediaKind::Image, "image/png", 100, None),
    ];
    s.on_seq(
        "POST",
        "/upload/v1/{}",
        vec![
            Reply::bytes(200, "text/plain", b"OK".to_vec()),
            Reply::json(503, json!({})),
            Reply::bytes(200, "text/plain", b"OK".to_vec()),
        ],
    );
    let c = connector(&s);
    let mut cx = cx(Part { text: "Two".into(), media });
    assert_eq!(c.publish(&mut cx).await.unwrap_err().class, ErrorClass::Temporary);
    assert!(c.nothing_sent(&cx.progress), "uploaded files are private until shared");
    c.publish(&mut cx).await.unwrap();
    let done = s.calls("POST", "/files.completeUploadExternal");
    assert_eq!(
        done[0].json()["files"],
        json!([{"id": "F1", "title": "a.png"}, {"id": "F3", "title": "b.png"}])
    );
}

#[tokio::test]
async fn rate_limited_is_a_temporary_error_with_slacks_wait() {
    let s = slack().await;
    s.on("POST", "/chat.postMessage", |_| {
        Reply::json(429, json!({"ok": false, "error": "ratelimited"})).header("retry-after", "30")
    });
    let c = connector(&s);
    let mut cx = cx(Part { text: "Hi".into(), media: vec![] });
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!((e.class, e.retry_after), (ErrorClass::Temporary, Some(30)));
    assert!(e.message.contains("ratelimited"));
    assert!(c.nothing_sent(&cx.progress));
}

#[tokio::test]
async fn refusals_carry_slacks_error_code() {
    let s = slack().await;
    let c = connector(&s);
    s.on("POST", "/chat.postMessage", |_| Reply::ok(json!({"ok": false, "error": "not_in_channel"})));
    let e = c.publish(&mut cx(Part { text: "Hi".into(), media: vec![] })).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("not_in_channel") && e.hint.unwrap().contains("/invite"));
    s.on("POST", "/chat.postMessage", |_| Reply::ok(json!({"ok": false, "error": "token_revoked"})));
    let e = c.publish(&mut cx(Part { text: "Hi".into(), media: vec![] })).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    s.on("POST", "/chat.postMessage", |_| Reply::ok(json!({"ok": false, "error": "fatal_error"})));
    let mut c2 = cx(Part { text: "Hi".into(), media: vec![] });
    let e = c.publish(&mut c2).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Unknown, "Slack says part of it may have happened");
    assert!(!c.nothing_sent(&c2.progress));
}

#[tokio::test]
async fn eleven_files_are_refused() {
    let s = slack().await;
    let dir = tempfile::tempdir().unwrap();
    let media = (0..11)
        .map(|i| file(dir.path(), &format!("{i}.png"), MediaKind::Image, "image/png", 10, None))
        .collect();
    let http = http_client();
    let account = AccountView {
        id: "a".into(),
        external_id: "T1:C1".into(),
        name: "n".into(),
        handle: None,
        settings: json!({}),
    };
    let vcx = ValidateCx { http: &http, account: &account, secret: None };
    let p = connector(&s).validate(&vcx, &cx(Part { text: "x".into(), media }).content).await;
    assert!(p.iter().any(|p| p.code == "too_many_media" && p.message.contains("at most 10")), "{p:?}");
}

#[test]
fn declaration_is_complete() {
    let d = Slack::default().descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert_eq!(d.media.max_documents, FILES_MAX);
    assert!(d.hosts.contains(&"files.slack.com".to_string()));
}
