//! LinkedIn Company Page against a stand-in serving www.linkedin.com (login) and api.linkedin.com.

use std::sync::Arc;

use serde_json::{Value, json};

use super::*;
use crate::core::oauth::{self, Callback, Completed, Started};
use crate::core::validation::{Candidate, MediaRef, PartInput, validate_targets};
use crate::testing::{Reply, Standin};

const ORG: &str = "urn:li:organization:1001";

async fn linkedin() -> Standin {
    let s = Standin::start().await;
    s.on("POST", "/oauth/v2/accessToken", |_| {
        Reply::ok(json!({
            "access_token": "page-at", "expires_in": 5_184_000, "refresh_token": "page-rt",
            "refresh_token_expires_in": 31_536_000, "scope": "rw_organization_admin,w_organization_social",
        }))
    });
    s.on("GET", "/rest/organizationAcls", |r| {
        assert_eq!(r.query["q"], "roleAssignee");
        assert_eq!(r.headers["x-restli-protocol-version"], "2.0.0");
        Reply::ok(json!({"elements": [
            {"role": "ADMINISTRATOR", "organization": "urn:li:organization:1001", "state": "APPROVED"},
            {"role": "CONTENT_ADMINISTRATOR", "organizationTarget": "urn:li:organization:1002", "state": "APPROVED"},
            {"role": "ADMINISTRATOR", "organization": "urn:li:organization:1003", "state": "APPROVED"},
            {"role": "ANALYST", "organization": "urn:li:organization:1004", "state": "APPROVED"},
        ]}))
    });
    s.on("GET", "/rest/organizations/{}", |r| {
        let id = r.path.rsplit('/').next().unwrap().to_string();
        let name = match id.as_str() {
            "1001" => "Acme Robotics",
            "1002" => "Acme Labs",
            _ => "Acme Foundation",
        };
        Reply::ok(json!({"id": id.parse::<u64>().unwrap(), "localizedName": name, "vanityName": format!("acme-{id}")}))
    });
    s.on("POST", "/rest/posts", |_| Reply::json(201, Value::Null).header("x-restli-id", "urn:li:share:9000"));
    s
}

fn connector(s: &Standin) -> LinkedInPage {
    LinkedInPage::new(&s.base, &s.base)
}

fn keys() -> AppKeys {
    AppKeys { client_id: "cid".into(), client_secret: "secret".into() }
}

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

fn file(dir: &std::path::Path, name: &str, kind: MediaKind, mime: &str, size: usize) -> MediaFile {
    let path = dir.join(name);
    std::fs::write(&path, vec![1u8; size]).unwrap();
    MediaFile {
        id: format!("med_{name}"),
        name: name.into(),
        kind,
        mime: mime.into(),
        size: size as u64,
        width: None,
        height: None,
        duration_ms: (kind == MediaKind::Video).then_some(12_000),
        alt: None,
        path: Some(path),
    }
}

fn cx(text: &str, media: Vec<MediaFile>) -> PublishCx {
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "1001".into(),
            name: "Acme Robotics".into(),
            handle: None,
            settings: json!({}),
        },
        secret: json!({"access_token": "page-at"}),
        app: None,
        content: TargetContent {
            target_id: "tgt_1".into(),
            parts: vec![Part { text: text.into(), media }],
            options: json!({}),
            publish_at: None,
            utc_offset_secs: 0,
        },
        progress: json!({}),
        sink: Arc::new(Sink),
    }
}

/// Start a login in a test instance and come back with `cb`'s code or error.
async fn login(
    s: &Standin,
    error: Option<(&str, &str)>,
) -> (Arc<crate::app::App>, tempfile::TempDir, crate::Result<Completed>) {
    let (app, d) = crate::testing::test_app_using(vec![Arc::new(connector(s))]).await;
    crate::core::accounts::save_app_keys(&app, "linkedin_page", "cid", "secret").unwrap();
    let Started::Browser { url, .. } = oauth::start(&app, "linkedin_page", None).await.unwrap() else {
        panic!("a browser login")
    };
    assert!(url.contains("scope=rw_organization_admin+w_organization_social"), "{url}");
    let state = crate::testing::parse_query(url.split('?').nth(1).unwrap())["state"].clone();
    let cb = Callback {
        state: Some(state),
        code: error.is_none().then(|| "code-1".into()),
        error: error.map(|e| e.0.into()),
        error_description: error.map(|e| e.1.into()),
    };
    let done = oauth::finish(&app, "linkedin_page", &cb).await;
    (app, d, done)
}

// ---------------------------------------------------------------------------------------------
// Login

#[tokio::test]
async fn choose_one_of_three_pages() {
    let s = linkedin().await;
    let (app, _d, done) = login(&s, None).await;
    let Completed::Choose { pending } = done.unwrap() else { panic!("expected a choice of Pages") };
    // The analyst role cannot post, so that Page is not offered.
    let names: Vec<&str> = pending.accounts.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["Acme Robotics", "Acme Labs", "Acme Foundation"]);
    assert!(crate::core::accounts::list(&app).unwrap().is_empty());
    let saved = oauth::pick(&app, &pending.token, &["1002".into()]).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].name, "Acme Labs");
    assert_eq!(crate::core::accounts::list(&app).unwrap().len(), 1);
    let secret = crate::core::accounts::secret(&app, &saved[0].id).unwrap();
    assert_eq!(secret["refresh_token"], "page-rt");
}

#[tokio::test]
async fn app_without_community_management_says_so_with_the_guide() {
    let s = linkedin().await;
    let (_app, _d, done) = login(
        &s,
        Some((
            "unauthorized_scope_error",
            "Scope \"w_organization_social\" is not authorized for your application",
        )),
    )
    .await;
    let e = done.unwrap_err();
    let hint = e.errors[0].hint.clone().unwrap();
    assert!(hint.contains("Community Management API"), "{hint}");
    assert!(hint.contains("linkedin-page.md"), "{hint}");

    // Or LinkedIn grants the login without the organization scope.
    s.on("POST", "/oauth/v2/accessToken", |_| {
        Reply::ok(json!({"access_token": "at", "expires_in": 100, "scope": "r_liteprofile"}))
    });
    let e =
        connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap_err();
    assert!(e.hint.unwrap().contains("Community Management API"));

    // Or the organization lookup is refused.
    s.on("POST", "/oauth/v2/accessToken", |_| {
        Reply::ok(json!({"access_token": "at", "expires_in": 100, "scope": "w_organization_social"}))
    });
    s.on("GET", "/rest/organizationAcls", |_| {
        Reply::json(403, json!({"status": 403, "serviceErrorCode": 100, "message": "Not enough permissions to access: organizationAcls.FINDER-roleAssignee"}))
    });
    let e =
        connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("Not enough permissions"), "{}", e.message);
    assert!(e.hint.unwrap().contains("Community Management API"));
}

#[tokio::test]
async fn a_member_with_no_page_is_told_which_role_is_needed() {
    let s = linkedin().await;
    s.on("GET", "/rest/organizationAcls", |_| Reply::ok(json!({"elements": []})));
    let e =
        connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap_err();
    assert!(e.message.contains("no Page"), "{}", e.message);
}

#[tokio::test]
async fn renewal_saves_the_new_token_and_a_refusal_needs_reconnecting() {
    let s = linkedin().await;
    s.on("POST", "/oauth/v2/accessToken", |_| {
        Reply::ok(json!({"access_token": "new", "expires_in": 5_184_000}))
    });
    let r = connector(&s)
        .refresh(&http_client(), Some(&keys()), &json!({"access_token": "old", "refresh_token": "rt"}))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(r.secret["access_token"], "new");
    assert_eq!(r.secret["refresh_token"], "rt");
    s.on("POST", "/oauth/v2/accessToken", |_| {
        Reply::json(
            400,
            json!({"error": "invalid_grant", "error_description": "The provided refresh token is revoked"}),
        )
    });
    let e = connector(&s)
        .refresh(&http_client(), Some(&keys()), &json!({"access_token": "old", "refresh_token": "rt"}))
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("revoked"), "{}", e.message);
}

// ---------------------------------------------------------------------------------------------
// Publishing

#[tokio::test]
async fn text_post_is_public_and_by_the_page() {
    let s = linkedin().await;
    let out = connector(&s).publish(&mut cx("Hello from #Acme", vec![])).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "urn:li:share:9000".into(),
            url: Some("https://www.linkedin.com/feed/update/urn:li:share:9000/".into())
        }
    );
    let b = s.calls("POST", "/rest/posts")[0].json();
    assert_eq!(b["author"], ORG);
    assert_eq!(b["visibility"], "PUBLIC");
    assert_eq!(b["commentary"], "Hello from {hashtag|\\#|Acme}");
}

#[tokio::test]
async fn document_carousel_carries_its_title() {
    let s = linkedin().await;
    s.on("POST", "/rest/documents", |r| {
        assert_eq!(r.json()["initializeUploadRequest"]["owner"], ORG);
        let base = r.headers["host"].clone();
        Reply::ok(json!({"value": {"uploadUrl": format!("http://{base}/upload/doc"), "document": "urn:li:document:D9"}}))
    });
    s.on("PUT", "/upload/doc", |_| Reply::json(201, Value::Null));
    s.on_seq(
        "GET",
        "/rest/documents/{}",
        vec![Reply::ok(json!({"status": "PROCESSING"})), Reply::ok(json!({"status": "AVAILABLE"}))],
    );
    let dir = tempfile::tempdir().unwrap();
    let pdf = file(dir.path(), "deck.pdf", MediaKind::Document, "application/pdf", 4096);
    let c = connector(&s);
    let mut cx = cx("Our 2027 plan", vec![pdf]);
    cx.content.options = json!({"document_title": "Plan for 2027"});
    assert!(matches!(c.publish(&mut cx).await.unwrap(), Outcome::Processing { .. }));
    assert_eq!(s.calls("PUT", "/upload/doc")[0].body_len, 4096);
    assert!(matches!(c.poll(&mut cx).await.unwrap(), Outcome::Processing { .. }));
    assert!(matches!(c.poll(&mut cx).await.unwrap(), Outcome::Published { .. }));
    let b = s.calls("POST", "/rest/posts")[0].json();
    assert_eq!(b["author"], ORG);
    assert_eq!(b["content"]["media"], json!({"title": "Plan for 2027", "id": "urn:li:document:D9"}));
}

#[tokio::test]
async fn images_and_video_are_uploaded_as_the_page() {
    let s = linkedin().await;
    s.on("POST", "/rest/images", |r| {
        assert_eq!(r.json()["initializeUploadRequest"]["owner"], ORG);
        let base = r.headers["host"].clone();
        Reply::ok(
            json!({"value": {"uploadUrl": format!("http://{base}/upload/img"), "image": "urn:li:image:I1"}}),
        )
    });
    s.on("PUT", "/upload/img", |_| Reply::json(201, Value::Null));
    let dir = tempfile::tempdir().unwrap();
    let img = file(dir.path(), "a.png", MediaKind::Image, "image/png", 100);
    let c = connector(&s);
    let mut cx1 = cx("Photo", vec![img]);
    c.publish(&mut cx1).await.unwrap();
    c.poll(&mut cx1).await.unwrap();
    assert_eq!(s.calls("POST", "/rest/posts")[0].json()["content"]["media"]["id"], "urn:li:image:I1");

    s.on("POST", "/rest/videos", |r| {
        let base = r.headers["host"].clone();
        match r.query.get("action").map(String::as_str) {
            Some("initializeUpload") => {
                assert_eq!(r.json()["initializeUploadRequest"]["owner"], ORG);
                Reply::ok(json!({"value": {"video": "urn:li:video:V1", "uploadToken": "",
                    "uploadInstructions": [{"uploadUrl": format!("http://{base}/upload/v"), "firstByte": 0, "lastByte": 999}]}}))
            }
            _ => Reply::ok(Value::Null),
        }
    });
    s.on("PUT", "/upload/v", |_| Reply::json(200, Value::Null).header("etag", "e1"));
    s.on("GET", "/rest/videos/{}", |_| Reply::ok(json!({"status": "AVAILABLE"})));
    let video = file(dir.path(), "v.mp4", MediaKind::Video, "video/mp4", 1000);
    let mut cx2 = cx("Watch", vec![video]);
    assert!(matches!(c.publish(&mut cx2).await.unwrap(), Outcome::Processing { .. }));
    assert!(matches!(c.poll(&mut cx2).await.unwrap(), Outcome::Published { .. }));
    let b = s.calls("POST", "/rest/posts")[1].json();
    assert_eq!(b["content"]["media"]["id"], "urn:li:video:V1");
}

#[tokio::test]
async fn document_with_an_image_fails_validation() {
    let s = linkedin().await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    let found =
        connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap();
    let acc =
        crate::core::accounts::save_new(&app, "linkedin_page", vec![found[0].clone()]).unwrap()[0].id.clone();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("deck.pdf"), b"%PDF-1.4\n%fake\n").unwrap();
    std::fs::write(dir.path().join("a.png"), crate::media::tests::sample_png(4, 3)).unwrap();
    let pdf = app.media.ingest_path(&app.store, &dir.path().join("deck.pdf")).await.unwrap();
    let png = app.media.ingest_path(&app.store, &dir.path().join("a.png")).await.unwrap();
    let shared = PartInput {
        text: "Both".into(),
        media: vec![MediaRef { id: pdf.id, alt: None }, MediaRef { id: png.id, alt: None }],
    };
    let c = Candidate { account_id: acc, target_id: None, own: None, options: json!({}) };
    let r = &validate_targets(&app, &shared, &[c], None).await[0];
    let p = r.problems.iter().find(|p| p.code == "mixed_media").expect("mixed media");
    assert!(p.message.contains("either one document, images or one video"), "{}", p.message);
}

#[tokio::test]
async fn a_restart_after_the_post_request_needs_attention_and_does_not_post_again() {
    let s = linkedin().await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    let found =
        connector(&s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap();
    let acc =
        crate::core::accounts::save_new(&app, "linkedin_page", vec![found[0].clone()]).unwrap()[0].id.clone();
    let input =
        crate::core::posts::PostInput { text: "Hello".into(), accounts: vec![acc], ..Default::default() };
    let post =
        crate::core::posts::save(&app, None, &input, crate::core::posts::Mode::Now).await.unwrap().post.id;
    let tid = crate::core::posts::get(&app, &post).unwrap().targets[0].id.clone();
    // A process sent the post request, then stopped before saving the answer.
    app.store
        .write(|tx| {
            tx.execute(
                "UPDATE targets SET state = 'publishing', claimed_by = 'gone', claimed_at = ?2,
                     progress = '{\"posting\":true}' WHERE id = ?1",
                rusqlite::params![tid, app.now()],
            )?;
            Ok(())
        })
        .unwrap();
    crate::testing::manual_clock(&app).advance(crate::scheduler::LEASE_SECS + 1);
    assert_eq!(crate::scheduler::recover_at_start(&app).unwrap().attention, 1);
    crate::scheduler::Scheduler::new(app.clone()).step().await;
    let t = crate::core::posts::get(&app, &post).unwrap().targets.remove(0);
    assert_eq!(t.state, crate::core::posts::State::NeedsAttention);
    assert!(s.calls("POST", "/rest/posts").is_empty(), "posted again after a restart");
    assert!(!connector(&s).nothing_sent(&json!({"posting": true})));
    assert!(connector(&s).nothing_sent(&json!({"images": {"m": "urn:li:image:1"}})));
}

#[test]
fn declaration_is_complete_and_separate_from_the_profile_app() {
    let d = LinkedInPage::default().descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert!(d.choose_accounts);
    // Own keys, stored under its own id, not the profile connector's.
    assert_eq!(d.app_family, None);
    assert_ne!(d.id, "linkedin");
    assert!(d.before_you_start[0].contains("Community Management API"));
    assert!(!d.option_names().contains(&"visibility".to_string()));
}
