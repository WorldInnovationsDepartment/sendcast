//! Telegram against a stand-in for api.telegram.org.

use std::sync::Arc;

use serde_json::{Value, json};

use super::*;
use crate::core::validation::{Candidate, MediaRef, PartInput, validate_targets};
use crate::testing::{Reply, Standin};

const TOKEN: &str = "123:ABC";

fn ok(result: Value) -> Reply {
    Reply::ok(json!({"ok": true, "result": result}))
}

fn refused(code: u16, description: &str) -> Reply {
    Reply::json(code, json!({"ok": false, "error_code": code, "description": description}))
}

/// A bot that is an admin with the right to post in the public channel @news (-1001).
async fn telegram() -> Standin {
    let s = Standin::start().await;
    s.on("POST", "/bot999:WRONG/getMe", |_| refused(401, "Unauthorized"));
    s.on("POST", &format!("/bot{TOKEN}/getMe"), |_| {
        ok(json!({"id": 777, "is_bot": true, "username": "news_bot"}))
    });
    s.on("POST", &format!("/bot{TOKEN}/getChat"), |_| {
        ok(json!({"id": -1001, "type": "channel", "title": "News", "username": "news"}))
    });
    s.on("POST", &format!("/bot{TOKEN}/getChatMember"), |_| {
        ok(json!({"status": "administrator", "can_post_messages": true, "user": {"id": 777}}))
    });
    s.on("POST", &format!("/bot{TOKEN}/sendMessage"), |_| {
        ok(json!({"message_id": 41, "chat": {"id": -1001, "type": "channel", "username": "news"}}))
    });
    for m in ["sendPhoto", "sendVideo"] {
        s.on("POST", &format!("/bot{TOKEN}/{m}"), |_| {
            ok(json!({"message_id": 42, "chat": {"id": -1001, "type": "channel", "username": "news"}}))
        });
    }
    s.on("POST", &format!("/bot{TOKEN}/sendMediaGroup"), |_| {
        let chat = json!({"id": -1001, "type": "channel", "username": "news"});
        ok(json!([
            {"message_id": 50, "chat": chat}, {"message_id": 51, "chat": chat}, {"message_id": 52, "chat": chat}
        ]))
    });
    s
}

fn connector(s: &Standin) -> Telegram {
    Telegram::new(&s.base)
}

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

fn image(dir: &std::path::Path, name: &str) -> MediaFile {
    let path = dir.join(name);
    std::fs::write(&path, crate::media::tests::sample_png(4, 3)).unwrap();
    let size = std::fs::metadata(&path).unwrap().len();
    MediaFile {
        id: format!("med_{name}"),
        name: name.into(),
        kind: MediaKind::Image,
        mime: "image/png".into(),
        size,
        width: Some(4),
        height: Some(3),
        duration_ms: None,
        alt: None,
        path: Some(path),
    }
}

fn cx(handle: Option<&str>, chat: i64, part: Part) -> PublishCx {
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: chat.to_string(),
            name: "News".into(),
            handle: handle.map(String::from),
            settings: json!({}),
        },
        secret: json!({"bot_token": TOKEN, "chat_id": chat}),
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

fn fields(chat: &str) -> Value {
    json!({"bot_token": TOKEN, "chat": chat})
}

// ---------------------------------------------------------------------------------------------
// Connecting

#[tokio::test]
async fn bot_admin_of_the_channel_is_saved_with_the_chat_title() {
    let s = telegram().await;
    let a = connector(&s).connect_credentials(&http_client(), &fields("@news")).await.unwrap();
    let a = &a[0];
    assert_eq!(
        (a.name.as_str(), a.external_id.as_str(), a.handle.as_deref()),
        ("News", "-1001", Some("news"))
    );
    assert_eq!(a.secret, json!({"bot_token": TOKEN, "chat_id": -1001}));
    assert_eq!(a.settings, json!({}), "nothing secret in settings");
    assert_eq!(s.calls("POST", &format!("/bot{TOKEN}/getChat"))[0].json()["chat_id"], "@news");
    let member = s.calls("POST", &format!("/bot{TOKEN}/getChatMember"))[0].json();
    assert_eq!(member, json!({"chat_id": -1001, "user_id": 777}));
    // A t.me link and a bare name mean the same chat; a numeric id is passed as it is.
    connector(&s).connect_credentials(&http_client(), &fields("https://t.me/news")).await.unwrap();
    connector(&s).connect_credentials(&http_client(), &fields("-1001")).await.unwrap();
    let asked: Vec<Value> = s
        .calls("POST", &format!("/bot{TOKEN}/getChat"))
        .iter()
        .map(|r| r.json()["chat_id"].clone())
        .collect();
    assert_eq!(asked, [json!("@news"), json!("@news"), json!("-1001")]);
}

#[tokio::test]
async fn bot_that_cannot_post_is_refused_and_told_to_be_made_admin() {
    let s = telegram().await;
    let c = connector(&s);
    // An admin of the channel without the right to post.
    s.on("POST", &format!("/bot{TOKEN}/getChatMember"), |_| {
        ok(json!({"status": "administrator", "can_post_messages": false}))
    });
    let e = c.connect_credentials(&http_client(), &fields("@news")).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("cannot post in News"), "{}", e.message);
    assert!(e.hint.as_deref().unwrap().contains("as an admin"));
    // Not a member at all.
    s.on("POST", &format!("/bot{TOKEN}/getChatMember"), |_| ok(json!({"status": "left"})));
    let e = c.connect_credentials(&http_client(), &fields("@news")).await.unwrap_err();
    assert!(e.hint.as_deref().unwrap().contains("as an admin"));
    // A private chat the bot is not in is invisible to it.
    s.on("POST", &format!("/bot{TOKEN}/getChat"), |_| refused(400, "Bad Request: chat not found"));
    let e = c.connect_credentials(&http_client(), &fields("-100999")).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(
        e.message.contains("chat not found") && e.hint.as_deref().unwrap().contains("as an admin"),
        "{e:?}"
    );
    // Nothing was ever posted while checking.
    assert!(s.calls("POST", &format!("/bot{TOKEN}/sendMessage")).is_empty());
}

#[tokio::test]
async fn a_member_of_a_group_may_post_but_not_of_a_channel() {
    let group = json!({"id": -5, "type": "supergroup", "title": "G"});
    let channel = json!({"id": -5, "type": "channel", "title": "C"});
    assert!(may_post(&group, &json!({"status": "member"})));
    assert!(!may_post(&channel, &json!({"status": "member"})));
    assert!(may_post(&channel, &json!({"status": "creator"})));
    assert!(!may_post(
        &group,
        &json!({"status": "restricted", "is_member": true, "can_send_messages": false})
    ));
    assert!(!may_post(&group, &json!({"status": "kicked"})));
}

#[tokio::test]
async fn wrong_token_is_a_credentials_error_without_the_token_in_it() {
    let s = telegram().await;
    let e = connector(&s)
        .connect_credentials(&http_client(), &json!({"bot_token": "999:WRONG", "chat": "@news"}))
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("Unauthorized"));
    assert!(!format!("{e:?}").contains("WRONG"));
    // A network failure does not leak the address, which holds the token.
    let dead = Telegram::new("http://127.0.0.1:9");
    let e = dead.connect_credentials(&http_client(), &fields("@news")).await.unwrap_err();
    assert!(!format!("{e:?}").contains("ABC"), "{e:?}");
}

// ---------------------------------------------------------------------------------------------
// Publishing

#[tokio::test]
async fn text_alone_is_one_message_with_its_public_address() {
    let s = telegram().await;
    let c = connector(&s);
    let mut cx = cx(Some("news"), -1001, Part { text: "Hello".into(), media: vec![] });
    cx.content.options = json!({"silent": true});
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(out, Outcome::Published { id: "41".into(), url: Some("https://t.me/news/41".into()) });
    assert_eq!(
        s.calls("POST", &format!("/bot{TOKEN}/sendMessage"))[0].json(),
        json!({"chat_id": -1001, "text": "Hello", "disable_notification": true})
    );
    // A retry after success sends nothing.
    c.publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", &format!("/bot{TOKEN}/sendMessage")).len(), 1);
    assert!(!c.nothing_sent(&cx.progress));
}

#[tokio::test]
async fn album_of_three_images_with_the_caption_on_the_first() {
    let s = telegram().await;
    let dir = tempfile::tempdir().unwrap();
    let media: Vec<MediaFile> = (1..=3).map(|i| image(dir.path(), &format!("{i}.png"))).collect();
    let size = media[0].size as usize;
    let c = connector(&s);
    let mut cx = cx(Some("news"), -1001, Part { text: "Three photos".into(), media });
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(out, Outcome::Published { id: "50".into(), url: Some("https://t.me/news/50".into()) });
    let calls = s.calls("POST", &format!("/bot{TOKEN}/sendMediaGroup"));
    assert_eq!(calls.len(), 1, "one album");
    let body = String::from_utf8_lossy(&calls[0].body).to_string();
    assert!(calls[0].headers["content-type"].starts_with("multipart/form-data"));
    let media_json = body.split("name=\"media\"\r\n\r\n").nth(1).unwrap().split("\r\n").next().unwrap();
    let items: Value = serde_json::from_str(media_json).unwrap();
    assert_eq!(
        items,
        json!([
            {"type": "photo", "media": "attach://file0", "caption": "Three photos"},
            {"type": "photo", "media": "attach://file1"},
            {"type": "photo", "media": "attach://file2"},
        ])
    );
    for i in 0..3 {
        assert!(body.contains(&format!("name=\"file{i}\"; filename=\"{}.png\"", i + 1)), "file{i}");
    }
    assert!(calls[0].body_len > 3 * size);
    assert!(s.calls("POST", &format!("/bot{TOKEN}/sendMessage")).is_empty());
}

#[tokio::test]
async fn one_photo_goes_through_send_photo_and_a_private_chat_gets_a_members_address() {
    let s = telegram().await;
    s.on("POST", &format!("/bot{TOKEN}/sendPhoto"), |_| {
        ok(json!({"message_id": 7, "chat": {"id": -1009, "type": "channel", "title": "Private"}}))
    });
    let dir = tempfile::tempdir().unwrap();
    let mut cx = cx(None, -1009, Part { text: "One".into(), media: vec![image(dir.path(), "a.png")] });
    let out = connector(&s).publish(&mut cx).await.unwrap();
    assert_eq!(out, Outcome::Published { id: "7".into(), url: Some("https://t.me/c/9/7".into()) });
    let body =
        String::from_utf8_lossy(&s.calls("POST", &format!("/bot{TOKEN}/sendPhoto"))[0].body).to_string();
    assert!(body.contains("name=\"caption\"\r\n\r\nOne\r\n"));
    assert!(body.contains("name=\"photo\"; filename=\"a.png\""));
    // A basic group (positive id, no name) has no address.
    assert_eq!(message_url(None, "-42", "1"), None);
}

#[tokio::test]
async fn a_pdf_goes_through_send_document_with_its_caption() {
    let s = telegram().await;
    s.on("POST", &format!("/bot{TOKEN}/sendDocument"), |_| {
        ok(json!({"message_id": 8, "chat": {"id": -1001, "type": "channel", "title": "News", "username": "news"}}))
    });
    let dir = tempfile::tempdir().unwrap();
    let pdf = crate::testing::pdf_file(dir.path(), "report.pdf");
    let mut cx = cx(Some("news"), -1001, Part { text: "The report".into(), media: vec![pdf] });
    let out = connector(&s).publish(&mut cx).await.unwrap();
    assert_eq!(out, Outcome::Published { id: "8".into(), url: Some("https://t.me/news/8".into()) });
    let body =
        String::from_utf8_lossy(&s.calls("POST", &format!("/bot{TOKEN}/sendDocument"))[0].body).to_string();
    assert!(body.contains("name=\"caption\"\r\n\r\nThe report\r\n"), "{body}");
    assert!(body.contains("name=\"document\"; filename=\"report.pdf\""), "{body}");
    assert!(body.contains("Content-Type: application/pdf"), "{body}");
}

#[tokio::test]
async fn caption_too_long_for_media_fails_validation_with_the_limit_and_length() {
    let s = telegram().await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    let new = connector(&s).connect_credentials(&http_client(), &fields("@news")).await.unwrap();
    let acc = crate::core::accounts::save_new(&app, "telegram", new).unwrap()[0].id.clone();
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.png");
    std::fs::write(&p, crate::media::tests::sample_png(4, 3)).unwrap();
    let m = app.media.ingest_path(&app.store, &p).await.unwrap();
    let text = "a".repeat(1500);
    let shared = PartInput { text: text.clone(), media: vec![MediaRef { id: m.id, alt: None }] };
    let c = Candidate { account_id: acc.clone(), target_id: None, own: None, options: json!({}) };
    let r = &validate_targets(&app, &shared, std::slice::from_ref(&c), None).await[0];
    let p = r.problems.iter().find(|p| p.code == "caption_too_long").expect("caption too long");
    assert!(p.message.contains("1024") && p.message.contains("1500"), "{}", p.message);
    assert_eq!(p.path.as_deref(), Some(format!("targets[{acc}].parts[0].text").as_str()));
    // The same text alone is within the 4,096 of a message.
    let shared = PartInput { text, media: vec![] };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(r.counts[0].limit, 4096);
}

#[tokio::test]
async fn eleven_files_are_more_than_an_album_holds() {
    let s = telegram().await;
    let dir = tempfile::tempdir().unwrap();
    let media: Vec<MediaFile> = (0..11).map(|i| image(dir.path(), &format!("{i}.png"))).collect();
    let account = AccountView {
        id: "a".into(),
        external_id: "-1001".into(),
        name: "News".into(),
        handle: None,
        settings: json!({}),
    };
    let http = http_client();
    let vcx = ValidateCx { http: &http, account: &account, secret: None };
    let content = cx(None, -1001, Part { text: "x".into(), media }).content;
    let p = connector(&s).validate(&vcx, &content).await;
    assert!(p.iter().any(|p| p.code == "too_many_media" && p.message.contains("at most 10")), "{p:?}");
}

#[tokio::test]
async fn refusals_are_classified_and_a_lost_answer_is_unknown() {
    let s = telegram().await;
    let c = connector(&s);
    // Flood control: wait as long as Telegram says.
    s.on("POST", &format!("/bot{TOKEN}/sendMessage"), |_| {
        Reply::json(429, json!({"ok": false, "error_code": 429, "description": "Too Many Requests: retry after 17", "parameters": {"retry_after": 17}}))
    });
    let mut cx1 = cx(Some("news"), -1001, Part { text: "Hi".into(), media: vec![] });
    let e = c.publish(&mut cx1).await.unwrap_err();
    assert_eq!((e.class, e.retry_after), (ErrorClass::Temporary, Some(17)));
    assert!(c.nothing_sent(&cx1.progress), "a refusal leaves nothing in the chat");
    // The bot was removed from the channel: the account needs fixing.
    s.on("POST", &format!("/bot{TOKEN}/sendMessage"), |_| {
        refused(403, "Forbidden: bot is not a member of the channel chat")
    });
    let e = c.publish(&mut cx1).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("not a member"));
    // A refused message (bad content) is invalid with Telegram's reason.
    s.on("POST", &format!("/bot{TOKEN}/sendMessage"), |_| refused(400, "Bad Request: message text is empty"));
    let e = c.publish(&mut cx1).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("message text is empty"));
    // A connection that drops after the request left: the message may be in the chat.
    let raw = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = raw.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = raw.accept().await {
            let mut buf = vec![0u8; 4096];
            let _ = tokio::io::AsyncReadExt::read(&mut sock, &mut buf).await;
            drop(sock);
        }
    });
    let lost = Telegram::new(&format!("http://{addr}"));
    let mut cx2 = cx(Some("news"), -1001, Part { text: "Hi".into(), media: vec![] });
    let e = lost.publish(&mut cx2).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Unknown, "{e:?}");
    assert!(!lost.nothing_sent(&cx2.progress), "the person decides whether to send again");
}

#[tokio::test]
async fn check_confirms_the_bot_may_still_post() {
    let s = telegram().await;
    let c = connector(&s);
    let account = AccountView {
        id: "a".into(),
        external_id: "-1001".into(),
        name: "News".into(),
        handle: None,
        settings: json!({}),
    };
    let secret = json!({"bot_token": TOKEN, "chat_id": -1001});
    c.check(&http_client(), &account, &secret).await.unwrap();
    s.on("POST", &format!("/bot{TOKEN}/getChatMember"), |_| ok(json!({"status": "kicked"})));
    assert_eq!(c.check(&http_client(), &account, &secret).await.unwrap_err().class, ErrorClass::Credentials);
}

#[test]
fn declaration_is_complete() {
    let d = Telegram::default().descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert_eq!(d.media.max_documents, 1);
    assert_eq!(d.verification, Verification::Unverified);
}
