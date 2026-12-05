//! Discord against a stand-in for discord.com/api.

use std::sync::Arc;

use serde_json::{Value, json};

use super::*;
use crate::core::accounts::Health;
use crate::core::posts::{self, Mode, PostInput, State};
use crate::testing::{Reply, Standin};

const HOOK: &str = "https://discord.com/api/webhooks/123456/tok-EN";

async fn discord() -> Standin {
    let s = Standin::start().await;
    s.on("GET", "/webhooks/123456/tok-EN", |_| {
        Reply::ok(json!({
            "id": "123456", "type": 1, "name": "Announcements", "avatar": null,
            "channel_id": "900", "guild_id": "800", "token": "tok-EN",
        }))
    });
    s.on("POST", "/webhooks/123456/tok-EN", |r| {
        let forum = r.json()["thread_name"].is_string()
            || String::from_utf8_lossy(&r.body).contains("\"thread_name\"");
        let channel = if forum { "950" } else { "900" };
        Reply::ok(json!({"id": "1001", "channel_id": channel, "content": "..."}))
    });
    s
}

fn connector(s: &Standin) -> Discord {
    Discord::new(&s.base)
}

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

fn secret() -> Value {
    json!({"webhook_id": "123456", "webhook_token": "tok-EN", "channel_id": "900", "guild_id": "800"})
}

fn cx(part: Part, options: Value) -> PublishCx {
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "123456".into(),
            name: "Announcements".into(),
            handle: Some("900".into()),
            settings: json!({}),
        },
        secret: secret(),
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

fn file(dir: &std::path::Path, name: &str, kind: MediaKind, mime: &str, alt: Option<&str>) -> MediaFile {
    let path = dir.join(name);
    std::fs::write(&path, vec![7u8; 3000]).unwrap();
    MediaFile {
        id: format!("med_{name}"),
        name: name.into(),
        kind,
        mime: mime.into(),
        size: 3000,
        width: None,
        height: None,
        duration_ms: None,
        alt: alt.map(String::from),
        path: Some(path),
    }
}

// ---------------------------------------------------------------------------------------------
// Connecting

#[tokio::test]
async fn working_webhook_is_saved_with_its_channel_and_name() {
    let s = discord().await;
    let a = connector(&s).connect_credentials(&http_client(), &json!({"webhook_url": HOOK})).await.unwrap();
    let a = &a[0];
    assert_eq!(a.name, "Announcements (channel 900)");
    assert_eq!((a.external_id.as_str(), a.handle.as_deref()), ("123456", Some("900")));
    assert_eq!(a.secret["webhook_token"], "tok-EN", "the webhook is a secret");
    assert_eq!(a.settings, json!({}));
    assert_eq!(s.calls("GET", "/webhooks/123456/tok-EN").len(), 1);
}

#[tokio::test]
async fn addresses_that_are_not_discord_webhooks_are_refused_without_a_request() {
    assert_eq!(parse_webhook("https://discord.com/api/v10/webhooks/1/abc"), Some(("1".into(), "abc".into())));
    assert_eq!(
        parse_webhook("https://canary.discord.com/api/webhooks/1/abc"),
        Some(("1".into(), "abc".into()))
    );
    for bad in [
        "http://discord.com/api/webhooks/1/abc",
        "https://evil.example/api/webhooks/1/abc",
        "https://discord.com/api/webhooks/1",
        "https://discord.com/api/webhooks/x/abc",
        "not an address",
    ] {
        assert_eq!(parse_webhook(bad), None, "{bad}");
    }
    let s = discord().await;
    let e = connector(&s)
        .connect_credentials(
            &http_client(),
            &json!({"webhook_url": "https://evil.example/api/webhooks/1/abc"}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(s.requests().is_empty());
}

#[tokio::test]
async fn unknown_webhook_at_connect_is_refused() {
    let s = discord().await;
    s.on("GET", "/webhooks/9/gone", |_| {
        Reply::json(404, json!({"code": 10015, "message": "Unknown Webhook"}))
    });
    let e = connector(&s)
        .connect_credentials(
            &http_client(),
            &json!({"webhook_url": "https://discord.com/api/webhooks/9/gone"}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(!format!("{e:?}").contains("gone"), "the token stays out of the error: {e:?}");
}

// ---------------------------------------------------------------------------------------------
// Publishing

#[tokio::test]
async fn text_with_display_name_is_one_message_without_pings() {
    let s = discord().await;
    let c = connector(&s);
    let mut cx = cx(text("Release 1.2 is out"), json!({"username": "Sendcast"}));
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "1001".into(),
            url: Some("https://discord.com/channels/800/900/1001".into())
        }
    );
    let call = &s.calls("POST", "/webhooks/123456/tok-EN")[0];
    assert_eq!(call.query["wait"], "true");
    assert_eq!(
        call.json(),
        json!({"content": "Release 1.2 is out", "username": "Sendcast", "allowed_mentions": {"parse": []}})
    );
    c.publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/webhooks/123456/tok-EN").len(), 1, "a retry after success sends nothing");
}

#[tokio::test]
async fn attachments_go_as_files_with_their_descriptions() {
    let s = discord().await;
    let dir = tempfile::tempdir().unwrap();
    let media = vec![
        file(dir.path(), "a.png", MediaKind::Image, "image/png", Some("A chart")),
        file(dir.path(), "b.mp4", MediaKind::Video, "video/mp4", None),
    ];
    connector(&s).publish(&mut cx(Part { text: "Two files".into(), media }, json!({}))).await.unwrap();
    let call = &s.calls("POST", "/webhooks/123456/tok-EN")[0];
    assert!(call.headers["content-type"].starts_with("multipart/form-data"));
    let body = String::from_utf8_lossy(&call.body).to_string();
    let payload = body.split("name=\"payload_json\"\r\n\r\n").nth(1).unwrap().split("\r\n").next().unwrap();
    let payload: Value = serde_json::from_str(payload).unwrap();
    assert_eq!(
        payload["attachments"],
        json!([{"id": 0, "filename": "a.png", "description": "A chart"}, {"id": 1, "filename": "b.mp4"}])
    );
    assert_eq!(payload["content"], "Two files");
    assert!(body.contains("name=\"files[0]\"; filename=\"a.png\""));
    assert!(body.contains("name=\"files[1]\"; filename=\"b.mp4\""));
    assert!(call.body_len > 6000);
}

#[tokio::test]
async fn a_pdf_is_attached_beside_an_image() {
    let s = discord().await;
    let dir = tempfile::tempdir().unwrap();
    let media = vec![
        file(dir.path(), "a.png", MediaKind::Image, "image/png", None),
        crate::testing::pdf_file(dir.path(), "menu.pdf"),
    ];
    connector(&s).publish(&mut cx(Part { text: "Menu".into(), media }, json!({}))).await.unwrap();
    let body = String::from_utf8_lossy(&s.calls("POST", "/webhooks/123456/tok-EN")[0].body).to_string();
    assert!(body.contains("name=\"files[1]\"; filename=\"menu.pdf\""), "{body}");
    assert!(body.contains("Content-Type: application/pdf"), "{body}");
    assert!(body.contains("\"filename\":\"menu.pdf\""), "{body}");
}

#[tokio::test]
async fn forum_webhook_with_a_thread_title_creates_a_thread() {
    let s = discord().await;
    let out = connector(&s)
        .publish(&mut cx(text("First message"), json!({"thread_name": "Weekly notes"})))
        .await
        .unwrap();
    // The message lives in the new thread, which is its channel.
    assert_eq!(
        out,
        Outcome::Published {
            id: "1001".into(),
            url: Some("https://discord.com/channels/800/950/1001".into())
        }
    );
    assert_eq!(s.calls("POST", "/webhooks/123456/tok-EN")[0].json()["thread_name"], "Weekly notes");
}

#[tokio::test]
async fn forum_webhook_without_a_thread_title_says_to_add_one() {
    let s = discord().await;
    s.on("POST", "/webhooks/123456/tok-EN", |_| {
        Reply::json(400, json!({"code": 220001, "message": "Webhooks posted to forum channels must have a thread_name or thread_id"}))
    });
    let e = connector(&s).publish(&mut cx(text("Hi"), json!({}))).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("thread_name"), "{}", e.message);
    assert!(e.hint.unwrap().contains("thread title"));
}

#[tokio::test]
async fn deleted_webhook_is_a_credentials_error_and_the_account_needs_a_new_one() {
    let s = discord().await;
    s.on("POST", "/webhooks/123456/tok-EN", |_| {
        Reply::json(404, json!({"code": 10015, "message": "Unknown Webhook"}))
    });
    let e = connector(&s).publish(&mut cx(text("Hi"), json!({}))).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("Unknown Webhook") && e.message.contains("new webhook"), "{}", e.message);
    assert!(!format!("{e:?}").contains("tok-EN"));

    // Through the scheduler: the target needs attention and the account says it needs reconnecting.
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    s.on("GET", "/webhooks/123456/tok-EN", |_| {
        Reply::ok(json!({"id": "123456", "name": "Announcements", "channel_id": "900", "guild_id": "800"}))
    });
    let new = connector(&s).connect_credentials(&http_client(), &json!({"webhook_url": HOOK})).await.unwrap();
    let acc = crate::core::accounts::save_new(&app, "discord", new).unwrap()[0].id.clone();
    let input = PostInput { text: "Hi".into(), accounts: vec![acc.clone()], ..Default::default() };
    let post = posts::save(&app, None, &input, Mode::Now).await.unwrap().post.id;
    crate::scheduler::Scheduler::new(app.clone()).step().await;
    let t = posts::get(&app, &post).unwrap().targets.remove(0);
    assert_eq!(t.state, State::NeedsAttention);
    let a = crate::core::accounts::get(&app, &acc).unwrap();
    assert_eq!(a.state, Health::ReconnectRequired);
    assert!(a.note.unwrap().contains("new webhook"));
}

#[tokio::test]
async fn rate_limit_waits_as_discord_says() {
    let s = discord().await;
    s.on("POST", "/webhooks/123456/tok-EN", |_| {
        Reply::json(
            429,
            json!({"message": "You are being rate limited.", "retry_after": 2.4, "global": false}),
        )
    });
    let c = connector(&s);
    let mut cx = cx(text("Hi"), json!({}));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!((e.class, e.retry_after), (ErrorClass::Temporary, Some(3)));
    assert!(c.nothing_sent(&cx.progress));
}

#[tokio::test]
async fn options_are_checked() {
    let s = discord().await;
    let http = http_client();
    let account = AccountView {
        id: "a".into(),
        external_id: "1".into(),
        name: "n".into(),
        handle: None,
        settings: json!({}),
    };
    let vcx = ValidateCx { http: &http, account: &account, secret: None };
    let content = cx(text("x"), json!({"username": "Discord bot", "thread_name": "t".repeat(101)})).content;
    let p = connector(&s).validate(&vcx, &content).await;
    let codes: Vec<&str> = p.iter().map(|p| p.code.as_str()).collect();
    assert!(codes.contains(&"username_not_allowed") && codes.contains(&"thread_name_too_long"), "{codes:?}");
    let dir = tempfile::tempdir().unwrap();
    let media =
        (0..11).map(|i| file(dir.path(), &format!("{i}.png"), MediaKind::Image, "image/png", None)).collect();
    let content = cx(Part { text: "x".into(), media }, json!({})).content;
    let p = connector(&s).validate(&vcx, &content).await;
    assert!(p.iter().any(|p| p.code == "too_many_media" && p.message.contains("at most 10")), "{p:?}");
    // Two files within 20 MiB each but over 25 MiB together.
    let mut big = vec![
        file(dir.path(), "x.png", MediaKind::Image, "image/png", None),
        file(dir.path(), "y.png", MediaKind::Image, "image/png", None),
    ];
    for m in &mut big {
        m.size = 15 * 1024 * 1024;
    }
    let p = connector(&s).validate(&vcx, &cx(Part { text: "x".into(), media: big }, json!({})).content).await;
    assert!(p.iter().any(|p| p.code == "media_too_large" && p.message.contains("25 MiB")), "{p:?}");
}

#[test]
fn declaration_is_complete() {
    let d = Discord::default().descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert_eq!(d.text.max, 2000);
    assert_eq!(d.media.max_documents, FILES_MAX);
    assert_eq!(d.login_fields[0].kind, FieldKind::Secret);
}
