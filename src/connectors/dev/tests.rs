//! DEV against a stand-in serving a Forem site's API.

use std::sync::Arc;

use serde_json::{Value, json};

use super::*;
use crate::core::validation::{Candidate, PartInput, validate_targets};
use crate::testing::{Reply, Standin};

const KEY: &str = "dev-key-123";

async fn forem() -> Standin {
    let s = Standin::start().await;
    s.on("GET", "/api/users/me", |r| {
        if r.headers.get("api-key").map(String::as_str) != Some(KEY) {
            return Reply::json(401, json!({"error": "unauthorized", "status": 401}));
        }
        Reply::ok(json!({"id": 1234, "username": "danylo", "name": "Danylo", "profile_image": "https://media.dev.to/p.png"}))
    });
    s.on("POST", "/api/articles", |_| {
        Reply::json(201, json!({"id": 3001, "url": "https://dev.to/danylo/hello-4kd2", "published": true}))
    });
    s
}

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

fn fields(s: &Standin) -> Value {
    json!({"api_key": KEY, "base_url": format!("{}/", s.base)})
}

async fn cx(s: &Standin, text: &str, options: Value) -> PublishCx {
    let acc = Dev.connect_credentials(&http_client(), &fields(s)).await.unwrap().remove(0);
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: acc.external_id,
            name: acc.name,
            handle: acc.handle,
            settings: json!({}),
        },
        secret: acc.secret,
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
    let (app, d) = crate::testing::test_app_using(vec![Arc::new(Dev)]).await;
    let new = Dev.connect_credentials(&http_client(), &fields(s)).await.unwrap();
    let id = crate::core::accounts::save_new(&app, "dev", new).unwrap()[0].id.clone();
    (app, d, id)
}

async fn report(
    app: &crate::app::App,
    acc: &str,
    text: &str,
    options: Value,
) -> crate::core::validation::TargetReport {
    let shared = PartInput { text: text.into(), media: vec![] };
    let c = Candidate { account_id: acc.into(), target_id: None, own: None, options };
    validate_targets(app, &shared, &[c], None).await.remove(0)
}

// ---------------------------------------------------------------------------------------------
// Declaration and login

#[test]
fn declaration_is_complete() {
    let d = Dev.descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert_eq!(d.hosts, vec!["dev.to".to_string(), ENTERED_ADDRESS.to_string()]);
    assert_eq!(d.verification, Verification::Unverified);
    assert_eq!(d.media.max_images + d.media.max_videos + d.media.max_documents, 0);
    let base = d.login_fields.iter().find(|f| f.name == "base_url").unwrap();
    assert_eq!(base.default, Some(json!("https://dev.to")));
    assert!(!base.required);
}

#[tokio::test]
async fn connects_with_an_api_key_on_the_entered_forem_site() {
    let s = forem().await;
    let acc = Dev.connect_credentials(&http_client(), &fields(&s)).await.unwrap().remove(0);
    let host = reqwest::Url::parse(&s.base).unwrap().host_str().unwrap().to_string();
    assert_eq!(acc.external_id, format!("{host}:1234"));
    assert_eq!((acc.name.as_str(), acc.handle.as_deref()), ("Danylo", Some("danylo")));
    assert_eq!(acc.secret, json!({"base_url": s.base, "api_key": KEY}));
    assert!(!acc.settings.to_string().contains(KEY));
    let me = &s.calls("GET", "/api/users/me")[0];
    assert_eq!(me.headers["accept"], "application/vnd.forem.api-v1+json");
}

#[test]
fn the_forem_address_defaults_to_dev_and_must_be_https() {
    assert_eq!(forem_address("").unwrap(), "https://dev.to");
    assert_eq!(forem_address("  ").unwrap(), "https://dev.to");
    assert_eq!(forem_address("community.example.org/").unwrap(), "https://community.example.org");
    assert_eq!(forem_address("https://dev.to/").unwrap(), "https://dev.to");
    for bad in ["ftp://dev.to", "javascript:alert(1)", "https://dev.to/?a=1"] {
        assert_eq!(forem_address(bad).unwrap_err().class, ErrorClass::Invalid, "{bad}");
    }
    // The API key goes with every request: plain http only where it does not leave this machine.
    let e = forem_address("http://community.example.org").unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("not an https address"), "{}", e.message);
    for local in ["http://localhost:3000", "http://127.0.0.1:8080", "http://[::1]:9000"] {
        assert_eq!(forem_address(local).unwrap(), local);
    }
}

#[test]
fn an_account_stored_with_a_plain_http_address_is_refused_before_sending_the_key() {
    let e =
        Forem::from_secret(&json!({"base_url": "http://community.example.org", "api_key": KEY})).unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(Forem::from_secret(&json!({"base_url": "http://127.0.0.1:1", "api_key": KEY})).is_ok());
    assert!(Forem::from_secret(&json!({"base_url": "https://dev.to", "api_key": KEY})).is_ok());
}

#[tokio::test]
async fn a_refused_key_is_a_credentials_error_saying_where_to_create_one() {
    let s = forem().await;
    let e = Dev
        .connect_credentials(&http_client(), &json!({"api_key": "wrong", "base_url": s.base}))
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("unauthorized"), "{}", e.message);
    assert!(e.hint.unwrap().contains("Settings → Extensions"));
    assert!(!e.message.contains("wrong"));
}

#[tokio::test]
async fn an_address_that_is_not_a_forem_site_is_refused() {
    let s = Standin::start().await;
    s.on("GET", "/api/users/me", |_| Reply::bytes(200, "text/html", b"<html>hi</html>".to_vec()));
    let e = Dev
        .connect_credentials(&http_client(), &json!({"api_key": KEY, "base_url": s.base}))
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.hint.unwrap().contains("No Forem API"));
}

// ---------------------------------------------------------------------------------------------
// Validation

#[tokio::test]
async fn five_tags_fail_validation_with_the_limit_of_four() {
    let s = forem().await;
    let (app, _d, acc) = app_with_account(&s).await;
    let r = report(&app, &acc, "Body", json!({"title": "T", "tags": ["a", "b", "c", "d", "e"]})).await;
    let p = r.problems.iter().find(|p| p.code == "too_many_tags").expect("too many tags");
    assert!(p.message.contains("at most 4"), "{}", p.message);
    assert_eq!(p.path.as_deref(), Some(format!("targets[{acc}].options.tags").as_str()));
    let r =
        report(&app, &acc, "Body", json!({"title": "T", "tags": ["#rust", " webdev ", "", "a", "b"]})).await;
    assert!(r.problems.is_empty(), "an empty tag is dropped, leaving four: {:?}", r.problems);
    assert_eq!(r.options["tags"], json!(["rust", "webdev", "a", "b"]));
}

#[tokio::test]
async fn no_title_and_bad_addresses_fail_validation() {
    let s = forem().await;
    let (app, _d, acc) = app_with_account(&s).await;
    let r = report(&app, &acc, "Body", json!({})).await;
    assert!(r.problems.iter().any(|p| p.code == "missing_option"
        && p.path.as_deref() == Some(format!("targets[{acc}].options.title").as_str())));
    let r = report(
        &app,
        &acc,
        "Body",
        json!({"title": "T", "canonical_url": "example.com/a", "main_image": "ftp://x/y.png"}),
    )
    .await;
    let bad: Vec<_> = r.problems.iter().filter(|p| p.code == "bad_address").collect();
    assert_eq!(bad.len(), 2, "{:?}", r.problems);
}

#[tokio::test]
async fn front_matter_at_the_start_of_the_body_is_a_warning() {
    let s = forem().await;
    let (app, _d, acc) = app_with_account(&s).await;
    let r = report(&app, &acc, "---\ntitle: Other\n---\nBody", json!({"title": "T"})).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(r.warnings[0].code, "dev_front_matter");
    assert!(report(&app, &acc, "Body\n---\n", json!({"title": "T"})).await.warnings.is_empty());
}

// ---------------------------------------------------------------------------------------------
// Publishing

#[tokio::test]
async fn an_article_carries_markdown_tags_canonical_address_and_series() {
    let s = forem().await;
    let md = "# Heading\n\n- one\n- two\n\n```rust\nfn main() {}\n```";
    let options = json!({
        "title": "Hello", "tags": ["rust", "webdev"], "canonical_url": "https://danylovorvul.com/blog/hello/",
        "series": "Building Sendcast", "description": "One line",
    });
    let mut c = cx(&s, md, options).await;
    assert!(Dev.nothing_sent(&c.progress));
    let out = Dev.publish(&mut c).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published { id: "3001".into(), url: Some("https://dev.to/danylo/hello-4kd2".into()) }
    );
    let r = &s.calls("POST", "/api/articles")[0];
    assert_eq!(r.headers["api-key"], KEY);
    assert_eq!(r.headers["accept"], "application/vnd.forem.api-v1+json");
    let a = &r.json()["article"];
    assert_eq!(a["title"], "Hello");
    assert_eq!(a["body_markdown"], md, "markdown is sent as it is");
    assert_eq!(a["published"], true);
    assert_eq!(a["tags"], "rust,webdev");
    assert_eq!(a["canonical_url"], "https://danylovorvul.com/blog/hello/");
    assert_eq!(a["series"], "Building Sendcast");
    assert_eq!(a["description"], "One line");
    assert!(a.get("main_image").is_none());
}

#[tokio::test]
async fn a_draft_is_created_unpublished() {
    let s = forem().await;
    let mut c = cx(&s, "Body", json!({"title": "Later", "draft": true})).await;
    Dev.publish(&mut c).await.unwrap();
    let a = &s.calls("POST", "/api/articles")[0].json()["article"];
    assert_eq!(a["published"], false);
    assert!(a.get("tags").is_none());
}

#[tokio::test]
async fn a_published_article_is_not_created_again_on_retry() {
    let s = forem().await;
    let mut c = cx(&s, "Body", json!({"title": "Once"})).await;
    Dev.publish(&mut c).await.unwrap();
    let again = Dev.publish(&mut c).await.unwrap();
    assert_eq!(
        again,
        Outcome::Published { id: "3001".into(), url: Some("https://dev.to/danylo/hello-4kd2".into()) }
    );
    assert_eq!(s.calls("POST", "/api/articles").len(), 1);
    assert!(!Dev.nothing_sent(&c.progress));
}

#[tokio::test]
async fn a_refused_article_carries_the_platform_message_and_may_be_retried() {
    let s = forem().await;
    s.on("POST", "/api/articles", |_| {
        Reply::json(422, json!({"error": "Canonical url has already been taken", "status": 422}))
    });
    let mut c = cx(&s, "Body", json!({"title": "Dup", "canonical_url": "https://a.example/x"})).await;
    let e = Dev.publish(&mut c).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("Canonical url has already been taken"), "{}", e.message);
    assert!(e.hint.is_some());
    assert!(Dev.nothing_sent(&c.progress), "refused: no article exists");
}

#[tokio::test]
async fn a_rate_limit_waits_as_dev_asks() {
    let s = forem().await;
    s.on("POST", "/api/articles", |_| {
        Reply::json(429, json!({"error": "Rate limit reached, try again in 30 seconds", "status": 429}))
            .header("retry-after", "30")
    });
    let mut c = cx(&s, "Body", json!({"title": "Fast"})).await;
    let e = Dev.publish(&mut c).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    assert_eq!(e.retry_after, Some(30));
}

#[test]
fn a_lost_answer_while_posting_is_not_retried_blindly() {
    assert!(!Dev.nothing_sent(&json!({"posting": true})));
    assert!(Dev.nothing_sent(&json!({})));
}
