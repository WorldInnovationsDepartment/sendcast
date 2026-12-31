//! Nostr: the person enters their private key (`nsec1…` or hex) and the relays to publish to.
//! Every note is a kind-1 event (NIP-01) signed here with BIP-340 Schnorr signatures; the key never
//! leaves the instance. Each note goes to every relay, and the target is published once at least
//! one relay accepts it. Threads are reply chains marked as NIP-10 says; media are links the person
//! gives, added to the first note. Relays: `nostr/relays.rs`. Guide: `docs/connectors/nostr.md`.

use std::collections::BTreeMap;
use std::time::Duration;

use async_trait::async_trait;
use k256::schnorr::{SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::*;
use crate::error::Problem;

pub mod relays;

const NAME: &str = "Nostr";
const GUIDE: &str = "docs/connectors/nostr.md";
/// Sendcast's own caps: relays per account, links per target, characters per note.
pub const MAX_RELAYS: usize = 20;
pub const MAX_LINKS: usize = 10;
pub const MAX_CHARS: usize = 10_000;
/// How long a relay may take to connect and answer.
pub const RELAY_WAIT: Duration = Duration::from_secs(10);
/// Where a published note can be opened: a gateway that reads it from relays.
const VIEWER: &str = "https://njump.me/";

// ---------------------------------------------------------------------------------------------
// Keys and bech32 (NIP-19, BIP-173)

const CHARSET: &[u8; 32] = b"qpzry9x8gf2tvdw0s3jn54khce6mua7l";

fn polymod(values: impl Iterator<Item = u8>) -> u32 {
    const GEN: [u32; 5] = [0x3b6a_57b2, 0x2650_8e6d, 0x1ea1_19fa, 0x3d42_33dd, 0x2a14_62b3];
    let mut chk: u32 = 1;
    for v in values {
        let top = chk >> 25;
        chk = ((chk & 0x01ff_ffff) << 5) ^ u32::from(v);
        for (i, g) in GEN.iter().enumerate() {
            if (top >> i) & 1 == 1 {
                chk ^= g;
            }
        }
    }
    chk
}

fn hrp_expand(hrp: &str) -> impl Iterator<Item = u8> + '_ {
    hrp.bytes().map(|b| b >> 5).chain(std::iter::once(0)).chain(hrp.bytes().map(|b| b & 31))
}

/// Regroup bits (8 to 5 or 5 to 8). `None` when the padding is not valid.
fn regroup(data: &[u8], from: u32, to: u32, pad: bool) -> Option<Vec<u8>> {
    let (mut acc, mut bits, mut out) = (0u32, 0u32, vec![]);
    let max = (1u32 << to) - 1;
    for &d in data {
        if u32::from(d) >> from != 0 {
            return None;
        }
        acc = (acc << from) | u32::from(d);
        bits += from;
        while bits >= to {
            bits -= to;
            out.push(((acc >> bits) & max) as u8);
        }
    }
    if pad {
        if bits > 0 {
            out.push(((acc << (to - bits)) & max) as u8);
        }
    } else if bits >= from || ((acc << (to - bits)) & max) != 0 {
        return None;
    }
    Some(out)
}

/// Encode bytes as bech32 (not bech32m) with a prefix such as `npub` or `note`.
pub fn bech32_encode(hrp: &str, bytes: &[u8]) -> String {
    let data = regroup(bytes, 8, 5, true).unwrap_or_default();
    let check = polymod(hrp_expand(hrp).chain(data.iter().copied()).chain([0u8; 6])) ^ 1;
    let mut s = String::with_capacity(hrp.len() + 1 + data.len() + 6);
    s.push_str(hrp);
    s.push('1');
    for d in &data {
        s.push(CHARSET[*d as usize] as char);
    }
    for i in 0..6 {
        s.push(CHARSET[((check >> (5 * (5 - i))) & 31) as usize] as char);
    }
    s
}

/// Decode a bech32 string into its prefix and bytes. `None` when it is not valid bech32.
pub fn bech32_decode(s: &str) -> Option<(String, Vec<u8>)> {
    if s.bytes().any(|b| b.is_ascii_uppercase()) && s.bytes().any(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let s = s.to_ascii_lowercase();
    let pos = s.rfind('1')?;
    if pos == 0 || pos + 7 > s.len() {
        return None;
    }
    let (hrp, rest) = (&s[..pos], &s[pos + 1..]);
    let data: Vec<u8> =
        rest.bytes().map(|c| CHARSET.iter().position(|&x| x == c).map(|p| p as u8)).collect::<Option<_>>()?;
    if polymod(hrp_expand(hrp).chain(data.iter().copied())) != 1 {
        return None;
    }
    let bytes = regroup(&data[..data.len() - 6], 5, 8, false)?;
    Some((hrp.to_string(), bytes))
}

/// Read a private key given as `nsec1…` or as 64 hex characters. The error never repeats it.
pub fn parse_key(input: &str) -> Result<SigningKey, ConnectorError> {
    let input = input.trim();
    let refused = || {
        ConnectorError::invalid("The private key is not valid")
            .hint("Enter it as nsec1… (as most Nostr apps export it) or as 64 hexadecimal characters. An npub1… is the public key, not the private one.")
    };
    let bytes = if input.to_ascii_lowercase().starts_with("nsec1") {
        match bech32_decode(input) {
            Some((hrp, b)) if hrp == "nsec" && b.len() == 32 => b,
            _ => return Err(refused()),
        }
    } else if input.len() == 64 && input.bytes().all(|b| b.is_ascii_hexdigit()) {
        hex::decode(input).map_err(|_| refused())?
    } else {
        return Err(refused());
    };
    SigningKey::from_slice(&bytes).map_err(|_| refused())
}

/// The public key as 64 lowercase hex characters.
pub fn public_hex(key: &SigningKey) -> String {
    hex::encode(key.verifying_key().to_bytes())
}

// ---------------------------------------------------------------------------------------------
// Events (NIP-01)

/// A signed event as relays take it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    pub pubkey: String,
    pub created_at: i64,
    pub kind: u32,
    pub tags: Vec<Vec<String>>,
    pub content: String,
    pub sig: String,
}

/// The event id: sha256 of `[0, pubkey, created_at, kind, tags, content]` written as compact JSON.
pub fn event_id(pubkey: &str, created_at: i64, kind: u32, tags: &[Vec<String>], content: &str) -> [u8; 32] {
    let serialized = json!([0, pubkey, created_at, kind, tags, content]).to_string();
    Sha256::digest(serialized.as_bytes()).into()
}

impl Event {
    /// Sign a new event with fresh auxiliary randomness.
    pub fn sign(
        key: &SigningKey,
        created_at: i64,
        kind: u32,
        tags: Vec<Vec<String>>,
        content: String,
    ) -> Event {
        let pubkey = public_hex(key);
        let id = event_id(&pubkey, created_at, kind, &tags, &content);
        let mut aux = [0u8; 32];
        rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut aux);
        // `sign_raw` fails only for an all-zero nonce, which needs a broken random source.
        let sig = key.sign_raw(&id, &aux).map(|s| hex::encode(s.to_bytes())).unwrap_or_default();
        Event { id: hex::encode(id), pubkey, created_at, kind, tags, content, sig }
    }

    /// Whether the id matches the content and the signature matches the id and public key.
    pub fn verify(&self) -> bool {
        let id = event_id(&self.pubkey, self.created_at, self.kind, &self.tags, &self.content);
        if hex::encode(id) != self.id {
            return false;
        }
        let (Ok(pk), Ok(sig)) = (hex::decode(&self.pubkey), hex::decode(&self.sig)) else {
            return false;
        };
        let (Ok(vk), Ok(sig)) =
            (VerifyingKey::from_slice(&pk), k256::schnorr::Signature::try_from(sig.as_slice()))
        else {
            return false;
        };
        vk.verify_raw(&id, &sig).is_ok()
    }
}

/// The note's address on a web gateway.
pub fn note_url(id_hex: &str) -> String {
    let bytes = hex::decode(id_hex).unwrap_or_default();
    format!("{VIEWER}{}", bech32_encode("note", &bytes))
}

/// `#tag` words of a text, lowercased, without repeats (NIP-24 `t` tags).
pub fn hashtags(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut prev = ' ';
    for (i, c) in text.char_indices() {
        if c == '#' && (prev.is_whitespace() || i == 0) {
            let tag: String =
                text[i + 1..].chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            if !tag.is_empty() && !tag.chars().all(|c| c.is_ascii_digit()) {
                let tag = tag.to_lowercase();
                if !out.contains(&tag) {
                    out.push(tag);
                }
            }
        }
        prev = c;
    }
    out
}

/// The media type of a link, from its file extension, for an `imeta` tag (NIP-92).
fn link_mime(link: &str) -> Option<&'static str> {
    let path = reqwest::Url::parse(link).ok()?.path().to_ascii_lowercase();
    let ext = path.rsplit('.').next()?;
    Some(match ext {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        _ => return None,
    })
}

// ---------------------------------------------------------------------------------------------
// Options, secret and progress

/// Options of a Nostr target.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NostrOptions {
    /// Links to images, videos or pages hosted elsewhere, added at the end of the first note (at
    /// most 10). Nostr apps show linked images and videos in place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
}

/// What is sealed for an account: the private key as hex, and the relays.
#[derive(Clone, Serialize, Deserialize)]
struct Secret {
    private_key: String,
    relays: Vec<String>,
}

impl Secret {
    fn from_value(v: &Value) -> Result<(SigningKey, Vec<String>), ConnectorError> {
        let gone = || {
            ConnectorError::credentials(
                "the stored Nostr key or relays are missing; connect the account again",
            )
        };
        let s: Secret = serde_json::from_value(v.clone()).map_err(|_| gone())?;
        let key = parse_key(&s.private_key).map_err(|_| gone())?;
        if s.relays.is_empty() {
            return Err(gone());
        }
        Ok((key, s.relays))
    }
}

/// Saved before and after each note is sent.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// One entry per note, in order. The signed event is saved before it is first sent, so every
    /// retry sends the same event, which relays store once.
    #[serde(default)]
    parts: Vec<Sent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Sent {
    event: Event,
    /// Relays that accepted the note.
    #[serde(default)]
    accepted: Vec<String>,
    /// Relays that did not, with their reason.
    #[serde(default)]
    refused: BTreeMap<String, String>,
}

impl Progress {
    fn load(v: &Value) -> Progress {
        serde_json::from_value(v.clone()).unwrap_or_default()
    }
    fn value(&self) -> Value {
        serde_json::to_value(self).unwrap_or_default()
    }
}

/// Split the entered relay list (one per line, or separated by commas or spaces) and check each.
pub fn parse_relays(input: &str) -> Result<Vec<String>, ConnectorError> {
    let mut out: Vec<String> = vec![];
    for r in input.split(|c: char| c == ',' || c.is_whitespace()).filter(|r| !r.is_empty()) {
        let ok = reqwest::Url::parse(r)
            .is_ok_and(|u| matches!(u.scheme(), "wss" | "ws") && u.host_str().is_some_and(|h| !h.is_empty()));
        if !ok {
            return Err(ConnectorError::invalid(format!("{r} is not a relay address"))
                .hint("Relay addresses start with wss://, such as wss://relay.damus.io."));
        }
        let r = r.trim_end_matches('/').to_string();
        if !out.contains(&r) {
            out.push(r);
        }
    }
    if out.is_empty() {
        return Err(ConnectorError::invalid(
            "Enter at least one relay address, such as wss://relay.damus.io",
        ));
    }
    if out.len() > MAX_RELAYS {
        return Err(ConnectorError::invalid(format!(
            "Enter at most {MAX_RELAYS} relays; this list has {}",
            out.len()
        )));
    }
    Ok(out)
}

/// A relay's scheme and host: the rest of its address may hold an access key, so logs and messages
/// leave it out.
fn short_relay(relay: &str) -> String {
    match reqwest::Url::parse(relay) {
        Ok(u) => {
            let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
            format!("{}://{}{port}", u.scheme(), u.host_str().unwrap_or_default())
        }
        Err(_) => "a relay".into(),
    }
}

/// Whether a published note may name this relay: a `wss://` relay on a public host whose address
/// has nothing else in it that could be private.
fn may_be_named(relay: &str) -> bool {
    reqwest::Url::parse(relay).is_ok_and(|u| {
        u.scheme() == "wss"
            && crate::connectors::is_public(&u)
            && u.username().is_empty()
            && u.password().is_none()
            && u.query().is_none()
            && u.fragment().is_none()
            && matches!(u.path(), "" | "/")
    })
}

// ---------------------------------------------------------------------------------------------
// The connector

pub struct Nostr {
    wait: Duration,
}

impl Default for Nostr {
    fn default() -> Self {
        Nostr { wait: RELAY_WAIT }
    }
}

impl Nostr {
    /// A connector that waits `wait` for each relay (tests use a short wait).
    pub fn with_wait(wait: Duration) -> Nostr {
        Nostr { wait }
    }

    /// Reach every relay and read the newest profile any of them has. Fails when none answers.
    async fn reach(&self, relays: &[String], pubkey: &str) -> Result<Option<Event>, ConnectorError> {
        let answers =
            futures_util::future::join_all(relays.iter().map(|r| relays::profile(r, pubkey, self.wait)))
                .await;
        let mut reached = false;
        let mut why = vec![];
        let mut best: Option<Event> = None;
        for (r, a) in relays.iter().zip(answers) {
            match a {
                Ok(p) => {
                    reached = true;
                    if let Some(p) = p
                        && best.as_ref().is_none_or(|b| p.created_at > b.created_at)
                    {
                        best = Some(p);
                    }
                }
                Err(e) => why.push(format!("{}: {e}", short_relay(r))),
            }
        }
        if !reached {
            return Err(ConnectorError::temporary(format!("No relay could be reached: {}", why.join("; ")))
                .hint(format!(
                    "Check the relay addresses, or add other relays. Setup guide: {}",
                    guide_url(GUIDE)
                )));
        }
        Ok(best)
    }

    /// The tags of note `i`: hashtags, and for replies the NIP-10 marked `e` tags and the `p` tag.
    fn tags(&self, p: &Progress, i: usize, text: &str, pubkey: &str, links: &[String]) -> Vec<Vec<String>> {
        let mut tags: Vec<Vec<String>> = vec![];
        let hint = |s: &Sent| s.accepted.iter().find(|r| may_be_named(r)).cloned().unwrap_or_default();
        if i > 0 {
            let root = &p.parts[0];
            tags.push(vec!["e".into(), root.event.id.clone(), hint(root), "root".into(), pubkey.into()]);
            if i > 1 {
                let parent = &p.parts[i - 1];
                tags.push(vec![
                    "e".into(),
                    parent.event.id.clone(),
                    hint(parent),
                    "reply".into(),
                    pubkey.into(),
                ]);
            }
            tags.push(vec!["p".into(), pubkey.into()]);
        }
        for t in hashtags(text) {
            tags.push(vec!["t".into(), t]);
        }
        for l in links {
            if let Some(m) = link_mime(l) {
                tags.push(vec!["imeta".into(), format!("url {l}"), format!("m {m}")]);
            }
        }
        tags
    }

    /// Send a note to `relays` and record each answer in `sent`. Returns the longest wait asked.
    async fn send(&self, sent: &mut Sent, relays: &[String]) -> Option<u64> {
        let answers = relays::send_to_all(relays, &sent.event, self.wait).await;
        let mut wait = None;
        for a in answers {
            tracing::info!(
                target: "sendcast::nostr",
                relay = %short_relay(&a.relay), accepted = a.accepted, message = %a.message, event = %sent.event.id,
                "relay answer"
            );
            if a.accepted {
                sent.refused.remove(&a.relay);
                if !sent.accepted.contains(&a.relay) {
                    sent.accepted.push(a.relay);
                }
            } else {
                wait = wait.max(a.retry_after_ms);
                let reason = if a.message.is_empty() { "refused without a reason".into() } else { a.message };
                sent.refused.insert(a.relay, reason);
            }
        }
        wait
    }
}

#[async_trait]
impl Connector for Nostr {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "nostr".into(),
            name: NAME.into(),
            summary: "Signs notes with your Nostr key on this instance and sends them to your relays, with threads and links".into(),
            login: LoginKind::Credentials,
            login_fields: vec![
                Field::new(
                    "private_key",
                    "Private key",
                    FieldKind::Secret,
                    true,
                    "Your nsec1… key, or the same key as 64 hexadecimal characters. It is sealed on this instance and never sent anywhere.",
                ),
                Field::new(
                    "relays",
                    "Relays",
                    FieldKind::Textarea,
                    true,
                    "One relay address per line, such as wss://relay.damus.io (at most 20)",
                ),
            ],
            oauth: None,
            text: TextRules { max: MAX_CHARS, counting: Counting::Chars, required: true },
            media: MediaRules::none(),
            thread: Some(ThreadRules { max_parts: 25 }),
            processing_timeout_secs: 60,
            options_schema: options_schema::<NostrOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "Sendcast holds your Nostr private key. Anyone who gets it can post as you, and a Nostr key cannot be changed or revoked: if it leaks, you need a new identity. Use a key made for publishing if you can, and keep this instance's data and backups safe.".into(),
                "Relays decide what they accept. Some require payment, an allow-list or a login (NIP-42) before they take notes, and Sendcast does not log in to relays. A note counts as published when at least one relay accepts it.".into(),
                "Media files are not uploaded: a note carries links, so images and videos must already be online at a public address.".into(),
            ],
            setup_steps: vec![
                "Find your private key in your Nostr app's key or backup settings (an nsec1… string), or create a new key pair in a Nostr app for publishing.".into(),
                "Choose the relays to publish to: the relays your Nostr app lists for your account, so your followers read the notes there.".into(),
                "Enter the private key and the relay addresses (one per line) in Sendcast. Sendcast checks that the key is valid and that at least one relay answers.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/nostr.provider.ts (read at b4b7d80, 2026-12-06)".into(),
                "siar rust/src/providers/decentral.rs, Nostr part (read at b77f938, 2026-12-06)".into(),
            ],
            hosts: vec![ENTERED_ADDRESS.into()],
        }
    }

    async fn connect_credentials(
        &self,
        _http: &reqwest::Client,
        fields: &Value,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let text = |k: &str| fields.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
        let key = text("private_key");
        if key.is_empty() {
            return Err(ConnectorError::invalid("Enter your Nostr private key"));
        }
        let key = parse_key(&key)?;
        let relays = parse_relays(&text("relays"))?;
        let pubkey = public_hex(&key);
        let profile = self.reach(&relays, &pubkey).await?;
        let npub = bech32_encode("npub", &key.verifying_key().to_bytes());
        let meta: Value = profile.and_then(|p| serde_json::from_str(&p.content).ok()).unwrap_or_default();
        let field = |k: &str| meta[k].as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from);
        let short: String = npub.chars().take(16).collect();
        let name =
            field("display_name").or(field("displayName")).or(field("name")).unwrap_or(format!("{short}…"));
        Ok(vec![NewAccount {
            external_id: pubkey,
            name,
            handle: Some(npub),
            picture: field("picture"),
            secret: json!({"private_key": hex::encode(key.to_bytes()), "relays": relays}),
            expires_in: None,
            has_refresh: false,
            settings: json!({}),
        }])
    }

    async fn check(
        &self,
        _http: &reqwest::Client,
        account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        let (key, relays) = Secret::from_value(secret)?;
        let pubkey = public_hex(&key);
        if pubkey != account.external_id {
            return Err(ConnectorError::credentials("the stored key belongs to another Nostr account"));
        }
        self.reach(&relays, &pubkey).await.map(|_| ())
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let mut problems = vec![];
        let links: Vec<String> = serde_json::from_value(content.options["links"].clone()).unwrap_or_default();
        if links.len() > MAX_LINKS {
            problems.push(
                Problem::new(
                    "too_many_links",
                    format!("A note takes at most {MAX_LINKS} links; this target has {}", links.len()),
                )
                .at("options.links"),
            );
        }
        for (i, l) in links.iter().enumerate() {
            let ok = reqwest::Url::parse(l).is_ok_and(|u| matches!(u.scheme(), "http" | "https"));
            if !ok {
                problems.push(
                    Problem::new("invalid_link", format!("{l} is not a web address"))
                        .at(format!("options.links[{i}]")),
                );
            }
        }
        problems
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let (key, relays) = Secret::from_value(&cx.secret)?;
        let pubkey = public_hex(&key);
        let links: Vec<String> =
            serde_json::from_value(cx.content.options["links"].clone()).unwrap_or_default();
        let mut p = Progress::load(&cx.progress);
        let total = cx.content.parts.len();
        if total == 0 {
            return Err(ConnectorError::invalid("the target has no parts"));
        }
        for i in 0..total {
            if i == p.parts.len() {
                let text = &cx.content.parts[i].text;
                let (content, note_links) = if i == 0 && !links.is_empty() {
                    (format!("{}\n\n{}", text.trim_end(), links.join("\n")), links.as_slice())
                } else {
                    (text.clone(), &[][..])
                };
                let tags = self.tags(&p, i, text, &pubkey, note_links);
                let event = Event::sign(&key, chrono::Utc::now().timestamp(), 1, tags, content);
                p.parts.push(Sent { event, accepted: vec![], refused: BTreeMap::new() });
                // Saved before the first send: a retry sends this same event, never a new one.
                cx.save_progress(p.value())?;
            }
            let already = !p.parts[i].accepted.is_empty();
            let pending: Vec<String> =
                relays.iter().filter(|r| !p.parts[i].accepted.contains(r)).cloned().collect();
            if pending.is_empty() {
                continue;
            }
            let wait = self.send(&mut p.parts[i], &pending).await;
            cx.save_progress(p.value())?;
            if already || !p.parts[i].accepted.is_empty() {
                continue;
            }
            let why: Vec<String> =
                p.parts[i].refused.iter().map(|(r, m)| format!("{}: {m}", short_relay(r))).collect();
            let mut message = format!("No relay accepted the note: {}", why.join("; "));
            if total > 1 {
                message = format!("part {} of {total}: {message}", i + 1);
            }
            let mut e = ConnectorError::temporary(message).hint(format!(
                "Check the relays' answers, or add relays that accept your notes. Setup guide: {}",
                guide_url(GUIDE)
            ));
            e.retry_after = wait.map(|ms| ms.div_ceil(1000));
            return Err(e);
        }
        let root = &p.parts[0].event.id;
        Ok(Outcome::Published { id: root.clone(), url: Some(note_url(root)) })
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        Progress::load(progress).parts.is_empty()
    }

    fn published_partly(&self, progress: &Value) -> bool {
        Progress::load(progress).parts.iter().any(|s| !s.accepted.is_empty())
    }
}

#[cfg(test)]
mod tests;
