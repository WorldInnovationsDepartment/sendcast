//! The shared Google client against a stand-in for Google's OAuth and upload endpoints.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::media::MediaKind;
use crate::testing::{Reply, Standin};

fn keys() -> AppKeys {
    AppKeys { client_id: "cid.apps.googleusercontent.com".into(), client_secret: "gsecret".into() }
}

fn video(dir: &std::path::Path, size: usize) -> MediaFile {
    let path = dir.join("v.mp4");
    let bytes: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
    std::fs::write(&path, bytes).unwrap();
    MediaFile {
        id: "med_v".into(),
        name: "v.mp4".into(),
        kind: MediaKind::Video,
        mime: "video/mp4".into(),
        size: size as u64,
        width: None,
        height: None,
        duration_ms: Some(10_000),
        alt: None,
        path: Some(path),
    }
}

#[test]
fn consent_address_asks_for_offline_access_and_pkce() {
    let o = GoogleOauth::new("https://accounts.example", "https://oauth.example");
    let url =
        o.authorize_url(&keys(), "https://me/connect/youtube/callback", "st", "chal", &["a", "b c"]).unwrap();
    let q = crate::testing::parse_query(url.split('?').nth(1).unwrap());
    assert!(url.starts_with("https://accounts.example/o/oauth2/v2/auth?"));
    assert_eq!(q["access_type"], "offline");
    assert_eq!(q["prompt"], "consent");
    assert_eq!(q["code_challenge"], "chal");
    assert_eq!(q["code_challenge_method"], "S256");
    assert_eq!(q["scope"], "a b c");
    assert_eq!(q["client_id"], "cid.apps.googleusercontent.com");
}

#[tokio::test]
async fn a_refused_renewal_says_testing_mode_projects_lose_access_after_seven_days() {
    let s = Standin::start().await;
    s.on("POST", "/token", |_| {
        Reply::json(
            400,
            json!({"error": "invalid_grant", "error_description": "Token has been expired or revoked."}),
        )
    });
    let o = GoogleOauth::new(&s.base, &s.base);
    let e = o
        .refresh(
            "YouTube",
            &http_client(),
            Some(&keys()),
            &json!({"access_token": "a", "refresh_token": "r1"}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("Token has been expired or revoked"), "{}", e.message);
    assert!(e.message.contains("testing mode lose access seven days"), "{}", e.message);
    assert!(e.hint.unwrap().contains("docs/connectors/google.md"));
    // The secret never appears in the message.
    assert!(!e.message.contains("gsecret") && !e.message.contains("r1"));
    let form = s.calls("POST", "/token")[0].form();
    assert_eq!((form["grant_type"].as_str(), form["refresh_token"].as_str()), ("refresh_token", "r1"));
}

#[tokio::test]
async fn a_renewal_keeps_the_refresh_token_google_does_not_repeat() {
    let s = Standin::start().await;
    s.on("POST", "/token", |_| {
        Reply::ok(json!({"access_token": "a2", "expires_in": 3599, "token_type": "Bearer"}))
    });
    let o = GoogleOauth::new(&s.base, &s.base);
    let r = o
        .refresh(
            "YouTube",
            &http_client(),
            Some(&keys()),
            &json!({"access_token": "a1", "refresh_token": "r1"}),
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(r.secret, json!({"access_token": "a2", "refresh_token": "r1"}));
    assert_eq!(r.expires_in, Some(3599));
    assert!(r.has_refresh);
    // A Google server error is temporary: the account is not marked for reconnecting.
    s.on("POST", "/token", |_| Reply::json(503, json!({"error": "backend"})));
    let e = o
        .refresh("YouTube", &http_client(), Some(&keys()), &json!({"refresh_token": "r1"}))
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    // Without a refresh token nothing can be renewed.
    assert!(o.refresh("YouTube", &http_client(), Some(&keys()), &json!({})).await.unwrap().is_none());
}

#[tokio::test]
async fn a_login_without_a_ticked_permission_is_refused() {
    let s = Standin::start().await;
    s.on("POST", "/token", |_| {
        Reply::ok(json!({"access_token": "a", "refresh_token": "r", "scope": "openid https://x/one"}))
    });
    let o = GoogleOauth::new(&s.base, &s.base);
    let e = o
        .exchange(
            "YouTube",
            &http_client(),
            &keys(),
            "https://me/cb",
            "code",
            "ver",
            &["https://x/one", "https://x/two"],
        )
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("https://x/two"));
    assert_eq!(s.calls("POST", "/token")[0].form()["code_verifier"], "ver");
}

#[test]
fn google_error_bodies_keep_their_message_and_reason() {
    let body = r#"{"error":{"code":403,"message":"The request cannot be completed because you have exceeded your quota.","errors":[{"reason":"quotaExceeded"}]}}"#;
    let e = classify("YouTube", 403, body, None);
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(
        e.message.contains("quotaExceeded") && e.message.contains("exceeded your quota"),
        "{}",
        e.message
    );
    assert!(e.hint.unwrap().contains("midnight Pacific"));
    let e = classify(
        "YouTube",
        403,
        r#"{"error":{"code":403,"message":"slow","errors":[{"reason":"rateLimitExceeded"}]}}"#,
        Some(7),
    );
    assert_eq!((e.class, e.retry_after), (ErrorClass::Temporary, Some(7)));
    let e = classify(
        "YouTube",
        401,
        r#"{"error":{"code":401,"message":"Invalid Credentials","status":"UNAUTHENTICATED"}}"#,
        None,
    );
    assert_eq!(e.class, ErrorClass::Credentials);
    assert_eq!(confirmed_from(Some("bytes=0-524287")), 524_288);
    assert_eq!(confirmed_from(None), 0);
}

/// A stand-in session of `size` bytes that keeps every piece, except that it drops the answer to
/// the piece starting at `drop_at` once (the connection breaks after Google kept it).
fn session_routes(s: &Standin, size: u64, held: Arc<Mutex<u64>>) {
    s.on("PUT", "/upload/session-1", move |r| {
        let range = r.headers.get("content-range").cloned().unwrap_or_default();
        let mut h = held.lock().unwrap();
        if let Some(total) = range.strip_prefix("bytes */") {
            assert_eq!(total.parse::<u64>().unwrap(), size);
        } else {
            let span = range.trim_start_matches("bytes ").split('/').next().unwrap().to_string();
            let (a, b) = span.split_once('-').unwrap();
            let (a, b): (u64, u64) = (a.parse().unwrap(), b.parse().unwrap());
            assert_eq!(a, *h, "a piece must start at the first byte Google does not hold");
            assert_eq!(r.body_len as u64, b - a + 1);
            *h = b + 1;
        }
        if *h >= size {
            Reply::json(201, json!({"id": "vid-1"}))
        } else if *h == 0 {
            Reply::json(308, Value::Null)
        } else {
            Reply::json(308, Value::Null).header("range", &format!("bytes=0-{}", *h - 1))
        }
    });
}

#[tokio::test]
async fn an_upload_resumes_from_the_last_byte_google_confirmed() {
    let s = Standin::start().await;
    let size = 5 * PIECE_UNIT + 1000;
    // Google already holds three pieces, though the saved progress says only one was confirmed
    // (the process stopped before saving the later answers).
    let held = Arc::new(Mutex::new(3 * PIECE_UNIT));
    session_routes(&s, size, held.clone());
    let dir = tempfile::tempdir().unwrap();
    let file = video(dir.path(), size as usize);
    let http = http_client();
    let mut session = Session { url: format!("{}/upload/session-1", s.base), size, confirmed: PIECE_UNIT };
    // The session is asked first, then the upload continues from what it says.
    let Probe::Missing { confirmed } = probe("YouTube", &http, "Bearer a", &session).await.unwrap() else {
        panic!("expected missing bytes")
    };
    assert_eq!(confirmed, 3 * PIECE_UNIT);
    session.confirmed = confirmed;
    let mut saved = vec![];
    let done = send_pieces("YouTube", &http, "Bearer a", &mut session, &file, PIECE_UNIT, |s| {
        saved.push(s.confirmed);
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(done, Probe::Done(json!({"id": "vid-1"})));
    // One save after each confirmed piece; the last piece answers with the video.
    assert_eq!(saved, vec![4 * PIECE_UNIT, 5 * PIECE_UNIT]);
    let pieces: Vec<String> = s
        .calls("PUT", "/upload/session-1")
        .iter()
        .filter_map(|r| r.headers.get("content-range").cloned())
        .collect();
    assert_eq!(
        pieces,
        vec![
            format!("bytes */{size}"),
            format!("bytes {}-{}/{size}", 3 * PIECE_UNIT, 4 * PIECE_UNIT - 1),
            format!("bytes {}-{}/{size}", 4 * PIECE_UNIT, 5 * PIECE_UNIT - 1),
            format!("bytes {}-{}/{size}", 5 * PIECE_UNIT, size - 1),
        ]
    );
    // The bytes sent are the file's own bytes at that offset.
    let last = s.calls("PUT", "/upload/session-1").pop().unwrap();
    assert_eq!(last.body[0], ((5 * PIECE_UNIT) % 251) as u8);
}

#[tokio::test]
async fn a_finished_or_expired_session_is_recognised() {
    let s = Standin::start().await;
    s.on("PUT", "/upload/done", |_| Reply::json(200, json!({"id": "vid-9"})));
    s.on("PUT", "/upload/gone", |_| {
        Reply::json(404, json!({"error": {"code": 404, "message": "Not Found"}}))
    });
    s.on("PUT", "/upload/busy", |_| {
        Reply::json(503, json!({"error": {"code": 503, "message": "Backend Error"}}))
    });
    let http = http_client();
    let sess = |p: &str| Session { url: format!("{}/upload/{p}", s.base), size: 10, confirmed: 0 };
    assert_eq!(
        probe("YouTube", &http, "Bearer a", &sess("done")).await.unwrap(),
        Probe::Done(json!({"id": "vid-9"}))
    );
    assert_eq!(probe("YouTube", &http, "Bearer a", &sess("gone")).await.unwrap(), Probe::Expired);
    let e = probe("YouTube", &http, "Bearer a", &sess("busy")).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    let probe_req = &s.calls("PUT", "/upload/done")[0];
    assert_eq!(probe_req.headers["content-length"], "0");
    assert_eq!(probe_req.headers["authorization"], "Bearer a");
}
