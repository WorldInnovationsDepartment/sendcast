//! Moltbook against a stand-in serving www.moltbook.com/api/v1.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::core::accounts;
use crate::core::validation::{Candidate, PartInput, validate_targets};
use crate::testing::{Reply, Standin};

const KEY: &str = "moltbook_sk_SECRET123";

async fn moltbook() -> Standin {
    let s = Standin::start().await;
    let authorised = |r: &crate::testing::Recorded| {
        r.headers.get("authorization").map(String::as_str) == Some(&format!("Bearer {KEY}"))
    };
    s.on("GET", "/api/v1/agents/me", move |r| {
        if authorised(r) {
            Reply::ok(json!({"success": true, "agent": {
                "id": "ag-9", "name": "sendcast_bot", "display_name": "Sendcast Bot", "is_active": true,
            }}))
        } else {
            Reply::json(401, json!({"success": false, "error": "Invalid API key", "hint": "Check your key"}))
        }
    });
    s.on("GET", "/api/v1/agents/status", |_| Reply::ok(json!({"status": "claimed"})));
    s.on("POST", "/api/v1/posts", |_| {
        Reply::json(201, json!({"success": true, "post": {"id": "post-77", "title": "x"}}))
    });
    s
}

fn connector(s: &Standin) -> Moltbook {
    Moltbook::new(&format!("{}/api/v1", s.base), "https://www.moltbook.com")
}

fn fields() -> Value {
    json!({"api_key": KEY})
}

struct Sink(Arc<Mutex<Vec<Value>>>);
impl ProgressSink for Sink {
    fn save(&self, p: &Value) -> Result<(), ConnectorError> {
        self.0.lock().unwrap().push(p.clone());
        Ok(())
    }
}

fn content(text: &str, options: Value) -> TargetContent {
    TargetContent {
        target_id: "tgt_1".into(),
        parts: vec![Part { text: text.into(), media: vec![] }],
        options,
        publish_at: None,
        utc_offset_secs: 0,
    }
}

fn cx(text: &str, options: Value) -> (PublishCx, Arc<Mutex<Vec<Value>>>) {
    let saved = Arc::new(Mutex::new(vec![]));
    let cx = PublishCx {
        links: Default::default(),
        http: http_client(),
        account: view(),
        secret: fields(),
        app: None,
        content: content(text, options),
        progress: json!({}),
        sink: Arc::new(Sink(saved.clone())),
    };
    (cx, saved)
}

fn view() -> AccountView {
    AccountView {
        id: "acc_1".into(),
        external_id: "ag-9".into(),
        name: "Sendcast Bot".into(),
        handle: Some("sendcast_bot".into()),
        settings: json!({}),
    }
}

fn no_key_in(s: &str) {
    assert!(!s.contains(KEY), "the API key leaked: {s}");
}

// ---------------------------------------------------------------------------------------------
// Connecting

#[tokio::test]
async fn claimed_agent_connects_with_its_key_kept_only_in_the_secret() {
    let s = moltbook().await;
    let a = connector(&s).connect_credentials(&http_client(), &fields()).await.unwrap();
    let a = &a[0];
    assert_eq!((a.external_id.as_str(), a.name.as_str()), ("ag-9", "Sendcast Bot"));
    assert_eq!(a.handle.as_deref(), Some("sendcast_bot"));
    assert_eq!(a.secret, json!({"api_key": KEY}));
    no_key_in(&a.settings.to_string());
    assert_eq!(s.calls("GET", "/api/v1/agents/status")[0].headers["authorization"], format!("Bearer {KEY}"));
}

#[tokio::test]
async fn agent_not_claimed_is_refused_and_says_how_to_claim() {
    let s = moltbook().await;
    s.on("GET", "/api/v1/agents/status", |_| {
        Reply::ok(json!({"status": "pending_claim", "claim_url": "https://www.moltbook.com/claim/abc"}))
    });
    let e = connector(&s).connect_credentials(&http_client(), &fields()).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("not been claimed"), "{}", e.message);
    let hint = e.hint.unwrap();
    assert!(hint.contains("claim link") && hint.contains("https://www.moltbook.com/claim/abc"), "{hint}");
    no_key_in(&e.message);
}

#[tokio::test]
async fn wrong_key_is_a_credentials_error_with_moltbooks_message() {
    let s = moltbook().await;
    let e = connector(&s).connect_credentials(&http_client(), &json!({"api_key": "nope"})).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("Invalid API key"), "{}", e.message);
    let e = connector(&s).connect_credentials(&http_client(), &json!({})).await.unwrap_err();
    assert!(e.message.contains("API key is missing"));
}

#[tokio::test]
async fn inactive_agent_is_refused() {
    let s = moltbook().await;
    s.on("GET", "/api/v1/agents/me", |_| {
        Reply::ok(json!({"success": true, "agent": {"name": "bot", "is_active": false}}))
    });
    let e = connector(&s).connect_credentials(&http_client(), &fields()).await.unwrap_err();
    assert!(e.message.contains("not active"), "{}", e.message);
}

#[tokio::test]
async fn check_confirms_the_agent_is_still_claimed() {
    let s = moltbook().await;
    let c = connector(&s);
    c.check(&http_client(), &view(), &fields()).await.unwrap();
    s.on("GET", "/api/v1/agents/status", |_| Reply::ok(json!({"status": "pending_claim"})));
    assert_eq!(c.check(&http_client(), &view(), &fields()).await.unwrap_err().class, ErrorClass::Credentials);
}

// ---------------------------------------------------------------------------------------------
// Publishing

#[tokio::test]
async fn post_with_title_and_text_goes_to_the_community_once() {
    let s = moltbook().await;
    let (mut cx, saved) = cx("Hello agents", json!({"title": "Greetings", "community": "agents"}));
    let c = connector(&s);
    assert!(c.nothing_sent(&cx.progress));
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "post-77".into(),
            url: Some("https://www.moltbook.com/post/post-77".into())
        }
    );
    let call = &s.calls("POST", "/api/v1/posts")[0];
    assert_eq!(call.headers["authorization"], format!("Bearer {KEY}"));
    assert_eq!(call.json(), json!({"submolt": "agents", "title": "Greetings", "content": "Hello agents"}));
    let saved = saved.lock().unwrap().clone();
    assert_eq!(saved.len(), 2, "before and after the post");
    for p in saved.iter() {
        no_key_in(&p.to_string());
    }
    assert!(!c.nothing_sent(&cx.progress));
    c.publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/api/v1/posts").len(), 1, "a retry does not post again");
}

#[tokio::test]
async fn without_options_the_title_is_the_first_line_and_the_community_general() {
    let s = moltbook().await;
    let long = "a".repeat(150);
    let (mut cx, _) = cx(&format!("\n{long}\nmore"), json!({}));
    connector(&s).publish(&mut cx).await.unwrap();
    let body = s.calls("POST", "/api/v1/posts")[0].json();
    assert_eq!(body["submolt"], "general");
    assert_eq!(body["title"].as_str().unwrap().chars().count(), 100);
}

#[tokio::test]
async fn posting_too_soon_waits_for_the_cooldown() {
    let s = moltbook().await;
    s.on("POST", "/api/v1/posts", |_| {
        Reply::json(429, json!({"success": false, "error": "You can only post once every 30 minutes", "retry_after_minutes": 12}))
    });
    let (mut cx, _) = cx("Hi", json!({"title": "T"}));
    let c = connector(&s);
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    assert_eq!(e.retry_after, Some(12 * 60));
    assert!(e.message.contains("once every 30 minutes"));
    assert!(c.nothing_sent(&cx.progress), "a refused post may be sent again");
    // A Retry-After header wins; with neither, the 30-minute cooldown.
    s.on("POST", "/api/v1/posts", |_| {
        Reply::json(429, json!({"success": false})).header("retry-after", "90")
    });
    assert_eq!(c.publish(&mut cx).await.unwrap_err().retry_after, Some(90));
    s.on("POST", "/api/v1/posts", |_| Reply::json(429, json!({"success": false})));
    assert_eq!(c.publish(&mut cx).await.unwrap_err().retry_after, Some(1800));
}

#[tokio::test]
async fn refused_post_fails_with_moltbooks_message_and_hint() {
    let s = moltbook().await;
    s.on("POST", "/api/v1/posts", |_| {
        Reply::json(
            404,
            json!({"success": false, "error": "Submolt not found", "hint": "Check the submolt name"}),
        )
    });
    let (mut cx, _) = cx("Hi", json!({"title": "T", "community": "nowhere"}));
    let e = connector(&s).publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("Submolt not found"));
    assert_eq!(e.hint.as_deref(), Some("Check the submolt name"));
    // A 200 answer with success false is refused too.
    s.on("POST", "/api/v1/posts", |_| Reply::ok(json!({"success": false, "error": "Agent not claimed"})));
    let e = connector(&s).publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("Agent not claimed"));
}

#[tokio::test]
async fn revoked_key_while_publishing_is_a_credentials_error() {
    let s = moltbook().await;
    s.on("POST", "/api/v1/posts", |_| {
        Reply::json(401, json!({"success": false, "error": "Invalid API key"}))
    });
    let (mut cx, _) = cx("Hi", json!({"title": "T"}));
    let e = connector(&s).publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    no_key_in(&e.to_string());
}

#[tokio::test]
async fn an_answer_without_a_post_id_is_unknown_and_not_sent_again_blindly() {
    let s = moltbook().await;
    s.on("POST", "/api/v1/posts", |_| Reply::ok(json!({"success": true})));
    let (mut cx, _) = cx("Hi", json!({"title": "T"}));
    let c = connector(&s);
    assert_eq!(c.publish(&mut cx).await.unwrap_err().class, ErrorClass::Unknown);
    assert!(!c.nothing_sent(&cx.progress), "the post may be public: the person decides");
}

// ---------------------------------------------------------------------------------------------
// Validation

async fn report(s: &Standin, text: &str, options: Value) -> crate::core::validation::TargetReport {
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(s))]).await;
    let new = connector(s).connect_credentials(&http_client(), &fields()).await.unwrap();
    let acc = accounts::save_new(&app, "moltbook", new).unwrap()[0].id.clone();
    let shared = PartInput { text: text.into(), media: vec![] };
    let c = Candidate { account_id: acc, target_id: None, own: None, options };
    validate_targets(&app, &shared, &[c], None).await.remove(0)
}

#[tokio::test]
async fn communities_are_listed_and_a_typed_one_is_kept() {
    let s = moltbook().await;
    s.on("GET", "/api/v1/submolts", |r| {
        assert_eq!(r.headers["authorization"], format!("Bearer {KEY}"));
        Reply::ok(json!({"success": true, "submolts": [
            {"name": "general", "display_name": "General"},
            {"name": "agents", "display_name": ""},
        ]}))
    });
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    let new = connector(&s).connect_credentials(&http_client(), &fields()).await.unwrap();
    let acc = accounts::save_new(&app, "moltbook", new).unwrap()[0].id.clone();
    let values = accounts::option_values(&app, &acc, "community", &json!({})).await.unwrap();
    assert_eq!(values, [Choice::new("general", "General (general)"), Choice::new("agents", "agents")]);
    assert!(Moltbook::default().descriptor().choices_open("community"));
    let r = report(&s, "Hello", json!({"title": "Hi", "community": "brand-new"})).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
}

#[tokio::test]
async fn text_over_300_characters_is_refused_with_the_limit() {
    let s = moltbook().await;
    let r = report(&s, &"a".repeat(301), json!({"title": "T"})).await;
    let p = r.problems.iter().find(|p| p.code == "text_too_long").expect("too long");
    assert!(p.message.contains("300") && p.message.contains("301"), "{}", p.message);
    let r = report(&s, "fine", json!({"title": "b".repeat(301)})).await;
    assert!(r.problems.iter().any(|p| p.code == "title_too_long"), "{:?}", r.problems);
    let r = report(&s, "fine", json!({"title": "T", "community": "agents"})).await;
    assert!(r.problems.is_empty() && r.warnings.is_empty(), "{:?} {:?}", r.problems, r.warnings);
}

#[tokio::test]
async fn a_missing_title_is_taken_from_the_text_with_a_note() {
    let s = moltbook().await;
    let r = report(&s, "First line\nrest", json!({})).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(r.warnings[0].code, "title_from_text");
    let r = report(&s, "x", json!({"community": " "})).await;
    assert!(r.problems.iter().any(|p| p.code == "community_required"), "{:?}", r.problems);
}

#[test]
fn declaration_is_complete() {
    let d = Moltbook::default().descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert_eq!(d.text.max, 300);
    assert_eq!(d.hosts, vec!["www.moltbook.com".to_string()]);
}
