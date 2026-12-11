//! Instagram through a Facebook Page against a stand-in serving www.facebook.com,
//! graph.facebook.com and rupload.facebook.com.

use serde_json::{Value, json};

use super::*;
use crate::connectors::instagram::tests::{V, container_routes, content, cx, file, is_link_to};
use crate::media::MediaKind;
use crate::testing::{Reply, Standin};

async fn meta_graph(pages: Value) -> Standin {
    let s = Standin::start().await;
    container_routes(&s);
    s.on("GET", &format!("{V}/oauth/access_token"), |r| {
        if r.query.get("grant_type").map(String::as_str) == Some("fb_exchange_token") {
            Reply::ok(json!({"access_token": "long-user", "token_type": "bearer", "expires_in": 5_183_944}))
        } else {
            Reply::ok(json!({"access_token": "short-user", "token_type": "bearer"}))
        }
    });
    s.on("GET", &format!("{V}/me/accounts"), move |r| {
        assert!(r.query["fields"].contains("instagram_business_account"));
        Reply::ok(pages.clone())
    });
    s
}

fn connector(s: &Standin) -> InstagramFacebook {
    InstagramFacebook::new(&s.base, &s.base, &s.base)
}

fn keys() -> AppKeys {
    AppKeys { client_id: "meta-app".into(), client_secret: "secret".into() }
}

fn page_cx(media: Vec<MediaFile>, options: Value) -> PublishCx {
    cx(media, options, json!({"access_token": "PAGE-TOKEN", "page_id": "101"}))
}

#[tokio::test]
async fn each_page_with_a_linked_professional_account_becomes_a_choice() {
    let s = meta_graph(json!({"data": [
        {"id": "101", "name": "Studio Page", "access_token": "PT1",
            "instagram_business_account": {"id": "1789", "username": "studio", "name": "Studio", "profile_picture_url": "https://cdn/p.jpg"}},
        {"id": "102", "name": "Page without Instagram", "access_token": "PT2"},
        {"id": "103", "name": "Shop Page", "access_token": "PT3", "instagram_business_account": {"id": "1790", "username": "shop"}},
    ]}))
    .await;
    let c = connector(&s);
    let url = c.authorize_url(&keys(), "https://me/connect/instagram_facebook/callback", "st", "ch").unwrap();
    assert!(url.starts_with(&format!("{}/v27.0/dialog/oauth?", s.base)), "{url}");
    assert!(url.contains("instagram_content_publish"));
    let found = c.complete_login(&http_client(), &keys(), "https://me/cb", "code", "v").await.unwrap();
    assert_eq!(found.iter().map(|a| a.external_id.as_str()).collect::<Vec<_>>(), ["1789", "1790"]);
    assert_eq!((found[0].name.as_str(), found[1].name.as_str()), ("Studio", "shop"));
    assert_eq!(found[0].secret, json!({"access_token": "PT1", "page_id": "101"}));
    assert!(!found[0].has_refresh && found[0].expires_in.is_none(), "Page tokens do not expire");
    assert!(c.descriptor().choose_accounts);
    assert_eq!(c.descriptor().app_family.as_deref(), Some("meta"));
}

#[tokio::test]
async fn no_linked_professional_account_says_to_switch_and_link_it() {
    let s = meta_graph(json!({"data": [{"id": "102", "name": "Page", "access_token": "PT2"}]})).await;
    let e = connector(&s)
        .complete_login(&http_client(), &keys(), "https://me/cb", "code", "v")
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    let hint = e.hint.unwrap();
    assert!(hint.contains("professional account") && hint.contains("Facebook Page"), "{hint}");
}

#[tokio::test]
async fn text_only_fails_validation() {
    let s = meta_graph(json!({"data": []})).await;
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
}

#[test]
fn only_images_are_fetched_from_public_links() {
    // Video goes through rupload, so only images need SENDCAST_PUBLIC_URL to be https; the core
    // refuses them otherwise (`public_address_needed`).
    let d = InstagramFacebook::default().descriptor();
    assert_eq!(d.media.public_links, vec![MediaKind::Image]);
    assert!(d.account_settings.is_empty(), "no media address setting any more");
}

#[tokio::test]
async fn reel_video_is_uploaded_to_rupload_with_the_page_token() {
    let s = meta_graph(json!({"data": []})).await;
    let dir = tempfile::tempdir().unwrap();
    let c = connector(&s);
    let mut cx = page_cx(vec![file(dir.path(), "v.mp4", MediaKind::Video, 70_000)], json!({}));
    assert!(matches!(c.publish(&mut cx).await.unwrap(), Outcome::Published { .. }));
    let create = s.calls("POST", &format!("{V}/1789/media"))[0].form();
    assert_eq!((create["media_type"].as_str(), create["upload_type"].as_str()), ("REELS", "resumable"));
    assert!(!create.contains_key("video_url"));
    let up = &s.calls("POST", &format!("/ig-api-upload{V}/c1"))[0];
    assert_eq!(up.headers["authorization"], "OAuth PAGE-TOKEN");
    assert_eq!((up.headers["offset"].as_str(), up.headers["file_size"].as_str()), ("0", "70000"));
    assert_eq!(up.body_len, 70_000);
    assert_eq!(
        s.calls("POST", &format!("{V}/1789/media_publish"))[0].headers["authorization"],
        "Bearer PAGE-TOKEN"
    );
}

#[tokio::test]
async fn carousel_of_four_images_and_a_video_is_published_once_after_processing() {
    let s = meta_graph(json!({"data": []})).await;
    s.on_seq(
        "GET",
        &format!("{V}/c5"),
        vec![Reply::ok(json!({"status_code": "IN_PROGRESS"})), Reply::ok(json!({"status_code": "FINISHED"}))],
    );
    let dir = tempfile::tempdir().unwrap();
    let mut media: Vec<MediaFile> =
        (1..=4).map(|i| file(dir.path(), &format!("{i}.jpg"), MediaKind::Image, 100)).collect();
    media.push(file(dir.path(), "v.mp4", MediaKind::Video, 1000));
    let c = connector(&s);
    let first = media[0].clone();
    let mut cx = page_cx(media, json!({}));
    assert_eq!(c.publish(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 30 });
    assert!(matches!(c.poll(&mut cx).await.unwrap(), Outcome::Published { .. }));
    let creates: Vec<_> = s.calls("POST", &format!("{V}/1789/media")).iter().map(|r| r.form()).collect();
    assert!(is_link_to(&creates[0]["image_url"], &first), "{}", creates[0]["image_url"]);
    assert_eq!(
        (creates[4]["media_type"].as_str(), creates[4]["upload_type"].as_str()),
        ("VIDEO", "resumable")
    );
    assert_eq!(creates[5]["children"], "c1,c2,c3,c4,c5");
    assert_eq!(s.calls("POST", &format!("/ig-api-upload{V}/{{}}")).len(), 1, "the video is uploaded once");
    assert_eq!(s.calls("POST", &format!("{V}/1789/media_publish")).len(), 1);
}

#[tokio::test]
async fn processing_failure_fails_with_meta_s_reason() {
    let s = meta_graph(json!({"data": []})).await;
    s.on("GET", &format!("{V}/c1"), |_| {
        Reply::ok(json!({"status_code": "ERROR", "status": "Error: Media download has failed"}))
    });
    let dir = tempfile::tempdir().unwrap();
    let c = connector(&s);
    let mut cx = page_cx(vec![file(dir.path(), "a.jpg", MediaKind::Image, 100)], json!({}));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("Media download has failed"));
    assert!(s.calls("POST", &format!("{V}/1789/media_publish")).is_empty());
}

#[tokio::test]
async fn an_interrupted_upload_continues_without_creating_the_container_again() {
    let s = meta_graph(json!({"data": []})).await;
    s.on_seq(
        "POST",
        &format!("/ig-api-upload{V}/{{}}"),
        vec![
            Reply::json(503, json!({"debug_info": {"message": "busy"}})),
            Reply::ok(json!({"success": true})),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let c = connector(&s);
    let mut cx = page_cx(vec![file(dir.path(), "v.mp4", MediaKind::Video, 1000)], json!({}));
    assert_eq!(c.publish(&mut cx).await.unwrap_err().class, ErrorClass::Temporary);
    assert!(c.nothing_sent(&cx.progress));
    assert!(matches!(c.publish(&mut cx).await.unwrap(), Outcome::Published { .. }));
    assert_eq!(s.calls("POST", &format!("{V}/1789/media")).len(), 1);
}

#[tokio::test]
async fn the_granted_permissions_are_recorded_and_insights_work_through_the_page() {
    let s = meta_graph(json!({"data": [
        {"id": "101", "name": "Studio Page", "access_token": "PT1", "instagram_business_account": {"id": "1789", "username": "studio"}},
    ]}))
    .await;
    s.on("GET", &format!("{V}/me/permissions"), |_| {
        Reply::ok(json!({"data": [
            {"permission": "instagram_basic", "status": "granted"},
            {"permission": "instagram_content_publish", "status": "granted"},
            {"permission": "instagram_manage_insights", "status": "declined"}
        ]}))
    });
    let c = connector(&s);
    let url = c.authorize_url(&keys(), "https://me/cb", "st", "ch").unwrap();
    assert!(url.contains("instagram_manage_insights"), "{url}");
    let found = c.complete_login(&http_client(), &keys(), "https://me/cb", "code", "v").await.unwrap();
    assert_eq!(found[0].secret["scope"], "instagram_basic,instagram_content_publish");
    assert!(!c.analytics_permitted(&found[0].secret), "declined: reconnect to collect analytics");
    assert!(c.analytics_permitted(&json!({"scope": "instagram_basic,instagram_manage_insights"})));

    crate::connectors::instagram::tests::insights_routes(&s);
    let mut acx = crate::connectors::instagram::tests::analytics_cx(1_800_000_000);
    acx.secret = json!({"access_token": "PT1", "page_id": "101", "scope": "instagram_manage_insights"});
    let posts = vec![TrackedRef {
        external_id: "album1".into(),
        kind: Some("album".into()),
        published_at: 1_800_000_000 - 5 * 86_400,
    }];
    let out = c.post_numbers(&acx, &posts).await.unwrap();
    assert_eq!(out[0].numbers.views, Some(2000));
    assert_eq!(s.calls("GET", &format!("{V}/album1/insights"))[0].headers["authorization"], "Bearer PT1");
}

// ---------------------------------------------------------------------------------------------
// Fitting images before they reach Instagram (`imagefit`), through the scheduler

mod fitting {
    use std::sync::Arc;

    use image::{DynamicImage, Rgb, RgbImage};

    use super::*;
    use crate::app::App;
    use crate::config::Config;
    use crate::connectors::Registry;
    use crate::core::posts::{self, Mode, PostInput, State, TargetInput};
    use crate::core::time::ManualClock;
    use crate::core::validation::MediaRef;
    use crate::scheduler::Scheduler;
    use crate::testing::T0;

    async fn instance(s: &Standin) -> (Arc<App>, tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::for_dir(dir.path());
        config.public_url = crate::connectors::instagram::tests::LINKS.into();
        let registry = Registry::with(vec![Arc::new(connector(s))]);
        let app = App::open_with(config, registry, Arc::new(ManualClock::at(T0))).unwrap();
        crate::core::accounts::save_app_keys(&app, "instagram_facebook", "meta-app", "secret").unwrap();
        let acc = crate::core::accounts::save_new(
            &app,
            "instagram_facebook",
            vec![NewAccount {
                external_id: "1789".into(),
                name: "Studio".into(),
                handle: Some("studio".into()),
                picture: None,
                secret: json!({"access_token": "PAGE-TOKEN", "page_id": "101"}),
                expires_in: None,
                has_refresh: false,
                settings: json!({}),
            }],
        )
        .unwrap();
        (app, dir, acc[0].id.clone())
    }

    async fn stage(
        app: &App,
        dir: &std::path::Path,
        name: &str,
        w: u32,
        h: u32,
    ) -> crate::media::MediaRecord {
        let path = dir.join(name);
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(w, h, Rgb([180, 40, 40])));
        img.save(&path).unwrap();
        app.media.ingest_path(&app.store, &path).await.unwrap()
    }

    fn post(acc: &str, media: &str, options: Value) -> PostInput {
        PostInput {
            text: "Caption".into(),
            media: vec![MediaRef { id: media.into(), alt: Some("A design".into()) }],
            accounts: vec![],
            groups: vec![],
            targets: vec![TargetInput { account: acc.into(), parts: None, options: Some(options) }],
        }
    }

    #[tokio::test]
    async fn a_3_by_4_png_is_published_as_a_4_by_5_jpeg_and_the_original_is_kept() {
        let s = meta_graph(json!({"data": []})).await;
        let (app, dir, acc) = instance(&s).await;
        let original = stage(&app, dir.path(), "design-5.png", 900, 1200).await;
        assert_eq!(original.mime, "image/png");

        // Without the option the post is refused.
        let refused = posts::save(&app, None, &post(&acc, &original.id, json!({})), Mode::Now).await;
        let text = refused.expect_err("refused").to_string();
        assert!(text.contains("Instagram takes JPEG images only"), "{text}");

        let input = post(&acc, &original.id, json!({"fit_images": "pad"}));
        let saved = posts::save(&app, None, &input, Mode::Now).await.unwrap();
        assert!(saved.targets.iter().all(|t| t.ok()), "{:?}", saved.targets[0].problems);
        let sched = Scheduler::new(app.clone());
        sched.step().await;
        let t = posts::get(&app, &saved.post.id).unwrap().targets.remove(0);
        assert_eq!(t.state, State::Published, "{:?}", t.reason);

        // Instagram was given a signed link to a different file: a JPEG inside 4:5 to 1.91:1.
        let url = s.calls("POST", &format!("{V}/1789/media"))[0].form()["image_url"].clone();
        let sent_id = url.rsplit('/').next().unwrap().strip_suffix(".jpg").unwrap().to_string();
        assert_ne!(sent_id, original.id);
        let sent = app.media.get(&app.store, &sent_id).unwrap();
        assert_eq!((sent.mime.as_str(), sent.name.as_str()), ("image/jpeg", "design-5-fitted.jpg"));
        let (w, h) = (sent.width.unwrap(), sent.height.unwrap());
        assert!((0.8 - 1e-3..=1.91).contains(&(w as f64 / h as f64)), "{w}×{h}");
        assert_eq!((w, h), (960, 1200), "padded on the sides to 4:5, not cut");
        assert_eq!(s.calls("POST", &format!("{V}/1789/media"))[0].form()["alt_text"], "A design");

        // The original is untouched, for any other target of the post.
        let kept = app.media.get(&app.store, &original.id).unwrap();
        assert_eq!((kept.mime.as_str(), kept.width, kept.height), ("image/png", Some(900), Some(1200)));
    }

    #[tokio::test]
    async fn with_allow_3_4_a_3_by_4_jpeg_is_sent_as_it_is_and_taller_ones_are_padded_to_3_by_4() {
        let s = meta_graph(json!({"data": []})).await;
        let (app, dir, acc) = instance(&s).await;
        let keep = stage(&app, dir.path(), "keep.jpg", 900, 1200).await;
        let tall = stage(&app, dir.path(), "tall.png", 800, 1200).await;
        for (m, expect) in [(&keep, (900, 1200)), (&tall, (900, 1200))] {
            let input = post(&acc, &m.id, json!({"fit_images": "pad", "allow_3_4": true}));
            let saved = posts::save(&app, None, &input, Mode::Now).await.unwrap();
            Scheduler::new(app.clone()).step().await;
            let t = posts::get(&app, &saved.post.id).unwrap().targets.remove(0);
            assert_eq!(t.state, State::Published, "{:?}", t.reason);
            let url = s.calls("POST", &format!("{V}/1789/media")).pop().unwrap().form()["image_url"].clone();
            let sent = app
                .media
                .get(&app.store, url.rsplit('/').next().unwrap().split('.').next().unwrap())
                .unwrap();
            assert_eq!((sent.width, sent.height), (Some(expect.0), Some(expect.1)));
            assert_eq!(sent.id == m.id, m.id == keep.id, "only the 3:4 JPEG is untouched");
        }
    }

    #[tokio::test]
    async fn an_image_instagram_takes_is_sent_as_it_is() {
        let s = meta_graph(json!({"data": []})).await;
        let (app, dir, acc) = instance(&s).await;
        let jpg = stage(&app, dir.path(), "ok.jpg", 1080, 1350).await;
        let input = post(&acc, &jpg.id, json!({"fit_images": "crop"}));
        let saved = posts::save(&app, None, &input, Mode::Now).await.unwrap();
        Scheduler::new(app.clone()).step().await;
        let t = posts::get(&app, &saved.post.id).unwrap().targets.remove(0);
        assert_eq!(t.state, State::Published, "{:?}", t.reason);
        let url = s.calls("POST", &format!("{V}/1789/media"))[0].form()["image_url"].clone();
        assert!(url.ends_with(&format!("/{}.jpg", jpg.id)), "{url}");
        assert_eq!(app.media.list(&app.store).unwrap().len(), 1, "no copy was made");
    }

    #[tokio::test]
    async fn a_polled_target_reuses_its_prepared_copy() {
        let s = meta_graph(json!({"data": []})).await;
        s.on_seq(
            "GET",
            &format!("{V}/c1"),
            vec![
                Reply::ok(json!({"status_code": "IN_PROGRESS"})),
                Reply::ok(json!({"status_code": "FINISHED"})),
            ],
        );
        let (app, dir, acc) = instance(&s).await;
        let png = stage(&app, dir.path(), "wide.png", 3000, 1000).await;
        let input = post(&acc, &png.id, json!({"fit_images": "crop", "fit_background": "auto"}));
        let saved = posts::save(&app, None, &input, Mode::Now).await.unwrap();
        let sched = Scheduler::new(app.clone());
        sched.step().await;
        assert_eq!(posts::get(&app, &saved.post.id).unwrap().targets[0].state, State::Processing);
        crate::testing::manual_clock(&app).advance(31);
        sched.step().await;
        let t = posts::get(&app, &saved.post.id).unwrap().targets.remove(0);
        assert_eq!(t.state, State::Published, "{:?}", t.reason);
        assert_eq!(s.calls("POST", &format!("{V}/1789/media")).len(), 1, "one container");
        assert_eq!(app.media.list(&app.store).unwrap().len(), 2, "the original and one prepared copy");
    }

    #[tokio::test]
    async fn an_image_that_cannot_be_decoded_fails_the_target_with_the_reason() {
        let s = meta_graph(json!({"data": []})).await;
        let (app, dir, acc) = instance(&s).await;
        // A PNG header with no image data behind it: detected as a PNG, but not decodable.
        let path = dir.path().join("broken.png");
        let mut bytes = crate::media::tests::sample_png(900, 1200);
        bytes.truncate(40);
        std::fs::write(&path, bytes).unwrap();
        let rec = app.media.ingest_path(&app.store, &path).await.unwrap();
        let input = post(&acc, &rec.id, json!({"fit_images": "pad"}));
        let saved = posts::save(&app, None, &input, Mode::Now).await.unwrap();
        Scheduler::new(app.clone()).step().await;
        let t = posts::get(&app, &saved.post.id).unwrap().targets.remove(0);
        assert_eq!(t.state, State::Failed);
        assert!(
            t.reason.as_deref().unwrap().contains("could not prepare broken.png for Instagram"),
            "{:?}",
            t.reason
        );
        assert!(s.calls("POST", &format!("{V}/1789/media")).is_empty());
    }
}
