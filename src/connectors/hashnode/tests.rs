//! Hashnode against a stand-in serving the GraphQL endpoint and the image upload address.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::core::validation::{Candidate, MediaRef, PartInput, validate_targets};
use crate::testing::{Recorded, Reply, Standin};

const PUB_ID: &str = "64a1b2c3d4e5f60718293a4b";
const OTHER_ID: &str = "65ffffffffffffffffffffff";

fn op(r: &Recorded) -> String {
    r.json()["query"].as_str().unwrap_or_default().to_string()
}

/// A Hashnode stand-in. `pro`: the publication has a Pro plan.
async fn hashnode(pro: bool) -> Standin {
    let s = Standin::start().await;
    let base = s.base.clone();
    let n = Arc::new(Mutex::new(0));
    s.on("POST", "/", move |r| {
        if r.headers.get("authorization").map(String::as_str) != Some("Bearer hn-token") {
            return Reply::ok(json!({"data": {"me": null}, "errors": [
                {"message": "Invalid token", "extensions": {"code": "UNAUTHENTICATED"}}
            ]}));
        }
        let q = op(r);
        if q.contains("publications(first") {
            Reply::ok(json!({"data": {"me": {"id": "u1", "username": "danylo", "name": "Danylo",
                "publications": {"edges": [
                    {"node": {"id": PUB_ID, "title": "Danylo's blog", "url": "https://danylo.hashnode.dev"}},
                    {"node": {"id": OTHER_ID, "title": "Team blog", "url": "https://blog.example.com"}}
                ]}}}}))
        } else if q.contains("posts(first: 20)") {
            Reply::ok(json!({"data": {"publication": {"posts": {"edges": [
                {"node": {"tags": [{"name": "Rust", "slug": "rust"}, {"name": "Web Development", "slug": "web-development"}]}},
                {"node": {"tags": [{"name": "Web Development", "slug": "web-development"}]}},
                {"node": {"tags": []}},
            ]}}}}))
        } else if q.contains("publication(id") {
            if pro {
                Reply::ok(json!({"data": {"publication": {"id": PUB_ID, "title": "Danylo's blog", "url": "https://danylo.hashnode.dev"}}}))
            } else {
                Reply::ok(json!({"data": {"publication": null}, "errors": [{
                    "message": "Publication does not have an active Pro plan. Upgrade in your dashboard to access this via the API.",
                    "extensions": {"code": "FORBIDDEN"}}]}))
            }
        } else if q.contains("me {") {
            Reply::ok(json!({"data": {"me": {"id": "u1", "username": "danylo", "name": "Danylo"}}}))
        } else if q.contains("createImageUploadURL") {
            Reply::ok(json!({"data": {"createImageUploadURL": {"presignedPut": {
                "url": format!("{base}/upload/k1"), "cdnUrl": "https://cdn.hashnode.com/k1.png", "key": "k1"}}}}))
        } else if q.contains("confirmImageUpload") {
            Reply::ok(json!({"data": {"confirmImageUpload": {"ok": true, "cdnUrl": "https://cdn.hashnode.com/k1.png"}}}))
        } else if q.contains("publishPost") {
            let mut n = n.lock().unwrap();
            *n += 1;
            Reply::ok(json!({"data": {"publishPost": {"post": {
                "id": format!("post{n}"), "slug": "hello", "url": "https://danylo.hashnode.dev/hello"}}}}))
        } else {
            Reply::ok(json!({"errors": [{"message": "unexpected", "extensions": {"code": "BAD_USER_INPUT"}}]}))
        }
    });
    s.on("PUT", "/upload/{}", |_| Reply::json(200, Value::Null));
    s
}

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

fn cx(text: &str, options: Value, media: Vec<MediaFile>) -> PublishCx {
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: PUB_ID.into(),
            name: "Danylo's blog".into(),
            handle: Some("danylo".into()),
            settings: json!({}),
        },
        secret: json!({"access_token": "hn-token", "publication_id": PUB_ID}),
        app: None,
        content: TargetContent {
            target_id: "tgt_1".into(),
            parts: vec![Part { text: text.into(), media }],
            options,
            publish_at: None,
            utc_offset_secs: 0,
        },
        progress: json!({}),
        sink: Arc::new(Sink),
    }
}

fn image(dir: &std::path::Path) -> MediaFile {
    let path = dir.join("cover.png");
    std::fs::write(&path, vec![7u8; 3000]).unwrap();
    MediaFile {
        id: "med_cover".into(),
        name: "cover.png".into(),
        kind: MediaKind::Image,
        mime: "image/png".into(),
        size: 3000,
        width: Some(10),
        height: Some(10),
        duration_ms: None,
        alt: None,
        path: Some(path),
    }
}

async fn app_with_account(s: &Standin) -> (Arc<crate::app::App>, tempfile::TempDir, String) {
    let c = Hashnode::new(&s.base);
    let new = c
        .connect_credentials(&http_client(), &json!({"token": "hn-token", "publication": PUB_ID}))
        .await
        .unwrap();
    let (app, d) = crate::testing::test_app_using(vec![Arc::new(c)]).await;
    let id = crate::core::accounts::save_new(&app, "hashnode", new).unwrap()[0].id.clone();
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

#[tokio::test]
async fn tags_of_recent_articles_are_offered_most_used_first() {
    let s = hashnode(true).await;
    let (app, _d, acc) = app_with_account(&s).await;
    let values = crate::core::accounts::option_values(&app, &acc, "tags", &json!({})).await.unwrap();
    assert_eq!(values, [Choice::new("web-development", "Web Development"), Choice::new("rust", "Rust")]);
    assert!(Hashnode::new(&s.base).descriptor().choices_open("tags"));
    // A tag not used before is still accepted: the list is open.
    let r = report(&app, &acc, "Body", json!({"title": "Hello", "tags": ["brand-new-tag"]})).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
}

// ---------------------------------------------------------------------------------------------
// Login

#[tokio::test]
async fn connects_with_a_token_and_the_blog_address() {
    let s = hashnode(true).await;
    let a = Hashnode::new(&s.base)
        .connect_credentials(
            &http_client(),
            &json!({"token": "hn-token", "publication": "https://Danylo.hashnode.dev/"}),
        )
        .await
        .unwrap();
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].external_id, PUB_ID);
    assert_eq!(a[0].name, "Danylo's blog");
    assert_eq!(a[0].handle.as_deref(), Some("danylo"));
    assert_eq!(a[0].secret, json!({"access_token": "hn-token", "publication_id": PUB_ID}));
    assert_eq!(a[0].settings, json!({}), "the token is not kept in settings");
    // The publication was read as well, which checks its plan.
    assert!(
        s.requests()
            .iter()
            .any(|r| op(r).contains("publication(id") && r.json()["variables"]["id"] == PUB_ID)
    );
}

#[tokio::test]
async fn connects_with_a_publication_id() {
    let s = hashnode(true).await;
    let a = Hashnode::new(&s.base)
        .connect_credentials(&http_client(), &json!({"token": "hn-token", "publication": OTHER_ID}))
        .await
        .unwrap();
    assert_eq!(a[0].external_id, OTHER_ID);
}

/// Scenario "Unknown publication".
#[tokio::test]
async fn unknown_publication_says_where_to_find_the_id() {
    let s = hashnode(true).await;
    let e = Hashnode::new(&s.base)
        .connect_credentials(
            &http_client(),
            &json!({"token": "hn-token", "publication": "6600000000000000000000aa"}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("6600000000000000000000aa") && e.message.contains("@danylo"), "{}", e.message);
    assert!(e.message.contains("danylo.hashnode.dev"), "lists the publications found: {}", e.message);
    let hint = e.hint.unwrap();
    assert!(hint.contains("publication id") && hint.contains("dashboard"), "{hint}");
    assert!(hint.contains("docs/connectors/hashnode.md"), "{hint}");
    assert!(!e.message.contains("hn-token"));
}

#[tokio::test]
async fn refused_token_is_a_credentials_error() {
    let s = hashnode(true).await;
    let e = Hashnode::new(&s.base)
        .connect_credentials(&http_client(), &json!({"token": "wrong", "publication": PUB_ID}))
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("Invalid token"), "carries Hashnode's message: {}", e.message);
    assert!(!e.message.contains("wrong"));
}

#[tokio::test]
async fn publication_without_pro_says_to_upgrade() {
    let s = hashnode(false).await;
    let e = Hashnode::new(&s.base)
        .connect_credentials(&http_client(), &json!({"token": "hn-token", "publication": PUB_ID}))
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("active Pro plan"), "{}", e.message);
    assert!(e.hint.unwrap().contains("Upgrade to Pro"));
}

// ---------------------------------------------------------------------------------------------
// Validation

/// Scenario "No title" (the article requirement, for Hashnode).
#[tokio::test]
async fn no_title_names_the_title_option() {
    let s = hashnode(true).await;
    let (app, _d, acc) = app_with_account(&s).await;
    let r = report(&app, &acc, "Body", json!({})).await;
    let p = r
        .problems
        .iter()
        .find(|p| p.path.as_deref() == Some(format!("targets[{acc}].options.title").as_str()));
    assert!(p.is_some(), "{:?}", r.problems);
    let r = report(&app, &acc, "Body", json!({"title": "  "})).await;
    assert!(
        r.problems.iter().any(|p| p.path.as_deref().is_some_and(|x| x.ends_with("options.title"))),
        "{:?}",
        r.problems
    );
}

#[tokio::test]
async fn sixteen_tags_and_a_bad_canonical_address_fail() {
    let s = hashnode(true).await;
    let (app, _d, acc) = app_with_account(&s).await;
    let tags: Vec<String> = (0..16).map(|i| format!("tag{i}")).collect();
    let r =
        report(&app, &acc, "Body", json!({"title": "T", "tags": tags, "canonical_url": "not an address"}))
            .await;
    let p = r.problems.iter().find(|p| p.code == "too_many_tags").expect("too many tags");
    assert!(p.message.contains("15"), "{}", p.message);
    assert!(r.problems.iter().any(|p| p.code == "bad_address"), "{:?}", r.problems);
}

#[tokio::test]
async fn a_complete_article_passes_and_a_body_over_the_request_limit_fails() {
    let s = hashnode(true).await;
    let (app, _d, acc) = app_with_account(&s).await;
    let o = json!({"title": "Hello", "subtitle": "Sub", "tags": ["Rust"], "canonical_url": "https://danylovorvul.com/blog/hello/"});
    let r = report(&app, &acc, "# Hello\n\nBody", o.clone()).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    let r = report(&app, &acc, &"é".repeat(60_000), o).await;
    assert!(r.problems.iter().any(|p| p.code == "article_too_large"), "{:?}", r.problems);
}

#[tokio::test]
async fn two_images_fail_with_the_limit_of_one_cover() {
    let s = hashnode(true).await;
    let (app, _d, acc) = app_with_account(&s).await;
    let dir = tempfile::tempdir().unwrap();
    let mut media = vec![];
    for i in 0..2 {
        let p = dir.path().join(format!("{i}.png"));
        std::fs::write(&p, crate::media::tests::sample_png(4 + i, 3)).unwrap();
        let m = app.media.ingest_path(&app.store, &p).await.unwrap();
        media.push(MediaRef { id: m.id, alt: None });
    }
    let shared = PartInput { text: "Body".into(), media };
    let c = Candidate { account_id: acc, target_id: None, own: None, options: json!({"title": "T"}) };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    assert!(r.problems.iter().any(|p| p.code == "too_many_images"), "{:?}", r.problems);
}

// ---------------------------------------------------------------------------------------------
// Publishing

#[tokio::test]
async fn article_with_tags_subtitle_canonical_address_and_cover() {
    let s = hashnode(true).await;
    let c = Hashnode::new(&s.base);
    let dir = tempfile::tempdir().unwrap();
    let mut cx = cx(
        "## Part one\n\nText",
        json!({"title": " Hello ", "subtitle": "A start", "tags": ["Rust", "Web Development"], "canonical_url": "https://danylovorvul.com/blog/hello/"}),
        vec![image(dir.path())],
    );
    assert!(c.nothing_sent(&cx.progress));
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published { id: "post1".into(), url: Some("https://danylo.hashnode.dev/hello".into()) }
    );

    let put = s.calls("PUT", "/upload/k1");
    assert_eq!(put.len(), 1);
    assert_eq!(put[0].body_len, 3000);
    assert_eq!(put[0].headers.get("content-type").map(String::as_str), Some("image/png"));
    assert!(!put[0].headers.contains_key("authorization"), "the token never goes to the upload address");

    let publish: Vec<Recorded> =
        s.calls("POST", "/").into_iter().filter(|r| op(r).contains("publishPost")).collect();
    assert_eq!(publish.len(), 1);
    let input = &publish[0].json()["variables"]["input"];
    assert_eq!(input["publicationId"], PUB_ID);
    assert_eq!(input["title"], "Hello");
    assert_eq!(input["subtitle"], "A start");
    assert_eq!(input["contentMarkdown"], "## Part one\n\nText");
    assert_eq!(input["originalArticleURL"], "https://danylovorvul.com/blog/hello/");
    assert_eq!(input["coverImage"], "https://cdn.hashnode.com/k1.png");
    assert_eq!(
        input["tags"],
        json!([{"slug": "rust", "name": "Rust"}, {"slug": "web-development", "name": "Web Development"}])
    );

    // A retry after the article exists publishes nothing new.
    c.publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/").iter().filter(|r| op(r).contains("publishPost")).count(), 1);
    assert!(!c.nothing_sent(&cx.progress));
}

#[tokio::test]
async fn a_retry_after_the_cover_was_uploaded_does_not_upload_it_again() {
    let s = hashnode(true).await;
    let c = Hashnode::new(&s.base);
    let dir = tempfile::tempdir().unwrap();
    let mut cx = cx("Body", json!({"title": "Hello"}), vec![image(dir.path())]);
    cx.progress =
        json!({"cover": {"key": "k1", "cdn_url": "https://cdn.hashnode.com/k1.png", "confirmed": false}});
    assert!(c.nothing_sent(&cx.progress), "an uploaded cover is not an article");
    c.publish(&mut cx).await.unwrap();
    assert!(s.calls("PUT", "/upload/{}").is_empty());
    let ops: Vec<String> = s.requests().iter().map(op).collect();
    assert!(ops.iter().any(|q| q.contains("confirmImageUpload")));
    assert!(!ops.iter().any(|q| q.contains("createImageUploadURL")));
}

#[tokio::test]
async fn refused_article_keeps_hashnodes_message_and_can_be_retried() {
    let s = hashnode(true).await;
    s.on("POST", "/", |_| {
        Reply::ok(json!({"data": null, "errors": [{"message": "Tag slug is invalid", "extensions": {"code": "BAD_USER_INPUT"}}]}))
    });
    let c = Hashnode::new(&s.base);
    let mut cx = cx("Body", json!({"title": "Hello"}), vec![]);
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("Tag slug is invalid"), "{}", e.message);
    assert!(c.nothing_sent(&cx.progress), "a refused article was not created");
}

#[tokio::test]
async fn a_lost_answer_while_publishing_is_unknown() {
    let s = hashnode(true).await;
    let c = Hashnode::new(&s.base);
    assert!(!c.nothing_sent(&json!({"posting": true})), "the article may exist: the person decides");
    // An answer that is not JSON after the article was sent.
    s.on("POST", "/", |_| Reply::bytes(200, "text/html", b"<html>gateway</html>".to_vec()));
    let mut cx = cx("Body", json!({"title": "Hello"}), vec![]);
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Unknown);
    assert!(!c.nothing_sent(&cx.progress));
}

#[tokio::test]
async fn rate_limit_waits_as_asked() {
    let s = hashnode(true).await;
    s.on("POST", "/", |_| Reply::json(429, json!({"message": "slow down"})).header("retry-after", "30"));
    let c = Hashnode::new(&s.base);
    let mut cx = cx("Body", json!({"title": "Hello"}), vec![]);
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    assert_eq!(e.retry_after, Some(30));
    assert!(c.nothing_sent(&cx.progress));
}

#[test]
fn tag_slugs() {
    assert_eq!(tag_slug("Web Development"), "web-development");
    assert_eq!(tag_slug(" rust "), "rust");
    assert_eq!(tag_slug("C++ / Go"), "c-go");
    assert_eq!(tag_slug("!!"), "");
}

#[test]
fn declaration_is_complete() {
    let d = Hashnode::default().descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert_eq!(d.media.max_documents, 0);
    assert_eq!(d.verification, Verification::Unverified);
}
