//! Listmonk against a stand-in instance.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::core::validation::{Candidate, PartInput, validate_targets};
use crate::testing::{Reply, Standin};

const AUTH: &str = "token sendcast:lm-token";

async fn listmonk() -> Standin {
    let s = Standin::start().await;
    s.on("GET", "/api/lists", |r| {
        if r.headers.get("authorization").map(String::as_str) != Some(AUTH) {
            return Reply::json(403, json!({"message": "invalid API credentials"}));
        }
        Reply::ok(json!({"data": {"results": [
            {"id": 3, "name": "Weekly", "type": "public", "optin": "single"},
            {"id": 7, "name": "Friends", "type": "private", "optin": "double"}
        ], "total": 2, "per_page": 20, "page": 1}}))
    });
    let n = Arc::new(Mutex::new(40));
    s.on("POST", "/api/campaigns", move |r| {
        let mut n = n.lock().unwrap();
        *n += 1;
        let b = r.json();
        Reply::ok(json!({"data": {"id": *n, "uuid": format!("uuid-{n}"), "status": "draft",
            "name": b["name"], "subject": b["subject"], "lists": b["lists"]}}))
    });
    s.on("PUT", "/api/campaigns/{}/status", |r| {
        Reply::ok(json!({"data": {"id": 41, "status": r.json()["status"]}}))
    });
    s
}

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

fn cx(s: &Standin, text: &str, options: Value) -> PublishCx {
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "127.0.0.1:sendcast".into(),
            name: "Listmonk".into(),
            handle: Some("sendcast".into()),
            settings: json!({}),
        },
        secret: json!({"base_url": s.base, "api_user": "sendcast", "token": "lm-token"}),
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

fn fields(s: &Standin, token: &str) -> Value {
    json!({"base_url": format!("{}/admin/", s.base), "api_user": "sendcast", "token": token})
}

async fn app_with_account(s: &Standin) -> (Arc<crate::app::App>, tempfile::TempDir, String) {
    let new = Listmonk.connect_credentials(&http_client(), &fields(s, "lm-token")).await.unwrap();
    let (app, d) = crate::testing::test_app_using(vec![Arc::new(Listmonk)]).await;
    let id = crate::core::accounts::save_new(&app, "listmonk", new).unwrap()[0].id.clone();
    (app, d, id)
}

async fn report(app: &crate::app::App, acc: &str, options: Value) -> crate::core::validation::TargetReport {
    let shared = PartInput { text: "Hello".into(), media: vec![] };
    let c = Candidate { account_id: acc.into(), target_id: None, own: None, options };
    validate_targets(app, &shared, &[c], None).await.remove(0)
}

// ---------------------------------------------------------------------------------------------
// Login

#[tokio::test]
async fn connects_with_address_api_user_and_token() {
    let s = listmonk().await;
    let a = Listmonk.connect_credentials(&http_client(), &fields(&s, "lm-token")).await.unwrap();
    assert_eq!(a[0].external_id, "127.0.0.1:sendcast");
    assert_eq!(a[0].name, "Listmonk (127.0.0.1)");
    assert_eq!(a[0].handle.as_deref(), Some("sendcast"));
    assert_eq!(a[0].secret["base_url"], s.base.as_str(), "the pasted /admin/ part is dropped");
    assert_eq!(a[0].settings, json!({}));
    assert_eq!(s.calls("GET", "/api/lists").len(), 1, "what was entered is checked before saving");
}

#[tokio::test]
async fn refused_token_is_a_credentials_error_with_listmonks_message() {
    let s = listmonk().await;
    let e = Listmonk.connect_credentials(&http_client(), &fields(&s, "zz-wrong-zz")).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("invalid API credentials"), "{}", e.message);
    assert!(e.hint.as_ref().unwrap().contains("Admin → Users"));
    assert!(!e.message.contains("zz-wrong-zz") && !e.hint.unwrap().contains("zz-wrong-zz"));
}

#[tokio::test]
async fn an_address_that_is_not_one_is_refused_before_any_request() {
    let e = Listmonk
        .connect_credentials(
            &http_client(),
            &json!({"base_url": "newsletter", "api_user": "u", "token": "t"}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
}

// ---------------------------------------------------------------------------------------------
// Validation

/// Scenario "No list chosen".
#[tokio::test]
async fn no_list_names_the_lists_option() {
    let s = listmonk().await;
    let (app, _d, acc) = app_with_account(&s).await;
    for options in [json!({"subject": "News"}), json!({"subject": "News", "lists": []})] {
        let r = report(&app, &acc, options).await;
        let p = r.problems.iter().find(|p| p.code == "lists_required").expect("lists required");
        assert_eq!(p.path.as_deref(), Some(format!("targets[{acc}].options.lists").as_str()));
    }
}

#[tokio::test]
async fn lists_are_listed_from_the_instance() {
    let s = listmonk().await;
    let (app, _d, acc) = app_with_account(&s).await;
    let values = crate::core::accounts::option_values(&app, &acc, "lists", &json!({})).await.unwrap();
    let pairs: Vec<(&str, &str)> = values.iter().map(|c| (c.value.as_str(), c.label.as_str())).collect();
    assert_eq!(pairs, [("3", "Weekly (3)"), ("7", "Friends (7)")]);
    let call = s.calls("GET", "/api/lists").pop().unwrap();
    assert_eq!(call.query["per_page"], "all");
}

#[tokio::test]
async fn no_subject_and_an_unknown_list_fail() {
    let s = listmonk().await;
    let (app, _d, acc) = app_with_account(&s).await;
    let r = report(&app, &acc, json!({"lists": [3]})).await;
    assert!(
        r.problems.iter().any(|p| p.path.as_deref().is_some_and(|x| x.ends_with("options.subject"))),
        "{:?}",
        r.problems
    );
    let r = report(&app, &acc, json!({"subject": "News", "lists": [3, 99]})).await;
    let p = r.problems.iter().find(|p| p.code == "option_not_allowed").expect("unknown list");
    assert!(p.message.contains("'99'"), "{}", p.message);
    assert!(p.hint.as_deref().unwrap_or_default().contains("3 (Weekly (3))"), "{:?}", p.hint);
    // The composer sends chosen values as text; they are the same lists.
    let r = report(&app, &acc, json!({"subject": "News", "lists": ["3", "7"]})).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    let r = report(&app, &acc, json!({"subject": "News", "lists": [3], "status": "later"})).await;
    assert!(r.problems.iter().any(|p| p.code == "bad_option"), "{:?}", r.problems);
    let r = report(&app, &acc, json!({"subject": "News", "lists": [3, 7]})).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
}

// ---------------------------------------------------------------------------------------------
// Publishing

/// Scenario "Send a campaign".
#[tokio::test]
async fn campaign_to_two_lists_is_created_started_and_its_address_recorded() {
    let s = listmonk().await;
    let mut cx = cx(&s, "# Hello\n\nNews of the week.", json!({"subject": "Weekly news", "lists": [3, 7]}));
    assert!(Listmonk.nothing_sent(&cx.progress));
    let out = Listmonk.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published { id: "41".into(), url: Some(format!("{}/admin/campaigns/41", s.base)) }
    );

    let created = s.calls("POST", "/api/campaigns");
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].headers.get("authorization").map(String::as_str), Some(AUTH));
    let b = created[0].json();
    assert_eq!(b["subject"], "Weekly news");
    assert_eq!(b["name"], "Weekly news");
    assert_eq!(b["lists"], json!([3, 7]));
    assert_eq!(b["type"], "regular");
    assert_eq!(b["content_type"], "markdown");
    assert_eq!(b["body"], "# Hello\n\nNews of the week.");
    let started = s.calls("PUT", "/api/campaigns/41/status");
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].json(), json!({"status": "running"}));

    Listmonk.publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/api/campaigns").len(), 1, "a retry creates nothing new");
    assert_eq!(s.calls("PUT", "/api/campaigns/{}/status").len(), 1, "and does not start it again");
    assert!(!Listmonk.nothing_sent(&cx.progress));
}

#[tokio::test]
async fn draft_is_created_and_not_started() {
    let s = listmonk().await;
    let mut cx =
        cx(&s, "Body", json!({"subject": "Later", "lists": [3], "status": "draft", "name": "december"}));
    Listmonk.publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/api/campaigns")[0].json()["name"], "december");
    assert!(s.calls("PUT", "/api/campaigns/{}/status").is_empty());
}

#[tokio::test]
async fn a_failed_start_is_retried_without_creating_a_second_campaign() {
    let s = listmonk().await;
    s.on_seq(
        "PUT",
        "/api/campaigns/{}/status",
        vec![Reply::json(503, json!({"message": "busy"})), Reply::ok(json!({"data": {"status": "running"}}))],
    );
    let mut cx = cx(&s, "Body", json!({"subject": "News", "lists": [3]}));
    let e = Listmonk.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    assert!(e.message.contains("draft") && e.message.contains("busy"), "{}", e.message);
    Listmonk.publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/api/campaigns").len(), 1);
    assert_eq!(s.calls("PUT", "/api/campaigns/{}/status").len(), 2);
}

#[tokio::test]
async fn refused_campaign_keeps_listmonks_message() {
    let s = listmonk().await;
    s.on("POST", "/api/campaigns", |_| Reply::json(400, json!({"message": "Invalid list IDs"})));
    let mut cx = cx(&s, "Body", json!({"subject": "News", "lists": [99]}));
    let e = Listmonk.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("Invalid list IDs"), "{}", e.message);
    assert!(Listmonk.nothing_sent(&cx.progress));
}

#[tokio::test]
async fn a_lost_answer_while_creating_is_unknown() {
    let s = listmonk().await;
    s.on("POST", "/api/campaigns", |_| Reply::bytes(200, "text/html", b"<html>proxy</html>".to_vec()));
    let mut cx = cx(&s, "Body", json!({"subject": "News", "lists": [3]}));
    let e = Listmonk.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Unknown);
    assert!(!Listmonk.nothing_sent(&cx.progress), "the campaign may exist: the person decides");
}

#[test]
fn declaration_is_complete() {
    let d = Listmonk.descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert_eq!(d.hosts, vec![ENTERED_ADDRESS.to_string()]);
}

#[test]
fn the_address_must_be_a_server_that_is_safe_to_send_the_token_to() {
    assert_eq!(base_url("https://news.example.com/admin/").unwrap(), "https://news.example.com");
    assert_eq!(base_url("http://listmonk:9000").unwrap(), "http://listmonk:9000");
    for bad in [
        "http://news.example.com",
        "http://10.0.0.5:8080/admin/status#",
        "https://news.example.com/?x=",
        "https://a:b@news.example.com",
        "http://169.254.169.254",
    ] {
        assert_eq!(base_url(bad).unwrap_err().class, ErrorClass::Invalid, "{bad}");
    }
    // An account saved before the rule is asked to reconnect.
    let old = json!({"base_url": "http://news.example.com", "api_user": "u", "token": "t"});
    assert_eq!(login(&old).err().unwrap().class, ErrorClass::Credentials);
}

#[tokio::test]
async fn a_server_that_is_not_listmonk_is_not_quoted() {
    let s = Standin::start().await;
    s.on("GET", "/api/lists", |_| Reply::bytes(500, "text/html", b"internal-detail".to_vec()));
    let e = Listmonk.connect_credentials(&http_client(), &fields(&s, "t")).await.unwrap_err();
    assert!(!e.message.contains("internal-detail"), "{}", e.message);
}
