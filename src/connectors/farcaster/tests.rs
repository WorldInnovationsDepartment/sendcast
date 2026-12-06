//! Farcaster against a stand-in for Neynar's API.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::core::validation::{Candidate, PartInput, validate_targets};
use crate::testing::{Reply, Standin};

const KEY: &str = "NEYNAR-KEY-1";
const SIGNER: &str = "19d0c5fd-9b33-4a48-a0e2-bc7b0555baec";

async fn neynar() -> Standin {
    let s = Standin::start().await;
    s.on("GET", "/v2/farcaster/signer", |r| {
        if r.headers.get("x-api-key").map(String::as_str) != Some(KEY) {
            return Reply::json(401, json!({"code": "Unauthorized", "message": "Invalid API key"}));
        }
        Reply::ok(json!({"object": "signer", "signer_uuid": r.query["signer_uuid"], "public_key": "0xabc", "status": "approved", "fid": 6131}))
    });
    s.on("GET", "/v2/farcaster/user/bulk", |_| {
        Reply::ok(json!({"users": [{"object": "user", "fid": 6131, "username": "alice", "display_name": "Alice", "pfp_url": "https://i.imgur.com/alice.png"}]}))
    });
    let n = Arc::new(Mutex::new(0));
    s.on("POST", "/v2/farcaster/cast", move |r| {
        let mut n = n.lock().unwrap();
        *n += 1;
        Reply::ok(json!({"success": true, "cast": {
            "hash": format!("0x{n:0>40}"), "author": {"fid": 6131, "username": "alice"}, "text": r.json()["text"],
        }}))
    });
    s
}

fn fields() -> Value {
    json!({"api_key": KEY, "signer_uuid": SIGNER})
}

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

fn cx(parts: &[&str], options: Value) -> PublishCx {
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "6131".into(),
            name: "Alice".into(),
            handle: Some("alice".into()),
            settings: json!({"long_casts": false}),
        },
        secret: json!({"api_key": KEY, "signer_uuid": SIGNER}),
        app: None,
        content: TargetContent {
            target_id: "tgt_1".into(),
            parts: parts.iter().map(|t| Part { text: t.to_string(), media: vec![] }).collect(),
            options,
            publish_at: None,
            utc_offset_secs: 0,
        },
        progress: json!({}),
        sink: Arc::new(Sink),
    }
}

fn casts(s: &Standin) -> Vec<Value> {
    s.calls("POST", "/v2/farcaster/cast").iter().map(|r| r.json()).collect()
}

fn hash(n: usize) -> String {
    format!("0x{n:0>40}")
}

// ---------------------------------------------------------------------------------------------
// Connecting

#[tokio::test]
async fn account_connected_with_key_and_approved_signer() {
    let s = neynar().await;
    let a = Farcaster::new(&s.base).connect_credentials(&http_client(), &fields()).await.unwrap().remove(0);
    assert_eq!(
        (a.external_id.as_str(), a.name.as_str(), a.handle.as_deref()),
        ("6131", "Alice", Some("alice"))
    );
    assert_eq!(a.picture.as_deref(), Some("https://i.imgur.com/alice.png"));
    assert_eq!(a.secret, json!({"api_key": KEY, "signer_uuid": SIGNER}));
    assert!(!a.has_refresh && a.expires_in.is_none());
    assert_eq!(a.settings, json!({"long_casts": false}), "no secret in the settings");
    let lookup = &s.calls("GET", "/v2/farcaster/signer")[0];
    assert_eq!((lookup.headers["x-api-key"].as_str(), lookup.query["signer_uuid"].as_str()), (KEY, SIGNER));
    assert_eq!(s.calls("GET", "/v2/farcaster/user/bulk")[0].query["fids"], "6131");
}

#[tokio::test]
async fn signer_not_approved_fails_and_says_how_to_approve_it() {
    let s = neynar().await;
    s.on("GET", "/v2/farcaster/signer", |_| {
        Reply::ok(json!({
            "object": "signer", "signer_uuid": SIGNER, "public_key": "0xabc", "status": "pending_approval",
            "signer_approval_url": "https://client.farcaster.xyz/deeplinks/signed-key-request?token=0x55",
        }))
    });
    let e = Farcaster::new(&s.base).connect_credentials(&http_client(), &fields()).await.unwrap_err();
    assert!(e.message.contains("not approved") && e.message.contains("pending_approval"), "{}", e.message);
    let hint = e.hint.unwrap();
    assert!(hint.contains("https://client.farcaster.xyz/deeplinks/signed-key-request?token=0x55"), "{hint}");
    assert!(hint.contains("Farcaster app") && hint.contains("docs/connectors/farcaster.md"), "{hint}");
    assert!(s.calls("GET", "/v2/farcaster/user/bulk").is_empty(), "nothing is saved or looked up further");
}

#[tokio::test]
async fn wrong_api_key_is_refused_without_repeating_it() {
    let s = neynar().await;
    let f = json!({"api_key": "nope-123", "signer_uuid": SIGNER});
    let e = Farcaster::new(&s.base).connect_credentials(&http_client(), &f).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("Invalid API key"), "{}", e.message);
    assert!(!e.message.contains("nope-123"));
}

#[tokio::test]
async fn revoked_signer_found_by_the_check() {
    let s = neynar().await;
    s.on("GET", "/v2/farcaster/signer", |_| {
        Reply::ok(json!({"signer_uuid": SIGNER, "status": "revoked", "fid": 6131}))
    });
    let c = Farcaster::new(&s.base);
    let acc = cx(&[], json!({})).account;
    let e = c.check(&http_client(), &acc, &json!({"api_key": KEY, "signer_uuid": SIGNER})).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("revoked"));
}

// ---------------------------------------------------------------------------------------------
// Casts

#[tokio::test]
async fn cast_with_embeds_in_a_channel() {
    let s = neynar().await;
    let c = Farcaster::new(&s.base);
    let mut cx = cx(
        &["Shipped 🚀"],
        json!({"embeds": ["https://example.com/post", "https://i.imgur.com/a.png"], "channel": "dev"}),
    );
    let out = c.publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published { id: hash(1), url: Some("https://farcaster.xyz/alice/0x00000000".into()) }
    );
    let body = &casts(&s)[0];
    assert_eq!(body["signer_uuid"], SIGNER);
    assert_eq!(body["text"], "Shipped 🚀");
    assert_eq!(
        body["embeds"],
        json!([{"url": "https://example.com/post"}, {"url": "https://i.imgur.com/a.png"}])
    );
    assert_eq!(body["channel_id"], "dev");
    assert_eq!(body["idem"].as_str().unwrap().len(), 16);
    assert!(body.get("parent").is_none());
    assert_eq!(s.calls("POST", "/v2/farcaster/cast")[0].headers["x-api-key"], KEY);
    // Called again (a retry after a crash), it casts nothing new.
    c.publish(&mut cx).await.unwrap();
    assert_eq!(casts(&s).len(), 1);
}

#[tokio::test]
async fn three_part_thread_is_a_reply_chain() {
    let s = neynar().await;
    let c = Farcaster::new(&s.base);
    let mut cx = cx(&["one", "two", "three"], json!({"embeds": ["https://example.com"], "channel": "dev"}));
    c.publish(&mut cx).await.unwrap();
    let b = casts(&s);
    assert_eq!(b.iter().map(|c| c["text"].as_str().unwrap()).collect::<Vec<_>>(), ["one", "two", "three"]);
    assert_eq!(
        (b[1]["parent"].as_str(), b[1]["parent_author_fid"].as_u64()),
        (Some(hash(1).as_str()), Some(6131))
    );
    assert_eq!(b[2]["parent"], hash(2));
    assert!(
        b[1].get("embeds").is_none() && b[1].get("channel_id").is_none(),
        "embeds and channel go on the first cast"
    );
    let idems: std::collections::HashSet<&str> = b.iter().map(|c| c["idem"].as_str().unwrap()).collect();
    assert_eq!(idems.len(), 3, "one idempotency key per cast");
}

#[tokio::test]
async fn a_stop_midway_makes_the_target_partial_and_a_retry_continues() {
    let s = neynar().await;
    s.on_seq(
        "POST",
        "/v2/farcaster/cast",
        vec![
            Reply::ok(json!({"success": true, "cast": {"hash": hash(1), "author": {"fid": 6131, "username": "alice"}}})),
            Reply::json(500, json!({"message": "Hub error"})),
            Reply::ok(json!({"success": true, "cast": {"hash": hash(2), "author": {"fid": 6131, "username": "alice"}}})),
            Reply::ok(json!({"success": true, "cast": {"hash": hash(3), "author": {"fid": 6131, "username": "alice"}}})),
        ],
    );
    let c = Farcaster::new(&s.base);
    let mut cx = cx(&["one", "two", "three"], json!({}));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    assert!(e.message.starts_with("part 2 of 3:") && e.message.contains("Hub error"), "{}", e.message);
    assert!(c.published_partly(&cx.progress));
    assert!(!c.nothing_sent(&cx.progress));
    c.publish(&mut cx).await.unwrap();
    let b = casts(&s);
    assert_eq!(b.len(), 4);
    assert_eq!(b.iter().filter(|c| c["text"] == "one").count(), 1);
    assert_eq!((b[2]["text"].as_str(), b[2]["parent"].as_str()), (Some("two"), Some(hash(1).as_str())));
    assert_eq!(b[1]["idem"], b[2]["idem"], "the retried cast keeps its idempotency key");
}

#[tokio::test]
async fn a_lost_answer_is_unknown_and_never_retried_blindly() {
    let s = neynar().await;
    s.on("POST", "/v2/farcaster/cast", |_| Reply::json(504, json!({"message": "Gateway Timeout"})));
    let c = Farcaster::new(&s.base);
    let mut cx = cx(&["one"], json!({}));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Unknown);
    assert!(!c.nothing_sent(&cx.progress), "the cast may be public: the person decides");
    assert!(!c.published_partly(&cx.progress));
}

#[tokio::test]
async fn signer_revoked_while_casting_is_a_credentials_error() {
    let s = neynar().await;
    s.on("POST", "/v2/farcaster/cast", |_| {
        Reply::json(
            400,
            json!({"code": "InvalidField", "message": "Signer is not approved", "property": "signer_uuid"}),
        )
    });
    let c = Farcaster::new(&s.base);
    let mut cx = cx(&["one"], json!({}));
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("Signer is not approved"));
    assert!(c.nothing_sent(&cx.progress));
}

#[tokio::test]
async fn rate_limit_carries_the_wait() {
    let s = neynar().await;
    s.on("POST", "/v2/farcaster/cast", |_| {
        Reply::json(429, json!({"message": "Too many requests"})).header("retry-after", "30")
    });
    let e = Farcaster::new(&s.base).publish(&mut cx(&["one"], json!({}))).await.unwrap_err();
    assert_eq!((e.class, e.retry_after), (ErrorClass::Temporary, Some(30)));
}

// ---------------------------------------------------------------------------------------------
// Validation

async fn report(
    s: &Standin,
    long: bool,
    own: Vec<&str>,
    options: Value,
) -> crate::core::validation::TargetReport {
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(Farcaster::new(&s.base))]).await;
    let mut new = Farcaster::new(&s.base).connect_credentials(&http_client(), &fields()).await.unwrap();
    new[0].settings = json!({"long_casts": long});
    let acc = crate::core::accounts::save_new(&app, "farcaster", new).unwrap()[0].id.clone();
    let own = own.into_iter().map(|t| PartInput { text: t.into(), media: vec![] }).collect();
    let c = Candidate { account_id: acc, target_id: None, own: Some(own), options };
    validate_targets(&app, &PartInput { text: String::new(), media: vec![] }, &[c], None).await.remove(0)
}

#[tokio::test]
async fn text_is_counted_in_bytes_up_to_320_or_1024_for_long_casts() {
    let s = neynar().await;
    let t = "€".repeat(107); // 3 bytes each: 321 bytes in 107 characters
    let r = report(&s, false, vec![&t], json!({})).await;
    assert_eq!((r.counts[0].length, r.counts[0].limit), (321, 320));
    assert!(r.problems.iter().any(|p| p.code == "text_too_long"), "{:?}", r.problems);
    let r = report(&s, true, vec![&t], json!({})).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(r.counts[0].limit, 1024);
}

#[tokio::test]
async fn more_than_two_embeds_or_a_bad_channel_are_named() {
    let s = neynar().await;
    let r = report(
        &s,
        false,
        vec!["hi"],
        json!({"embeds": ["https://a.example", "https://b.example", "not a link"], "channel": "My Channel"}),
    )
    .await;
    let codes: Vec<&str> = r.problems.iter().map(|p| p.code.as_str()).collect();
    assert!(
        codes.contains(&"too_many_embeds")
            && codes.contains(&"invalid_embed")
            && codes.contains(&"invalid_channel"),
        "{codes:?}"
    );
    let p = r.problems.iter().find(|p| p.code == "invalid_embed").unwrap();
    assert!(p.path.as_deref().unwrap().ends_with("options.embeds[2]"), "{:?}", p.path);
}

#[tokio::test]
async fn media_files_are_refused_because_casts_take_links() {
    let s = neynar().await;
    let d = Farcaster::new(&s.base).descriptor();
    assert_eq!(d.media.max_images + d.media.max_videos + d.media.max_documents, 0);
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert_eq!(d.hosts, vec!["api.neynar.com".to_string()]);
}
