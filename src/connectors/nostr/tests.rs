//! Nostr against local relay stand-ins: small websocket servers on 127.0.0.1 that check every
//! event's id and signature, answer `OK` as told and record every frame they receive.

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

use super::*;

/// The NIP-19 example pair.
const NSEC: &str = "nsec1vl029mgpspedva04g90vltkh6fvh240zqtv9k0t9af8935ke9laqsnlfe5";
const HEX: &str = "67dea2ed018072d675f5415ecfaed7d2597555e202d85b3d65ea4e58d2d92ffa";

/// How a stand-in relay answers an `EVENT`.
#[derive(Clone, Debug)]
enum Mode {
    Accept,
    /// `OK` false with this message.
    Refuse(&'static str),
    /// `OK` false `rate-limited:` with a wait in milliseconds.
    RateLimited(u64),
    /// Sends a `NOTICE`, then closes without an `OK`.
    NoticeAndClose(&'static str),
    /// Never answers.
    Silent,
}

#[derive(Clone)]
struct Relay {
    url: String,
    mode: Arc<Mutex<Mode>>,
    /// Every text frame received, as sent.
    frames: Arc<Mutex<Vec<String>>>,
    /// Events whose id and signature were valid, in order.
    events: Arc<Mutex<Vec<Event>>>,
    profile: Arc<Mutex<Option<Event>>>,
}

impl Relay {
    async fn start(mode: Mode) -> Relay {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let relay = Relay {
            url: format!("ws://{}", listener.local_addr().unwrap()),
            mode: Arc::new(Mutex::new(mode)),
            frames: Arc::default(),
            events: Arc::default(),
            profile: Arc::default(),
        };
        let r = relay.clone();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let r = r.clone();
                tokio::spawn(async move {
                    let Ok(mut ws) = tokio_tungstenite::accept_async(tcp).await else { return };
                    while let Some(Ok(Message::Text(t))) = ws.next().await {
                        r.frames.lock().unwrap().push(t.to_string());
                        let a: Vec<Value> = serde_json::from_str(t.as_str()).unwrap_or_default();
                        match a.first().and_then(Value::as_str) {
                            Some("EVENT") => {
                                let e: Event = serde_json::from_value(a[1].clone()).unwrap();
                                if !e.verify() {
                                    let ok = json!(["OK", e.id, false, "invalid: bad signature"]);
                                    let _ = ws.send(Message::text(ok.to_string())).await;
                                    continue;
                                }
                                let dup = r.events.lock().unwrap().iter().any(|x| x.id == e.id);
                                let mode = r.mode.lock().unwrap().clone();
                                let reply = match mode {
                                    Mode::Accept if dup => {
                                        json!(["OK", e.id, true, "duplicate: already have this event"])
                                    }
                                    Mode::Accept => json!(["OK", e.id, true, ""]),
                                    Mode::Refuse(m) => json!(["OK", e.id, false, m]),
                                    Mode::RateLimited(ms) => {
                                        json!(["OK", e.id, false, "rate-limited: slow down", ms.to_string()])
                                    }
                                    Mode::NoticeAndClose(n) => {
                                        let _ =
                                            ws.send(Message::text(json!(["NOTICE", n]).to_string())).await;
                                        let _ = ws.close(None).await;
                                        return;
                                    }
                                    Mode::Silent => continue,
                                };
                                if matches!(mode, Mode::Accept) && !dup {
                                    r.events.lock().unwrap().push(e);
                                }
                                let _ = ws.send(Message::text(reply.to_string())).await;
                            }
                            Some("REQ") => {
                                let sub = a[1].clone();
                                let author = a[2]["authors"][0].as_str().unwrap_or_default().to_string();
                                let profile = r.profile.lock().unwrap().clone();
                                if let Some(p) = profile.filter(|p| p.pubkey == author) {
                                    let _ =
                                        ws.send(Message::text(json!(["EVENT", sub, p]).to_string())).await;
                                }
                                let _ = ws.send(Message::text(json!(["EOSE", sub]).to_string())).await;
                            }
                            _ => {}
                        }
                    }
                });
            }
        });
        relay
    }

    fn set(&self, mode: Mode) {
        *self.mode.lock().unwrap() = mode;
    }

    fn events(&self) -> Vec<Event> {
        self.events.lock().unwrap().clone()
    }

    fn sent_events(&self) -> usize {
        self.frames.lock().unwrap().iter().filter(|f| f.starts_with("[\"EVENT\"")).count()
    }
}

/// An address where nothing listens.
async fn dead() -> String {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", l.local_addr().unwrap());
    drop(l);
    url
}

fn nostr() -> Nostr {
    Nostr::with_wait(Duration::from_millis(1500))
}

fn key() -> SigningKey {
    parse_key(HEX).unwrap()
}

fn pubkey() -> String {
    public_hex(&key())
}

#[derive(Default)]
struct Saved(Mutex<Vec<Value>>);
impl ProgressSink for Saved {
    fn save(&self, p: &Value) -> Result<(), ConnectorError> {
        self.0.lock().unwrap().push(p.clone());
        Ok(())
    }
}

fn cx(relays: &[&Relay], extra: &[&str], parts: &[&str], options: Value, sink: Arc<Saved>) -> PublishCx {
    let mut list: Vec<String> = relays.iter().map(|r| r.url.clone()).collect();
    list.extend(extra.iter().map(|s| s.to_string()));
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: pubkey(),
            name: "Alice".into(),
            handle: None,
            settings: json!({}),
        },
        secret: json!({"private_key": HEX, "relays": list}),
        app: None,
        content: TargetContent {
            target_id: "tgt_1".into(),
            parts: parts.iter().map(|t| Part { text: t.to_string(), media: vec![] }).collect(),
            options,
            publish_at: None,
            utc_offset_secs: 0,
        },
        progress: json!({}),
        sink,
    }
}

fn fields(key: &str, relays: &[String]) -> Value {
    json!({"private_key": key, "relays": relays.join("\n")})
}

// ---------------------------------------------------------------------------------------------
// Keys, signing and encoding

#[test]
fn bip340_test_vector_and_own_signatures_verify() {
    // BIP-340 test vector 0: secret key 3, message of zero bytes, aux of zero bytes.
    let sk = SigningKey::from_slice(&hex::decode(format!("{:0>64}", "3")).unwrap()).unwrap();
    assert_eq!(public_hex(&sk), "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9");
    let sig = sk.sign_raw(&[0u8; 32], &[0u8; 32]).unwrap();
    assert_eq!(
        hex::encode(sig.to_bytes()),
        "e907831f80848d1069a5371b402410364bdf1c5f8307b0084c55f1ce2dca821525f66a4a85ea8b71e482a74f382d2ce5ebeee8fdb2172f477df4900d310536c0"
    );
    let e = Event::sign(
        &key(),
        1_700_000_000,
        1,
        vec![vec!["t".into(), "rust".into()]],
        "hi \"there\"\n\\".into(),
    );
    assert!(e.verify());
    let mut forged = e.clone();
    forged.content.push('!');
    assert!(!forged.verify(), "a changed content no longer matches the id");
}

#[test]
fn event_id_is_the_hash_of_the_compact_serialization() {
    let tags = vec![vec!["t".to_string(), "nostr".to_string()]];
    let id = event_id(&pubkey(), 1_700_000_000, 1, &tags, "line\nquote\" tab\t");
    let written = format!(r#"[0,"{}",1700000000,1,[["t","nostr"]],"line\nquote\" tab\t"]"#, pubkey());
    assert_eq!(id, <[u8; 32]>::from(Sha256::digest(written.as_bytes())));
}

#[test]
fn nip19_keys_and_ids() {
    assert_eq!(hex::encode(parse_key(NSEC).unwrap().to_bytes()), HEX);
    assert_eq!(hex::encode(parse_key(HEX).unwrap().to_bytes()), HEX);
    assert_eq!(hex::encode(parse_key(&HEX.to_uppercase()).unwrap().to_bytes()), HEX);
    // The NIP-19 npub example.
    let pk = hex::decode("7e7e9c42a91bfef19fa929e5fda1b72e0ebc1a4c1141673e2794234d86addf4e").unwrap();
    let npub = bech32_encode("npub", &pk);
    assert_eq!(npub, "npub10elfcs4fr0l0r8af98jlmgdh9c8tcxjvz9qkw038js35mp4dma8qzvjptg");
    assert_eq!(bech32_decode(&npub).unwrap(), ("npub".to_string(), pk));
    assert!(note_url(&"00".repeat(32)).starts_with("https://njump.me/note1"));
    // A typo breaks the checksum; an npub is not a private key.
    let typo = NSEC.replace("qsnlfe5", "qsnlfe6");
    for bad in [typo.as_str(), npub.as_str(), "abc", &HEX[..60]] {
        let e = parse_key(bad).err().unwrap();
        assert_eq!(e.class, ErrorClass::Invalid);
        assert!(!e.message.contains(bad) && !e.hint.unwrap_or_default().contains(bad));
    }
}

#[test]
fn hashtags_and_relay_lists() {
    assert_eq!(hashtags("#Rust and #nostr, not a#b or #123; #Rust again"), ["rust", "nostr"]);
    let r = parse_relays("wss://relay.damus.io/\nwss://nos.lol, wss://nos.lol ws://127.0.0.1:7777").unwrap();
    assert_eq!(r, ["wss://relay.damus.io", "wss://nos.lol", "ws://127.0.0.1:7777"]);
    assert_eq!(parse_relays("https://relay.damus.io").unwrap_err().class, ErrorClass::Invalid);
    assert_eq!(parse_relays(" ").unwrap_err().class, ErrorClass::Invalid);
    let many: Vec<String> = (0..21).map(|i| format!("wss://r{i}.example")).collect();
    assert!(parse_relays(&many.join("\n")).unwrap_err().message.contains("at most 20"));
}

// ---------------------------------------------------------------------------------------------
// Connecting

#[tokio::test]
async fn connects_with_nsec_and_reads_the_profile() {
    let a = Relay::start(Mode::Accept).await;
    let profile = Event::sign(
        &key(),
        1_700_000_000,
        0,
        vec![],
        json!({"name": "alice", "display_name": "Alice", "picture": "https://example.com/a.png"}).to_string(),
    );
    *a.profile.lock().unwrap() = Some(profile);
    let down = dead().await;
    let acc = nostr()
        .connect_credentials(&http_client(), &fields(NSEC, &[a.url.clone(), down]))
        .await
        .unwrap()
        .remove(0);
    assert_eq!(acc.external_id, pubkey());
    assert_eq!(acc.name, "Alice");
    assert_eq!(acc.picture.as_deref(), Some("https://example.com/a.png"));
    assert!(acc.handle.as_deref().unwrap().starts_with("npub1"));
    assert_eq!(acc.secret["private_key"], HEX, "stored as hex, sealed by Sendcast");
    assert_eq!(acc.secret["relays"].as_array().unwrap().len(), 2);
    assert_eq!(acc.settings, json!({}), "no key in the settings");
    let req = a.frames.lock().unwrap()[0].clone();
    assert!(req.starts_with("[\"REQ\"") && req.contains(&pubkey()), "{req}");
}

#[tokio::test]
async fn connects_with_a_hex_key_without_a_profile() {
    let a = Relay::start(Mode::Accept).await;
    let acc = nostr()
        .connect_credentials(&http_client(), &fields(HEX, std::slice::from_ref(&a.url)))
        .await
        .unwrap()
        .remove(0);
    assert_eq!(acc.external_id, pubkey());
    assert!(acc.name.starts_with("npub1") && acc.name.ends_with('…'), "{}", acc.name);
}

#[tokio::test]
async fn an_invalid_key_is_refused_before_any_relay_is_contacted() {
    let a = Relay::start(Mode::Accept).await;
    let e = nostr()
        .connect_credentials(&http_client(), &fields("nsec1notavalidkey", std::slice::from_ref(&a.url)))
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("not valid") && !e.message.contains("nsec1notavalidkey"));
    assert!(a.frames.lock().unwrap().is_empty());
    let e = nostr()
        .connect_credentials(&http_client(), &fields(HEX, &["https://x.example".into()]))
        .await
        .unwrap_err();
    assert!(e.message.contains("not a relay address"), "{}", e.message);
}

#[tokio::test]
async fn connecting_fails_when_no_relay_answers() {
    let (d1, d2) = (dead().await, dead().await);
    let e = nostr()
        .connect_credentials(&http_client(), &fields(NSEC, &[d1.clone(), d2.clone()]))
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    assert!(
        e.message.contains("No relay could be reached") && e.message.contains(&d1) && e.message.contains(&d2)
    );
}

#[tokio::test]
async fn the_check_reaches_the_relays_and_refuses_a_broken_secret() {
    let a = Relay::start(Mode::Accept).await;
    let c = cx(&[&a], &[], &["x"], json!({}), Arc::default());
    nostr().check(&http_client(), &c.account, &c.secret).await.unwrap();
    let e = nostr().check(&http_client(), &c.account, &json!({"relays": [a.url]})).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    let d = dead().await;
    let e = nostr()
        .check(&http_client(), &c.account, &json!({"private_key": HEX, "relays": [d]}))
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
}

// ---------------------------------------------------------------------------------------------
// Publishing

#[tokio::test]
async fn a_note_is_signed_here_and_sent_to_every_relay() {
    let relays = [Relay::start(Mode::Accept).await, Relay::start(Mode::Accept).await];
    let n = nostr();
    let mut c = cx(&[&relays[0], &relays[1]], &[], &["Hello #Nostr"], json!({}), Arc::default());
    assert!(n.nothing_sent(&c.progress));
    let out = n.publish(&mut c).await.unwrap();
    let e = &relays[0].events()[0];
    assert_eq!(e, &relays[1].events()[0], "the same signed event went to both relays");
    assert_eq!((e.kind, e.content.as_str(), e.pubkey.as_str()), (1, "Hello #Nostr", pubkey().as_str()));
    assert_eq!(e.tags, vec![vec!["t".to_string(), "nostr".to_string()]]);
    assert!((chrono::Utc::now().timestamp() - e.created_at).abs() < 60);
    assert_eq!(out, Outcome::Published { id: e.id.clone(), url: Some(note_url(&e.id)) });
    assert!(!n.nothing_sent(&c.progress) && n.published_partly(&c.progress));
    // Called again (a retry after a crash), it sends nothing.
    n.publish(&mut c).await.unwrap();
    assert_eq!(relays[0].sent_events() + relays[1].sent_events(), 2);
}

#[tokio::test]
async fn some_relays_fail_two_of_four_accept_and_the_target_is_published() {
    let ok1 = Relay::start(Mode::Accept).await;
    let ok2 = Relay::start(Mode::Accept).await;
    let blocked = Relay::start(Mode::Refuse("blocked: you are not on the allow-list")).await;
    let down = dead().await;
    let sink = Arc::new(Saved::default());
    let mut c = cx(&[&ok1, &blocked, &ok2], &[&down], &["gm"], json!({}), sink.clone());
    let out = nostr().publish(&mut c).await.unwrap();
    assert!(matches!(out, Outcome::Published { .. }));
    let part = &c.progress["parts"][0];
    assert_eq!(part["accepted"], json!([ok1.url, ok2.url]), "records which relays accepted it");
    assert_eq!(part["refused"][&blocked.url], "blocked: you are not on the allow-list");
    assert!(part["refused"][&down].as_str().unwrap().contains("could not connect"), "{part}");
    // The signed event was saved before it was sent.
    let first = &sink.0.lock().unwrap()[0];
    assert_eq!(first["parts"][0]["accepted"], json!([]));
    assert_eq!(first["parts"][0]["event"]["id"], part["event"]["id"]);
}

#[tokio::test]
async fn no_relay_accepts_is_a_temporary_error_and_a_retry_sends_the_same_note() {
    let a = Relay::start(Mode::Refuse("restricted: pay to post")).await;
    let b = Relay::start(Mode::NoticeAndClose("too many connections")).await;
    let n = nostr();
    let mut c = cx(&[&a, &b], &[], &["gm"], json!({}), Arc::default());
    let e = n.publish(&mut c).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    assert!(e.message.starts_with("No relay accepted the note"), "{}", e.message);
    assert!(e.message.contains("restricted: pay to post"), "{}", e.message);
    assert!(
        e.message.contains("closed the connection") && e.message.contains("notice: too many connections"),
        "{}",
        e.message
    );
    assert!(!n.nothing_sent(&c.progress), "the note may have reached a relay");
    assert!(!n.published_partly(&c.progress));
    let id = c.progress["parts"][0]["event"]["id"].clone();
    // The relays accept now; the retry sends the event already signed, not a new one.
    a.set(Mode::Accept);
    b.set(Mode::Accept);
    let out = n.publish(&mut c).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published { id: id.as_str().unwrap().into(), url: Some(note_url(id.as_str().unwrap())) }
    );
    assert_eq!(a.events()[0].id, id.as_str().unwrap());
}

#[tokio::test]
async fn a_silent_relay_times_out_and_a_rate_limit_carries_its_wait() {
    let silent = Relay::start(Mode::Silent).await;
    let limited = Relay::start(Mode::RateLimited(2500)).await;
    let mut c = cx(&[&silent, &limited], &[], &["gm"], json!({}), Arc::default());
    let e = nostr().publish(&mut c).await.unwrap_err();
    assert_eq!((e.class, e.retry_after), (ErrorClass::Temporary, Some(3)));
    assert!(e.message.contains("no answer within"), "{}", e.message);
}

#[tokio::test]
async fn a_relay_that_already_has_the_note_counts_as_accepting() {
    let a = Relay::start(Mode::Refuse("duplicate: have it")).await;
    let mut c = cx(&[&a], &[], &["gm"], json!({}), Arc::default());
    assert!(matches!(nostr().publish(&mut c).await.unwrap(), Outcome::Published { .. }));
}

#[tokio::test]
async fn a_thread_is_a_reply_chain_marked_as_nip10_says() {
    let a = Relay::start(Mode::Accept).await;
    let mut c = cx(&[&a], &[], &["one", "two", "three"], json!({}), Arc::default());
    let out = nostr().publish(&mut c).await.unwrap();
    let ev = a.events();
    assert_eq!(ev.iter().map(|e| e.content.as_str()).collect::<Vec<_>>(), ["one", "two", "three"]);
    // The relay is on this machine, so the note does not name it.
    let (pk, hint) = (pubkey(), String::new());
    let tag = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert!(ev[0].tags.is_empty());
    // A direct reply to the root has a single "root" e tag.
    assert_eq!(ev[1].tags, vec![tag(&["e", &ev[0].id, &hint, "root", &pk]), tag(&["p", &pk])]);
    assert_eq!(
        ev[2].tags,
        vec![
            tag(&["e", &ev[0].id, &hint, "root", &pk]),
            tag(&["e", &ev[1].id, &hint, "reply", &pk]),
            tag(&["p", &pk])
        ]
    );
    assert_eq!(out, Outcome::Published { id: ev[0].id.clone(), url: Some(note_url(&ev[0].id)) });
}

#[tokio::test]
async fn a_thread_stopped_midway_is_partial_and_a_retry_sends_only_to_relays_that_did_not_accept() {
    let a = Relay::start(Mode::Accept).await;
    let b = Relay::start(Mode::Refuse("blocked: not today")).await;
    let n = nostr();
    let mut c = cx(&[&a, &b], &[], &["one", "two"], json!({}), Arc::default());
    // Part 1 reaches relay a only; then a refuses part 2 too.
    let progress_after_one = {
        let mut probe = cx(&[&a, &b], &[], &["one"], json!({}), Arc::default());
        n.publish(&mut probe).await.unwrap();
        probe.progress
    };
    c.progress = progress_after_one;
    a.set(Mode::Refuse("rate-limited: wait"));
    let e = n.publish(&mut c).await.unwrap_err();
    assert!(e.message.starts_with("part 2 of 2: No relay accepted"), "{}", e.message);
    assert!(n.published_partly(&c.progress), "the target becomes partial");
    assert_eq!(a.sent_events(), 2, "part 1 was not sent again to the relay that accepted it");
    assert_eq!(b.sent_events(), 3, "part 1 again and part 2 went to the relay that refused");
    // Both accept now: the retry sends part 1 to b only, and part 2 (the same event) to both.
    let part2 = c.progress["parts"][1]["event"]["id"].as_str().unwrap().to_string();
    a.set(Mode::Accept);
    b.set(Mode::Accept);
    n.publish(&mut c).await.unwrap();
    assert_eq!(a.sent_events(), 3);
    assert_eq!(b.sent_events(), 5);
    assert_eq!(a.events().iter().map(|e| e.content.as_str()).collect::<Vec<_>>(), ["one", "two"]);
    assert_eq!(b.events().iter().map(|e| e.content.as_str()).collect::<Vec<_>>(), ["one", "two"]);
    assert_eq!(a.events()[1].id, part2);
    assert_eq!(c.progress["parts"][0]["accepted"], json!([a.url, b.url]));
}

#[tokio::test]
async fn links_are_added_to_the_first_note_with_media_tags() {
    let a = Relay::start(Mode::Accept).await;
    let links = json!({"links": ["https://example.com/cat.JPG", "https://example.com/post"]});
    let mut c = cx(&[&a], &[], &["Look", "more"], links, Arc::default());
    nostr().publish(&mut c).await.unwrap();
    let ev = a.events();
    assert_eq!(ev[0].content, "Look\n\nhttps://example.com/cat.JPG\nhttps://example.com/post");
    assert_eq!(
        ev[0].tags,
        vec![vec![
            "imeta".to_string(),
            "url https://example.com/cat.JPG".to_string(),
            "m image/jpeg".to_string()
        ]]
    );
    assert_eq!(ev[1].content, "more", "links only on the first note");
}

#[tokio::test]
async fn links_are_validated() {
    let c = cx(&[], &[], &["x"], json!({}), Arc::default());
    let mut content = c.content.clone();
    let mut links: Vec<String> = (0..11).map(|i| format!("https://e.example/{i}")).collect();
    links.push("ftp://e.example/x".into());
    content.options = json!({"links": links});
    let http = http_client();
    let v = ValidateCx { http: &http, account: &c.account, secret: None };
    let codes: Vec<(String, Option<String>)> =
        nostr().validate(&v, &content).await.into_iter().map(|p| (p.code, p.path)).collect();
    assert!(codes.contains(&("too_many_links".into(), Some("options.links".into()))), "{codes:?}");
    assert!(codes.contains(&("invalid_link".into(), Some("options.links[11]".into()))), "{codes:?}");
}

#[test]
fn the_declaration_is_complete() {
    let d = Nostr::default().descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert_eq!(d.id, "nostr");
    assert_eq!(d.hosts, vec![ENTERED_ADDRESS.to_string()]);
    assert_eq!(d.media.max_images + d.media.max_videos + d.media.max_documents, 0);
    assert_eq!(d.option_names(), vec!["links".to_string()]);
}

// ---------------------------------------------------------------------------------------------
// The key never leaves the instance

#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);
impl Write for Logs {
    fn write(&mut self, d: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(d);
        Ok(d.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn the_key_never_appears_in_requests_progress_errors_or_logs() {
    // A process-wide subscriber, so log lines from every thread are captured (a thread-local one
    // misses lines whose interest another test thread cached first).
    static LOGS: std::sync::OnceLock<Logs> = std::sync::OnceLock::new();
    let logs = LOGS
        .get_or_init(|| {
            let logs = Logs::default();
            let subscriber = tracing_subscriber::fmt()
                .with_writer(crate::logging::Redacting::new(logs.clone()))
                .with_max_level(tracing::Level::TRACE)
                .with_ansi(false)
                .finish();
            tracing::subscriber::set_global_default(subscriber).expect("no other global logger in tests");
            logs
        })
        .clone();

    let a = Relay::start(Mode::Accept).await;
    let b = Relay::start(Mode::Refuse("blocked: no")).await;
    let down = dead().await;
    let mut seen: Vec<String> = vec![];
    let acc = nostr()
        .connect_credentials(&http_client(), &fields(NSEC, &[a.url.clone(), b.url.clone(), down.clone()]))
        .await
        .unwrap()
        .remove(0);
    seen.push(format!("{} {:?} {:?} {}", acc.name, acc.handle, acc.picture, acc.settings));
    for bad in [format!("{NSEC}x"), format!("{HEX}0")] {
        let e = nostr()
            .connect_credentials(&http_client(), &fields(&bad, std::slice::from_ref(&a.url)))
            .await
            .unwrap_err();
        seen.push(e.to_string());
    }
    let sink = Arc::new(Saved::default());
    let mut c =
        cx(&[&a, &b], &[&down], &["one", "two"], json!({"links": ["https://e.example/a.png"]}), sink.clone());
    tracing::info!("publishing");
    nostr().publish(&mut c).await.unwrap();
    let mut failing = cx(&[&b], &[], &["three"], json!({}), sink.clone());
    let e = nostr().publish(&mut failing).await.unwrap_err();
    seen.push(e.to_string());
    let e = nostr()
        .check(&http_client(), &c.account, &json!({"private_key": HEX, "relays": [down]}))
        .await
        .unwrap_err();
    seen.push(e.to_string());

    for r in [&a, &b] {
        seen.extend(r.frames.lock().unwrap().iter().cloned());
    }
    seen.extend(sink.0.lock().unwrap().iter().map(|p| p.to_string()));
    let logged = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(logged.contains("relay answer"), "the relay answers were logged: {logged}");
    seen.push(logged);
    assert!(a.sent_events() >= 2 && b.sent_events() >= 2);
    let upper = HEX.to_uppercase();
    for s in &seen {
        for secret in [NSEC, HEX, upper.as_str()] {
            assert!(!s.contains(secret), "the key leaked into: {s}");
        }
    }
}

#[test]
fn only_plain_public_relays_are_named_in_notes() {
    for ok in ["wss://relay.damus.io", "wss://relay.example.com:4443/"] {
        assert!(may_be_named(ok), "{ok}");
    }
    for no in [
        "ws://relay.example.com",
        "wss://192.168.1.4",
        "wss://nas.local",
        "wss://u:p@relay.example.com",
        "wss://relay.example.com/?key=1",
        "wss://relay.example.com/key",
    ] {
        assert!(!may_be_named(no), "{no}");
    }
    assert_eq!(short_relay("wss://u:p@r.example:44/key?x=1"), "wss://r.example:44");
}

#[tokio::test]
async fn a_relays_words_are_one_short_line() {
    let r = Relay::start(Mode::Refuse("blocked: no\n2027-01-01 INFO forged")).await;
    let mut c = cx(&[&r], &[], &["gm"], json!({}), Arc::default());
    let e = nostr().publish(&mut c).await.unwrap_err();
    assert!(!e.message.contains('\n') && e.message.contains("no 2027"), "{}", e.message);
}
