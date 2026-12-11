//! Instagram with Instagram Login against a stand-in serving www.instagram.com, api.instagram.com
//! and graph.instagram.com. The routes for media containers are shared with the tests of
//! Instagram through a Facebook Page.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::media::MediaKind;
use crate::testing::{Reply, Standin};

pub(crate) const V: &str = "/v27.0";
/// The public address the test links are made under.
pub(crate) const LINKS: &str = "https://sendcast.example";

/// Whether `url` is a signed public link to `f`.
pub(crate) fn is_link_to(url: &str, f: &MediaFile) -> bool {
    let ext = crate::links::extension(&f.mime);
    url.starts_with(&format!("{LINKS}/public/media/")) && url.ends_with(&format!("/{}.{ext}", f.id))
}

/// Container routes: every container is created and finished; `media_publish` returns `M900`.
pub(crate) fn container_routes(s: &Standin) {
    s.on("GET", &format!("{V}/{{}}"), |r| {
        let id = r.path.rsplit('/').next().unwrap().to_string();
        if r.query.get("fields").is_some_and(|f| f.contains("status_code")) {
            Reply::ok(
                json!({"id": id, "status_code": "FINISHED", "status": "Finished: Media has been uploaded"}),
            )
        } else {
            Reply::ok(json!({"id": id, "permalink": format!("https://www.instagram.com/p/{id}/")}))
        }
    });
    let n = Arc::new(Mutex::new(0));
    s.on("POST", &format!("{V}/{{}}/media"), move |r| {
        let mut n = n.lock().unwrap();
        *n += 1;
        let form = r.form();
        if form.get("upload_type").map(String::as_str) == Some("resumable") {
            Reply::ok(json!({"id": format!("c{n}"), "uri": format!("https://rupload.facebook.com/ig-api-upload/v27.0/c{n}")}))
        } else {
            Reply::ok(json!({"id": format!("c{n}")}))
        }
    });
    s.on("POST", &format!("{V}/{{}}/media_publish"), |_| Reply::ok(json!({"id": "M900"})));
    s.on("POST", &format!("{V}/{{}}/comments"), |_| Reply::ok(json!({"id": "cm1"})));
    s.on("POST", &format!("/ig-api-upload{V}/{{}}"), |_| {
        Reply::ok(json!({"success": true, "message": "Upload successful."}))
    });
}

async fn instagram() -> Standin {
    let s = Standin::start().await;
    container_routes(&s);
    s.on("POST", "/oauth/access_token", |r| {
        let f = r.form();
        assert_eq!((f["grant_type"].as_str(), f["client_id"].as_str()), ("authorization_code", "ig-app"));
        Reply::ok(json!({"access_token": "short-ig", "user_id": 1789, "permissions": "instagram_business_basic,instagram_business_content_publish"}))
    });
    s.on("GET", "/access_token", |r| {
        assert_eq!(
            (r.query["grant_type"].as_str(), r.query["access_token"].as_str()),
            ("ig_exchange_token", "short-ig")
        );
        Reply::ok(json!({"access_token": "long-ig", "token_type": "bearer", "expires_in": 5_183_944}))
    });
    s.on("GET", &format!("{V}/me"), |_| {
        Reply::ok(
            json!({"user_id": "1789", "username": "studio", "name": "Studio", "account_type": "BUSINESS",
            "profile_picture_url": "https://cdn.example/p.jpg"}),
        )
    });
    s.on("GET", "/refresh_access_token", |r| {
        assert_eq!(r.query["grant_type"], "ig_refresh_token");
        Reply::ok(json!({"access_token": "renewed-ig", "token_type": "bearer", "expires_in": 5_184_000}))
    });
    s
}

fn connector(s: &Standin) -> Instagram {
    Instagram::new(&s.base, &s.base, &s.base)
}

fn keys() -> AppKeys {
    AppKeys { client_id: "ig-app".into(), client_secret: "ig-secret".into() }
}

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

pub(crate) fn file(dir: &std::path::Path, name: &str, kind: MediaKind, size: usize) -> MediaFile {
    let path = dir.join(name);
    std::fs::write(&path, vec![1u8; size]).unwrap();
    MediaFile {
        id: format!("med_{name}"),
        name: name.into(),
        kind,
        mime: if kind == MediaKind::Video { "video/mp4".into() } else { "image/jpeg".into() },
        size: size as u64,
        width: Some(1080),
        height: Some(1350),
        duration_ms: (kind == MediaKind::Video).then_some(20_000),
        alt: None,
        path: Some(path),
    }
}

pub(crate) fn cx(media: Vec<MediaFile>, options: Value, secret: Value) -> PublishCx {
    PublishCx {
        links: crate::links::MediaLinks::for_tests(LINKS),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "1789".into(),
            name: "Studio".into(),
            handle: Some("studio".into()),
            settings: json!({}),
        },
        secret,
        app: None,
        content: TargetContent {
            target_id: "tgt_1".into(),
            parts: vec![Part { text: "Caption #one".into(), media }],
            options,
            publish_at: None,
            utc_offset_secs: 0,
        },
        progress: json!({}),
        sink: Arc::new(Sink),
    }
}

fn ig_cx(media: Vec<MediaFile>, options: Value) -> PublishCx {
    cx(media, options, json!({"access_token": "long-ig", "user_id": "1789"}))
}

pub(crate) fn content(media: Vec<MediaFile>) -> TargetContent {
    TargetContent {
        target_id: "t".into(),
        parts: vec![Part { text: "Just words".into(), media }],
        options: json!({}),
        publish_at: None,
        utc_offset_secs: 0,
    }
}

// ---------------------------------------------------------------------------------------------
// Login and renewal

#[tokio::test]
async fn instagram_login_connects_a_professional_account_with_a_long_lived_token() {
    let s = instagram().await;
    let c = connector(&s);
    let url = c.authorize_url(&keys(), "https://me/connect/instagram/callback", "st", "ch").unwrap();
    assert!(url.starts_with(&format!("{}/oauth/authorize?", s.base)), "{url}");
    assert!(url.contains("scope=instagram_business_basic%2Cinstagram_business_content_publish%2Cinstagram_business_manage_comments%2Cinstagram_business_manage_insights"));
    let a = c.complete_login(&http_client(), &keys(), "https://me/cb", "code", "v").await.unwrap().remove(0);
    assert_eq!(
        (a.external_id.as_str(), a.handle.as_deref(), a.name.as_str()),
        ("1789", Some("studio"), "Studio")
    );
    assert_eq!(
        a.secret,
        json!({"access_token": "long-ig", "user_id": "1789", "scope": "instagram_business_basic,instagram_business_content_publish"})
    );
    assert!(a.has_refresh);
    assert_eq!(a.expires_in, Some(5_183_944 - meta::RENEW_EARLY_SECS));
    assert_eq!(s.calls("GET", &format!("{V}/me"))[0].headers["authorization"], "Bearer long-ig");
}

#[tokio::test]
async fn instagram_login_refuses_a_personal_account() {
    let s = instagram().await;
    s.on("GET", &format!("{V}/me"), |_| {
        Reply::ok(json!({"user_id": "5", "username": "me", "account_type": "PERSONAL"}))
    });
    let e = connector(&s)
        .complete_login(&http_client(), &keys(), "https://me/cb", "code", "v")
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.hint.as_deref().unwrap().contains("professional account"));
    assert!(!e.hint.unwrap().contains("Facebook Page"), "Instagram Login needs no Page");
}

#[tokio::test]
async fn instagram_login_access_is_renewed_when_about_50_days_old() {
    let s = instagram().await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    crate::core::accounts::save_app_keys(&app, "instagram", "ig-app", "ig-secret").unwrap();
    let new = connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap();
    let acc = crate::core::accounts::save_new(&app, "instagram", new).unwrap()[0].id.clone();
    let sched = crate::scheduler::Scheduler::new(app.clone());
    crate::testing::manual_clock(&app).advance(45 * 86_400);
    sched.clone().dispatch().await.unwrap();
    assert!(s.calls("GET", "/refresh_access_token").is_empty(), "not yet");
    crate::testing::manual_clock(&app).advance(5 * 86_400);
    sched.clone().dispatch().await.unwrap();
    assert_eq!(s.calls("GET", "/refresh_access_token")[0].query["access_token"], "long-ig");
    assert_eq!(crate::core::accounts::secret(&app, &acc).unwrap()["access_token"], "renewed-ig");
}

// ---------------------------------------------------------------------------------------------
// Publishing

#[tokio::test]
async fn text_only_fails_validation() {
    let s = instagram().await;
    let http = http_client();
    let account = AccountView {
        id: "a".into(),
        external_id: "1".into(),
        name: "S".into(),
        handle: None,
        settings: json!({}),
    };
    let vcx = ValidateCx { http: &http, account: &account, secret: None };
    let p = connector(&s).validate(&vcx, &content(vec![])).await;
    assert_eq!(p[0].code, "media_required");
    assert!(p[0].message.contains("Instagram needs at least one image or video"));
}

#[test]
fn images_and_video_are_fetched_from_public_links() {
    // The core refuses such media unless SENDCAST_PUBLIC_URL is https (`public_address_needed`).
    let d = Instagram::default().descriptor();
    assert_eq!(d.media.public_links, vec![MediaKind::Image, MediaKind::Video]);
    assert!(d.account_settings.is_empty(), "no media address setting any more");
}

#[tokio::test]
async fn one_image_is_a_feed_post_with_a_first_comment() {
    let s = instagram().await;
    let dir = tempfile::tempdir().unwrap();
    let mut img = file(dir.path(), "a.jpg", MediaKind::Image, 100);
    img.alt = Some("A cat".into());
    let c = connector(&s);
    let mut cx = ig_cx(vec![img.clone()], json!({"first_comment": "#more #tags"}));
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published { id: "M900".into(), url: Some("https://www.instagram.com/p/M900/".into()) }
    );
    let create = s.calls("POST", &format!("{V}/1789/media"))[0].form();
    assert!(is_link_to(&create["image_url"], &img), "{}", create["image_url"]);
    assert_eq!((create["caption"].as_str(), create["alt_text"].as_str()), ("Caption #one", "A cat"));
    assert!(!create.contains_key("is_carousel_item"));
    assert_eq!(s.calls("POST", &format!("{V}/1789/media_publish"))[0].form()["creation_id"], "c1");
    assert_eq!(s.calls("POST", &format!("{V}/M900/comments"))[0].form()["message"], "#more #tags");
}

#[tokio::test]
async fn one_video_is_a_reel_fetched_from_a_public_link() {
    let s = instagram().await;
    let dir = tempfile::tempdir().unwrap();
    let c = connector(&s);
    let video = file(dir.path(), "v.mp4", MediaKind::Video, 100);
    let mut cx = ig_cx(vec![video.clone()], json!({"share_to_feed": false}));
    assert!(matches!(c.publish(&mut cx).await.unwrap(), Outcome::Published { .. }));
    let create = s.calls("POST", &format!("{V}/1789/media"))[0].form();
    assert_eq!(create["media_type"], "REELS");
    assert!(is_link_to(&create["video_url"], &video), "{}", create["video_url"]);
    assert_eq!(create["share_to_feed"], "false");
    assert!(
        s.calls("POST", &format!("/ig-api-upload{V}/{{}}")).is_empty(),
        "Instagram Login has no resumable upload"
    );
}

#[tokio::test]
async fn carousel_of_four_images_and_a_video_is_published_after_every_item_is_processed() {
    let s = instagram().await;
    // The video (fifth container) is still processing at the first check.
    let checks = Arc::new(Mutex::new(0));
    s.on("GET", &format!("{V}/c5"), move |_| {
        let mut n = checks.lock().unwrap();
        *n += 1;
        Reply::ok(json!({"status_code": if *n == 1 { "IN_PROGRESS" } else { "FINISHED" }}))
    });
    let dir = tempfile::tempdir().unwrap();
    let mut media: Vec<MediaFile> =
        (1..=4).map(|i| file(dir.path(), &format!("{i}.jpg"), MediaKind::Image, 100)).collect();
    media.push(file(dir.path(), "v.mp4", MediaKind::Video, 100));
    let c = connector(&s);
    let mut cx = ig_cx(media, json!({}));
    assert_eq!(c.publish(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 30 });
    assert!(
        s.calls("POST", &format!("{V}/1789/media_publish")).is_empty(),
        "nothing is published while an item processes"
    );
    assert!(c.nothing_sent(&cx.progress));
    let out = c.poll(&mut cx).await.unwrap();
    assert!(matches!(out, Outcome::Published { ref id, .. } if id == "M900"));
    let creates: Vec<_> = s.calls("POST", &format!("{V}/1789/media")).iter().map(|r| r.form()).collect();
    assert_eq!(creates.len(), 6, "five items and the carousel, each created once");
    for item in &creates[..5] {
        assert_eq!(item["is_carousel_item"], "true");
        assert!(!item.contains_key("caption"), "items carry no caption");
    }
    assert_eq!(creates[4]["media_type"], "VIDEO");
    assert_eq!(creates[5]["media_type"], "CAROUSEL");
    assert_eq!(creates[5]["children"], "c1,c2,c3,c4,c5");
    assert_eq!(creates[5]["caption"], "Caption #one");
    let published = s.calls("POST", &format!("{V}/1789/media_publish"));
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].form()["creation_id"], "c6");
}

#[tokio::test]
async fn a_container_meta_cannot_process_fails_with_its_reason_and_creates_no_post() {
    let s = instagram().await;
    s.on("GET", &format!("{V}/c1"), |_| {
        Reply::ok(json!({"status_code": "ERROR", "status": "Error: The video's aspect ratio is not supported (2207009)"}))
    });
    let dir = tempfile::tempdir().unwrap();
    let c = connector(&s);
    let mut cx = ig_cx(vec![file(dir.path(), "v.mp4", MediaKind::Video, 100)], json!({}));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("aspect ratio is not supported"), "{}", e.message);
    assert!(s.calls("POST", &format!("{V}/1789/media_publish")).is_empty());
    assert!(c.nothing_sent(&cx.progress));
}

#[tokio::test]
async fn a_lost_publish_answer_is_not_retried_blindly() {
    let s = instagram().await;
    s.on("POST", &format!("{V}/{{}}/media_publish"), |_| {
        Reply::json(500, json!({"error": {"message": "An unexpected error has occurred.", "code": 2, "is_transient": true}}))
    });
    let dir = tempfile::tempdir().unwrap();
    let c = connector(&s);
    let mut cx = ig_cx(vec![file(dir.path(), "a.jpg", MediaKind::Image, 100)], json!({}));
    assert_eq!(c.publish(&mut cx).await.unwrap_err().class, ErrorClass::Unknown);
    assert!(!c.nothing_sent(&cx.progress));
    assert_eq!(c.publish(&mut cx).await.unwrap_err().class, ErrorClass::Unknown);
    assert_eq!(s.calls("POST", &format!("{V}/1789/media_publish")).len(), 1);
}

#[tokio::test]
async fn too_many_hashtags_fail_validation() {
    let s = instagram().await;
    let http = http_client();
    let account = AccountView {
        id: "a".into(),
        external_id: "1".into(),
        name: "S".into(),
        handle: None,
        settings: json!({}),
    };
    let vcx = ValidateCx { http: &http, account: &account, secret: None };
    let dir = tempfile::tempdir().unwrap();
    let mut c = content(vec![file(dir.path(), "a.jpg", MediaKind::Image, 10)]);
    c.parts[0].text = (0..31).map(|i| format!("#t{i}")).collect::<Vec<_>>().join(" ");
    let p = connector(&s).validate(&vcx, &c).await;
    assert_eq!(p[0].code, "too_many_hashtags");
}

// ---------------------------------------------------------------------------------------------
// Images Instagram would refuse

async fn problems_of(s: &Standin, c: TargetContent) -> Vec<crate::error::Problem> {
    let http = http_client();
    let account = AccountView {
        id: "a".into(),
        external_id: "1".into(),
        name: "S".into(),
        handle: None,
        settings: json!({}),
    };
    let vcx = ValidateCx { http: &http, account: &account, secret: None };
    connector(s).validate(&vcx, &c).await
}

fn image(dir: &std::path::Path, name: &str, mime: &str, w: u32, h: u32, size: usize) -> MediaFile {
    MediaFile {
        mime: mime.into(),
        width: Some(w),
        height: Some(h),
        size: size as u64,
        ..file(dir, name, MediaKind::Image, size)
    }
}

#[tokio::test]
async fn a_3_by_4_image_is_refused_and_the_message_names_the_way_out() {
    let s = instagram().await;
    let dir = tempfile::tempdir().unwrap();
    let c = content(vec![image(dir.path(), "evisa--5.jpg", "image/jpeg", 3504, 4672, 100)]);
    let p = problems_of(&s, c).await;
    assert_eq!(p.len(), 1, "{p:?}");
    assert_eq!(p[0].code, "aspect_ratio");
    assert_eq!(p[0].message, "Instagram takes images from 4:5 to 1.91:1; evisa--5.jpg is 3504×4672");
    assert!(p[0].hint.as_deref().unwrap().contains("fit_images"), "{:?}", p[0].hint);
}

#[tokio::test]
async fn a_png_and_a_large_file_are_refused_without_fitting() {
    let s = instagram().await;
    let dir = tempfile::tempdir().unwrap();
    let png = image(dir.path(), "a.png", "image/png", 1080, 1350, 100);
    let big = image(dir.path(), "b.jpg", "image/jpeg", 1080, 1350, 9 * 1024 * 1024);
    let p = problems_of(&s, content(vec![png, big])).await;
    let codes: Vec<_> = p.iter().map(|p| (p.code.as_str(), p.path.as_deref())).collect();
    assert_eq!(
        codes,
        [
            ("media_type_not_supported", Some("parts[0].media[0]")),
            ("media_too_large", Some("parts[0].media[1]"))
        ]
    );
    assert!(
        p[0].message.contains("JPEG images only") && p[0].message.contains("image/png"),
        "{}",
        p[0].message
    );
}

#[tokio::test]
async fn asking_for_fitting_accepts_what_it_can_prepare() {
    let s = instagram().await;
    let dir = tempfile::tempdir().unwrap();
    for options in [json!({"fit_images": "pad"}), json!({"fit_images": "crop", "fit_background": "auto"})] {
        let mut c = content(vec![
            image(dir.path(), "a.jpg", "image/jpeg", 3504, 4672, 100),
            image(dir.path(), "b.png", "image/png", 1080, 1350, 100),
            image(dir.path(), "c.webp", "image/webp", 4000, 1000, 20 * 1024 * 1024),
        ]);
        c.options = options;
        assert!(problems_of(&s, c).await.is_empty());
    }
    let mut c = content(vec![image(dir.path(), "a.jpg", "image/jpeg", 3504, 4672, 100)]);
    c.options = json!({"fit_images": "off"});
    assert_eq!(problems_of(&s, c).await[0].code, "aspect_ratio", "off keeps today's behaviour");
}

#[tokio::test]
async fn allow_3_4_widens_the_accepted_range_to_3_by_4_and_no_further() {
    let s = instagram().await;
    let dir = tempfile::tempdir().unwrap();
    let mut c = content(vec![image(dir.path(), "a.jpg", "image/jpeg", 3504, 4672, 100)]);
    c.options = json!({"allow_3_4": true});
    assert!(problems_of(&s, c).await.is_empty(), "3:4 passes untouched");
    let mut c = content(vec![image(dir.path(), "b.jpg", "image/jpeg", 1080, 1620, 100)]);
    c.options = json!({"allow_3_4": true});
    let p = problems_of(&s, c).await;
    assert_eq!(p[0].message, "Instagram takes images from 3:4 to 1.91:1; b.jpg is 1080×1620");
    let mut c = content(vec![image(dir.path(), "a.jpg", "image/jpeg", 3504, 4672, 100)]);
    c.options = json!({"allow_3_4": false});
    assert_eq!(problems_of(&s, c).await[0].code, "aspect_ratio");
}

#[tokio::test]
async fn the_fit_options_are_checked() {
    let s = instagram().await;
    let dir = tempfile::tempdir().unwrap();
    let check = |options: Value| {
        let mut c = content(vec![image(dir.path(), "a.jpg", "image/jpeg", 1080, 1350, 100)]);
        c.options = options;
        problems_of(&s, c)
    };
    assert!(check(json!({"fit_images": "pad", "fit_background": "#ffffff"})).await.is_empty());
    assert!(check(json!({"fit_images": "off"})).await.is_empty());
    let p = check(json!({"fit_images": "stretch"})).await;
    assert_eq!(p[0].code, "bad_option");
    assert!(p[0].message.contains("stretch") && p[0].message.contains("pad"), "{}", p[0].message);
    let p = check(json!({"fit_images": "pad", "fit_background": "teal"})).await;
    assert_eq!((p[0].code.as_str(), p[0].path.as_deref()), ("bad_option", Some("options.fit_background")));
    let d = Instagram::default().descriptor();
    assert!(d.options_schema.to_string().contains("fit_images"), "listed with the connector's options");
    assert_eq!(d.media.image_types.len(), 4, "the types fit_images can convert");
}

// ---------------------------------------------------------------------------------------------
// Analytics

const NOW: i64 = 1_800_000_000;

fn ig_time(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0).unwrap().format("%Y-%m-%dT%H:%M:%S+0000").to_string()
}

pub(crate) fn analytics_cx(now: i64) -> AnalyticsCx {
    AnalyticsCx {
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "1789".into(),
            name: "Studio".into(),
            handle: Some("studio".into()),
            settings: json!({}),
        },
        secret: json!({"access_token": "long-ig", "scope": "instagram_business_basic,instagram_business_manage_insights"}),
        app: None,
        now,
    }
}

fn withheld(metric: &str) -> Reply {
    Reply::json(
        400,
        json!({"error": {"message": format!("(#10) The metric {metric} is not available for this media"), "type": "OAuthException", "code": 10}}),
    )
}

/// Insights for media `reel1`, `album1` and `post1`; `post1` withholds shares.
pub(crate) fn insights_routes(s: &Standin) {
    s.on("GET", &format!("{V}/1789/media"), |r| {
        assert!(r.query["fields"].contains("media_product_type"));
        Reply::ok(json!({"data": [
            {"id": "reel1", "media_type": "VIDEO", "media_product_type": "REELS", "permalink": "https://www.instagram.com/reel/R1/", "timestamp": ig_time(NOW - 3600), "caption": "A reel"},
            {"id": "album1", "media_type": "CAROUSEL_ALBUM", "media_product_type": "FEED", "permalink": "https://www.instagram.com/p/A1/", "timestamp": ig_time(NOW - 5 * 86_400)},
            {"id": "post1", "media_type": "IMAGE", "media_product_type": "FEED", "permalink": "https://www.instagram.com/p/P1/", "timestamp": ig_time(NOW - 10 * 86_400)}
        ], "paging": {"cursors": {"after": "c2"}, "next": "https://graph/next"}}))
    });
    s.on("GET", &format!("{V}/{{}}/insights"), |r| {
        let media = r.path.split('/').nth(2).unwrap().to_string();
        let metrics: Vec<String> = r.query["metric"].split(',').map(String::from).collect();
        if media == "1789" {
            let rows = |name: &str, base: i64| json!({"name": name, "period": "day", "values": [
                {"value": base, "end_time": "2027-01-14T08:00:00+0000"},
                {"value": base + 10, "end_time": "2027-01-15T08:00:00+0000"}]});
            return Reply::ok(json!({"data": [if metrics[0] == "reach" { rows("reach", 900) } else { rows("follower_count", 3) }]}));
        }
        if media == "post1" && metrics.iter().any(|m| m == "shares") {
            return withheld("shares");
        }
        let value = |m: &str| match m {
            "views" => 2000, "reach" => 1500, "likes" => 120, "comments" => 14, "shares" => 9, "saved" => 30,
            "ig_reels_avg_watch_time" => 6400, "ig_reels_video_view_total_time" => 12_800_000, _ => 0,
        };
        let data: Vec<Value> = metrics.iter().map(|m| json!({"name": m, "period": "lifetime", "values": [{"value": value(m)}]})).collect();
        Reply::ok(json!({"data": data}))
    });
    s.on("GET", &format!("{V}/1789"), |_| Reply::ok(json!({"id": "1789", "followers_count": 4321})));
}

#[tokio::test]
async fn an_account_without_the_insights_permission_shows_reconnect_and_still_publishes() {
    let s = instagram().await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    let new = connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap();
    let acc = crate::core::accounts::save_new(&app, "instagram", new).unwrap()[0].id.clone();
    let st = crate::analytics::report::status(&app, &acc).unwrap();
    assert_eq!(st.needs.as_deref(), Some("reconnect to collect analytics"));
    let dir = tempfile::tempdir().unwrap();
    let mut pcx = cx(
        vec![file(dir.path(), "a.jpg", MediaKind::Image, 1000)],
        json!({}),
        json!({"access_token": "long-ig"}),
    );
    let out = connector(&s).publish(&mut pcx).await.unwrap();
    assert!(matches!(out, Outcome::Published { .. } | Outcome::Processing { .. }), "{out:?}");
    // Granted at the next login: collection is allowed.
    let c = connector(&s);
    assert!(c.analytics_permitted(&analytics_cx(NOW).secret));
}

#[tokio::test]
async fn media_are_discovered_with_their_type() {
    let s = instagram().await;
    insights_routes(&s);
    let at = Discovery { since: NOW - 90 * 86_400, cursor: None, newest_known: None };
    let page = connector(&s).discover_posts(&analytics_cx(NOW), &at).await.unwrap();
    let kinds: Vec<(&str, Option<&str>)> =
        page.items.iter().map(|p| (p.external_id.as_str(), p.kind.as_deref())).collect();
    assert_eq!(kinds, vec![("reel1", Some("reel")), ("album1", Some("album")), ("post1", Some("post"))]);
    assert_eq!(page.items[0].published_at, NOW - 3600);
    assert_eq!(page.items[0].url.as_deref(), Some("https://www.instagram.com/reel/R1/"));
    assert_eq!(page.next.as_deref(), Some("c2"));
}

#[tokio::test]
async fn a_reel_an_album_and_a_withheld_metric() {
    let s = instagram().await;
    insights_routes(&s);
    let posts = vec![
        TrackedRef { external_id: "reel1".into(), kind: Some("reel".into()), published_at: NOW - 3600 },
        TrackedRef {
            external_id: "album1".into(),
            kind: Some("album".into()),
            published_at: NOW - 5 * 86_400,
        },
        TrackedRef {
            external_id: "post1".into(),
            kind: Some("post".into()),
            published_at: NOW - 10 * 86_400,
        },
    ];
    let out = connector(&s).post_numbers(&analytics_cx(NOW), &posts).await.unwrap();
    let reel = &out[0];
    assert!(reel.partial, "under 48 hours");
    assert_eq!(reel.numbers.extra["avg_watch_time_ms"], json!(6400));
    assert_eq!(reel.numbers.views, Some(2000));
    let album = &out[1];
    assert!(!album.partial);
    assert_eq!(
        (album.numbers.reach, album.numbers.reactions, album.numbers.saves),
        (Some(1500), Some(120), Some(30))
    );
    assert!(!album.numbers.extra.contains_key("avg_watch_time_ms"), "feed metrics only");
    let post = &out[2];
    assert_eq!(post.numbers.shares, None, "withheld, so absent rather than 0");
    assert_eq!(post.numbers.comments, Some(14), "the rest is still collected");
    let album_call = s.calls("GET", &format!("{V}/album1/insights"));
    assert_eq!(album_call[0].query["metric"], "views,reach,likes,comments,shares,saved");
}

#[tokio::test]
async fn every_metric_withheld_asks_to_reconnect() {
    let s = instagram().await;
    s.on("GET", &format!("{V}/{{}}/insights"), |_| withheld("views"));
    let posts = vec![TrackedRef { external_id: "p".into(), kind: None, published_at: NOW - 86_400 * 3 }];
    let e = connector(&s).post_numbers(&analytics_cx(NOW), &posts).await.unwrap_err();
    assert!(e.is_analytics_permission(), "{e:?}");
}

#[tokio::test]
async fn daily_reach_new_followers_and_the_follower_count() {
    let s = instagram().await;
    insights_routes(&s);
    let days = connector(&s).account_numbers(&analytics_cx(NOW), "2027-01-09", "2027-01-15").await.unwrap();
    assert_eq!(days.len(), 3, "{days:?}");
    assert_eq!(
        (days[0].day.as_str(), days[0].reach, days[0].followers_gained),
        ("2027-01-13", Some(900), Some(3))
    );
    assert_eq!(
        (days[1].day.as_str(), days[1].reach, days[1].followers_gained),
        ("2027-01-14", Some(910), Some(13))
    );
    assert_eq!(days[1].followers, None);
    // The follower count belongs to the day of collection.
    assert_eq!((days[2].day.as_str(), days[2].followers, days[2].reach), ("2027-01-15", Some(4321), None));
}
