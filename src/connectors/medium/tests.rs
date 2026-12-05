//! Medium against a stand-in serving api.medium.com.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::core::validation::{Candidate, PartInput, validate_targets};
use crate::testing::{Reply, Standin};

async fn medium() -> Standin {
    let s = Standin::start().await;
    s.on("GET", "/v1/me", |r| {
        if r.headers.get("authorization").map(String::as_str) == Some("Bearer md-token") {
            Reply::ok(json!({"data": {"id": "5303d74c64f66366f00cb9b2a94f3251bf5", "username": "danylo",
                "name": "Danylo", "url": "https://medium.com/@danylo", "imageUrl": "https://cdn-images.medium.com/a.png"}}))
        } else {
            Reply::json(401, json!({"errors": [{"message": "Token was invalid.", "code": 6003}]}))
        }
    });
    let n = Arc::new(Mutex::new(0));
    let n2 = n.clone();
    s.on("POST", "/v1/users/{}/posts", move |r| {
        let mut n = n.lock().unwrap();
        *n += 1;
        let b = r.json();
        Reply::json(
            201,
            json!({"data": {"id": format!("story{n}"), "title": b["title"],
            "url": format!("https://medium.com/@danylo/story{n}"), "publishStatus": b["publishStatus"]}}),
        )
    });
    s.on("POST", "/v1/publications/{}/posts", move |r| {
        let mut n = n2.lock().unwrap();
        *n += 1;
        let pid = r.path.split('/').nth(3).unwrap().to_string();
        Reply::json(
            201,
            json!({"data": {"id": format!("story{n}"), "publicationId": pid,
            "url": format!("https://medium.com/p/story{n}")}}),
        )
    });
    s.on("GET", "/v1/publications/{}/contributors", |r| {
        let pid = r.path.split('/').nth(3).unwrap().to_string();
        let role = if pid == "pub-edit" { "editor" } else { "writer" };
        Reply::ok(json!({"data": [
            {"publicationId": pid, "userId": "5303d74c64f66366f00cb9b2a94f3251bf5", "role": role},
            {"publicationId": pid, "userId": "someone-else", "role": "editor"}
        ]}))
    });
    s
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
            external_id: "5303d74c64f66366f00cb9b2a94f3251bf5".into(),
            name: "Danylo".into(),
            handle: Some("danylo".into()),
            settings: json!({}),
        },
        secret: json!({"access_token": "md-token", "user_id": "5303d74c64f66366f00cb9b2a94f3251bf5"}),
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
    let c = Medium::new(&s.base);
    let new = c.connect_credentials(&http_client(), &json!({"token": "md-token"})).await.unwrap();
    let (app, d) = crate::testing::test_app_using(vec![Arc::new(c)]).await;
    let id = crate::core::accounts::save_new(&app, "medium", new).unwrap()[0].id.clone();
    (app, d, id)
}

async fn report(app: &crate::app::App, acc: &str, options: Value) -> crate::core::validation::TargetReport {
    let shared = PartInput { text: "Body".into(), media: vec![] };
    let c = Candidate { account_id: acc.into(), target_id: None, own: None, options };
    validate_targets(app, &shared, &[c], None).await.remove(0)
}

// ---------------------------------------------------------------------------------------------
// Login

#[tokio::test]
async fn connects_with_an_integration_token() {
    let s = medium().await;
    let a = Medium::new(&s.base)
        .connect_credentials(&http_client(), &json!({"token": " md-token "}))
        .await
        .unwrap();
    assert_eq!(a[0].external_id, "5303d74c64f66366f00cb9b2a94f3251bf5");
    assert_eq!(a[0].name, "Danylo");
    assert_eq!(a[0].handle.as_deref(), Some("danylo"));
    assert_eq!(a[0].picture.as_deref(), Some("https://cdn-images.medium.com/a.png"));
    assert_eq!(a[0].secret["access_token"], "md-token");
    assert_eq!(a[0].settings, json!({}));
}

/// Scenario "Token refused".
#[tokio::test]
async fn refused_token_says_new_tokens_are_not_issued_and_links_the_guide() {
    let s = medium().await;
    let e = Medium::new(&s.base)
        .connect_credentials(&http_client(), &json!({"token": "zz-secret-zz"}))
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("Token was invalid."), "carries Medium's message: {}", e.message);
    let hint = e.hint.unwrap();
    assert!(hint.contains("no longer issues new integration tokens"), "{hint}");
    assert!(hint.contains(&guide_url("docs/connectors/medium.md")), "{hint}");
    assert!(!e.message.contains("zz-secret-zz") && !hint.contains("zz-secret-zz"));
}

// ---------------------------------------------------------------------------------------------
// Validation

/// Scenario "No title" (the article requirement, for Medium).
#[tokio::test]
async fn no_title_names_the_title_option() {
    let s = medium().await;
    let (app, _d, acc) = app_with_account(&s).await;
    let r = report(&app, &acc, json!({})).await;
    assert!(
        r.problems
            .iter()
            .any(|p| p.path.as_deref() == Some(format!("targets[{acc}].options.title").as_str())),
        "{:?}",
        r.problems
    );
    let r = report(&app, &acc, json!({"title": "x".repeat(101)})).await;
    let p = r.problems.iter().find(|p| p.code == "title_too_long").expect("too long");
    assert!(p.message.contains("100"), "{}", p.message);
}

#[tokio::test]
async fn four_tags_a_long_tag_and_an_unknown_status_fail() {
    let s = medium().await;
    let (app, _d, acc) = app_with_account(&s).await;
    let r = report(&app, &acc, json!({"title": "T", "tags": ["a", "b", "c", "d"]})).await;
    let p = r.problems.iter().find(|p| p.code == "too_many_tags").expect("too many tags");
    assert!(p.message.contains('3'), "{}", p.message);
    let r = report(&app, &acc, json!({"title": "T", "tags": ["x".repeat(26)]})).await;
    assert!(r.problems.iter().any(|p| p.code == "bad_tag" && p.message.contains("25")), "{:?}", r.problems);
    let r = report(&app, &acc, json!({"title": "T", "status": "private"})).await;
    assert!(r.problems.iter().any(|p| p.code == "bad_option"), "{:?}", r.problems);
}

#[tokio::test]
async fn a_writer_may_only_send_drafts_to_a_publication() {
    let s = medium().await;
    let (app, _d, acc) = app_with_account(&s).await;
    let r = report(&app, &acc, json!({"title": "T", "publication": "pub-write"})).await;
    assert!(r.problems.iter().any(|p| p.code == "writer_drafts_only"), "{:?}", r.problems);
    let r = report(&app, &acc, json!({"title": "T", "publication": "pub-write", "status": "draft"})).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    let r = report(&app, &acc, json!({"title": "T", "publication": "pub-edit", "status": "unlisted"})).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
}

// ---------------------------------------------------------------------------------------------
// Publishing

#[tokio::test]
async fn story_with_tags_canonical_address_and_status() {
    let s = medium().await;
    let c = Medium::new(&s.base);
    let mut cx = cx(
        "Some **markdown**.",
        json!({"title": "Hello", "tags": ["rust", "self-hosting"], "canonical_url": "https://danylovorvul.com/blog/hello/", "status": "unlisted"}),
    );
    assert!(c.nothing_sent(&cx.progress));
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published { id: "story1".into(), url: Some("https://medium.com/@danylo/story1".into()) }
    );
    let posts = s.calls("POST", "/v1/users/5303d74c64f66366f00cb9b2a94f3251bf5/posts");
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].headers.get("authorization").map(String::as_str), Some("Bearer md-token"));
    let b = posts[0].json();
    assert_eq!(b["title"], "Hello");
    assert_eq!(b["contentFormat"], "markdown");
    assert_eq!(b["content"], "# Hello\n\nSome **markdown**.");
    assert_eq!(b["tags"], json!(["rust", "self-hosting"]));
    assert_eq!(b["canonicalUrl"], "https://danylovorvul.com/blog/hello/");
    assert_eq!(b["publishStatus"], "unlisted");

    c.publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/v1/users/{}/posts").len(), 1, "a retry publishes nothing new");
    assert!(!c.nothing_sent(&cx.progress));
}

#[tokio::test]
async fn status_defaults_to_public_and_a_publication_gets_the_story() {
    let s = medium().await;
    let c = Medium::new(&s.base);
    let mut a = cx("Body", json!({"title": "Hello"}));
    c.publish(&mut a).await.unwrap();
    assert_eq!(s.calls("POST", "/v1/users/{}/posts")[0].json()["publishStatus"], "public");

    let mut b = cx("Body", json!({"title": "Hello", "publication": "pub-edit", "status": "draft"}));
    let out = c.publish(&mut b).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published { id: "story2".into(), url: Some("https://medium.com/p/story2".into()) }
    );
    let p = s.calls("POST", "/v1/publications/pub-edit/posts");
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].json()["publishStatus"], "draft");
}

#[tokio::test]
async fn refused_story_keeps_mediums_message() {
    let s = medium().await;
    s.on("POST", "/v1/publications/{}/posts", |_| {
        Reply::json(403, json!({"errors": [{"message": "You are not allowed to publish to this publication.", "code": 6026}]}))
    });
    let c = Medium::new(&s.base);
    let mut cx = cx("Body", json!({"title": "Hello", "publication": "pub-x"}));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("not allowed to publish"), "{}", e.message);
    assert!(c.nothing_sent(&cx.progress));
}

#[tokio::test]
async fn a_lost_answer_is_unknown_and_not_retried_blindly() {
    let s = medium().await;
    s.on("POST", "/v1/users/{}/posts", |_| Reply::bytes(201, "text/html", b"<html>oops</html>".to_vec()));
    let c = Medium::new(&s.base);
    let mut cx = cx("Body", json!({"title": "Hello"}));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Unknown);
    assert!(!c.nothing_sent(&cx.progress), "the story may exist: the person decides");
}

#[tokio::test]
async fn rate_limit_waits_as_asked() {
    let s = medium().await;
    s.on("POST", "/v1/users/{}/posts", |_| {
        Reply::json(429, json!({"errors": [{"message": "Too many requests"}]})).header("retry-after", "60")
    });
    let c = Medium::new(&s.base);
    let mut cx = cx("Body", json!({"title": "Hello"}));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    assert_eq!(e.retry_after, Some(60));
    assert!(c.nothing_sent(&cx.progress));
}

#[test]
fn declaration_is_complete_and_says_tokens_are_not_issued() {
    let d = Medium::default().descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert!(d.before_you_start[0].contains("no longer issues integration tokens"));
    assert_eq!(d.media.max_documents, 0);
}
