//! Farcaster through Neynar: the person enters a Neynar API key and the UUID of a signer they
//! approved for their Farcaster account. Casts and hand-written threads go through
//! `POST /v2/farcaster/cast`, with up to 2 embedded links and an optional channel. Text is
//! counted in bytes, as the protocol counts it (`count`). Guide: `docs/connectors/farcaster.md`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::*;
use crate::error::Problem;

const NAME: &str = "Farcaster";
pub const API: &str = "https://api.neynar.com";
const GUIDE: &str = "docs/connectors/farcaster.md";
/// A cast's text: 320 bytes; a long cast (Farcaster Pro): 1024 bytes.
pub const MAX_BYTES: usize = 320;
pub const LONG_MAX_BYTES: usize = 1024;
/// "A cast can have up to 2 embeds which can each be up to 256 bytes long."
const MAX_EMBEDS: usize = 2;
const EMBED_MAX_BYTES: usize = 256;

/// Options of a Farcaster target.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FarcasterOptions {
    /// Links shown as embeds under the first cast: pages, images or videos hosted elsewhere (at
    /// most 2, each up to 256 bytes).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub embeds: Vec<String>,
    /// The id of the channel to cast in, such as `farcaster` or `dev` (as in
    /// farcaster.xyz/~/channel/dev). Leave empty to cast to your own feed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
}

/// What is sealed for an account.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Secret {
    api_key: String,
    signer_uuid: String,
}

impl Secret {
    fn from_value(v: &Value) -> Result<Secret, ConnectorError> {
        serde_json::from_value(v.clone()).map_err(|_| {
            ConnectorError::credentials(
                "the stored Neynar key or signer is missing; connect the account again",
            )
        })
    }
}

/// Saved after each published cast.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// Published casts, in order. A retry continues after the last one.
    #[serde(default)]
    parts: Vec<Cast>,
    /// The index of the cast being sent: if the answer is lost, a restart must not post again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    posting: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Cast {
    hash: String,
    url: String,
}

impl Progress {
    fn load(v: &Value) -> Progress {
        serde_json::from_value(v.clone()).unwrap_or_default()
    }
    fn value(&self) -> Value {
        serde_json::to_value(self).unwrap_or_default()
    }
}

pub struct Farcaster {
    api: String,
}

impl Default for Farcaster {
    fn default() -> Self {
        Farcaster::new(API)
    }
}

impl Farcaster {
    /// A connector talking to a stand-in instead of Neynar (tests).
    pub fn new(api: &str) -> Farcaster {
        Farcaster { api: api.trim_end_matches('/').into() }
    }

    fn url(&self, path: &str) -> String {
        format!("{}/v2/farcaster/{path}", self.api)
    }

    /// Look up the signer and require it to be approved.
    async fn approved_signer(&self, http: &reqwest::Client, s: &Secret) -> Result<Value, ConnectorError> {
        let signer = send(
            http.get(self.url("signer"))
                .query(&[("signer_uuid", s.signer_uuid.as_str())])
                .header("x-api-key", &s.api_key),
            false,
        )
        .await?;
        let status = signer["status"].as_str().unwrap_or("unknown");
        if status != "approved" {
            let link = signer["signer_approval_url"]
                .as_str()
                .map(|u| format!("Open {u} on the phone where the Farcaster app is signed in to your account, approve it there, then connect again."))
                .unwrap_or_else(|| "Open the signer's approval link in the Farcaster app and approve it, then connect again.".into());
            return Err(ConnectorError::credentials(format!(
                "Neynar reports that the signer is not approved (status: {status})"
            ))
            .hint(format!("{link} Setup guide: {}", guide_url(GUIDE))));
        }
        Ok(signer)
    }
}

fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("Neynar's answer had no {what}"))
}

/// The cast's address on farcaster.xyz: the author and the start of the hash.
pub fn cast_url(username: &str, hash: &str) -> String {
    let short: String = hash.chars().take(10).collect();
    format!("https://farcaster.xyz/{username}/{short}")
}

/// Neynar's idempotency key for one cast of one target: the same on every retry.
fn idem(target: &str, index: usize) -> String {
    hex::encode(Sha256::digest(format!("sendcast:{target}:{index}").as_bytes()))[..16].to_string()
}

fn is_long(account: &AccountView) -> bool {
    let v = &account.settings["long_casts"];
    v.as_bool().unwrap_or(v.as_str() == Some("true"))
}

/// Send a request to Neynar. Its errors carry `message` (and sometimes `code`); refusals that name
/// the signer or the key are credentials errors. With `writes`, a lost answer is `Unknown`.
async fn send(req: reqwest::RequestBuilder, writes: bool) -> Result<Value, ConnectorError> {
    let resp = match req.send().await {
        Ok(r) => r,
        Err(e) if writes && !e.is_connect() && !e.is_builder() => {
            return Err(ConnectorError::unknown(format!(
                "Neynar: the answer was lost ({}); the cast may have been published",
                crate::connectors::errors::plain(&e)
            )));
        }
        Err(e) => return Err(ConnectorError::from_reqwest(NAME, &e)),
    };
    let status = resp.status().as_u16();
    let header = |k: &str| {
        resp.headers().get(k).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok())
    };
    let retry_after = header("retry-after");
    let text = crate::connectors::errors::read_text(resp)
        .await
        .map_err(|e| ConnectorError::from_reqwest(NAME, &e))?;
    if !(200..300).contains(&status) {
        let body: Value = serde_json::from_str(&text).unwrap_or_default();
        let message = body["message"].as_str().unwrap_or("").to_lowercase();
        let mut e = ConnectorError::from_status("Neynar", status, &text, retry_after);
        if status == 403 || message.contains("api key") {
            e.class = ErrorClass::Credentials;
            e.hint = Some(format!(
                "Check the Neynar API key, and that your Neynar plan allows this request. Setup guide: {}",
                guide_url(GUIDE)
            ));
        } else if message.contains("signer")
            && (message.contains("approv")
                || message.contains("revoked")
                || message.contains("not found")
                || message.contains("invalid"))
        {
            e.class = ErrorClass::Credentials;
            e.hint = Some(format!(
                "The signer is no longer approved for your account; create and approve a new one, then reconnect. Setup guide: {}",
                guide_url(GUIDE)
            ));
        }
        if writes && matches!(status, 502 | 504) {
            e.class = ErrorClass::Unknown;
        }
        return Err(e);
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).map_err(|_| ConnectorError::unknown("Neynar sent an answer that is not JSON"))
}

#[async_trait]
impl Connector for Farcaster {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "farcaster".into(),
            name: NAME.into(),
            summary: "Casts text, threads and links to your Farcaster account through Neynar, in your feed or a channel".into(),
            login: LoginKind::Credentials,
            login_fields: vec![
                Field::new("api_key", "Neynar API key", FieldKind::Secret, true, "From your app in the Neynar developer portal (dev.neynar.com)"),
                Field::new(
                    "signer_uuid",
                    "Signer UUID",
                    FieldKind::Text,
                    true,
                    "The signer created with this API key and approved in the Farcaster app",
                ),
            ],
            oauth: None,
            text: TextRules { max: MAX_BYTES, counting: Counting::Chars, required: true },
            media: MediaRules::none(),
            thread: Some(ThreadRules { max_parts: 25 }),
            processing_timeout_secs: 60,
            options_schema: options_schema::<FarcasterOptions>(),
            account_settings: vec![
                Field::new(
                    "long_casts",
                    "Long casts",
                    FieldKind::Bool,
                    false,
                    "The account may cast up to 1,024 bytes (Farcaster Pro) instead of 320",
                )
                .default(json!(false)),
            ],
            before_you_start: vec![
                "Sendcast reaches Farcaster through Neynar, and every cast spends Neynar credits (150 per cast when checked). Neynar's Free plan included write access when checked, but Neynar has closed plans to new customers before, so you may need a paid plan (Scale was $249 a month).".into(),
                "You need a Neynar signer approved by your Farcaster account. Creating one takes an app with its own Farcaster account (or Neynar's sign-in), and approving it may cost an onchain fee unless Neynar sponsors it from your credits.".into(),
                "Media files are not uploaded: a cast carries up to 2 links as embeds, so images and videos must already be online at a public address.".into(),
            ],
            setup_steps: vec![
                "Sign in to the Neynar developer portal (https://dev.neynar.com) with your Farcaster account, create an app and copy its API key.".into(),
                "With that API key, create a managed signer for your Farcaster account (POST /v2/farcaster/signer, then POST /v2/farcaster/signer/signed_key, as Neynar's managed signer guide shows) and note its signer UUID.".into(),
                "Open the signer's approval link (signer_approval_url) on the phone where the Farcaster app is signed in, and approve it.".into(),
                "Enter the API key and the signer UUID in Sendcast.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/farcaster.provider.ts (read at b4b7d80, 2026-12-05)".into(),
                "siar rust/src/providers/decentral.rs, Farcaster part (read at b77f938, 2026-12-05)".into(),
            ],
            hosts: vec!["api.neynar.com".into()],
        }
    }

    async fn connect_credentials(
        &self,
        http: &reqwest::Client,
        fields: &Value,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let text = |k: &str| fields.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
        let s = Secret { api_key: text("api_key"), signer_uuid: text("signer_uuid") };
        if s.api_key.is_empty() || s.signer_uuid.is_empty() {
            return Err(ConnectorError::invalid("Enter the Neynar API key and the signer UUID"));
        }
        let signer = self.approved_signer(http, &s).await?;
        let fid = signer["fid"].as_u64().ok_or_else(|| missing("account (fid) for the signer"))?;
        let users = send(
            http.get(self.url("user/bulk"))
                .query(&[("fids", fid.to_string())])
                .header("x-api-key", &s.api_key),
            false,
        )
        .await?;
        let u = &users["users"][0];
        let username = u["username"].as_str().map(String::from);
        let name = u["display_name"]
            .as_str()
            .filter(|n| !n.trim().is_empty())
            .map(String::from)
            .or(username.clone())
            .unwrap_or_else(|| format!("fid {fid}"));
        Ok(vec![NewAccount {
            external_id: fid.to_string(),
            name,
            handle: username,
            picture: u["pfp_url"].as_str().map(String::from),
            secret: serde_json::to_value(&s).unwrap_or_default(),
            expires_in: None,
            has_refresh: false,
            settings: json!({"long_casts": false}),
        }])
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        _account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        self.approved_signer(http, &Secret::from_value(secret)?).await.map(|_| ())
    }

    fn count(&self, text: &str, account: &AccountView) -> Count {
        Count { length: text.len(), limit: if is_long(account) { LONG_MAX_BYTES } else { MAX_BYTES } }
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let mut problems = vec![];
        let embeds: Vec<String> =
            serde_json::from_value(content.options["embeds"].clone()).unwrap_or_default();
        if embeds.len() > MAX_EMBEDS {
            problems.push(
                Problem::new(
                    "too_many_embeds",
                    format!("A cast takes at most {MAX_EMBEDS} embeds; this target has {}", embeds.len()),
                )
                .at("options.embeds"),
            );
        }
        for (i, e) in embeds.iter().enumerate() {
            let at = format!("options.embeds[{i}]");
            let ok = reqwest::Url::parse(e).is_ok_and(|u| matches!(u.scheme(), "http" | "https"));
            if !ok {
                problems
                    .push(Problem::new("invalid_embed", format!("{e} is not a web address")).at(at.clone()));
            }
            if e.len() > EMBED_MAX_BYTES {
                problems.push(
                    Problem::new(
                        "embed_too_long",
                        format!("An embed may be up to {EMBED_MAX_BYTES} bytes; this one has {}", e.len()),
                    )
                    .at(at),
                );
            }
        }
        if let Some(channel) = content.options["channel"].as_str() {
            let valid = !channel.is_empty()
                && channel.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            if !valid {
                problems.push(
                    Problem::new("invalid_channel", format!("{channel} is not a channel id"))
                        .at("options.channel")
                        .hint("Use the id from the channel's address, such as dev for farcaster.xyz/~/channel/dev."),
                );
            }
        }
        problems
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut p = Progress::load(&cx.progress);
        let s = Secret::from_value(&cx.secret)?;
        let fid: u64 = cx.account.external_id.parse().unwrap_or_default();
        let embeds: Vec<String> =
            serde_json::from_value(cx.content.options["embeds"].clone()).unwrap_or_default();
        let channel = cx.content.options["channel"].as_str().filter(|c| !c.is_empty()).map(String::from);
        let total = cx.content.parts.len();
        for i in p.parts.len()..total {
            let mut body = json!({
                "signer_uuid": s.signer_uuid,
                "text": cx.content.parts[i].text,
                "idem": idem(&cx.content.target_id, i),
            });
            match p.parts.last() {
                None => {
                    if !embeds.is_empty() {
                        body["embeds"] = json!(embeds.iter().map(|u| json!({"url": u})).collect::<Vec<_>>());
                    }
                    if let Some(c) = &channel {
                        body["channel_id"] = json!(c);
                    }
                }
                Some(prev) => {
                    body["parent"] = json!(prev.hash);
                    if fid > 0 {
                        body["parent_author_fid"] = json!(fid);
                    }
                }
            }
            p.posting = Some(i);
            cx.save_progress(p.value())?;
            let answer =
                send(cx.http.post(self.url("cast")).header("x-api-key", &s.api_key).json(&body), true).await;
            let r = match answer {
                Ok(r) => r,
                Err(mut e) => {
                    // A lost answer keeps `posting`: the cast may be public.
                    if e.class != ErrorClass::Unknown {
                        p.posting = None;
                        cx.save_progress(p.value())?;
                    }
                    if total > 1 {
                        e.message = format!("part {} of {total}: {}", i + 1, e.message);
                    }
                    return Err(e);
                }
            };
            let cast = &r["cast"];
            let hash = cast["hash"].as_str().ok_or_else(|| missing("cast hash"))?.to_string();
            let username = cast["author"]["username"]
                .as_str()
                .map(String::from)
                .or(cx.account.handle.clone())
                .unwrap_or_else(|| fid.to_string());
            p.parts.push(Cast { url: cast_url(&username, &hash), hash });
            p.posting = None;
            cx.save_progress(p.value())?;
        }
        let first = p.parts.first().ok_or_else(|| ConnectorError::invalid("the target has no parts"))?;
        Ok(Outcome::Published { id: first.hash.clone(), url: Some(first.url.clone()) })
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p = Progress::load(progress);
        p.posting.is_none() && p.parts.is_empty()
    }

    fn published_partly(&self, progress: &Value) -> bool {
        !Progress::load(progress).parts.is_empty()
    }
}

#[cfg(test)]
mod tests;
