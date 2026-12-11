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
fn images_and_video_are_fetched_from_public_links() {
    // Meta fetches both from signed links, so SENDCAST_PUBLIC_URL must be https; the core refuses
    // them otherwise (`public_address_needed`).
    let d = InstagramFacebook::default().descriptor();
    assert_eq!(d.media.public_links, vec![MediaKind::Image, MediaKind::Video]);
    assert!(d.account_settings.is_empty(), "no media address setting any more");
}

#[tokio::test]
async fn reel_video_is_fetched_by_meta_from_a_signed_link_and_polled() {
    let s = meta_graph(json!({"data": []})).await;
    s.on_seq(
        "GET",
        &format!("{V}/c1"),
        vec![Reply::ok(json!({"status_code": "IN_PROGRESS"})), Reply::ok(json!({"status_code": "FINISHED"}))],
    );
    let dir = tempfile::tempdir().unwrap();
    let c = connector(&s);
    let v = file(dir.path(), "v.mp4", MediaKind::Video, 70_000);
    let mut cx = page_cx(vec![v.clone()], json!({}));
    assert_eq!(c.publish(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 30 });
    assert!(s.calls("POST", &format!("{V}/1789/media_publish")).is_empty(), "not before FINISHED");
    assert!(matches!(c.poll(&mut cx).await.unwrap(), Outcome::Published { .. }));
    let creates = s.calls("POST", &format!("{V}/1789/media"));
    assert_eq!(creates.len(), 1, "the container is made once");
    let create = creates[0].form();
    assert_eq!(create["media_type"], "REELS");
    assert!(!create.contains_key("upload_type"));
    assert!(is_link_to(&create["video_url"], &v), "{}", create["video_url"]);
    assert!(s.calls("POST", &format!("/ig-api-upload{V}/{{}}")).is_empty(), "nothing goes to rupload");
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
    assert_eq!(creates[4]["media_type"], "VIDEO");
    assert!(!creates[4].contains_key("upload_type"));
    assert!(creates[4]["video_url"].contains("/public/media/"));
    assert_eq!(creates[5]["children"], "c1,c2,c3,c4,c5");
    assert!(s.calls("POST", &format!("/ig-api-upload{V}/{{}}")).is_empty(), "nothing goes to rupload");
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
async fn a_container_saved_for_a_resumable_upload_still_gets_its_bytes() {
    // Progress saved by an older build: a resumable container whose upload did not finish.
    let s = meta_graph(json!({"data": []})).await;
    let dir = tempfile::tempdir().unwrap();
    let c = connector(&s);
    let v = file(dir.path(), "v.mp4", MediaKind::Video, 1000);
    let mut cx = page_cx(vec![v.clone()], json!({}));
    cx.progress = json!({"items": {v.id.clone(): {"container": "c9", "uploaded": false}}});
    assert!(matches!(c.publish(&mut cx).await.unwrap(), Outcome::Published { .. }));
    assert!(s.calls("POST", &format!("{V}/1789/media")).is_empty(), "the container is not made again");
    assert_eq!(s.calls("POST", &format!("/ig-api-upload{V}/c9")).len(), 1);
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
