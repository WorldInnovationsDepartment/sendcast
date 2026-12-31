//! WordPress against a stand-in serving one site's REST API.

use std::sync::{Arc, Mutex};

use base64::Engine;
use serde_json::{Value, json};

use super::*;
use crate::core::validation::{Candidate, MediaRef, PartInput, validate_targets};
use crate::testing::{Recorded, Reply, Standin};

const USER: &str = "danylo";
const PASSWORD: &str = "abcd EFGH 1234 ijkl MNOP 6789";

fn authorised(r: &Recorded) -> bool {
    let want = base64::engine::general_purpose::STANDARD.encode(format!("{USER}:{PASSWORD}"));
    r.headers.get("authorization").map(String::as_str) == Some(format!("Basic {want}").as_str())
}

fn refused() -> Reply {
    Reply::json(
        401,
        json!({"code": "incorrect_password", "message": "The provided password is an invalid application password.", "data": {"status": 401}}),
    )
}

/// A site with pretty permalinks, application passwords, one category "News" (id 3) and one tag
/// "rust" (id 7). New tags get ids from 100, uploads from 500, posts from 900.
async fn site() -> Standin {
    let s = Standin::start().await;
    s.on("GET", "/wp-json", |_| {
        Reply::ok(json!({
            "name": "Danylo &amp; Co", "url": "https://blog.example", "namespaces": ["wp/v2"],
            "authentication": {"application-passwords": {"endpoints": {"authorization": "https://blog.example/wp-admin/authorize-application.php"}}},
        }))
    });
    s.on("GET", "/wp-json/wp/v2/users/me", |r| {
        if !authorised(r) {
            return refused();
        }
        Reply::ok(json!({
            "id": 2, "name": "Danylo", "slug": "danylo",
            "avatar_urls": {"24": "https://gravatar/24", "96": "https://gravatar/96"},
            "capabilities": {"edit_posts": true, "publish_posts": true},
        }))
    });
    s.on("GET", "/wp-json/wp/v2/categories", |r| {
        let q = r.query.get("search").cloned().unwrap_or_default().to_lowercase();
        let all = [
            json!({"id": 3, "name": "News", "slug": "news"}),
            json!({"id": 4, "name": "Newsletters", "slug": "newsletters"}),
        ];
        Reply::ok(json!(
            all.into_iter()
                .filter(|c| c["name"].as_str().unwrap().to_lowercase().contains(&q))
                .collect::<Vec<_>>()
        ))
    });
    let tags = Arc::new(Mutex::new(vec![json!({"id": 7, "name": "rust", "slug": "rust"})]));
    let t = tags.clone();
    s.on("GET", "/wp-json/wp/v2/tags", move |r| {
        let q = r.query.get("search").cloned().unwrap_or_default().to_lowercase();
        let all = t.lock().unwrap().clone();
        Reply::ok(json!(
            all.into_iter()
                .filter(|c| c["name"].as_str().unwrap().to_lowercase().contains(&q))
                .collect::<Vec<_>>()
        ))
    });
    s.on("POST", "/wp-json/wp/v2/tags", move |r| {
        let mut all = tags.lock().unwrap();
        let id = 100 + all.len() as u64;
        let name = r.json()["name"].as_str().unwrap_or_default().to_string();
        let tag = json!({"id": id, "name": name, "slug": name.to_lowercase()});
        all.push(tag.clone());
        Reply::json(201, tag)
    });
    let m = Arc::new(Mutex::new(500u64));
    s.on("POST", "/wp-json/wp/v2/media", move |_| {
        let mut m = m.lock().unwrap();
        *m += 1;
        Reply::json(
            201,
            json!({"id": *m, "source_url": format!("https://blog.example/wp-content/uploads/{m}.png")}),
        )
    });
    s.on("POST", "/wp-json/wp/v2/media/{}", |r| {
        Reply::ok(json!({"id": 501, "alt_text": r.json()["alt_text"]}))
    });
    let p = Arc::new(Mutex::new(900u64));
    s.on("POST", "/wp-json/wp/v2/posts", move |_| {
        let mut p = p.lock().unwrap();
        *p += 1;
        Reply::json(
            201,
            json!({"id": *p, "link": format!("https://blog.example/?p={p}"), "status": "publish"}),
        )
    });
    s
}

fn fields(s: &Standin) -> Value {
    json!({"site": format!("  {}/ ", s.base), "username": USER, "app_password": PASSWORD})
}

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

fn png(dir: &std::path::Path, name: &str, alt: Option<&str>) -> MediaFile {
    let path = dir.join(name);
    let bytes = crate::media::tests::sample_png(8, 6);
    std::fs::write(&path, &bytes).unwrap();
    MediaFile {
        id: format!("med_{name}"),
        name: name.into(),
        kind: MediaKind::Image,
        mime: "image/png".into(),
        size: bytes.len() as u64,
        width: Some(8),
        height: Some(6),
        duration_ms: None,
        alt: alt.map(String::from),
        path: Some(path),
    }
}

async fn cx(s: &Standin, text: &str, media: Vec<MediaFile>, options: Value) -> PublishCx {
    let acc = WordPress.connect_credentials(&http_client(), &fields(s)).await.unwrap().remove(0);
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
            parts: vec![Part { text: text.into(), media }],
            options,
            publish_at: None,
            utc_offset_secs: 0,
        },
        progress: json!({}),
        sink: Arc::new(Sink),
    }
}

async fn app_with_account(s: &Standin) -> (Arc<crate::app::App>, tempfile::TempDir, String) {
    let (app, d) = crate::testing::test_app_using(vec![Arc::new(WordPress)]).await;
    let new = WordPress.connect_credentials(&http_client(), &fields(s)).await.unwrap();
    let id = crate::core::accounts::save_new(&app, "wordpress", new).unwrap()[0].id.clone();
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

fn text(t: &str) -> PartInput {
    PartInput { text: t.into(), media: vec![] }
}

// ---------------------------------------------------------------------------------------------
// Declaration and login

#[test]
fn declaration_is_complete() {
    let d = WordPress.descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert_eq!(d.hosts, vec![ENTERED_ADDRESS.to_string()]);
    assert_eq!(d.verification, Verification::Unverified);
    assert_eq!(d.media.max_documents, 0);
    let status = &d.options_schema["properties"]["status"];
    assert_eq!(status["enum"], json!(["publish", "draft", "pending", "private"]), "{status}");
    assert_eq!(d.options_schema["required"], json!(["title"]));
}

#[tokio::test]
async fn connects_with_an_application_password_and_keeps_it_secret() {
    let s = site().await;
    let acc = WordPress.connect_credentials(&http_client(), &fields(&s)).await.unwrap().remove(0);
    let host = s.base.trim_start_matches("http://");
    assert_eq!(acc.external_id, format!("{host}:2"), "with the port: two sites may share a host");
    assert_eq!(acc.name, "Danylo & Co");
    assert_eq!(acc.picture.as_deref(), Some("https://gravatar/96"));
    assert_eq!(acc.secret["site"], json!(s.base), "the address is trimmed");
    assert_eq!(acc.secret["app_password"], PASSWORD);
    assert!(!acc.settings.to_string().contains(PASSWORD));
    let me = &s.calls("GET", "/wp-json/wp/v2/users/me")[0];
    assert_eq!(me.query.get("context").map(String::as_str), Some("edit"));
}

#[tokio::test]
async fn application_password_refused_says_how_to_create_one_and_names_security_plugins() {
    let s = site().await;
    let mut f = fields(&s);
    f["app_password"] = json!("my-login-password");
    let e = WordPress.connect_credentials(&http_client(), &f).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(
        e.message.contains("invalid application password") && e.message.contains("incorrect_password"),
        "{}",
        e.message
    );
    let hint = e.hint.unwrap();
    assert!(hint.contains("Users → Profile → Application Passwords"), "{hint}");
    assert!(hint.contains("security plugins"), "{hint}");
    assert!(!e.message.contains("my-login-password"));
}

#[tokio::test]
async fn application_passwords_turned_off_on_the_site_are_named_before_logging_in() {
    let s = site().await;
    s.on("GET", "/wp-json", |_| {
        Reply::ok(json!({"name": "Blog", "namespaces": ["wp/v2"], "authentication": {}}))
    });
    let e = WordPress.connect_credentials(&http_client(), &fields(&s)).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("does not offer application passwords"), "{}", e.message);
    assert!(e.hint.unwrap().contains("security plugins"));
    assert!(s.calls("GET", "/wp-json/wp/v2/users/me").is_empty());
}

#[tokio::test]
async fn a_security_plugin_answering_with_a_page_is_refused_with_the_hint() {
    let s = site().await;
    s.on("GET", "/wp-json/wp/v2/users/me", |_| {
        Reply::bytes(200, "text/html", b"<html>Blocked</html>".to_vec())
    });
    let e = WordPress.connect_credentials(&http_client(), &fields(&s)).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.hint.unwrap().contains("security plugins"));
}

#[tokio::test]
async fn addresses_that_are_not_http_are_refused_without_a_request() {
    let s = site().await;
    for bad in ["ftp://blog.example", "javascript:alert(1)", "", "https://blog.example/?p=1"] {
        let mut f = fields(&s);
        f["site"] = json!(bad);
        let e = WordPress.connect_credentials(&http_client(), &f).await.unwrap_err();
        assert_eq!(e.class, ErrorClass::Invalid, "{bad}");
    }
    assert!(s.requests().is_empty());
    assert_eq!(normalise_address("blog.example/").unwrap(), "https://blog.example");
    assert_eq!(normalise_address(" https://blog.example/news// ").unwrap(), "https://blog.example/news");
    // The application password goes with every request: plain http only on this machine.
    let e = normalise_address("http://blog.example").unwrap_err();
    assert!(e.message.contains("not an https address"), "{}", e.message);
    assert_eq!(normalise_address("http://localhost:8080/wp").unwrap(), "http://localhost:8080/wp");
    assert_eq!(normalise_address("http://127.0.0.1:9000").unwrap(), "http://127.0.0.1:9000");
    assert_eq!(normalise_address("http://[::1]:9000").unwrap(), "http://[::1]:9000");
    assert!(normalise_address("http://127.0.0.1.example.com").is_err());
}

#[tokio::test]
async fn a_site_without_pretty_permalinks_is_reached_through_rest_route() {
    let s = Standin::start().await;
    s.on("GET", "/wp-json", |_| Reply::json(404, json!({"code": "not_found"})));
    s.on("GET", "/", |r| match r.query.get("rest_route").map(String::as_str) {
        Some("/") => Reply::ok(json!({"name": "Plain", "namespaces": ["wp/v2"], "authentication": {"application-passwords": {}}})),
        Some("/wp/v2/users/me") if authorised(r) => Reply::ok(json!({"id": 5, "name": "D", "slug": "d"})),
        _ => refused(),
    });
    s.on("POST", "/", |r| match r.query.get("rest_route").map(String::as_str) {
        Some("/wp/v2/posts") => Reply::json(201, json!({"id": 1, "link": "https://plain.example/?p=1"})),
        _ => Reply::json(404, json!({})),
    });
    let acc = WordPress.connect_credentials(&http_client(), &fields(&s)).await.unwrap().remove(0);
    assert_eq!(acc.secret["rest_route"], true);
    WordPress
        .check(
            &http_client(),
            &AccountView {
                id: "a".into(),
                external_id: "e".into(),
                name: "n".into(),
                handle: None,
                settings: json!({}),
            },
            &acc.secret,
        )
        .await
        .unwrap();
    let mut c = PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "a".into(),
            external_id: acc.external_id,
            name: acc.name,
            handle: None,
            settings: json!({}),
        },
        secret: acc.secret,
        app: None,
        content: TargetContent {
            target_id: "t".into(),
            parts: vec![Part { text: "Hi".into(), media: vec![] }],
            options: json!({"title": "T"}),
            publish_at: None,
            utc_offset_secs: 0,
        },
        progress: json!({}),
        sink: Arc::new(Sink),
    };
    let out = WordPress.publish(&mut c).await.unwrap();
    assert_eq!(out, Outcome::Published { id: "1".into(), url: Some("https://plain.example/?p=1".into()) });
}

#[tokio::test]
async fn a_user_who_cannot_write_posts_is_refused() {
    let s = site().await;
    s.on("GET", "/wp-json/wp/v2/users/me", |_| {
        Reply::ok(json!({"id": 9, "name": "Sub", "slug": "sub", "capabilities": {"read": true, "subscriber": true}}))
    });
    let e = WordPress.connect_credentials(&http_client(), &fields(&s)).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("cannot write posts"), "{}", e.message);
}

// ---------------------------------------------------------------------------------------------
// Validation

#[tokio::test]
async fn no_title_fails_validation_naming_the_title_option() {
    let s = site().await;
    let (app, _d, acc) = app_with_account(&s).await;
    let r = report(&app, &acc, text("Body"), json!({})).await;
    let p = r.problems.iter().find(|p| p.code == "missing_option").expect("missing title");
    assert_eq!(p.path.as_deref(), Some(format!("targets[{acc}].options.title").as_str()));
    let r = report(&app, &acc, text("Body"), json!({"title": "   "})).await;
    assert!(
        r.problems
            .iter()
            .any(|p| p.path.as_deref() == Some(format!("targets[{acc}].options.title").as_str()))
    );
    let r = report(&app, &acc, text("Body"), json!({"title": "Hello", "status": "draft"})).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
}

#[tokio::test]
async fn an_unknown_status_and_an_unknown_category_fail_validation() {
    let s = site().await;
    let (app, _d, acc) = app_with_account(&s).await;
    let r = report(&app, &acc, text("Body"), json!({"title": "T", "status": "future"})).await;
    assert!(
        r.problems.iter().any(|p| p.code == "bad_option" && p.message.contains("publish")),
        "{:?}",
        r.problems
    );
    let r = report(&app, &acc, text("Body"), json!({"title": "T", "categories": ["News", "Recipes", "12"]}))
        .await;
    let p: Vec<_> = r.problems.iter().filter(|p| p.code == "unknown_category").collect();
    assert_eq!(p.len(), 1, "{:?}", r.problems);
    assert!(p[0].message.contains("'Recipes'"));
}

#[tokio::test]
async fn two_images_fail_validation_with_the_limit_of_one() {
    let s = site().await;
    let (app, _d, acc) = app_with_account(&s).await;
    let dir = tempfile::tempdir().unwrap();
    let mut media = vec![];
    for i in 0..2 {
        let p = dir.path().join(format!("{i}.png"));
        std::fs::write(&p, crate::media::tests::sample_png(4 + i, 3)).unwrap();
        let m = app.media.ingest_path(&app.store, &p).await.unwrap();
        media.push(MediaRef { id: m.id, alt: None });
    }
    let r = report(&app, &acc, PartInput { text: "Two".into(), media }, json!({"title": "T"})).await;
    let p = r.problems.iter().find(|p| p.code == "too_many_images").expect("too many images");
    assert!(p.message.contains("at most 1"), "{}", p.message);
}

// ---------------------------------------------------------------------------------------------
// Publishing

#[tokio::test]
async fn markdown_headings_and_lists_are_published_as_html() {
    let s = site().await;
    let mut c =
        cx(&s, "# A heading\n\nSome *text*.\n\n- one\n- two", vec![], json!({"title": "Hello"})).await;
    let out = WordPress.publish(&mut c).await.unwrap();
    assert_eq!(out, Outcome::Published { id: "901".into(), url: Some("https://blog.example/?p=901".into()) });
    let body = s.calls("POST", "/wp-json/wp/v2/posts")[0].json();
    let html = body["content"].as_str().unwrap();
    assert!(html.contains("<h1>A heading</h1>"), "{html}");
    assert!(html.contains("<ul>\n<li>one</li>\n<li>two</li>\n</ul>"), "{html}");
    assert_eq!(body["title"], "Hello");
    assert_eq!(body["status"], "publish");
    assert!(body.get("featured_media").is_none() && body.get("tags").is_none());
}

#[tokio::test]
async fn one_image_is_uploaded_to_the_media_library_and_set_as_the_featured_image() {
    let s = site().await;
    let dir = tempfile::tempdir().unwrap();
    let img = png(dir.path(), "my cover.png", Some("A mug on a desk"));
    let size = img.size as usize;
    let mut c = cx(&s, "Body", vec![img], json!({"title": "With a cover"})).await;
    WordPress.publish(&mut c).await.unwrap();
    let up = &s.calls("POST", "/wp-json/wp/v2/media")[0];
    assert!(authorised(up));
    assert_eq!(up.headers["content-type"], "image/png");
    assert_eq!(up.headers["content-disposition"], "attachment; filename=\"my-cover.png\"");
    assert_eq!(up.body_len, size);
    assert_eq!(s.calls("POST", "/wp-json/wp/v2/media/501")[0].json()["alt_text"], "A mug on a desk");
    let post = s.calls("POST", "/wp-json/wp/v2/posts")[0].json();
    assert_eq!(post["featured_media"], 501);
    // Order: upload, alternative text, post.
    let paths: Vec<String> =
        s.requests().into_iter().filter(|r| r.method == "POST").map(|r| r.path).collect();
    assert_eq!(paths, ["/wp-json/wp/v2/media", "/wp-json/wp/v2/media/501", "/wp-json/wp/v2/posts"]);
}

#[tokio::test]
async fn status_categories_tags_and_excerpt_are_sent_with_names_resolved_to_ids() {
    let s = site().await;
    let options = json!({
        "title": "Notes", "status": "pending", "excerpt": " Short. ",
        "categories": ["news", "12"], "tags": ["Rust", "sendcast", "40"],
    });
    let mut c = cx(&s, "Body", vec![], options).await;
    WordPress.publish(&mut c).await.unwrap();
    let post = s.calls("POST", "/wp-json/wp/v2/posts")[0].json();
    assert_eq!(post["status"], "pending");
    assert_eq!(post["excerpt"], "Short.");
    assert_eq!(post["categories"], json!([3, 12]));
    assert_eq!(post["tags"], json!([7, 101, 40]));
    let created = s.calls("POST", "/wp-json/wp/v2/tags");
    assert_eq!(created.len(), 1, "only the missing tag is created");
    assert_eq!(created[0].json()["name"], "sendcast");
}

#[tokio::test]
async fn an_unknown_category_at_publish_time_is_invalid_and_nothing_is_posted() {
    let s = site().await;
    let mut c = cx(&s, "Body", vec![], json!({"title": "T", "categories": ["Recipes"]})).await;
    let e = WordPress.publish(&mut c).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("no category named 'Recipes'"), "{}", e.message);
    assert!(s.calls("POST", "/wp-json/wp/v2/posts").is_empty());
    assert!(WordPress.nothing_sent(&c.progress));
}

#[tokio::test]
async fn a_failed_post_is_retried_without_uploading_or_creating_tags_again() {
    let s = site().await;
    s.on_seq(
        "POST",
        "/wp-json/wp/v2/posts",
        vec![
            Reply::json(503, json!({"code": "overloaded", "message": "Try later"}))
                .header("retry-after", "30"),
            Reply::json(201, json!({"id": 77, "link": "https://blog.example/notes/"})),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let mut c =
        cx(&s, "Body", vec![png(dir.path(), "c.png", None)], json!({"title": "Notes", "tags": ["new-tag"]}))
            .await;
    let e = WordPress.publish(&mut c).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    assert_eq!(e.retry_after, Some(30));
    assert!(e.message.contains("Try later"), "{}", e.message);
    assert!(WordPress.nothing_sent(&c.progress), "the site refused: no post exists");
    let out = WordPress.publish(&mut c).await.unwrap();
    assert_eq!(out, Outcome::Published { id: "77".into(), url: Some("https://blog.example/notes/".into()) });
    assert_eq!(s.calls("POST", "/wp-json/wp/v2/media").len(), 1);
    assert_eq!(s.calls("POST", "/wp-json/wp/v2/tags").len(), 1);
    assert_eq!(s.calls("POST", "/wp-json/wp/v2/posts").len(), 2);
    // Called once more (a restart after the answer was saved), nothing is sent.
    s.clear_log();
    WordPress.publish(&mut c).await.unwrap();
    assert!(s.requests().is_empty());
    assert!(!WordPress.nothing_sent(&c.progress));
}

#[tokio::test]
async fn a_user_who_may_not_publish_gets_wordpress_message_and_a_hint() {
    let s = site().await;
    s.on("POST", "/wp-json/wp/v2/posts", |_| {
        Reply::json(403, json!({"code": "rest_cannot_publish", "message": "Sorry, you are not allowed to publish posts as this user.", "data": {"status": 403}}))
    });
    let mut c = cx(&s, "Body", vec![], json!({"title": "T"})).await;
    let e = WordPress.publish(&mut c).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("not allowed to publish posts"), "{}", e.message);
    assert!(e.hint.unwrap().contains("pending"));
}

#[tokio::test]
async fn a_tag_created_meanwhile_is_used_instead_of_failing() {
    let s = site().await;
    let seen = Arc::new(Mutex::new(0));
    let n = seen.clone();
    s.on("GET", "/wp-json/wp/v2/tags", move |_| {
        let mut n = n.lock().unwrap();
        *n += 1;
        // The first search misses it; after the refusal it is there.
        if *n == 1 {
            Reply::ok(json!([]))
        } else {
            Reply::ok(json!([{"id": 55, "name": "late", "slug": "late"}]))
        }
    });
    s.on("POST", "/wp-json/wp/v2/tags", |_| {
        Reply::json(400, json!({"code": "term_exists", "message": "A term with the name provided already exists.", "data": {"status": 400, "term_id": 55}}))
    });
    let mut c = cx(&s, "Body", vec![], json!({"title": "T", "tags": ["late"]})).await;
    WordPress.publish(&mut c).await.unwrap();
    assert_eq!(s.calls("POST", "/wp-json/wp/v2/posts")[0].json()["tags"], json!([55]));
}

#[test]
fn a_lost_answer_while_posting_is_not_retried_blindly() {
    assert!(!WordPress.nothing_sent(&json!({"posting": true})), "the post may exist: the person decides");
    assert!(WordPress.nothing_sent(&json!({"media": {"id": 501}})), "an upload is not a public post");
    assert!(WordPress.nothing_sent(&json!({})));
}

#[test]
fn upload_names_are_plain_and_carry_an_extension() {
    let f = |name: &str, mime: &str| MediaFile {
        id: "m".into(),
        name: name.into(),
        kind: MediaKind::Image,
        mime: mime.into(),
        size: 1,
        width: None,
        height: None,
        duration_ms: None,
        alt: None,
        path: None,
    };
    assert_eq!(upload_name(&f("Café \"x\".jpg", "image/jpeg")), "Caf---x-.jpg");
    assert_eq!(upload_name(&f("photo", "image/webp")), "photo.webp");
}

/// Two sites on one host are two accounts, also when the first was saved with the older id.
#[tokio::test]
async fn a_second_site_on_the_same_host_does_not_replace_the_first() {
    let (one, two) = (site().await, site().await);
    let (app, _d, first) = app_with_account(&one).await;
    app.store
        .write(
            |tx| Ok(tx.execute("UPDATE accounts SET external_id = '127.0.0.1:2' WHERE id = ?1", [&first])?),
        )
        .unwrap();
    let connect = async |s: &Standin| {
        let new = WordPress.connect_credentials(&http_client(), &fields(s)).await.unwrap();
        crate::core::accounts::save_new(&app, "wordpress", new).unwrap()[0].id.clone()
    };
    let second = connect(&two).await;
    assert_ne!(second, first);
    assert_eq!(crate::core::accounts::secret(&app, &first).unwrap()["site"], json!(one.base));
    assert_eq!(connect(&one).await, first, "reconnecting the older account finds it");
}

#[test]
fn the_account_id_has_the_whole_site_address() {
    let id = |site: &str| {
        Site { site: site.into(), username: "u".into(), app_password: "p".into(), rest_route: false }
            .external_id("5")
    };
    assert_eq!(id("https://Example.com"), "example.com:5", "as before for most sites");
    assert_eq!(id("https://example.com:8443/blog"), "example.com:8443/blog:5");
}
