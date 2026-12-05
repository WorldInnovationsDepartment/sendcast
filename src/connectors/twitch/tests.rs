//! Twitch against a stand-in serving both id.twitch.tv and api.twitch.tv.

use std::sync::Arc;

use serde_json::{Value, json};

use super::*;
use crate::core::validation::{Candidate, MediaRef, PartInput, validate_targets};
use crate::testing::{Reply, Standin};

async fn twitch() -> Standin {
    let s = Standin::start().await;
    s.on("POST", "/oauth2/token", |r| {
        let f = r.form();
        if f.get("grant_type").map(String::as_str) == Some("refresh_token") {
            return Reply::ok(json!({"access_token": "at-2", "refresh_token": "rt-2", "expires_in": 14000, "scope": ["user:write:chat", "moderator:manage:announcements"], "token_type": "bearer"}));
        }
        Reply::ok(json!({
            "access_token": "at-1", "refresh_token": "rt-1", "expires_in": 14124, "token_type": "bearer",
            "scope": ["moderator:manage:announcements", "user:write:chat"],
        }))
    });
    s.on("GET", "/helix/users", |r| {
        if r.headers.get("client-id").map(String::as_str) != Some("cid") {
            return Reply::json(401, json!({"error": "Unauthorized", "status": 401, "message": "Client ID and OAuth token do not match"}));
        }
        Reply::ok(json!({"data": [{
            "id": "141981764", "login": "danylo_live", "display_name": "Danylo_Live",
            "profile_image_url": "https://static-cdn.jtvnw.net/p.png",
        }]}))
    });
    s.on("POST", "/helix/chat/messages", |_| {
        Reply::ok(json!({"data": [{"message_id": "abc-123-def", "is_sent": true, "drop_reason": null}]}))
    });
    s.on("POST", "/helix/chat/announcements", |_| Reply::json(204, Value::Null));
    s
}

fn connector(s: &Standin) -> Twitch {
    Twitch::new(&s.base, &s.base)
}

fn keys() -> AppKeys {
    AppKeys { client_id: "cid".into(), client_secret: "csecret".into() }
}

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

fn cx(text: &str, options: Value) -> PublishCx {
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "141981764".into(),
            name: "Danylo_Live".into(),
            handle: Some("danylo_live".into()),
            settings: json!({}),
        },
        secret: json!({"access_token": "at-1", "client_id": "cid"}),
        app: None,
        content: TargetContent {
            target_id: "tgt_1".into(),
            parts: vec![Part { text: text.into(), media: vec![] }],
            options,
            publish_at: None,
            utc_offset_secs: 0,
        },
        progress: json!({}),
        sink: Arc::new(Sink),
    }
}

async fn app_with_account(s: &Standin) -> (Arc<crate::app::App>, tempfile::TempDir, String) {
    let (app, d) = crate::testing::test_app_using(vec![Arc::new(connector(s))]).await;
    crate::core::accounts::save_app_keys(&app, "twitch", "cid", "csecret").unwrap();
    let new = connector(s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap();
    let id = crate::core::accounts::save_new(&app, "twitch", new).unwrap()[0].id.clone();
    (app, d, id)
}

async fn report(
    app: &crate::app::App,
    acc: &str,
    shared: PartInput,
    options: Value,
) -> crate::core::validation::TargetReport {
    let c = Candidate { account_id: acc.into(), target_id: None, own: None, options };
    validate_targets(app, &shared, &[c], None).await.remove(0)
}

// ---------------------------------------------------------------------------------------------
// Streaming connectors say they send chat messages

#[tokio::test]
async fn the_connection_screen_says_posts_are_sent_as_chat_messages() {
    let s = twitch().await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    let d = connector(&s).descriptor();
    assert!(d.summary.contains("chat message") && d.summary.contains("announcement"), "{}", d.summary);
    assert!(d.before_you_start[0].contains("chat message"), "chat messages are stated first");

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = crate::server::router(app.clone());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let link = crate::core::auth::setup_link(&app).unwrap().unwrap();
    let token = link.split("token=").nth(1).unwrap();
    let session =
        crate::core::auth::complete_setup(&app, token, "correct horse battery", "Europe/Kyiv").unwrap();
    let page = reqwest::Client::new()
        .get(format!("{base}/accounts/connect/twitch"))
        .header("cookie", format!("{}={session}", crate::api::SESSION_COOKIE))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let limits = page.find("is sent as a chat message, or as an announcement").expect("the screen says so");
    let steps = page.find("Register Your Application").expect("the setup steps are shown");
    assert!(limits < steps, "what the target becomes comes before the steps");
}

// ---------------------------------------------------------------------------------------------
// Connect a Twitch channel

#[tokio::test]
async fn channel_connected_with_name_and_picture() {
    let s = twitch().await;
    let c = connector(&s);
    let url = c.authorize_url(&keys(), "https://me/cb", "st", "chal").unwrap();
    let q: std::collections::HashMap<_, _> =
        reqwest::Url::parse(&url).unwrap().query_pairs().into_owned().collect();
    assert_eq!(q["scope"], "user:write:chat moderator:manage:announcements", "only chat permissions");
    assert_eq!(q["code_challenge_method"], "S256");
    assert_eq!(q["client_id"], "cid");

    let a = c.complete_login(&http_client(), &keys(), "https://me/cb", "code-1", "ver-1").await.unwrap();
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].external_id, "141981764");
    assert_eq!(a[0].name, "Danylo_Live");
    assert_eq!(a[0].handle.as_deref(), Some("danylo_live"));
    assert_eq!(a[0].picture.as_deref(), Some("https://static-cdn.jtvnw.net/p.png"));
    assert!(a[0].has_refresh);
    assert_eq!(a[0].secret["client_id"], "cid");
    let f = s.calls("POST", "/oauth2/token")[0].form();
    assert_eq!(f["code_verifier"], "ver-1");
    assert_eq!(f["client_secret"], "csecret");
    assert_eq!(f["grant_type"], "authorization_code");
}

#[tokio::test]
async fn renewal_saves_the_new_tokens_and_a_refused_renewal_asks_to_reconnect() {
    let s = twitch().await;
    let c = connector(&s);
    let r = c
        .refresh(&http_client(), Some(&keys()), &json!({"access_token": "at-1", "refresh_token": "rt-1"}))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(r.secret["access_token"], "at-2");
    assert_eq!(r.secret["refresh_token"], "rt-2");
    assert_eq!(r.secret["client_id"], "cid");
    assert_eq!(r.expires_in, Some(14000));

    s.on("POST", "/oauth2/token", |_| {
        Reply::json(400, json!({"status": 400, "message": "Invalid refresh token"}))
    });
    let e = c.refresh(&http_client(), Some(&keys()), &json!({"refresh_token": "rt-gone"})).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("Invalid refresh token"), "{}", e.message);
    assert!(!e.message.contains("rt-gone"));
}

// ---------------------------------------------------------------------------------------------
// Send a Twitch chat message or announcement

#[tokio::test]
async fn a_chat_message_is_sent_to_the_channel() {
    let s = twitch().await;
    let mut cx = cx("Live in 10 minutes!", json!({}));
    let out = connector(&s).publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "abc-123-def".into(),
            url: Some("https://www.twitch.tv/danylo_live".into())
        }
    );
    let r = &s.calls("POST", "/helix/chat/messages")[0];
    assert_eq!(
        r.json(),
        json!({"broadcaster_id": "141981764", "sender_id": "141981764", "message": "Live in 10 minutes!"})
    );
    assert_eq!(r.headers["client-id"], "cid");
    assert_eq!(r.headers["authorization"], "Bearer at-1");

    // A retry after the step was done sends nothing new.
    connector(&s).publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/helix/chat/messages").len(), 1);
    assert!(!connector(&s).nothing_sent(&cx.progress));
}

#[tokio::test]
async fn a_purple_announcement() {
    let s = twitch().await;
    let mut cx = cx("We are live", json!({"announcement": true, "color": "purple"}));
    let out = connector(&s).publish(&mut cx).await.unwrap();
    let Outcome::Published { url, .. } = out else { panic!() };
    assert_eq!(url.as_deref(), Some("https://www.twitch.tv/danylo_live"));
    let r = &s.calls("POST", "/helix/chat/announcements")[0];
    assert_eq!(r.query["broadcaster_id"], "141981764");
    assert_eq!(r.query["moderator_id"], "141981764");
    assert_eq!(r.json(), json!({"message": "We are live", "color": "purple"}));
    assert!(s.calls("POST", "/helix/chat/messages").is_empty());
}

#[tokio::test]
async fn a_dropped_message_fails_with_twitchs_reason_and_can_be_retried() {
    let s = twitch().await;
    s.on("POST", "/helix/chat/messages", |_| {
        Reply::ok(json!({"data": [{"message_id": "", "is_sent": false, "drop_reason": {"code": "followers_only_mode", "message": "This room is in followers-only mode."}}]}))
    });
    let mut cx = cx("hello", json!({}));
    let e = connector(&s).publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("followers-only mode"), "{}", e.message);
    assert!(connector(&s).nothing_sent(&cx.progress));
}

#[tokio::test]
async fn a_rate_limit_waits_and_a_lost_answer_is_unknown() {
    let s = twitch().await;
    s.on("POST", "/helix/chat/messages", |_| {
        Reply::json(429, json!({"error": "Too Many Requests", "message": "slow down"}))
            .header("retry-after", "7")
    });
    let mut c1 = cx("hello", json!({}));
    let e = connector(&s).publish(&mut c1).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    assert_eq!(e.retry_after, Some(7));
    assert!(connector(&s).nothing_sent(&c1.progress));

    // A server that accepts the request and closes without answering: the outcome is unknown.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let _ = tokio::io::AsyncReadExt::read(&mut sock, &mut buf).await;
            drop(sock);
        }
    });
    let mut c2 = cx("hello", json!({}));
    let e = Twitch::new(&s.base, &dead).publish(&mut c2).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Unknown, "{e:?}");
    assert!(!connector(&s).nothing_sent(&c2.progress));
}

#[tokio::test]
async fn a_600_character_message_fails_validation_with_the_limit_of_500() {
    let s = twitch().await;
    let (app, _d, acc) = app_with_account(&s).await;
    let r = report(&app, &acc, PartInput { text: "a".repeat(600), media: vec![] }, json!({})).await;
    let p = r.problems.iter().find(|p| p.code == "text_too_long").expect("too long");
    assert!(p.message.contains("500"), "{}", p.message);
}

#[tokio::test]
async fn media_and_a_colour_without_an_announcement_are_refused_at_validation() {
    let s = twitch().await;
    let (app, _d, acc) = app_with_account(&s).await;
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.png");
    std::fs::write(&p, crate::media::tests::sample_png(4, 3)).unwrap();
    let m = app.media.ingest_path(&app.store, &p).await.unwrap();
    let shared = PartInput { text: "hi".into(), media: vec![MediaRef { id: m.id, alt: None }] };
    let r = report(&app, &acc, shared, json!({})).await;
    assert!(r.problems.iter().any(|p| p.code == "media_not_supported"), "{:?}", r.problems);

    let r =
        report(&app, &acc, PartInput { text: "hi".into(), media: vec![] }, json!({"color": "blue"})).await;
    assert!(r.problems.iter().any(|p| p.code == "color_without_announcement"), "{:?}", r.problems);

    let r = report(
        &app,
        &acc,
        PartInput { text: "hi".into(), media: vec![] },
        json!({"announcement": true, "color": "pink"}),
    )
    .await;
    assert!(
        r.problems.iter().any(|p| p.path.as_deref().is_some_and(|x| x.ends_with("options.color"))),
        "{:?}",
        r.problems
    );
}
