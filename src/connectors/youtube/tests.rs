//! YouTube against one stand-in serving Google's login, token, Data API and upload addresses.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::connectors::google::PIECE_UNIT;
use crate::core::validation::{Candidate, MediaRef, PartInput, validate_targets};
use crate::media::MediaKind;
use crate::testing::{Reply, Standin};

const SCOPE_GRANTED: &str =
    "https://www.googleapis.com/auth/youtube.upload https://www.googleapis.com/auth/youtube.force-ssl";

fn channel(id: &str, title: &str) -> Value {
    json!({"id": id, "snippet": {"title": title, "customUrl": format!("@{title}"), "country": "UA",
        "thumbnails": {"default": {"url": format!("https://yt3.example/{id}.jpg")}}}})
}

/// Google's stand-in: login and token, one channel, categories, playlists, and an upload session
/// that keeps every piece and answers the last with the video.
async fn google_standin(size: u64) -> (Standin, Arc<Mutex<u64>>) {
    let s = Standin::start().await;
    s.on("POST", "/token", |r| {
        let form = r.form();
        if form.get("grant_type").map(String::as_str) == Some("refresh_token") {
            Reply::ok(json!({"access_token": "ya29.renewed", "expires_in": 3599}))
        } else {
            Reply::ok(json!({"access_token": "ya29.a", "refresh_token": "1//rt", "expires_in": 3599, "scope": SCOPE_GRANTED}))
        }
    });
    s.on("GET", "/youtube/v3/channels", |_| Reply::ok(json!({"items": [channel("UC1", "Danylo")]})));
    s.on("GET", "/youtube/v3/videoCategories", |r| {
        assert_eq!(r.query["regionCode"], "UA");
        Reply::ok(json!({"items": [
            {"id": "10", "snippet": {"title": "Music", "assignable": true}},
            {"id": "18", "snippet": {"title": "Short Movies", "assignable": false}},
            {"id": "22", "snippet": {"title": "People & Blogs", "assignable": true}},
        ]}))
    });
    s.on("GET", "/youtube/v3/playlists", |r| {
        if r.query.contains_key("pageToken") {
            Reply::ok(json!({"items": [{"id": "PL2", "snippet": {"title": "Live"}}]}))
        } else {
            Reply::ok(
                json!({"items": [{"id": "PL1", "snippet": {"title": "Tutorials"}}], "nextPageToken": "p2"}),
            )
        }
    });
    s.on("POST", "/upload/youtube/v3/videos", |r| {
        let base = r.headers["host"].clone();
        Reply::json(200, Value::Null)
            .header("location", &format!("http://{base}/upload/session/s1?upload_id=xyz"))
    });
    let held = Arc::new(Mutex::new(0u64));
    let h = held.clone();
    s.on("PUT", "/upload/session/s1", move |r| {
        let range = r.headers.get("content-range").cloned().unwrap_or_default();
        let mut held = h.lock().unwrap();
        if !range.starts_with("bytes */") {
            let span = range.trim_start_matches("bytes ").split('/').next().unwrap().to_string();
            let (a, b) = span.split_once('-').unwrap();
            assert_eq!(a.parse::<u64>().unwrap(), *held, "pieces start where Google's copy ends");
            *held = b.parse::<u64>().unwrap() + 1;
        }
        if *held >= size {
            Reply::json(201, json!({"id": "vid-1", "status": {"uploadStatus": "uploaded"}}))
        } else if *held == 0 {
            Reply::json(308, Value::Null)
        } else {
            Reply::json(308, Value::Null).header("range", &format!("bytes=0-{}", *held - 1))
        }
    });
    s.on("POST", "/upload/youtube/v3/thumbnails/set", |_| Reply::ok(json!({"items": [{"default": {}}]})));
    s.on_seq(
        "GET",
        "/youtube/v3/videos",
        vec![
            Reply::ok(json!({"items": [{"processingDetails": {"processingStatus": "processing"}}]})),
            Reply::ok(json!({"items": [{"processingDetails": {"processingStatus": "succeeded"}}]})),
        ],
    );
    s.on("GET", "/youtube/v3/playlistItems", |_| Reply::ok(json!({"items": []})));
    s.on("POST", "/youtube/v3/playlistItems", |_| Reply::ok(json!({"id": "PLI1"})));
    (s, held)
}

fn connector(s: &Standin) -> YouTube {
    YouTube::new(&s.base, PIECE_UNIT)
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

fn file(dir: &std::path::Path, name: &str, kind: MediaKind, mime: &str, size: usize) -> MediaFile {
    let path = dir.join(name);
    std::fs::write(&path, (0..size).map(|i| (i % 253) as u8).collect::<Vec<u8>>()).unwrap();
    MediaFile {
        id: format!("med_{name}"),
        name: name.into(),
        kind,
        mime: mime.into(),
        size: size as u64,
        width: None,
        height: None,
        duration_ms: (kind == MediaKind::Video).then_some(30_000),
        alt: None,
        path: Some(path),
    }
}

fn cx(text: &str, media: Vec<MediaFile>, options: Value) -> (PublishCx, Arc<Mutex<Vec<Value>>>) {
    let saved = Arc::new(Mutex::new(vec![]));
    let cx = PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "UC1".into(),
            name: "Danylo".into(),
            handle: None,
            settings: json!({"country": "UA"}),
        },
        secret: json!({"access_token": "ya29.a", "refresh_token": "1//rt"}),
        app: Some(keys()),
        content: TargetContent {
            target_id: "tgt_1".into(),
            parts: vec![Part { text: text.into(), media }],
            options,
            publish_at: None,
            utc_offset_secs: 0,
        },
        progress: json!({}),
        sink: Arc::new(Saved(saved.clone())),
    };
    (cx, saved)
}

fn opts() -> Value {
    json!({"title": "Launch day", "made_for_kids": false, "privacy": "unlisted", "tags": ["rust", "self hosted"], "category": "10"})
}

// ---------------------------------------------------------------------------------------------
// Login

#[tokio::test]
async fn one_channel_is_saved_without_a_choice_screen() {
    let (s, _) = google_standin(1).await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    crate::core::accounts::save_app_keys(&app, "youtube", "cid.apps.googleusercontent.com", "gsecret")
        .unwrap();
    let crate::core::oauth::Started::Browser { url, .. } =
        crate::core::oauth::start(&app, "youtube", None).await.unwrap()
    else {
        panic!("a browser login")
    };
    let q = crate::testing::parse_query(url.split('?').nth(1).unwrap());
    assert_eq!(q["access_type"], "offline");
    assert!(q["scope"].contains("youtube.upload"));
    let cb = crate::core::oauth::Callback {
        code: Some("4/code".into()),
        state: Some(q["state"].clone()),
        ..Default::default()
    };
    let done = crate::core::oauth::finish(&app, "youtube", &cb).await.unwrap();
    let crate::core::oauth::Completed::Saved { accounts } = done else { panic!("no choice for one channel") };
    assert_eq!((accounts[0].name.as_str(), accounts[0].handle.as_deref()), ("Danylo", Some("@Danylo")));
    assert!(accounts[0].renews_itself);
    let secret = crate::core::accounts::secret(&app, &accounts[0].id).unwrap();
    assert_eq!(secret, json!({"access_token": "ya29.a", "refresh_token": "1//rt", "scope": SCOPE_GRANTED}));
    // The keys are stored once, for the Google family.
    assert_eq!(crate::core::accounts::list_apps(&app).unwrap()[0].connector, "google");
    // PKCE: the verifier goes with the code.
    assert!(s.calls("POST", "/token")[0].form().contains_key("code_verifier"));
}

#[tokio::test]
async fn several_channels_wait_for_the_persons_choice() {
    let (s, _) = google_standin(1).await;
    s.on("GET", "/youtube/v3/channels", |_| {
        Reply::ok(json!({"items": [channel("UC1", "Main"), channel("UC2", "Clips")]}))
    });
    let found =
        connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap();
    assert_eq!(found.iter().map(|a| a.external_id.as_str()).collect::<Vec<_>>(), ["UC1", "UC2"]);
    assert!(connector(&s).descriptor().choose_accounts);
}

#[tokio::test]
async fn a_google_account_without_a_channel_is_told_to_create_one() {
    let (s, _) = google_standin(1).await;
    s.on("GET", "/youtube/v3/channels", |_| Reply::ok(json!({"items": []})));
    let e =
        connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap_err();
    assert!(e.message.contains("no YouTube channel"), "{}", e.message);
    assert!(e.hint.unwrap().contains("youtube.com"));
}

#[tokio::test]
async fn a_project_in_testing_mode_shows_reconnect_with_the_seven_day_reason() {
    let (s, _) = google_standin(1).await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    crate::core::accounts::save_app_keys(&app, "youtube", "cid", "gsecret").unwrap();
    let mut found =
        connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap();
    found[0].expires_in = Some(300);
    let acc = crate::core::accounts::save_new(&app, "youtube", found).unwrap()[0].id.clone();
    // Seven days later Google refuses the refresh token of a project in testing mode.
    s.on("POST", "/token", |_| {
        Reply::json(
            400,
            json!({"error": "invalid_grant", "error_description": "Token has been expired or revoked."}),
        )
    });
    let sched = crate::scheduler::Scheduler::new(app.clone());
    sched.step().await;
    let a = crate::core::accounts::get(&app, &acc).unwrap();
    assert_eq!(a.state, crate::core::accounts::Health::ReconnectRequired);
    let note = a.note.unwrap();
    assert!(note.contains("testing mode lose access seven days"), "{note}");
    assert!(note.contains("Token has been expired or revoked"), "{note}");
}

#[tokio::test]
async fn renewal_saves_the_new_access_token() {
    let (s, _) = google_standin(1).await;
    let r = connector(&s)
        .refresh(&http_client(), Some(&keys()), &json!({"access_token": "old", "refresh_token": "1//rt"}))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(r.secret["access_token"], "ya29.renewed");
    assert_eq!(r.secret["refresh_token"], "1//rt");
}

// ---------------------------------------------------------------------------------------------
// Validation and platform values

async fn app_with_channel(s: &Standin) -> (Arc<crate::app::App>, tempfile::TempDir, String) {
    let (app, d) = crate::testing::test_app_using(vec![Arc::new(connector(s))]).await;
    let found =
        connector(s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap();
    let acc = crate::core::accounts::save_new(&app, "youtube", found).unwrap()[0].id.clone();
    (app, d, acc)
}

async fn ingest(app: &crate::app::App, dir: &std::path::Path, name: &str, bytes: Vec<u8>) -> MediaRef {
    std::fs::write(dir.join(name), bytes).unwrap();
    let m = app.media.ingest_path(&app.store, &dir.join(name)).await.unwrap();
    MediaRef { id: m.id, alt: None }
}

#[tokio::test]
async fn a_target_without_a_video_fails_validation() {
    let (s, _) = google_standin(1).await;
    let (app, _d, acc) = app_with_channel(&s).await;
    let dir = tempfile::tempdir().unwrap();
    let png = ingest(&app, dir.path(), "t.png", crate::media::tests::sample_png(1280, 720)).await;
    let shared = PartInput { text: "Description".into(), media: vec![png] };
    let c = Candidate { account_id: acc, target_id: None, own: None, options: opts() };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    let p = r.problems.iter().find(|p| p.code == "video_required").expect("video required");
    assert_eq!(p.message, "YouTube needs one video");
}

#[tokio::test]
async fn title_and_made_for_kids_are_required_and_limits_are_checked() {
    let (s, _) = google_standin(1).await;
    let (app, _d, acc) = app_with_channel(&s).await;
    let dir = tempfile::tempdir().unwrap();
    let mp4 =
        ingest(&app, dir.path(), "v.mp4", crate::media::tests::sample_mp4(b"isom", 1280, 720, 10, 1000))
            .await;
    let shared = PartInput { text: "Desc".into(), media: vec![mp4.clone()] };
    let c = Candidate { account_id: acc.clone(), target_id: None, own: None, options: json!({}) };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    let codes: Vec<&str> = r.problems.iter().map(|p| p.code.as_str()).collect();
    assert_eq!(codes, ["missing_option", "missing_option"]);
    assert!(
        r.problems.iter().any(|p| p.path.as_deref().is_some_and(|x| x.ends_with("options.made_for_kids"))),
        "{:?}",
        r.problems
    );
    let shared = PartInput { text: "Desc <b>".into(), media: vec![mp4.clone()] };
    let c = Candidate { account_id: acc.clone(), target_id: None, own: None, options: opts() };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    assert!(r.problems.iter().any(|p| p.code == "bad_text"), "{:?}", r.problems);

    let tags: Vec<String> = (0..60).map(|i| format!("tag number {i}")).collect();
    let options = json!({"title": "x".repeat(101), "made_for_kids": true, "tags": tags, "category": "18"});
    let shared = PartInput { text: "Fine".into(), media: vec![mp4] };
    let c = Candidate { account_id: acc, target_id: None, own: None, options };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    let codes: Vec<&str> = r.problems.iter().map(|p| p.code.as_str()).collect();
    assert!(codes.contains(&"title_too_long") && codes.contains(&"tags_too_long"), "{codes:?}");
    // Category 18 is not assignable, so it is not among the channel's values.
    let p = r.problems.iter().find(|p| p.code == "option_not_allowed").expect("category checked");
    assert!(p.hint.as_ref().unwrap().contains("22 (People & Blogs)"), "{:?}", p.hint);
}

#[test]
fn tags_are_counted_as_youtube_counts_them() {
    assert_eq!(tags_length(&["rust".into(), "self hosted".into()]), 4 + 1 + 11 + 2);
    assert_eq!(tags_length(&[]), 0);
}

#[tokio::test]
async fn playlists_and_categories_come_from_the_channel() {
    let (s, _) = google_standin(1).await;
    let account = AccountView {
        id: "acc_1".into(),
        external_id: "UC1".into(),
        name: "Danylo".into(),
        handle: None,
        settings: json!({"country": "UA"}),
    };
    let secret = json!({"access_token": "ya29.a"});
    let http = http_client();
    let vcx = ValidateCx { http: &http, account: &account, secret: Some(&secret) };
    let c = connector(&s);
    let playlists = c.choices(&vcx, "playlists", &json!({})).await.unwrap();
    assert_eq!(playlists, vec![Choice::new("PL1", "Tutorials"), Choice::new("PL2", "Live")]);
    let cats = c.choices(&vcx, "categories", &json!({})).await.unwrap();
    assert_eq!(cats, vec![Choice::new("10", "Music"), Choice::new("22", "People & Blogs")]);
    assert_eq!(
        c.descriptor().choice_options(),
        vec![
            ("category".to_string(), "categories".to_string()),
            ("playlist".to_string(), "playlists".to_string())
        ]
    );
}

#[tokio::test]
async fn a_public_video_warns_about_the_audit_and_can_still_be_scheduled() {
    let (s, _) = google_standin(1).await;
    let (app, _d, acc) = app_with_channel(&s).await;
    let dir = tempfile::tempdir().unwrap();
    let mp4 =
        ingest(&app, dir.path(), "v.mp4", crate::media::tests::sample_mp4(b"isom", 1280, 720, 10, 1000))
            .await;
    let options = json!({"title": "Launch", "made_for_kids": false, "privacy": "public"});
    let shared = PartInput { text: "Out now".into(), media: vec![mp4.clone()] };
    let c = Candidate { account_id: acc.clone(), target_id: None, own: None, options: options.clone() };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    let w = r.warnings.iter().find(|w| w.code == "youtube_audit").expect("audit warning");
    assert!(w.message.contains("audit") && w.message.contains("private"), "{}", w.message);
    // A private target carries no such warning.
    let c = Candidate {
        account_id: acc.clone(),
        target_id: None,
        own: None,
        options: json!({"title": "Launch", "made_for_kids": false, "privacy": "private"}),
    };
    assert!(
        validate_targets(&app, &shared, &[c], None).await[0]
            .warnings
            .iter()
            .all(|w| w.code != "youtube_audit")
    );
    // The warning does not stop scheduling.
    let input = crate::core::posts::PostInput {
        text: "Out now".into(),
        media: vec![mp4],
        targets: vec![crate::core::posts::TargetInput { account: acc, parts: None, options: Some(options) }],
        ..Default::default()
    };
    let saved =
        crate::core::posts::save(&app, None, &input, crate::core::posts::Mode::Schedule(app.now() + 3600))
            .await;
    assert!(saved.is_ok(), "{:?}", saved.err());
}

// ---------------------------------------------------------------------------------------------
// Publishing

#[tokio::test]
async fn a_video_is_uploaded_in_pieces_with_its_details() {
    let size = 3 * PIECE_UNIT as usize + 500;
    let (s, _) = google_standin(size as u64).await;
    let dir = tempfile::tempdir().unwrap();
    let v = file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", size);
    let (mut cx, saved) = cx("Our launch", vec![v], opts());
    let c = connector(&s);
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published { id: "vid-1".into(), url: Some("https://www.youtube.com/watch?v=vid-1".into()) }
    );
    let start = &s.calls("POST", "/upload/youtube/v3/videos")[0];
    assert_eq!(start.query["uploadType"], "resumable");
    assert_eq!(start.query["part"], "snippet,status");
    assert_eq!(start.headers["x-upload-content-length"], size.to_string());
    assert_eq!(start.headers["x-upload-content-type"], "video/mp4");
    assert_eq!(start.headers["authorization"], "Bearer ya29.a");
    let meta = start.json();
    assert_eq!(meta["snippet"]["title"], "Launch day");
    assert_eq!(meta["snippet"]["description"], "Our launch");
    assert_eq!(meta["snippet"]["tags"], json!(["rust", "self hosted"]));
    assert_eq!(meta["snippet"]["categoryId"], "10");
    assert_eq!(meta["status"], json!({"privacyStatus": "unlisted", "selfDeclaredMadeForKids": false}));
    let pieces = s.calls("PUT", "/upload/session/s1");
    assert_eq!(pieces.len(), 4);
    assert_eq!(pieces.iter().map(|p| p.body_len).sum::<usize>(), size);
    // The confirmed offset was saved after each piece, and the session address with it.
    let offsets: Vec<u64> =
        saved.lock().unwrap().iter().filter_map(|p| p["upload"]["confirmed"].as_u64()).collect();
    assert_eq!(offsets, vec![0, PIECE_UNIT, 2 * PIECE_UNIT, 3 * PIECE_UNIT]);
    assert_eq!(cx.progress["video"], "vid-1");
    // No thumbnail and no playlist: nothing else is called.
    assert!(s.calls("POST", "/upload/youtube/v3/thumbnails/set").is_empty());
    assert!(s.calls("POST", "/youtube/v3/playlistItems").is_empty());
    // Called again, it publishes nothing new.
    c.publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/upload/youtube/v3/videos").len(), 1);
}

#[tokio::test]
async fn a_restart_mid_upload_continues_from_the_last_byte_youtube_confirmed() {
    let size = 4 * PIECE_UNIT as usize;
    let (s, held) = google_standin(size as u64).await;
    // The third piece's answer never arrives: the process stops.
    let seen = Arc::new(Mutex::new(0));
    let h = held.clone();
    let seen2 = seen.clone();
    let normal = {
        let held = held.clone();
        move |r: &crate::testing::Recorded| -> Reply {
            let range = r.headers.get("content-range").cloned().unwrap_or_default();
            let mut held = held.lock().unwrap();
            if !range.starts_with("bytes */") {
                let span = range.trim_start_matches("bytes ").split('/').next().unwrap().to_string();
                let (a, b) = span.split_once('-').unwrap();
                assert_eq!(a.parse::<u64>().unwrap(), *held, "pieces start where Google's copy ends");
                *held = b.parse::<u64>().unwrap() + 1;
            }
            if *held >= size as u64 {
                Reply::json(201, json!({"id": "vid-1"}))
            } else {
                Reply::json(308, Value::Null).header("range", &format!("bytes=0-{}", *held - 1))
            }
        }
    };
    s.on("PUT", "/upload/session/s1", move |r| {
        let mut n = seen2.lock().unwrap();
        *n += 1;
        if *n == 3 {
            // Google keeps the piece but the service stops before reading the answer.
            *h.lock().unwrap() = 3 * PIECE_UNIT;
            return Reply::json(503, json!({"error": {"code": 503, "message": "Backend Error"}}));
        }
        normal(r)
    });
    let dir = tempfile::tempdir().unwrap();
    let v = file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", size);
    let c = connector(&s);
    let (mut first, _) = cx("Desc", vec![v.clone()], opts());
    let e = c.publish(&mut first).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    // Half the video was confirmed and saved; nothing is on the channel yet.
    assert_eq!(first.progress["upload"]["confirmed"], 2 * PIECE_UNIT);
    assert!(first.progress["upload"]["url"].as_str().unwrap().ends_with("/upload/session/s1?upload_id=xyz"));
    assert!(c.nothing_sent(&first.progress), "a restart may run the upload again");
    assert!(!c.published_partly(&first.progress));

    // After the restart: the session is asked first, then the upload continues from the byte
    // YouTube confirmed, not from the start and not from the saved offset.
    let (mut again, _) = cx("Desc", vec![v], opts());
    again.progress = first.progress.clone();
    s.clear_log();
    let out = c.publish(&mut again).await.unwrap();
    assert!(matches!(out, Outcome::Published { ref id, .. } if id == "vid-1"), "{out:?}");
    let ranges: Vec<String> =
        s.calls("PUT", "/upload/session/s1").iter().map(|r| r.headers["content-range"].clone()).collect();
    assert_eq!(
        ranges,
        vec![format!("bytes */{size}"), format!("bytes {}-{}/{size}", 3 * PIECE_UNIT, size - 1)]
    );
    assert!(s.calls("POST", "/upload/youtube/v3/videos").is_empty(), "no new session");
    assert!(!c.nothing_sent(&again.progress));
}

#[tokio::test]
async fn an_expired_session_starts_a_new_upload() {
    let size = PIECE_UNIT as usize;
    let (s, _) = google_standin(size as u64).await;
    s.on("PUT", "/upload/session/old", |_| {
        Reply::json(404, json!({"error": {"code": 404, "message": "Not Found"}}))
    });
    let dir = tempfile::tempdir().unwrap();
    let v = file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", size);
    let (mut cx, _) = cx("Desc", vec![v], opts());
    cx.progress =
        json!({"upload": {"url": format!("{}/upload/session/old", s.base), "size": size, "confirmed": 0}});
    let out = connector(&s).publish(&mut cx).await.unwrap();
    assert!(matches!(out, Outcome::Published { .. }));
    assert_eq!(s.calls("POST", "/upload/youtube/v3/videos").len(), 1);
}

#[tokio::test]
async fn a_finished_upload_whose_answer_was_lost_is_found_by_asking_the_session() {
    let size = PIECE_UNIT as usize;
    let (s, held) = google_standin(size as u64).await;
    *held.lock().unwrap() = size as u64;
    let dir = tempfile::tempdir().unwrap();
    let v = file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", size);
    let (mut cx, _) = cx("Desc", vec![v], opts());
    cx.progress =
        json!({"upload": {"url": format!("{}/upload/session/s1", s.base), "size": size, "confirmed": 0}});
    let out = connector(&s).publish(&mut cx).await.unwrap();
    assert!(matches!(out, Outcome::Published { ref id, .. } if id == "vid-1"));
    // Only the status question was sent: no byte twice, no second video.
    assert_eq!(s.calls("PUT", "/upload/session/s1").len(), 1);
}

#[tokio::test]
async fn thumbnail_waits_for_processing_then_the_playlist_gets_the_video() {
    let size = PIECE_UNIT as usize;
    let (s, _) = google_standin(size as u64).await;
    let dir = tempfile::tempdir().unwrap();
    let v = file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", size);
    let t = file(dir.path(), "t.jpg", MediaKind::Image, "image/jpeg", 4000);
    let mut o = opts();
    o["playlist"] = json!("PL1");
    let (mut cx, _) = cx("Desc", vec![t, v], o);
    let c = connector(&s);
    assert_eq!(c.publish(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 15 });
    assert!(s.calls("POST", "/upload/youtube/v3/thumbnails/set").is_empty());
    assert!(c.published_partly(&cx.progress), "the video is on the channel");
    // Still processing, then done.
    assert_eq!(c.poll(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 15 });
    let out = c.poll(&mut cx).await.unwrap();
    assert!(matches!(out, Outcome::Published { .. }), "{out:?}");
    let thumb = &s.calls("POST", "/upload/youtube/v3/thumbnails/set")[0];
    assert_eq!((thumb.query["videoId"].as_str(), thumb.body_len), ("vid-1", 4000));
    assert_eq!(thumb.headers["content-type"], "image/jpeg");
    let item = s.calls("POST", "/youtube/v3/playlistItems")[0].json();
    assert_eq!(
        item["snippet"],
        json!({"playlistId": "PL1", "resourceId": {"kind": "youtube#video", "videoId": "vid-1"}})
    );
}

#[tokio::test]
async fn a_refused_thumbnail_leaves_the_video_published_and_a_retry_continues() {
    let size = PIECE_UNIT as usize;
    let (s, _) = google_standin(size as u64).await;
    s.on_seq(
        "POST",
        "/upload/youtube/v3/thumbnails/set",
        vec![
            Reply::json(403, json!({"error": {"code": 403, "message": "The authenticated user doesnt have permissions to upload and set custom video thumbnails.", "errors": [{"reason": "forbidden"}]}})),
            Reply::ok(json!({})),
        ],
    );
    s.on("GET", "/youtube/v3/videos", |_| {
        Reply::ok(json!({"items": [{"processingDetails": {"processingStatus": "succeeded"}}]}))
    });
    let dir = tempfile::tempdir().unwrap();
    let v = file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", size);
    let t = file(dir.path(), "t.png", MediaKind::Image, "image/png", 100);
    let (mut cx, _) = cx("Desc", vec![v, t], opts());
    let c = connector(&s);
    c.publish(&mut cx).await.unwrap();
    let e = c.poll(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.hint.unwrap().contains("youtube.com/verify"));
    assert!(c.published_partly(&cx.progress), "the target becomes partial, not failed");
    // Retry: the upload is not repeated, only the thumbnail.
    assert!(matches!(c.publish(&mut cx).await.unwrap(), Outcome::Processing { .. }));
    assert!(matches!(c.poll(&mut cx).await.unwrap(), Outcome::Published { .. }));
    assert_eq!(s.calls("POST", "/upload/youtube/v3/videos").len(), 1);
}

#[tokio::test]
async fn a_playlist_insert_whose_answer_was_lost_is_not_repeated() {
    let size = PIECE_UNIT as usize;
    let (s, _) = google_standin(size as u64).await;
    s.on("GET", "/youtube/v3/playlistItems", |r| {
        assert_eq!((r.query["playlistId"].as_str(), r.query["videoId"].as_str()), ("PL1", "vid-1"));
        Reply::ok(json!({"items": [{"id": "PLI1"}]}))
    });
    let dir = tempfile::tempdir().unwrap();
    let v = file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", size);
    let mut o = opts();
    o["playlist"] = json!("PL1");
    let (mut cx, _) = cx("Desc", vec![v], o);
    cx.progress = json!({"video": "vid-1", "playlist_adding": true});
    let out = connector(&s).publish(&mut cx).await.unwrap();
    assert!(matches!(out, Outcome::Published { .. }));
    assert!(s.calls("POST", "/youtube/v3/playlistItems").is_empty());
}

#[tokio::test]
async fn the_daily_upload_quota_fails_with_googles_message() {
    let size = PIECE_UNIT as usize;
    let (s, _) = google_standin(size as u64).await;
    s.on("POST", "/upload/youtube/v3/videos", |_| {
        Reply::json(403, json!({"error": {"code": 403, "message": "The user has exceeded the number of videos they may upload.", "errors": [{"reason": "uploadLimitExceeded"}]}}))
    });
    let dir = tempfile::tempdir().unwrap();
    let v = file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", size);
    let (mut cx, _) = cx("Desc", vec![v], opts());
    let e = connector(&s).publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("exceeded the number of videos"), "{}", e.message);
    assert!(connector(&s).nothing_sent(&cx.progress));
}
