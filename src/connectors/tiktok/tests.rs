//! TikTok against a stand-in serving www.tiktok.com (login), open.tiktokapis.com and the upload host.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::core::posts::{self, Mode, PostInput, State, TargetInput};
use crate::core::validation::{Candidate, MediaRef, PartInput, validate_targets};
use crate::testing::{Reply, Standin};

fn ok(data: Value) -> Reply {
    Reply::ok(json!({"data": data, "error": {"code": "ok", "message": "", "log_id": "l1"}}))
}

fn refused(status: u16, code: &str, message: &str) -> Reply {
    Reply::json(status, json!({"data": {}, "error": {"code": code, "message": message, "log_id": "l2"}}))
}

/// A stand-in whose creator info offers `levels`.
async fn tiktok(levels: &[&str]) -> Standin {
    let s = Standin::start().await;
    s.on("POST", "/v2/oauth/token/", |r| {
        let f = r.form();
        if f.get("grant_type").map(String::as_str) == Some("refresh_token") {
            Reply::ok(json!({"access_token": "act.new", "refresh_token": "rft.new", "expires_in": 86400,
                "refresh_expires_in": 31_536_000, "open_id": "open-1", "scope": "user.info.basic,video.publish", "token_type": "Bearer"}))
        } else {
            Reply::ok(json!({"access_token": "act.1", "refresh_token": "rft.1", "expires_in": 86400,
                "refresh_expires_in": 31_536_000, "open_id": "open-1",
                "scope": "user.info.basic,user.info.profile,video.publish", "token_type": "Bearer"}))
        }
    });
    s.on("GET", "/v2/user/info/", |_| {
        ok(json!({"user": {"open_id": "open-1", "display_name": "Danylo Makes", "username": "danylo.makes",
            "avatar_url": "https://p16.tiktokcdn.com/a.jpeg"}}))
    });
    let levels: Vec<String> = levels.iter().map(|l| l.to_string()).collect();
    s.on("POST", "/v2/post/publish/creator_info/query/", move |_| {
        ok(json!({"creator_nickname": "Danylo Makes", "creator_username": "danylo.makes",
            "privacy_level_options": levels, "comment_disabled": false, "duet_disabled": true,
            "stitch_disabled": false, "max_video_post_duration_sec": 600}))
    });
    s.on("POST", "/v2/post/publish/video/init/", |r| {
        let base = r.headers["host"].clone();
        ok(json!({"publish_id": "v_pub_file~v2-1.7300", "upload_url": format!("http://{base}/upload/?upload_id=7300&upload_token=t")}))
    });
    s.on("PUT", "/upload", |r| {
        let range = r.headers["content-range"].clone();
        let total: u64 = range.rsplit('/').next().unwrap().parse().unwrap();
        let last: u64 = range.split('-').nth(1).unwrap().split('/').next().unwrap().parse().unwrap();
        if last + 1 == total { Reply::json(201, Value::Null) } else { Reply::json(206, Value::Null) }
    });
    s.on("POST", "/v2/post/publish/content/init/", |_| ok(json!({"publish_id": "p_pub_url~v2.7301"})));
    s
}

fn connector(s: &Standin) -> TikTok {
    TikTok::new(&s.base, &s.base)
}

fn keys() -> AppKeys {
    AppKeys { client_id: "ckey".into(), client_secret: "csecret".into() }
}

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

/// A video file of `size` bytes, sparse so large sizes cost nothing.
fn video(dir: &std::path::Path, size: u64) -> MediaFile {
    let path = dir.join("v.mp4");
    std::fs::File::create(&path).unwrap().set_len(size).unwrap();
    MediaFile {
        id: "med_v".into(),
        name: "v.mp4".into(),
        kind: MediaKind::Video,
        mime: "video/mp4".into(),
        size,
        width: Some(1080),
        height: Some(1920),
        duration_ms: Some(20_000),
        alt: None,
        path: Some(path),
    }
}

/// The public address the test links are made under.
const LINKS: &str = "https://sendcast.example";

fn cx(text: &str, media: Vec<MediaFile>, options: Value) -> PublishCx {
    PublishCx {
        links: crate::links::MediaLinks::for_tests(LINKS),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "open-1".into(),
            name: "Danylo Makes".into(),
            handle: Some("danylo.makes".into()),
            settings: json!({}),
        },
        secret: json!({"access_token": "act.1", "refresh_token": "rft.1"}),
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

/// An instance with one connected TikTok account; returns it and the account id.
async fn instance(c: TikTok) -> (Arc<crate::app::App>, tempfile::TempDir, String) {
    let found = c.complete_login(&http_client(), &keys(), "https://me/cb", "code", "v").await.unwrap();
    let (app, d) = crate::testing::test_app_using(vec![Arc::new(c)]).await;
    let acc = crate::core::accounts::save_new(&app, "tiktok", found).unwrap()[0].id.clone();
    (app, d, acc)
}

async fn staged_video(app: &crate::app::App, dir: &std::path::Path) -> String {
    std::fs::write(dir.join("v.mp4"), crate::media::tests::sample_mp4(b"isom", 1080, 1920, 20, 2000))
        .unwrap();
    app.media.ingest_path(&app.store, &dir.join("v.mp4")).await.unwrap().id
}

// ---------------------------------------------------------------------------------------------
// Login and renewal

#[tokio::test]
async fn account_connected_with_display_name_and_avatar() {
    let s = tiktok(&["SELF_ONLY"]).await;
    let c = connector(&s);
    let url = c.authorize_url(&keys(), "https://me.example/connect/tiktok/callback", "st", "ch").unwrap();
    assert!(url.starts_with(&format!("{}/v2/auth/authorize/?client_key=ckey", s.base)), "{url}");
    assert!(url.contains("scope=user.info.basic%2Cuser.info.profile%2Cvideo.publish"), "{url}");
    let a = &c.complete_login(&http_client(), &keys(), "https://me/cb", "code-1", "v").await.unwrap()[0];
    assert_eq!(a.name, "Danylo Makes");
    assert_eq!(a.handle.as_deref(), Some("danylo.makes"));
    assert_eq!(a.picture.as_deref(), Some("https://p16.tiktokcdn.com/a.jpeg"));
    assert_eq!(a.external_id, "open-1");
    assert!(a.has_refresh);
    let form = s.calls("POST", "/v2/oauth/token/")[0].form();
    assert_eq!((form["client_key"].as_str(), form["grant_type"].as_str()), ("ckey", "authorization_code"));
    assert_eq!(s.calls("GET", "/v2/user/info/")[0].headers["authorization"], "Bearer act.1");
}

#[tokio::test]
async fn renewal_saves_the_new_refresh_token_and_a_refusal_needs_reconnecting() {
    let s = tiktok(&["SELF_ONLY"]).await;
    let c = connector(&s);
    let r = c
        .refresh(&http_client(), Some(&keys()), &json!({"access_token": "a", "refresh_token": "rft.1"}))
        .await;
    let r = r.unwrap().unwrap();
    assert_eq!(
        (r.secret["access_token"].as_str(), r.secret["refresh_token"].as_str()),
        (Some("act.new"), Some("rft.new"))
    );
    assert_eq!(r.expires_in, Some(86400));
    assert_eq!(s.calls("POST", "/v2/oauth/token/")[0].form()["refresh_token"], "rft.1");
    // TikTok answers a refused renewal with 200 and an error.
    s.on("POST", "/v2/oauth/token/", |_| {
        Reply::ok(json!({"error": "invalid_grant", "error_description": "Refresh token is invalid or expired.", "log_id": "x"}))
    });
    let e = c.refresh(&http_client(), Some(&keys()), &json!({"refresh_token": "rft.1"})).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("Refresh token is invalid or expired"), "{}", e.message);
}

// ---------------------------------------------------------------------------------------------
// Privacy from TikTok

#[tokio::test]
async fn unaudited_app_offers_only_me_and_warns() {
    let s = tiktok(&["SELF_ONLY"]).await;
    let (app, _d, acc) = instance(connector(&s)).await;
    let view = crate::core::accounts::view(&app, &acc).unwrap();
    let secret = crate::core::accounts::secret(&app, &acc).unwrap();
    let vcx = ValidateCx { http: &app.http, account: &view, secret: Some(&secret) };
    let levels = connector(&s).choices(&vcx, "privacy_levels", &json!({})).await.unwrap();
    assert_eq!(levels, vec![Choice::new("SELF_ONLY", "Only me")]);
    assert_eq!(
        TikTok::default().descriptor().choice_options(),
        vec![("privacy_level".to_string(), "privacy_levels".to_string())]
    );

    let dir = tempfile::tempdir().unwrap();
    let mid = staged_video(&app, dir.path()).await;
    let shared = PartInput { text: "Hi".into(), media: vec![MediaRef { id: mid, alt: None }] };
    let c = Candidate {
        account_id: acc,
        target_id: None,
        own: None,
        options: json!({"privacy_level": "SELF_ONLY"}),
    };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    let w = r.warnings.iter().find(|w| w.code == "tiktok_only_me").expect("the audit warning");
    assert!(w.message.contains("not audited"), "{}", w.message);
}

#[tokio::test]
async fn privacy_not_offered_fails_and_lists_the_allowed_levels() {
    let s = tiktok(&["FOLLOWER_OF_CREATOR", "SELF_ONLY"]).await;
    let (app, _d, acc) = instance(connector(&s)).await;
    let dir = tempfile::tempdir().unwrap();
    let mid = staged_video(&app, dir.path()).await;
    let shared = PartInput { text: "Hi".into(), media: vec![MediaRef { id: mid, alt: None }] };
    let c = Candidate {
        account_id: acc.clone(),
        target_id: None,
        own: None,
        options: json!({"privacy_level": "PUBLIC_TO_EVERYONE"}),
    };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    let p = r.problems.iter().find(|p| p.code == "option_not_allowed").expect("not allowed");
    let hint = p.hint.clone().unwrap();
    assert!(
        hint.contains("FOLLOWER_OF_CREATOR (Followers)") && hint.contains("SELF_ONLY (Only me)"),
        "{hint}"
    );

    // There is no default: a target without a privacy level is refused.
    let c = Candidate { account_id: acc, target_id: None, own: None, options: json!({}) };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    assert!(
        r.problems
            .iter()
            .any(|p| p.code == "missing_option"
                && p.path.as_deref().is_some_and(|x| x.contains("privacy_level"))),
        "{:?}",
        r.problems
    );
}

#[tokio::test]
async fn branded_content_cannot_be_only_me() {
    let s = tiktok(&["SELF_ONLY"]).await;
    let (app, _d, acc) = instance(connector(&s)).await;
    let dir = tempfile::tempdir().unwrap();
    let mid = staged_video(&app, dir.path()).await;
    let shared = PartInput { text: "Hi".into(), media: vec![MediaRef { id: mid, alt: None }] };
    let options = json!({"privacy_level": "SELF_ONLY", "branded_content": true});
    let c = Candidate { account_id: acc, target_id: None, own: None, options };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    assert!(r.problems.iter().any(|p| p.code == "branded_content_private"), "{:?}", r.problems);
}

// ---------------------------------------------------------------------------------------------
// Publishing

#[tokio::test]
async fn text_only_fails_validation() {
    let s = tiktok(&["SELF_ONLY"]).await;
    let (app, _d, acc) = instance(connector(&s)).await;
    let shared = PartInput { text: "Just words".into(), media: vec![] };
    let c = Candidate {
        account_id: acc,
        target_id: None,
        own: None,
        options: json!({"privacy_level": "SELF_ONLY"}),
    };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    let p = r.problems.iter().find(|p| p.code == "media_required").expect("media required");
    assert!(p.message.contains("TikTok needs a video or images"), "{}", p.message);
}

#[tokio::test]
async fn video_is_uploaded_in_pieces_then_processing_until_tiktok_reports() {
    let s = tiktok(&["PUBLIC_TO_EVERYONE", "SELF_ONLY"]).await;
    s.on_seq(
        "POST",
        "/v2/post/publish/status/fetch/",
        vec![
            ok(json!({"status": "PROCESSING_UPLOAD", "uploaded_bytes": 10})),
            ok(json!({"status": "PUBLISH_COMPLETE", "publicaly_available_post_id": [7_300_000_000_000_000_001u64]})),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let size = 75 * MB + 123;
    let c = connector(&s);
    let options = json!({"privacy_level": "PUBLIC_TO_EVERYONE", "allow_comments": true, "allow_duet": true, "ai_generated": true});
    let mut cx = cx("Launch day #rust", vec![video(dir.path(), size)], options);
    assert_eq!(c.publish(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 10 });
    let init = s.calls("POST", "/v2/post/publish/video/init/")[0].json();
    assert_eq!(
        init["source_info"],
        json!({"source": "FILE_UPLOAD", "video_size": size, "chunk_size": 10 * MB, "total_chunk_count": 7})
    );
    let pi = &init["post_info"];
    assert_eq!(pi["title"], "Launch day #rust");
    assert_eq!(pi["privacy_level"], "PUBLIC_TO_EVERYONE");
    assert_eq!(pi["disable_comment"], false);
    // The creator turned duets off in TikTok, which wins over the option.
    assert_eq!(pi["disable_duet"], true);
    assert_eq!(pi["disable_stitch"], true, "interactions start off");
    assert_eq!(pi["is_aigc"], true);
    let puts = s.calls("PUT", "/upload");
    assert_eq!(puts.len(), 7);
    assert_eq!(puts[0].headers["content-range"], format!("bytes 0-{}/{size}", 10 * MB - 1));
    assert_eq!(puts[0].query["upload_id"], "7300");
    assert_eq!(puts[6].body_len as u64, size - 60 * MB);
    assert_eq!(puts[6].headers["content-range"], format!("bytes {}-{}/{size}", 60 * MB, size - 1));
    assert_eq!(c.poll(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 10 });
    assert_eq!(
        c.poll(&mut cx).await.unwrap(),
        Outcome::Published {
            id: "7300000000000000001".into(),
            url: Some("https://www.tiktok.com/@danylo.makes/video/7300000000000000001".into())
        }
    );
    assert_eq!(
        s.calls("POST", "/v2/post/publish/status/fetch/")[0].json()["publish_id"],
        "v_pub_file~v2-1.7300"
    );
}

#[tokio::test]
async fn small_video_goes_in_one_piece_and_a_private_post_records_the_profile() {
    let s = tiktok(&["SELF_ONLY"]).await;
    s.on("POST", "/v2/post/publish/status/fetch/", |_| ok(json!({"status": "PUBLISH_COMPLETE"})));
    let dir = tempfile::tempdir().unwrap();
    let c = connector(&s);
    let mut cx = cx("Hi", vec![video(dir.path(), 3 * MB)], json!({"privacy_level": "SELF_ONLY"}));
    c.publish(&mut cx).await.unwrap();
    let init = s.calls("POST", "/v2/post/publish/video/init/")[0].json();
    assert_eq!(init["source_info"]["chunk_size"], 3 * MB);
    assert_eq!(init["source_info"]["total_chunk_count"], 1);
    // A post visible only to the author never gets a public id.
    let out = c.poll(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "v_pub_file~v2-1.7300".into(),
            url: Some("https://www.tiktok.com/@danylo.makes".into())
        }
    );
}

#[tokio::test]
async fn a_failed_piece_continues_from_that_piece() {
    let s = tiktok(&["SELF_ONLY"]).await;
    let n = Arc::new(Mutex::new(0));
    s.on("PUT", "/upload", move |r| {
        let mut n = n.lock().unwrap();
        *n += 1;
        if *n == 3 {
            return Reply::json(503, json!({"error": "busy"}));
        }
        let range = r.headers["content-range"].clone();
        if range.ends_with(&format!("{}/{}", 70 * MB - 1, 70 * MB)) {
            Reply::json(201, Value::Null)
        } else {
            Reply::json(206, Value::Null)
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let c = connector(&s);
    let file = video(dir.path(), 70 * MB);
    let mut first = cx("Hi", vec![file.clone()], json!({"privacy_level": "SELF_ONLY"}));
    let e = c.publish(&mut first).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    // Nothing is public before the last piece, so a restart may continue.
    assert!(c.nothing_sent(&first.progress));
    let mut again = cx("Hi", vec![file], json!({"privacy_level": "SELF_ONLY"}));
    again.progress = first.progress.clone();
    assert!(matches!(c.publish(&mut again).await.unwrap(), Outcome::Processing { .. }));
    assert_eq!(s.calls("POST", "/v2/post/publish/video/init/").len(), 1, "the post is started once");
    let ranges: Vec<String> =
        s.calls("PUT", "/upload").iter().map(|r| r.headers["content-range"].clone()).collect();
    assert_eq!(ranges.len(), 8);
    assert_eq!(ranges[2], ranges[3], "the failed piece is sent again");
    assert!(!c.nothing_sent(&again.progress), "after the last piece TikTok publishes");
}

#[tokio::test]
async fn daily_limit_is_temporary_with_tiktoks_message() {
    let s = tiktok(&["SELF_ONLY"]).await;
    s.on("POST", "/v2/post/publish/video/init/", |_| {
        refused(403, "spam_risk_too_many_posts", "The user has reached the daily post limit.")
    });
    let (app, dir, acc) = instance(connector(&s)).await;
    let mid = staged_video(&app, dir.path()).await;
    let input = PostInput {
        text: "Hi".into(),
        media: vec![MediaRef { id: mid, alt: None }],
        targets: vec![TargetInput {
            account: acc,
            parts: None,
            options: Some(json!({"privacy_level": "SELF_ONLY"})),
            comment: None,
        }],
        ..Default::default()
    };
    let post = posts::save(&app, None, &input, Mode::Now).await.unwrap().post.id;
    crate::scheduler::Scheduler::new(app.clone()).step().await;
    let t = posts::get(&app, &post).unwrap().targets.remove(0);
    assert_eq!(t.state, State::Scheduled, "retried later");
    let err = t.history.last().and_then(|a| a.error.clone()).unwrap();
    assert!(err.contains("spam_risk_too_many_posts") && err.contains("daily post limit"), "{err}");
    // The post was refused, so a retry may start it again.
    assert!(connector(&s).nothing_sent(&t.progress));

    // The same limit reported by the creator info.
    let s2 = tiktok(&["SELF_ONLY"]).await;
    s2.on("POST", "/v2/post/publish/creator_info/query/", |_| {
        refused(200, "spam_risk_too_many_posts", "daily limit")
    });
    let dir2 = tempfile::tempdir().unwrap();
    let mut cx = cx("Hi", vec![video(dir2.path(), MB)], json!({"privacy_level": "SELF_ONLY"}));
    let e = connector(&s2).publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    assert!(e.retry_after.is_some());
}

#[tokio::test]
async fn a_lost_answer_to_the_post_request_is_never_repeated() {
    let s = tiktok(&["SELF_ONLY"]).await;
    let dir = tempfile::tempdir().unwrap();
    let mut cx = cx("Hi", vec![video(dir.path(), MB)], json!({"privacy_level": "SELF_ONLY"}));
    cx.progress = json!({"initiating": true});
    assert!(!connector(&s).nothing_sent(&cx.progress));
    let e = connector(&s).publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Unknown);
    assert!(s.calls("POST", "/v2/post/publish/video/init/").is_empty());
}

#[tokio::test]
async fn processing_failure_fails_with_tiktoks_reason() {
    let s = tiktok(&["SELF_ONLY"]).await;
    s.on("POST", "/v2/post/publish/status/fetch/", |_| {
        ok(json!({"status": "FAILED", "fail_reason": "frame_rate_check_failed"}))
    });
    let dir = tempfile::tempdir().unwrap();
    let c = connector(&s);
    let mut cx = cx("Hi", vec![video(dir.path(), MB)], json!({"privacy_level": "SELF_ONLY"}));
    c.publish(&mut cx).await.unwrap();
    let e = c.poll(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("frame_rate_check_failed"), "{}", e.message);
}

#[tokio::test]
async fn photo_post_is_pulled_from_signed_public_links() {
    let s = tiktok(&["SELF_ONLY"]).await;
    s.on("POST", "/v2/post/publish/status/fetch/", |_| {
        ok(json!({"status": "PUBLISH_COMPLETE", "publicaly_available_post_id": [42]}))
    });
    let c = connector(&s);
    let dir = tempfile::tempdir().unwrap();
    let imgs: Vec<MediaFile> = (1..=3)
        .map(|i| {
            let path = dir.path().join(format!("{i}.jpg"));
            std::fs::write(&path, [1u8; 10]).unwrap();
            MediaFile {
                id: format!("med_{i}"),
                name: format!("{i}.jpg"),
                kind: MediaKind::Image,
                mime: "image/jpeg".into(),
                size: 10,
                width: None,
                height: None,
                duration_ms: None,
                alt: None,
                path: Some(path),
            }
        })
        .collect();
    let options = json!({"privacy_level": "SELF_ONLY", "title": "Trip", "auto_add_music": true});
    let mut cx = cx("Three days in the mountains", imgs.clone(), options);
    assert!(matches!(c.publish(&mut cx).await.unwrap(), Outcome::Processing { .. }));
    let b = s.calls("POST", "/v2/post/publish/content/init/")[0].json();
    assert_eq!(b["media_type"], "PHOTO");
    assert_eq!(b["post_mode"], "DIRECT_POST");
    assert_eq!(b["source_info"]["source"], "PULL_FROM_URL");
    let urls = b["source_info"]["photo_images"].as_array().unwrap();
    assert_eq!(urls.len(), 3);
    for (url, img) in urls.iter().zip(&imgs) {
        let url = url.as_str().unwrap();
        assert!(url.starts_with(&format!("{LINKS}/public/media/")), "{url}");
        assert!(url.ends_with(&format!("/{}.jpg", img.id)), "{url}");
    }
    assert_eq!(b["post_info"]["title"], "Trip");
    assert_eq!(b["post_info"]["description"], "Three days in the mountains");
    assert!(b["post_info"].get("disable_duet").is_none());
    assert!(!c.nothing_sent(&cx.progress), "TikTok publishes a photo post on its own");
    let out = c.poll(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "42".into(),
            url: Some("https://www.tiktok.com/@danylo.makes/photo/42".into())
        }
    );
}

#[tokio::test]
async fn photo_posts_are_fetched_from_public_links_and_need_one() {
    let s = tiktok(&["SELF_ONLY"]).await;
    let c = connector(&s);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.jpg");
    std::fs::write(&path, [1u8; 10]).unwrap();
    let img = MediaFile {
        id: "med_a".into(),
        name: "a.jpg".into(),
        kind: MediaKind::Image,
        mime: "image/jpeg".into(),
        size: 10,
        width: None,
        height: None,
        duration_ms: None,
        alt: None,
        path: Some(path),
    };
    // Photos come from public links (the core refuses them without an https public address,
    // `public_address_needed`); video is uploaded.
    assert_eq!(c.descriptor().media.public_links, vec![MediaKind::Image]);
    let mut cx = cx("Hi", vec![img], json!({"privacy_level": "SELF_ONLY"}));
    let account = cx.account.clone();
    let vcx = ValidateCx { http: &cx.http, account: &account, secret: None };
    let problems = c.validate(&vcx, &cx.content).await;
    assert!(problems.is_empty(), "photo posts are supported: {problems:?}");
    // Without a public address no link can be made, so nothing is sent.
    cx.links = Default::default();
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(s.calls("POST", "/v2/post/publish/content/init/").is_empty());
}

#[test]
fn pieces_follow_tiktoks_rules() {
    assert_eq!(plan(3 * MB), (3 * MB, 1));
    assert_eq!(plan(64 * MB), (64 * MB, 1));
    assert_eq!(plan(64 * MB + 1), (10 * MB, 6));
    // The last piece takes the rest and stays under 128 MB.
    let (piece, n) = plan(4 * 1024 * MB);
    assert!(n <= 1000 && 4 * 1024 * MB - piece * (n - 1) < 128 * MB);
}

#[test]
fn declaration_is_complete_and_states_the_audit_first() {
    let d = TikTok::default().descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert!(d.before_you_start[0].contains("audit"));
    let req = d.options_schema["required"].as_array().unwrap();
    assert!(req.contains(&json!("privacy_level")));
}
