//! Kick against a stand-in serving both id.kick.com and api.kick.com.

use std::sync::Arc;

use serde_json::{Value, json};

use super::*;
use crate::core::validation::{Candidate, MediaRef, PartInput, validate_targets};
use crate::testing::{Reply, Standin};

async fn kick() -> Standin {
    let s = Standin::start().await;
    s.on("POST", "/oauth/token", |r| {
        if r.form().get("grant_type").map(String::as_str) == Some("refresh_token") {
            return Reply::ok(json!({"access_token": "k-at-2", "refresh_token": "k-rt-2", "expires_in": 7200, "token_type": "Bearer", "scope": "user:read channel:read chat:write"}));
        }
        Reply::ok(json!({"access_token": "k-at-1", "refresh_token": "k-rt-1", "expires_in": 7200, "token_type": "Bearer", "scope": "user:read channel:read chat:write"}))
    });
    s.on("GET", "/public/v1/users", |_| {
        Reply::ok(json!({"data": [{"user_id": 4377088, "name": "Danylo_Live", "email": "d@example.com", "profile_picture": "https://files.kick.com/p.webp"}], "message": "OK"}))
    });
    s.on("GET", "/public/v1/channels", |_| {
        Reply::ok(json!({"data": [{"broadcaster_user_id": 4377088, "slug": "danylo-live"}], "message": "OK"}))
    });
    s.on("POST", "/public/v1/chat", |_| {
        Reply::ok(json!({"data": {"is_sent": true, "message_id": "6d4e4ad6-6a8f-4b4f-9d0e-0b5f6b5a1c11"}, "message": "OK"}))
    });
    s
}

fn connector(s: &Standin) -> Kick {
    Kick::new(&s.base, &s.base)
}

fn keys() -> AppKeys {
    AppKeys { client_id: "kcid".into(), client_secret: "ksecret".into() }
}

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

fn cx(text: &str) -> PublishCx {
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "4377088".into(),
            name: "Danylo_Live".into(),
            handle: Some("danylo-live".into()),
            settings: json!({}),
        },
        secret: json!({"access_token": "k-at-1"}),
        app: None,
        content: TargetContent {
            target_id: "tgt_1".into(),
            parts: vec![Part { text: text.into(), media: vec![] }],
            options: json!({}),
            publish_at: None,
            utc_offset_secs: 0,
        },
        progress: json!({}),
        sink: Arc::new(Sink),
    }
}

async fn app_with_account(s: &Standin) -> (Arc<crate::app::App>, tempfile::TempDir, String) {
    let (app, d) = crate::testing::test_app_using(vec![Arc::new(connector(s))]).await;
    crate::core::accounts::save_app_keys(&app, "kick", "kcid", "ksecret").unwrap();
    let new = connector(s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap();
    let id = crate::core::accounts::save_new(&app, "kick", new).unwrap()[0].id.clone();
    (app, d, id)
}

#[test]
fn kick_says_it_sends_chat_messages_first() {
    let d = Kick::default().descriptor();
    assert!(d.summary.contains("chat message"));
    assert!(d.before_you_start[0].contains("chat message") && d.before_you_start[0].contains("not a post"));
}

#[tokio::test]
async fn channel_connected_with_pkce_and_its_address() {
    let s = kick().await;
    let c = connector(&s);
    let url = c.authorize_url(&keys(), "https://me/cb", "st", "chal").unwrap();
    let q: std::collections::HashMap<_, _> =
        reqwest::Url::parse(&url).unwrap().query_pairs().into_owned().collect();
    assert_eq!(q["code_challenge"], "chal");
    assert_eq!(q["scope"], "user:read channel:read chat:write");

    let a = c.complete_login(&http_client(), &keys(), "https://me/cb", "code-1", "ver-1").await.unwrap();
    assert_eq!(a[0].external_id, "4377088");
    assert_eq!(a[0].name, "Danylo_Live");
    assert_eq!(a[0].handle.as_deref(), Some("danylo-live"));
    assert_eq!(a[0].picture.as_deref(), Some("https://files.kick.com/p.webp"));
    assert!(a[0].has_refresh);
    let f = s.calls("POST", "/oauth/token")[0].form();
    assert_eq!(f["code_verifier"], "ver-1");
    assert_eq!(f["client_secret"], "ksecret");
}

#[tokio::test]
async fn renewal_saves_the_new_tokens_and_a_refused_renewal_asks_to_reconnect() {
    let s = kick().await;
    let c = connector(&s);
    let r =
        c.refresh(&http_client(), Some(&keys()), &json!({"refresh_token": "k-rt-1"})).await.unwrap().unwrap();
    assert_eq!(r.secret["access_token"], "k-at-2");
    assert_eq!(r.secret["refresh_token"], "k-rt-2");
    s.on("POST", "/oauth/token", |_| Reply::json(400, json!({"error": "Invalid request"})));
    let e =
        c.refresh(&http_client(), Some(&keys()), &json!({"refresh_token": "k-rt-old"})).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("Invalid request"));
}

#[tokio::test]
async fn message_sent_records_the_channels_address() {
    let s = kick().await;
    let mut cx = cx("Going live soon");
    let out = connector(&s).publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "6d4e4ad6-6a8f-4b4f-9d0e-0b5f6b5a1c11".into(),
            url: Some("https://kick.com/danylo-live".into())
        }
    );
    let r = &s.calls("POST", "/public/v1/chat")[0];
    assert_eq!(
        r.json(),
        json!({"type": "user", "content": "Going live soon", "broadcaster_user_id": 4377088})
    );
    assert_eq!(r.headers["authorization"], "Bearer k-at-1");
    connector(&s).publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/public/v1/chat").len(), 1, "a retry sends nothing new");
}

#[tokio::test]
async fn refusals_carry_kicks_message_and_a_rate_limit_waits() {
    let s = kick().await;
    s.on("POST", "/public/v1/chat", |_| {
        Reply::json(403, json!({"message": "chat is in followers only mode", "data": null}))
    });
    let mut c = cx("hi");
    let e = connector(&s).publish(&mut c).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("followers only"), "{}", e.message);
    assert!(connector(&s).nothing_sent(&c.progress));

    s.on("POST", "/public/v1/chat", |_| {
        Reply::json(429, json!({"message": "Too Many Requests"})).header("retry-after", "12")
    });
    let e = connector(&s).publish(&mut c).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    assert_eq!(e.retry_after, Some(12));

    s.on("POST", "/public/v1/chat", |_| Reply::json(401, json!({"message": "Unauthorized"})));
    let e = connector(&s).publish(&mut c).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
}

#[tokio::test]
async fn graphemes_are_counted_and_media_is_refused_at_validation() {
    let s = kick().await;
    let (app, _d, acc) = app_with_account(&s).await;
    let account = AccountView {
        id: acc.clone(),
        external_id: "4377088".into(),
        name: "x".into(),
        handle: None,
        settings: json!({}),
    };
    // A family emoji is one character to Kick.
    assert_eq!(connector(&s).count("👨‍👩‍👧", &account).length, 1);

    let c = |text: String, media| Candidate {
        account_id: acc.clone(),
        target_id: None,
        own: Some(vec![PartInput { text, media }]),
        options: json!({}),
    };
    let shared = PartInput { text: "x".into(), media: vec![] };
    let r = &validate_targets(&app, &shared, &[c("a".repeat(501), vec![])], None).await[0];
    assert!(
        r.problems.iter().any(|p| p.code == "text_too_long" && p.message.contains("500")),
        "{:?}",
        r.problems
    );
    // 300 graphemes (a thumbs-up with a skin tone is one), but 2400 bytes.
    let r = &validate_targets(&app, &shared, &[c("👍🏽".repeat(300), vec![])], None).await[0];
    assert!(r.problems.iter().any(|p| p.message.contains("2048 bytes")), "{:?}", r.problems);

    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.png");
    std::fs::write(&p, crate::media::tests::sample_png(4, 3)).unwrap();
    let m = app.media.ingest_path(&app.store, &p).await.unwrap();
    let r = &validate_targets(&app, &shared, &[c("hi".into(), vec![MediaRef { id: m.id, alt: None }])], None)
        .await[0];
    assert!(r.problems.iter().any(|p| p.code == "media_not_supported"), "{:?}", r.problems);
}
