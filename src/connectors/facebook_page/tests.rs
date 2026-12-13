//! Facebook Page against a stand-in serving www.facebook.com, graph.facebook.com,
//! graph-video.facebook.com and rupload.facebook.com.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::core::oauth::{Callback, Completed, Started};
use crate::media::MediaKind;
use crate::testing::{Reply, Standin};

const V: &str = "/v27.0";

fn pages(n: usize) -> Value {
    let data: Vec<Value> = (1..=n)
        .map(|i| {
            json!({"id": format!("10{i}"), "name": format!("Page {i}"), "access_token": format!("PAGE-TOKEN-{i}"),
                "tasks": ["ADVERTISE", "ANALYZE", "CREATE_CONTENT", "MODERATE", "MANAGE"],
                "picture": {"data": {"url": format!("https://scontent.example/{i}.jpg")}}})
        })
        .collect();
    json!({"data": data, "paging": {"cursors": {"before": "a", "after": "b"}}})
}

async fn facebook(n_pages: usize) -> Standin {
    let s = Standin::start().await;
    s.on("GET", &format!("{V}/oauth/access_token"), |r| {
        if r.query.get("grant_type").map(String::as_str) == Some("fb_exchange_token") {
            assert_eq!(r.query["fb_exchange_token"], "short-user");
            Reply::ok(json!({"access_token": "long-user", "token_type": "bearer", "expires_in": 5_183_944}))
        } else {
            assert_eq!(r.query["client_secret"], "secret");
            Reply::ok(json!({"access_token": "short-user", "token_type": "bearer", "expires_in": 3600}))
        }
    });
    let all = pages(n_pages);
    s.on("GET", &format!("{V}/me/accounts"), move |r| {
        assert_eq!(r.headers["authorization"], "Bearer long-user");
        Reply::ok(all.clone())
    });
    let n = Arc::new(Mutex::new(0));
    s.on("POST", &format!("{V}/{{}}/photos"), move |_| {
        let mut n = n.lock().unwrap();
        *n += 1;
        Reply::ok(json!({"id": format!("ph{n}")}))
    });
    s.on("POST", &format!("{V}/{{}}/feed"), |_| Reply::ok(json!({"id": "101_9001"})));
    s.on("GET", &format!("{V}/{{}}"), |r| {
        let id = r.path.rsplit('/').next().unwrap().to_string();
        Reply::ok(json!({"id": id, "permalink_url": format!("https://www.facebook.com/page/posts/{id}")}))
    });
    s.on("POST", &format!("{V}/{{}}/videos"), |_| Reply::ok(json!({"id": "V77"})));
    s.on("POST", &format!("{V}/{{}}/video_reels"), |r| match r.json()["upload_phase"].as_str() {
        Some("start") => Reply::ok(
            json!({"video_id": "R1", "upload_url": "https://rupload.facebook.com/video-upload/v27.0/R1"}),
        ),
        Some("finish") => Reply::ok(json!({"success": true})),
        _ => Reply::json(400, json!({"error": {"message": "bad phase", "code": 100}})),
    });
    s.on("POST", &format!("/video-upload{V}/{{}}"), |_| Reply::ok(json!({"success": true})));
    s.on("POST", &format!("{V}/{{}}/photo_stories"), |_| {
        Reply::ok(json!({"success": true, "post_id": "S100"}))
    });
    s.on("POST", &format!("{V}/{{}}/video_stories"), |r| match r.json()["upload_phase"].as_str() {
        Some("start") => Reply::ok(
            json!({"video_id": "SV1", "upload_url": "https://rupload.facebook.com/video-upload/v27.0/SV1"}),
        ),
        Some("finish") => Reply::ok(json!({"success": true, "post_id": 1234})),
        _ => Reply::json(400, json!({"error": {"message": "bad phase", "code": 100}})),
    });
    s.on("POST", &format!("{V}/{{}}/comments"), |_| Reply::ok(json!({"id": "101_9001_c1"})));
    s
}

fn connector(s: &Standin) -> FacebookPage {
    FacebookPage::new(&s.base, &s.base, &s.base, &s.base)
}

fn keys() -> AppKeys {
    AppKeys { client_id: "meta-app".into(), client_secret: "secret".into() }
}

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

pub(crate) fn file(dir: &std::path::Path, name: &str, kind: MediaKind, mime: &str, size: usize) -> MediaFile {
    let path = dir.join(name);
    std::fs::write(&path, vec![1u8; size]).unwrap();
    MediaFile {
        id: format!("med_{name}"),
        name: name.into(),
        kind,
        mime: mime.into(),
        size: size as u64,
        width: Some(1080),
        height: Some(1920),
        duration_ms: (kind == MediaKind::Video).then_some(30_000),
        alt: None,
        path: Some(path),
    }
}

fn cx(part: Part, options: Value) -> PublishCx {
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "101".into(),
            name: "Page 1".into(),
            handle: None,
            settings: json!({}),
        },
        secret: json!({"access_token": "PAGE-TOKEN-1", "page_id": "101"}),
        app: None,
        content: TargetContent {
            target_id: "tgt_1".into(),
            parts: vec![part],
            options,
            publish_at: None,
            utc_offset_secs: 0,
        },
        progress: json!({}),
        sink: Arc::new(Sink),
    }
}

fn text(t: &str) -> Part {
    Part { text: t.into(), media: vec![] }
}

// ---------------------------------------------------------------------------------------------
// Login

#[tokio::test]
async fn choose_two_of_five_pages() {
    let s = facebook(5).await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    crate::core::accounts::save_app_keys(&app, "facebook_page", "meta-app", "secret").unwrap();
    let Started::Browser { url, redirect_uri } =
        crate::core::oauth::start(&app, "facebook_page", None).await.unwrap()
    else {
        panic!("a browser login")
    };
    assert!(url.starts_with(&format!("{}/v27.0/dialog/oauth?", s.base)), "{url}");
    assert!(
        url.contains(
            "scope=pages_show_list%2Cpages_read_engagement%2Cpages_manage_posts%2Cpages_manage_engagement"
        ),
        "{url}"
    );
    assert!(redirect_uri.ends_with("/connect/facebook_page/callback"));
    let state = crate::testing::parse_query(url.split('?').nth(1).unwrap())["state"].clone();
    let done = crate::core::oauth::finish(
        &app,
        "facebook_page",
        &Callback { code: Some("code-1".into()), state: Some(state), ..Default::default() },
    )
    .await
    .unwrap();
    let Completed::Choose { pending } = done else { panic!("expected a choice of Pages") };
    assert_eq!(pending.accounts.len(), 5);
    let saved = crate::core::oauth::pick(&app, &pending.token, &["102".into(), "104".into()]).unwrap();
    assert_eq!(saved.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Page 2", "Page 4"]);
    assert_eq!(crate::core::accounts::list(&app).unwrap().len(), 2);
    let secret = crate::core::accounts::secret(&app, &saved[1].id).unwrap();
    assert_eq!(secret, json!({"access_token": "PAGE-TOKEN-4", "page_id": "104"}));
    // The user token was exchanged for a long-lived one before the Pages were read: their tokens
    // then do not expire, so nothing needs renewing.
    assert_eq!(s.calls("GET", &format!("{V}/oauth/access_token")).len(), 2);
    let acc = crate::core::accounts::get(&app, &saved[0].id).unwrap();
    assert!(acc.expires_at.is_none());
}

#[tokio::test]
async fn no_pages_says_a_facebook_page_is_required() {
    let s = facebook(0).await;
    let e =
        connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("a Facebook Page is required"), "{}", e.message);
}

#[tokio::test]
async fn pages_without_the_create_content_task_are_left_out() {
    let s = facebook(2).await;
    s.on("GET", &format!("{V}/me/accounts"), |_| {
        Reply::ok(json!({"data": [
            {"id": "1", "name": "Mine", "access_token": "T1", "tasks": ["CREATE_CONTENT"]},
            {"id": "2", "name": "Analyst only", "access_token": "T2", "tasks": ["ANALYZE"]},
        ]}))
    });
    let found =
        connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap();
    assert_eq!(found.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Mine"]);
}

#[tokio::test]
async fn second_connector_of_the_family_does_not_ask_for_keys_again() {
    let s = facebook(1).await;
    let (app, _d) = crate::testing::test_app_using(vec![
        Arc::new(connector(&s)),
        Arc::new(crate::connectors::instagram_facebook::InstagramFacebook::new(&s.base, &s.base, &s.base)),
        Arc::new(crate::connectors::threads::Threads::new(&s.base, &s.base)),
    ])
    .await;
    let saved = crate::core::accounts::save_app_keys(&app, "facebook_page", "meta-app", "secret").unwrap();
    assert_eq!(saved.connector, "meta");
    assert_eq!(saved.connectors, ["Facebook Page", "Instagram (through a Facebook Page)"]);
    // Instagram through a Facebook Page starts its login with the same keys, and its setup shows
    // its own redirect address to add to the same app.
    let Started::Browser { url, redirect_uri } =
        crate::core::oauth::start(&app, "instagram_facebook", None).await.unwrap()
    else {
        panic!("a browser login")
    };
    assert!(url.contains("client_id=meta-app"));
    assert!(redirect_uri.ends_with("/connect/instagram_facebook/callback"));
    let steps = crate::core::oauth::setup_steps(&app, "instagram_facebook").unwrap();
    assert!(steps.iter().any(|st| st.contains(&redirect_uri)), "{steps:?}");
    // Threads uses the Threads app id that the same Meta app shows, so it asks for those.
    assert!(crate::core::accounts::app_keys(&app, "threads").unwrap().is_none());
}

// ---------------------------------------------------------------------------------------------
// Publishing

#[test]
fn media_is_uploaded_directly_not_fetched_from_public_links() {
    assert!(FacebookPage::default().descriptor().media.public_links.is_empty());
}

#[tokio::test]
async fn three_images_make_one_post_whose_address_is_recorded() {
    let s = facebook(1).await;
    let dir = tempfile::tempdir().unwrap();
    let media = (1..=3)
        .map(|i| file(dir.path(), &format!("{i}.jpg"), MediaKind::Image, "image/jpeg", 2000))
        .collect();
    let c = connector(&s);
    let mut cx = cx(Part { text: "Three".into(), media }, json!({}));
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "101_9001".into(),
            url: Some("https://www.facebook.com/page/posts/101_9001".into())
        }
    );
    let photos = s.calls("POST", &format!("{V}/101/photos"));
    assert_eq!(photos.len(), 3);
    let body = String::from_utf8_lossy(&photos[0].body);
    assert!(body.contains("name=\"published\"\r\n\r\nfalse"), "photos are uploaded unpublished");
    assert!(body.contains("name=\"source\"; filename=\"1.jpg\""));
    assert_eq!(photos[0].headers["authorization"], "Bearer PAGE-TOKEN-1");
    let feed = s.calls("POST", &format!("{V}/101/feed"));
    assert_eq!(feed.len(), 1);
    assert_eq!(
        feed[0].json()["attached_media"],
        json!([{"media_fbid": "ph1"}, {"media_fbid": "ph2"}, {"media_fbid": "ph3"}])
    );
    assert_eq!(feed[0].json()["message"], "Three");
    assert_eq!(cx.progress["url"], "https://www.facebook.com/page/posts/101_9001");
}

#[tokio::test]
async fn link_post_with_a_first_comment() {
    let s = facebook(1).await;
    let c = connector(&s);
    let mut cx =
        cx(text("Read this"), json!({"link": "https://example.com/a", "first_comment": "More below"}));
    assert!(matches!(c.publish(&mut cx).await.unwrap(), Outcome::Published { .. }));
    let feed = s.calls("POST", &format!("{V}/101/feed"))[0].json();
    assert_eq!(
        (feed["message"].as_str(), feed["link"].as_str()),
        (Some("Read this"), Some("https://example.com/a"))
    );
    let comment = &s.calls("POST", &format!("{V}/101_9001/comments"))[0];
    assert_eq!(comment.json()["message"], "More below");
}

#[tokio::test]
async fn a_failed_first_comment_leaves_the_post_and_a_retry_adds_only_the_comment() {
    let s = facebook(1).await;
    s.on_seq(
        "POST",
        &format!("{V}/{{}}/comments"),
        vec![
            Reply::json(400, json!({"error": {"message": "(#100) bad comment", "code": 100}})),
            Reply::ok(json!({"id": "c2"})),
        ],
    );
    let c = connector(&s);
    let mut cx = cx(text("Hello"), json!({"first_comment": "First!"}));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert!(e.message.contains("the post is published, but the first comment failed"), "{}", e.message);
    assert!(c.published_partly(&cx.progress));
    assert!(!c.nothing_sent(&cx.progress));
    assert!(matches!(c.publish(&mut cx).await.unwrap(), Outcome::Published { .. }));
    assert_eq!(s.calls("POST", &format!("{V}/101/feed")).len(), 1, "the post is not repeated");
    assert_eq!(s.calls("POST", &format!("{V}/{{}}/comments")).len(), 2);
}

#[tokio::test]
async fn feed_video_is_streamed_with_its_description_and_title() {
    let s = facebook(1).await;
    let dir = tempfile::tempdir().unwrap();
    let v = file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", 300_000);
    let c = connector(&s);
    let mut cx = cx(Part { text: "Watch".into(), media: vec![v] }, json!({"video_title": "Trailer"}));
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published { id: "V77".into(), url: Some("https://www.facebook.com/101/videos/V77".into()) }
    );
    let up = &s.calls("POST", &format!("{V}/101/videos"))[0];
    let body = String::from_utf8_lossy(&up.body);
    assert!(body.contains("name=\"description\"\r\n\r\nWatch"));
    assert!(body.contains("name=\"title\"\r\n\r\nTrailer"));
    assert!(up.body_len > 300_000);
}

#[tokio::test]
async fn video_as_a_reel_is_published_after_meta_processes_it() {
    let s = facebook(1).await;
    s.on_seq(
        "GET",
        &format!("{V}/R1"),
        vec![
            Reply::ok(json!({"status": {"video_status": "processing", "uploading_phase": {"status": "complete"},
                "processing_phase": {"status": "in_progress"}, "publishing_phase": {"status": "not_started"}}})),
            Reply::ok(json!({"status": {"video_status": "ready", "processing_phase": {"status": "complete"},
                "publishing_phase": {"status": "complete", "publish_status": "published"}}})),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let v = file(dir.path(), "r.mp4", MediaKind::Video, "video/mp4", 50_000);
    let c = connector(&s);
    let mut cx = cx(Part { text: "My reel".into(), media: vec![v] }, json!({"video_as": "reel"}));
    assert_eq!(c.publish(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 10 });
    let up = &s.calls("POST", &format!("/video-upload{V}/R1"))[0];
    assert_eq!(up.headers["authorization"], "OAuth PAGE-TOKEN-1");
    assert_eq!((up.headers["offset"].as_str(), up.headers["file_size"].as_str()), ("0", "50000"));
    assert_eq!(up.body_len, 50_000);
    let reels: Vec<Value> =
        s.calls("POST", &format!("{V}/101/video_reels")).iter().map(|r| r.json()).collect();
    assert_eq!(reels[1]["upload_phase"], "finish");
    assert_eq!(reels[1]["video_state"], "PUBLISHED");
    assert_eq!(reels[1]["description"], "My reel");
    assert!(!c.nothing_sent(&cx.progress), "publishing was asked for");
    assert_eq!(c.poll(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 15 });
    assert_eq!(
        c.poll(&mut cx).await.unwrap(),
        Outcome::Published { id: "R1".into(), url: Some("https://www.facebook.com/reel/R1".into()) }
    );
    assert_eq!(s.calls("POST", &format!("{V}/101/video_reels")).len(), 2, "started and finished once");
}

#[tokio::test]
async fn a_reel_meta_cannot_process_fails_with_its_reason() {
    let s = facebook(1).await;
    s.on("GET", &format!("{V}/R1"), |_| {
        Reply::ok(json!({"status": {"video_status": "error", "processing_phase": {"status": "error", "error": {"message": "Video is too short"}}}}))
    });
    let dir = tempfile::tempdir().unwrap();
    let v = file(dir.path(), "r.mp4", MediaKind::Video, "video/mp4", 1000);
    let c = connector(&s);
    let mut cx = cx(Part { text: "".into(), media: vec![v] }, json!({"video_as": "reel"}));
    c.publish(&mut cx).await.unwrap();
    let e = c.poll(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("Video is too short"));
}

#[tokio::test]
async fn a_lost_answer_while_posting_is_not_retried_blindly() {
    let s = facebook(1).await;
    s.on("POST", &format!("{V}/{{}}/feed"), |_| {
        Reply::json(500, json!({"error": {"message": "An unknown error has occurred.", "code": 1}}))
    });
    let c = connector(&s);
    let mut cx = cx(text("Hello"), json!({}));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Unknown);
    assert!(!c.nothing_sent(&cx.progress));
    // Called again, it does not post a second time.
    assert_eq!(c.publish(&mut cx).await.unwrap_err().class, ErrorClass::Unknown);
    assert_eq!(s.calls("POST", &format!("{V}/101/feed")).len(), 1);
}

#[tokio::test]
async fn an_expired_page_token_is_a_credentials_error() {
    let s = facebook(1).await;
    s.on("POST", &format!("{V}/{{}}/feed"), |_| {
        Reply::json(400, json!({"error": {"message": "Error validating access token: The session has been invalidated", "type": "OAuthException", "code": 190, "error_subcode": 460}}))
    });
    let c = connector(&s);
    let mut cx = cx(text("Hello"), json!({}));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(c.nothing_sent(&cx.progress), "a refused post can be sent again after reconnecting");
}

#[tokio::test]
async fn validation_refuses_a_horizontal_reel_and_a_link_with_images() {
    let s = facebook(1).await;
    let c = connector(&s);
    let http = http_client();
    let account = AccountView {
        id: "a".into(),
        external_id: "101".into(),
        name: "P".into(),
        handle: None,
        settings: json!({}),
    };
    let vcx = ValidateCx { http: &http, account: &account, secret: None };
    let dir = tempfile::tempdir().unwrap();
    let mut v = file(dir.path(), "w.mp4", MediaKind::Video, "video/mp4", 10);
    v.width = Some(1920);
    v.height = Some(1080);
    v.duration_ms = Some(120_000);
    let content = |part: Part, options: Value| TargetContent {
        target_id: "t".into(),
        parts: vec![part],
        options,
        publish_at: None,
        utc_offset_secs: 0,
    };
    let p = c
        .validate(&vcx, &content(Part { text: "x".into(), media: vec![v] }, json!({"video_as": "reel"})))
        .await;
    let codes: Vec<&str> = p.iter().map(|p| p.code.as_str()).collect();
    assert_eq!(codes, ["reel_duration", "reel_not_vertical"]);
    let img = file(dir.path(), "a.jpg", MediaKind::Image, "image/jpeg", 10);
    let p = c
        .validate(
            &vcx,
            &content(Part { text: "x".into(), media: vec![img] }, json!({"link": "https://e.com"})),
        )
        .await;
    assert_eq!(p[0].code, "link_with_media");
    let p = c.validate(&vcx, &content(text(""), json!({}))).await;
    assert_eq!(p[0].code, "empty_post");
}

#[tokio::test]
async fn one_photo_as_a_story_is_uploaded_unpublished_then_posted_as_a_story() {
    let s = facebook(1).await;
    let dir = tempfile::tempdir().unwrap();
    let img = file(dir.path(), "s.jpg", MediaKind::Image, "image/jpeg", 2000);
    let c = connector(&s);
    let mut cx = cx(Part { text: "".into(), media: vec![img] }, json!({"post_as": "story"}));
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published { id: "S100".into(), url: Some("https://www.facebook.com/stories/S100".into()) }
    );
    assert_eq!(s.calls("POST", &format!("{V}/101/photos")).len(), 1);
    let story = &s.calls("POST", &format!("{V}/101/photo_stories"))[0];
    assert_eq!(story.json()["photo_id"], "ph1");
    assert!(s.calls("POST", &format!("{V}/101/feed")).is_empty(), "a story is not a feed post");
    // A retry does not publish the story again.
    assert!(matches!(c.publish(&mut cx).await.unwrap(), Outcome::Published { .. }));
    assert_eq!(s.calls("POST", &format!("{V}/101/photo_stories")).len(), 1);
}

#[tokio::test]
async fn one_video_as_a_story_finishes_with_its_post_id() {
    let s = facebook(1).await;
    let dir = tempfile::tempdir().unwrap();
    let v = file(dir.path(), "s.mp4", MediaKind::Video, "video/mp4", 50_000);
    let c = connector(&s);
    let mut cx = cx(Part { text: "".into(), media: vec![v] }, json!({"post_as": "story"}));
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published { id: "1234".into(), url: Some("https://www.facebook.com/stories/1234".into()) }
    );
    let up = &s.calls("POST", &format!("/video-upload{V}/SV1"))[0];
    assert_eq!(up.headers["authorization"], "OAuth PAGE-TOKEN-1");
    assert_eq!(up.body_len, 50_000);
    let calls: Vec<Value> =
        s.calls("POST", &format!("{V}/101/video_stories")).iter().map(|r| r.json()).collect();
    assert_eq!(calls.len(), 2, "started and finished once");
    assert_eq!(calls[1]["upload_phase"], "finish");
    assert_eq!(calls[1]["video_id"], "SV1");
    assert!(calls[1].get("description").is_none(), "a story carries no text");
    assert!(s.calls("POST", &format!("{V}/101/video_reels")).is_empty());
    assert!(!c.nothing_sent(&cx.progress));
}

#[tokio::test]
async fn story_validation_refuses_text_a_link_and_two_files() {
    let s = facebook(1).await;
    let c = connector(&s);
    let http = http_client();
    let account = AccountView {
        id: "a".into(),
        external_id: "101".into(),
        name: "P".into(),
        handle: None,
        settings: json!({}),
    };
    let vcx = ValidateCx { http: &http, account: &account, secret: None };
    let dir = tempfile::tempdir().unwrap();
    let media = vec![
        file(dir.path(), "1.jpg", MediaKind::Image, "image/jpeg", 10),
        file(dir.path(), "2.jpg", MediaKind::Image, "image/jpeg", 10),
    ];
    let content = |part: Part, options: Value| TargetContent {
        target_id: "t".into(),
        parts: vec![part],
        options,
        publish_at: None,
        utc_offset_secs: 0,
    };
    let p = c
        .validate(
            &vcx,
            &content(
                Part { text: "Hello".into(), media },
                json!({"post_as": "story", "link": "https://e.com", "first_comment": "First!"}),
            ),
        )
        .await;
    let codes: Vec<&str> = p.iter().map(|p| p.code.as_str()).collect();
    assert!(codes.contains(&"story_media_count"), "{codes:?}");
    assert!(codes.contains(&"story_text"), "{codes:?}");
    assert!(codes.contains(&"story_link"), "{codes:?}");
    assert!(codes.contains(&"story_first_comment"), "{codes:?}");
    // One vertical video with no text is a valid story; a long horizontal one is not.
    let v = file(dir.path(), "s.mp4", MediaKind::Video, "video/mp4", 10);
    let p = c
        .validate(&vcx, &content(Part { text: "".into(), media: vec![v] }, json!({"post_as": "story"})))
        .await;
    assert!(p.is_empty(), "{p:?}");
    let mut v = file(dir.path(), "w.mp4", MediaKind::Video, "video/mp4", 10);
    v.width = Some(1920);
    v.height = Some(1080);
    v.duration_ms = Some(61_000);
    let p = c
        .validate(&vcx, &content(Part { text: "".into(), media: vec![v] }, json!({"post_as": "story"})))
        .await;
    let codes: Vec<&str> = p.iter().map(|p| p.code.as_str()).collect();
    assert_eq!(codes, ["story_video_duration", "story_not_vertical"]);
}
