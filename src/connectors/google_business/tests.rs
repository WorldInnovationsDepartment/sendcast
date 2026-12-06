//! Google Business Profile against one stand-in serving Google's login, token, account
//! management, business information and local post addresses.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::core::oauth::{Callback, Completed, Started};
use crate::core::validation::{Candidate, MediaRef, PartInput, validate_targets};
use crate::media::MediaKind;
use crate::testing::{Reply, Standin};

async fn google_standin() -> Standin {
    let s = Standin::start().await;
    s.on("POST", "/token", |_| {
        Reply::ok(
            json!({"access_token": "ya29.b", "refresh_token": "1//rt", "expires_in": 3599, "scope": SCOPE}),
        )
    });
    s.on("GET", "/v1/accounts", |r| {
        if r.query.contains_key("pageToken") {
            Reply::ok(json!({"accounts": [{"name": "accounts/2", "accountName": "Second"}]}))
        } else {
            Reply::ok(
                json!({"accounts": [{"name": "accounts/1", "accountName": "Café"}], "nextPageToken": "n"}),
            )
        }
    });
    s.on("GET", "/v1/accounts/1/locations", |r| {
        assert!(r.query["readMask"].contains("title"));
        Reply::ok(json!({"locations": [
            {"name": "locations/11", "title": "Café Centre", "storefrontAddress": {"addressLines": ["Khreshchatyk 1"], "locality": "Kyiv"}},
            {"name": "locations/12", "title": "Café Podil"},
        ]}))
    });
    s.on("GET", "/v1/accounts/2/locations", |_| {
        Reply::ok(json!({"locations": [{"name": "locations/21", "title": "Bakery"}]}))
    });
    s.on("GET", "/v1/locations/{}", |_| Reply::ok(json!({"name": "locations/11", "title": "Café Centre"})));
    s.on("POST", "/v4/accounts/1/locations/11/localPosts", |r| {
        Reply::ok(json!({
            "name": "accounts/1/locations/11/localPosts/555",
            "state": "LIVE",
            "searchUrl": "https://local.google.com/place?id=1&use=posts&lpsid=555",
            "summary": r.json()["summary"],
        }))
    });
    s
}

fn connector(s: &Standin) -> GoogleBusiness {
    GoogleBusiness::new(&s.base)
}

fn keys() -> AppKeys {
    AppKeys { client_id: "cid.apps.googleusercontent.com".into(), client_secret: "gsecret".into() }
}

struct Saved(Arc<Mutex<Vec<Value>>>);
impl ProgressSink for Saved {
    fn save(&self, p: &Value) -> Result<(), ConnectorError> {
        self.0.lock().unwrap().push(p.clone());
        Ok(())
    }
}

/// The public address the test links are made under.
const LINKS: &str = "https://sendcast.example";

fn cx(text: &str, options: Value) -> PublishCx {
    PublishCx {
        links: crate::links::MediaLinks::for_tests(LINKS),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "accounts/1/locations/11".into(),
            name: "Café Centre".into(),
            handle: None,
            settings: json!({}),
        },
        secret: json!({"access_token": "ya29.b", "refresh_token": "1//rt"}),
        app: Some(keys()),
        content: TargetContent {
            target_id: "tgt_1".into(),
            parts: vec![Part { text: text.into(), media: vec![] }],
            options,
            publish_at: None,
            utc_offset_secs: 0,
        },
        progress: json!({}),
        sink: Arc::new(Saved(Arc::new(Mutex::new(vec![])))),
    }
}

/// Start and finish a browser login for `connector` in `app`.
async fn login(app: &crate::app::App, connector: &str) -> Result<Completed, crate::error::Error> {
    let Started::Browser { url, .. } = crate::core::oauth::start(app, connector, None).await? else {
        panic!("a browser login")
    };
    let q = crate::testing::parse_query(url.split('?').nth(1).unwrap());
    let cb = Callback { code: Some("4/c".into()), state: Some(q["state"].clone()), ..Default::default() };
    crate::core::oauth::finish(app, connector, &cb).await
}

// ---------------------------------------------------------------------------------------------
// One Google project, login and location choice

#[tokio::test]
async fn the_second_google_connector_reuses_the_keys_and_shows_its_redirect_address() {
    let s = google_standin().await;
    let (app, _d) = crate::testing::test_app_using(vec![
        Arc::new(crate::connectors::youtube::YouTube::new(&s.base, google::PIECE_UNIT)),
        Arc::new(connector(&s)),
    ])
    .await;
    // Keys entered while connecting YouTube.
    let saved =
        crate::core::accounts::save_app_keys(&app, "youtube", "cid.apps.googleusercontent.com", "gsecret")
            .unwrap();
    assert_eq!(saved.connector, "google");
    assert_eq!(saved.connectors, vec!["YouTube", "Google Business Profile"]);
    // Google Business Profile starts without asking for keys, with its own redirect address and
    // only its own permission.
    let Started::Browser { url, redirect_uri } =
        crate::core::oauth::start(&app, "google_business", None).await.unwrap()
    else {
        panic!("a browser login")
    };
    assert!(redirect_uri.ends_with("/connect/google_business/callback"), "{redirect_uri}");
    let q = crate::testing::parse_query(url.split('?').nth(1).unwrap());
    assert_eq!(q["client_id"], "cid.apps.googleusercontent.com");
    assert_eq!(q["redirect_uri"], redirect_uri);
    assert_eq!(q["scope"], SCOPE);
    let steps = crate::core::oauth::setup_steps(&app, "google_business").unwrap();
    assert!(steps.iter().any(|s| s.contains(&redirect_uri)), "{steps:?}");
}

#[tokio::test]
async fn the_person_chooses_among_the_locations_found() {
    let s = google_standin().await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    crate::core::accounts::save_app_keys(&app, "google_business", "cid", "gsecret").unwrap();
    let Completed::Choose { pending } = login(&app, "google_business").await.unwrap() else {
        panic!("expected a choice")
    };
    let ids: Vec<&str> = pending.accounts.iter().map(|a| a.external_id.as_str()).collect();
    assert_eq!(ids, ["accounts/1/locations/11", "accounts/1/locations/12", "accounts/2/locations/21"]);
    assert_eq!(pending.accounts[0].handle.as_deref(), Some("Khreshchatyk 1, Kyiv"));
    let saved = crate::core::oauth::pick(&app, &pending.token, &["accounts/1/locations/11".into()]).unwrap();
    assert_eq!(saved[0].name, "Café Centre");
    let secret = crate::core::accounts::secret(&app, &saved[0].id).unwrap();
    assert_eq!(secret["refresh_token"], "1//rt");
}

#[tokio::test]
async fn a_project_without_business_profile_api_access_is_told_to_request_it() {
    let s = google_standin().await;
    s.on("GET", "/v1/accounts", |_| {
        Reply::json(429, json!({"error": {"code": 429, "message": "Quota exceeded for quota metric 'Requests' and limit 'Requests per minute' of service 'mybusinessaccountmanagement.googleapis.com' for consumer 'project_number:123'.", "status": "RESOURCE_EXHAUSTED"}}))
    });
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    crate::core::accounts::save_app_keys(&app, "google_business", "cid", "gsecret").unwrap();
    let e = login(&app, "google_business").await.unwrap_err();
    let p = &e.errors[0];
    assert!(p.message.contains("Request API access"), "{}", p.message);
    assert!(p.message.contains("Quota exceeded"), "{}", p.message);
    assert!(p.hint.as_deref().unwrap().contains("docs/connectors/google-business.md"), "{:?}", p.hint);
    assert!(crate::core::accounts::list(&app).unwrap().is_empty());
    // A disabled API is the same case.
    s.on("GET", "/v1/accounts", |_| {
        Reply::json(403, json!({"error": {"code": 403, "message": "My Business Account Management API has not been used in project 123 before or it is disabled.", "status": "PERMISSION_DENIED"}}))
    });
    let e =
        connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("Request API access"));
}

#[tokio::test]
async fn an_account_without_locations_is_refused() {
    let s = google_standin().await;
    s.on("GET", "/v1/accounts", |_| Reply::ok(json!({})));
    let e =
        connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap_err();
    assert!(e.message.contains("no Business Profile location"), "{}", e.message);
}

// ---------------------------------------------------------------------------------------------
// Validation

async fn report(s: &Standin, text: &str, options: Value) -> crate::core::validation::TargetReport {
    report_with(s, text, options, 0).await
}

/// Validate a target with `images` attached PNG images, on an instance whose public address is
/// the test default (plain http).
async fn report_with(
    s: &Standin,
    text: &str,
    options: Value,
    images: usize,
) -> crate::core::validation::TargetReport {
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(s))]).await;
    let mut found =
        connector(s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap();
    found.truncate(1);
    let acc = crate::core::accounts::save_new(&app, "google_business", found).unwrap()[0].id.clone();
    let dir = tempfile::tempdir().unwrap();
    let mut media = vec![];
    for i in 0..images {
        let path = dir.path().join(format!("{i}.png"));
        std::fs::write(&path, crate::media::tests::sample_png(4 + i as u32, 3)).unwrap();
        let m = app.media.ingest_path(&app.store, &path).await.unwrap();
        media.push(MediaRef { id: m.id, alt: None });
    }
    let shared = PartInput { text: text.into(), media };
    let c = Candidate { account_id: acc, target_id: None, own: None, options };
    validate_targets(&app, &shared, &[c], None).await.remove(0)
}

#[tokio::test]
async fn a_button_without_an_address_names_the_address_option() {
    let s = google_standin().await;
    let r = report(&s, "Open late on Fridays", json!({"call_to_action": "learn_more"})).await;
    let p = r.problems.iter().find(|p| p.code == "missing_option").expect("missing address");
    assert!(p.message.contains("call_to_action_url"), "{}", p.message);
    assert!(p.path.as_deref().unwrap().ends_with("options.call_to_action_url"), "{:?}", p.path);
    // A call button takes no address.
    let r = report(&s, "Call us", json!({"call_to_action": "call"})).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
}

#[tokio::test]
async fn text_limits_and_addresses_are_checked() {
    let s = google_standin().await;
    let r = report(&s, &"a".repeat(1501), json!({})).await;
    assert!(r.problems.iter().any(|p| p.code == "text_too_long"), "{:?}", r.problems);
    let r = report(
        &s,
        "Hi",
        json!({"call_to_action": "order", "call_to_action_url": "http://cafe.example/order"}),
    )
    .await;
    let p = r.problems.iter().find(|p| p.code == "bad_option").expect("https required");
    assert!(p.path.as_deref().unwrap().ends_with("options.call_to_action_url"));
    let r = report(&s, "", json!({})).await;
    assert!(r.problems.iter().any(|p| p.code == "empty_text"), "{:?}", r.problems);
}

#[test]
fn the_optional_image_is_attached_and_fetched_from_a_public_link() {
    let m = GoogleBusiness::default().descriptor().media;
    assert_eq!((m.kinds, m.max_images, m.max_videos), (vec![MediaKind::Image], 1, 0));
    assert_eq!(m.image_types, ["image/jpeg", "image/png"]);
    assert_eq!(m.public_links, vec![MediaKind::Image]);
}

#[tokio::test]
async fn an_image_needs_an_https_public_address_and_only_one_is_taken() {
    let s = google_standin().await;
    // The test instance's public address is plain http, so no link can be given to Google.
    let r = report_with(&s, "New menu", json!({}), 1).await;
    assert!(r.problems.iter().any(|p| p.code == "public_address_needed"), "{:?}", r.problems);
    let r = report_with(&s, "New menu", json!({}), 2).await;
    assert!(r.problems.iter().any(|p| p.code == "too_many_images"), "{:?}", r.problems);
}

// ---------------------------------------------------------------------------------------------
// Publishing

#[tokio::test]
async fn a_local_post_carries_its_image_and_button() {
    let s = google_standin().await;
    let c = connector(&s);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("menu.jpg");
    std::fs::write(&path, [1u8; 10]).unwrap();
    let image = MediaFile {
        id: "med_menu".into(),
        name: "menu.jpg".into(),
        kind: MediaKind::Image,
        mime: "image/jpeg".into(),
        size: 10,
        width: None,
        height: None,
        duration_ms: None,
        alt: None,
        path: Some(path),
    };
    let mut cx = cx(
        "New menu this week",
        json!({"call_to_action": "order", "call_to_action_url": "https://cafe.example/order", "language": "uk"}),
    );
    cx.content.parts[0].media = vec![image.clone()];
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "accounts/1/locations/11/localPosts/555".into(),
            url: Some("https://local.google.com/place?id=1&use=posts&lpsid=555".into())
        }
    );
    let req = &s.calls("POST", "/v4/accounts/1/locations/11/localPosts")[0];
    assert_eq!(req.headers["authorization"], "Bearer ya29.b");
    let mut body = req.json();
    let source = body["media"][0]["sourceUrl"].as_str().unwrap().to_string();
    assert!(source.starts_with(&format!("{LINKS}/public/media/")), "{source}");
    assert!(source.ends_with(&format!("/{}.jpg", image.id)), "{source}");
    body["media"][0]["sourceUrl"] = json!("<link>");
    assert_eq!(
        body,
        json!({
            "languageCode": "uk",
            "summary": "New menu this week",
            "topicType": "STANDARD",
            "callToAction": {"actionType": "ORDER", "url": "https://cafe.example/order"},
            "media": [{"mediaFormat": "PHOTO", "sourceUrl": "<link>"}],
        })
    );
    // A retry publishes nothing new.
    c.publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/v4/accounts/1/locations/11/localPosts").len(), 1);
    assert!(!c.nothing_sent(&cx.progress));
}

#[tokio::test]
async fn a_text_post_with_a_call_button_sends_no_address() {
    let s = google_standin().await;
    let mut cx = cx("Call for a table", json!({"call_to_action": "call"}));
    connector(&s).publish(&mut cx).await.unwrap();
    let b = s.calls("POST", "/v4/accounts/1/locations/11/localPosts")[0].json();
    assert_eq!(b["callToAction"], json!({"actionType": "CALL"}));
    assert_eq!(b["languageCode"], "en");
    assert!(b.get("media").is_none());
}

#[tokio::test]
async fn a_refused_post_fails_with_googles_message_and_may_be_retried() {
    let s = google_standin().await;
    s.on("POST", "/v4/accounts/1/locations/11/localPosts", |_| {
        Reply::json(400, json!({"error": {"code": 400, "message": "Request contains an invalid argument.", "status": "INVALID_ARGUMENT"}}))
    });
    let c = connector(&s);
    let mut cx = cx("Hello", json!({}));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(
        e.message.contains("invalid argument") && e.message.contains("INVALID_ARGUMENT"),
        "{}",
        e.message
    );
    assert!(c.nothing_sent(&cx.progress));
}

#[tokio::test]
async fn a_rejected_post_is_a_failure() {
    let s = google_standin().await;
    s.on("POST", "/v4/accounts/1/locations/11/localPosts", |_| {
        Reply::ok(json!({"name": "accounts/1/locations/11/localPosts/9", "state": "REJECTED"}))
    });
    let e = connector(&s).publish(&mut cx("Hello", json!({}))).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("content policy"));
}

#[tokio::test]
async fn a_lost_answer_is_unknown_and_never_posted_again_on_its_own() {
    let s = google_standin().await;
    s.on("POST", "/v4/accounts/1/locations/11/localPosts", |_| {
        Reply::bytes(200, "text/html", b"<html>".to_vec())
    });
    let c = connector(&s);
    let mut cx = cx("Hello", json!({}));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Unknown);
    assert!(!c.nothing_sent(&cx.progress), "a restart must not assume nothing was sent");
}

#[tokio::test]
async fn an_expired_token_is_a_credentials_error() {
    let s = google_standin().await;
    s.on("POST", "/v4/accounts/1/locations/11/localPosts", |_| {
        Reply::json(401, json!({"error": {"code": 401, "message": "Request had invalid authentication credentials.", "status": "UNAUTHENTICATED"}}))
    });
    let e = connector(&s).publish(&mut cx("Hello", json!({}))).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
}
