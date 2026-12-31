//! Mastodon (task 3.2): a server address and an access token the person creates on their server,
//! statuses with media and alternative text, hand-written threads, visibility, content warning and
//! language. The server's own limits are read when connecting and kept in the account's settings,
//! so `count` and `validate` use that server's numbers. Guide: `docs/connectors/mastodon.md`.

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::*;
use crate::error::Problem;
use crate::media::MediaKind;

const NAME: &str = "Mastodon";
const GUIDE: &str = "docs/connectors/mastodon.md";
const MB: u64 = 1024 * 1024;
const READ_CHUNK: usize = 256 * 1024;
const SCOPES_HINT: &str = "Create an application under Preferences → Development with the scopes profile (or read:accounts), write:statuses and write:media, and copy its access token";

// Mastodon's defaults (`GET /api/v2/instance`, checked on 2026-12-05). A server's own values replace
// them in the account's settings.
const DEFAULT_MAX_CHARACTERS: u64 = 500;
const DEFAULT_MAX_MEDIA: u64 = 4;
const DEFAULT_URL_CHARS: u64 = 23;
const DEFAULT_IMAGE_BYTES: u64 = 16 * MB;
const DEFAULT_VIDEO_BYTES: u64 = 103_809_024; // 99 MB
const DEFAULT_DESCRIPTION_LIMIT: u64 = 1500;

/// Who sees a status.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Public,
    Unlisted,
    Private,
    Direct,
}

/// Options of a Mastodon target.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MastodonOptions {
    /// Who sees the status: public, unlisted, private (followers only) or direct (mentioned people
    /// only). When left out, the first part is public and later parts of a thread are unlisted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<Visibility>,
    /// A content warning: the status appears collapsed behind this text. It counts toward the
    /// server's character limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_warning: Option<String>,
    /// The language of the text, as an ISO 639 code such as `en` or `uk`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

/// Saved after each step: uploads, then each published part.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// Media id → its attachment on the server.
    #[serde(default)]
    media: BTreeMap<String, Upload>,
    /// Published parts, in order. A retry continues after the last one.
    #[serde(default)]
    parts: Vec<PublishedPart>,
    /// The part being posted: if the answer is lost, a restart must not post blindly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    posting: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Upload {
    id: String,
    /// The server finished processing the file (`url` is set).
    ready: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PublishedPart {
    id: String,
    url: String,
}

/// The server's limits, read at connect and kept in the account's settings.
#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    pub max_characters: u64,
    pub max_media_attachments: u64,
    pub characters_reserved_per_url: u64,
    pub image_size_limit: u64,
    pub video_size_limit: u64,
    pub description_limit: u64,
    pub supported_mime_types: Vec<String>,
}

impl Limits {
    /// Read from the account's settings; a missing or unreadable value is Mastodon's default.
    pub fn from_settings(s: &Value) -> Limits {
        let n = |k: &str, d: u64| number(&s[k]).filter(|v| *v > 0).unwrap_or(d);
        Limits {
            max_characters: n("max_characters", DEFAULT_MAX_CHARACTERS),
            max_media_attachments: n("max_media_attachments", DEFAULT_MAX_MEDIA),
            characters_reserved_per_url: n("characters_reserved_per_url", DEFAULT_URL_CHARS),
            image_size_limit: n("image_size_limit", DEFAULT_IMAGE_BYTES),
            video_size_limit: n("video_size_limit", DEFAULT_VIDEO_BYTES),
            description_limit: n("description_limit", DEFAULT_DESCRIPTION_LIMIT),
            supported_mime_types: strings(&s["supported_mime_types"]),
        }
    }

    /// Read from `GET /api/v2/instance`, or from the older `GET /api/v1/instance` (which some
    /// servers, Pleroma and Akkoma among them, answer with `max_toot_chars`).
    pub fn from_instance(i: &Value) -> Limits {
        let c = &i["configuration"];
        let st = &c["statuses"];
        let ma = &c["media_attachments"];
        let n = |v: &Value| number(v).filter(|v| *v > 0);
        Limits {
            max_characters: n(&st["max_characters"])
                .or_else(|| n(&i["max_toot_chars"]))
                .unwrap_or(DEFAULT_MAX_CHARACTERS),
            max_media_attachments: n(&st["max_media_attachments"]).unwrap_or(DEFAULT_MAX_MEDIA),
            characters_reserved_per_url: n(&st["characters_reserved_per_url"]).unwrap_or(DEFAULT_URL_CHARS),
            image_size_limit: n(&ma["image_size_limit"]).unwrap_or(DEFAULT_IMAGE_BYTES),
            video_size_limit: n(&ma["video_size_limit"]).unwrap_or(DEFAULT_VIDEO_BYTES),
            description_limit: n(&ma["description_limit"]).unwrap_or(DEFAULT_DESCRIPTION_LIMIT),
            supported_mime_types: strings(&ma["supported_mime_types"]),
        }
    }

    fn to_settings(&self) -> Value {
        json!({
            "max_characters": self.max_characters,
            "max_media_attachments": self.max_media_attachments,
            "characters_reserved_per_url": self.characters_reserved_per_url,
            "image_size_limit": self.image_size_limit,
            "video_size_limit": self.video_size_limit,
            "description_limit": self.description_limit,
            "supported_mime_types": self.supported_mime_types,
        })
    }
}

fn number(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default()
}

/// Count text the way Mastodon does: every link counts as `url_chars` whatever its length, and a
/// mention of an account on another server counts only its `@username` part.
pub fn length(text: &str, url_chars: u64) -> usize {
    let mut total = text.chars().count();
    for word in text.split_whitespace() {
        let core = word.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '"', '\'']);
        let n = core.chars().count();
        let is_link = ["http://", "https://"].iter().any(|s| core.len() > s.len() && core.starts_with(s));
        if is_link {
            total = total - n + url_chars as usize;
        } else if let Some(rest) = core.strip_prefix('@')
            && let Some((user, domain)) = rest.split_once('@')
            && !user.is_empty()
            && domain.contains('.')
        {
            total -= domain.chars().count() + 1;
        }
    }
    total
}

/// `https://host[:port]` from what the person entered; only http and https are accepted.
pub fn normalise_address(raw: &str) -> Result<String, ConnectorError> {
    let raw = raw.trim().trim_end_matches('/');
    if raw.is_empty() {
        return Err(ConnectorError::invalid(
            "Enter your server's address, for example https://mastodon.social",
        ));
    }
    let with_scheme = if raw.contains("://") { raw.to_string() } else { format!("https://{raw}") };
    let url = reqwest::Url::parse(&with_scheme)
        .map_err(|_| ConnectorError::invalid(format!("\"{raw}\" is not a server address")))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(ConnectorError::invalid(format!(
            "\"{raw}\" is not an http or https address; enter your server's address, for example https://mastodon.social"
        )));
    }
    crate::connectors::check_server(&url, PlainHttp::ThisMachine)?;
    Ok(url.origin().ascii_serialization())
}

fn host_of(base: &str) -> String {
    reqwest::Url::parse(base)
        .ok()
        .map(|u| match (u.host_str(), u.port()) {
            (Some(h), Some(p)) => format!("{h}:{p}"),
            (Some(h), None) => h.to_string(),
            _ => base.to_string(),
        })
        .unwrap_or_else(|| base.to_string())
}

/// An answer from the server: the status code and the JSON body (or `Null`).
struct Answer {
    status: u16,
    body: Value,
}

/// Send a request. Every answer outside 2xx becomes a classified error carrying the server's own
/// message. `may_arrive`: a failure after the request may have reached the server is `Unknown`.
async fn send(req: reqwest::RequestBuilder, may_arrive: bool) -> Result<Answer, ConnectorError> {
    let resp = req.send().await.map_err(|e| {
        let mut err = ConnectorError::from_reqwest(NAME, &e);
        if may_arrive && !e.is_connect() {
            err.class = ErrorClass::Unknown;
            err.message = format!("{}; the status may or may not have been published", err.message);
        }
        err
    })?;
    let status = resp.status().as_u16();
    let retry_after = retry_after(resp.headers());
    let text = crate::connectors::errors::read_text(resp).await.map_err(|e| {
        let mut err = ConnectorError::from_reqwest(NAME, &e);
        if may_arrive {
            err.class = ErrorClass::Unknown;
        }
        err
    })?;
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        let said = errors::said(body["error"].as_str());
        return Err(classify(ConnectorError::from_status(NAME, status, &said, retry_after), status, &said));
    }
    if body.is_null() && !text.trim().is_empty() {
        return Err(ConnectorError::unknown(format!("{NAME} sent an answer that is not JSON")));
    }
    Ok(Answer { status, body })
}

/// Seconds to wait: `Retry-After`, or Mastodon's `X-RateLimit-Reset` time.
fn retry_after(h: &reqwest::header::HeaderMap) -> Option<u64> {
    let get = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).map(str::trim);
    if let Some(s) = get("retry-after").and_then(|v| v.parse::<u64>().ok()) {
        return Some(s);
    }
    let reset = get("x-ratelimit-reset")?;
    let at = chrono::DateTime::parse_from_rfc3339(reset).ok()?;
    Some((at.timestamp() - chrono::Utc::now().timestamp()).clamp(1, 900) as u64)
}

/// Refusals that mean the token cannot be used, whatever the status code.
fn classify(mut e: ConnectorError, status: u16, said: &str) -> ConnectorError {
    let s = said.to_lowercase();
    if s.contains("login is currently disabled")
        || s.contains("requires an authenticated user")
        || s.contains("outside the authorized scopes")
        || s.contains("access token is invalid")
        || s.contains("access token was revoked")
    {
        e.class = ErrorClass::Credentials;
        e.hint = Some(format!("{SCOPES_HINT}, then reconnect the account. Guide: {GUIDE}"));
    } else if status == 422 && s.contains("not finished processing") {
        // The status was refused because a file is still processing: nothing was published.
        e.class = ErrorClass::Temporary;
    }
    e
}

fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("{NAME}'s answer had no {what}"))
}

fn id_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

#[derive(Default)]
pub struct Mastodon;

impl Mastodon {
    fn base(secret: &Value) -> Result<String, ConnectorError> {
        let base = secret["server"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ConnectorError::credentials("no server address is stored for this account"))?;
        crate::connectors::check_stored_server(NAME, base, PlainHttp::ThisMachine)?;
        Ok(base.to_string())
    }

    async fn me(&self, http: &reqwest::Client, base: &str, token: &str) -> Result<Value, ConnectorError> {
        send(http.get(format!("{base}/api/v1/accounts/verify_credentials")).bearer_auth(token), false)
            .await
            .map(|a| a.body)
    }

    /// The server's limits: `/api/v2/instance` (Mastodon 4.0 and later), else `/api/v1/instance`.
    async fn limits(
        &self,
        http: &reqwest::Client,
        base: &str,
        token: &str,
    ) -> Result<Limits, ConnectorError> {
        match send(http.get(format!("{base}/api/v2/instance")), false).await {
            Ok(a) => Ok(Limits::from_instance(&a.body)),
            Err(e) if e.class == ErrorClass::Invalid => {
                // An older server: the v1 answer needs a token on servers in limited federation mode.
                let a = send(http.get(format!("{base}/api/v1/instance")).bearer_auth(token), false).await?;
                Ok(Limits::from_instance(&a.body))
            }
            Err(e) => Err(e),
        }
    }

    async fn upload(
        &self,
        cx: &mut PublishCx,
        progress: &mut Progress,
        f: &MediaFile,
    ) -> Result<(), ConnectorError> {
        let base = Self::base(&cx.secret)?;
        let auth = cx.bearer()?;
        let reader = f.reader(READ_CHUNK).await?;
        let file = reqwest::multipart::Part::stream_with_length(
            reqwest::Body::wrap_stream(reader.into_stream()),
            f.size,
        )
        .file_name(f.name.clone())
        .mime_str(&f.mime)
        .map_err(|e| ConnectorError::unknown(e.to_string()))?;
        let mut form = reqwest::multipart::Form::new().part("file", file);
        if let Some(alt) = f.alt.as_ref().filter(|a| !a.trim().is_empty()) {
            form = form.text("description", alt.clone());
        }
        let a = send(
            cx.http.post(format!("{base}/api/v2/media")).header("authorization", &auth).multipart(form),
            false,
        )
        .await?;
        let id = id_of(&a.body["id"]).ok_or_else(|| missing("media id"))?;
        // 200 with a `url`: ready. 202 (video, GIF, audio), `url` null: still processing.
        let ready = a.status != 202 && a.body["url"].is_string();
        progress.media.insert(f.id.clone(), Upload { id, ready });
        cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())
    }

    /// Post every part not posted yet, each as a reply to the previous one.
    async fn post_parts(
        &self,
        cx: &mut PublishCx,
        progress: &mut Progress,
    ) -> Result<Outcome, ConnectorError> {
        let base = Self::base(&cx.secret)?;
        let auth = cx.bearer()?;
        let opts = &cx.content.options;
        let visibility = opts["visibility"].as_str().map(String::from);
        let warning =
            opts["content_warning"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from);
        let language = opts["language"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from);
        let parts = cx.content.parts.clone();
        let total = parts.len();
        for (i, part) in parts.iter().enumerate().skip(progress.parts.len()) {
            let ids: Vec<&str> =
                part.media.iter().filter_map(|m| progress.media.get(&m.id)).map(|u| u.id.as_str()).collect();
            let vis = visibility.clone().unwrap_or_else(|| if i == 0 { "public" } else { "unlisted" }.into());
            let mut body = json!({"status": part.text, "visibility": vis});
            if !ids.is_empty() {
                body["media_ids"] = json!(ids);
            }
            if let Some(prev) = progress.parts.last() {
                body["in_reply_to_id"] = json!(prev.id);
            }
            if let Some(w) = &warning {
                body["spoiler_text"] = json!(w);
            }
            if let Some(l) = &language {
                body["language"] = json!(l);
            }
            progress.posting = Some(i);
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
            let answer = send(
                cx.http
                    .post(format!("{base}/api/v1/statuses"))
                    .header("authorization", &auth)
                    .header("idempotency-key", idempotency_key(&cx.content.target_id, i, &part.text))
                    .json(&body),
                true,
            )
            .await;
            let a = match answer {
                Ok(a) => a,
                Err(mut e) => {
                    if e.class != ErrorClass::Unknown {
                        // Refused, so this part is not public: a retry may post it.
                        progress.posting = None;
                        cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
                    }
                    if total > 1 {
                        e.message = format!("part {} of {total}: {}", i + 1, e.message);
                    }
                    return Err(e);
                }
            };
            let id = id_of(&a.body["id"]).ok_or_else(|| missing("status id"))?;
            let url = a.body["url"].as_str().map(String::from).unwrap_or_else(|| {
                let user = cx.account.handle.as_deref().and_then(|h| h.split('@').next()).unwrap_or("");
                format!("{base}/@{user}/{id}")
            });
            progress.parts.push(PublishedPart { id, url });
            progress.posting = None;
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        }
        let first =
            progress.parts.first().ok_or_else(|| ConnectorError::invalid("the target has no parts"))?;
        Ok(Outcome::Published { id: first.id.clone(), url: Some(first.url.clone()) })
    }
}

/// The same part of the same target with the same text gets the same key, so a repeat within an
/// hour returns the status already created instead of a second one.
fn idempotency_key(target: &str, part: usize, text: &str) -> String {
    let h = Sha256::digest(format!("{target}\n{part}\n{text}").as_bytes());
    format!("sendcast-{}", &hex::encode(h)[..32])
}

#[async_trait]
impl Connector for Mastodon {
    fn descriptor(&self) -> Descriptor {
        let n = |name: &str, label: &str, help: &str| Field::new(name, label, FieldKind::Number, false, help);
        Descriptor {
            id: "mastodon".into(),
            name: NAME.into(),
            summary: "Posts statuses, threads, images and video to your account on any Mastodon server".into(),
            login: LoginKind::Credentials,
            login_fields: vec![
                Field::new("server", "Server address", FieldKind::Url, true, "Your server, for example https://mastodon.social"),
                Field::new(
                    "access_token",
                    "Access token",
                    FieldKind::Secret,
                    true,
                    "Preferences → Development → New application, scopes profile, write:statuses and write:media; copy \"Your access token\"",
                ),
            ],
            oauth: None,
            text: TextRules { max: DEFAULT_MAX_CHARACTERS as usize, counting: Counting::Chars, required: false },
            media: MediaRules {
                kinds: vec![MediaKind::Image, MediaKind::Video],
                max_images: DEFAULT_MAX_MEDIA as usize,
                max_videos: 1,
                mix: false,
                max_image_bytes: DEFAULT_IMAGE_BYTES,
                max_video_bytes: DEFAULT_VIDEO_BYTES,
                max_video_secs: None,
                image_types: vec![
                    "image/jpeg".into(),
                    "image/png".into(),
                    "image/gif".into(),
                    "image/webp".into(),
                    "image/avif".into(),
                    "image/heic".into(),
                ],
                video_types: vec!["video/mp4".into(), "video/quicktime".into(), "video/webm".into()],
                max_documents: 0,
                max_document_bytes: 0,
                documents_mix: false,
                public_links: vec![],
            },
            thread: Some(ThreadRules { max_parts: 25 }),
            processing_timeout_secs: 15 * 60,
            options_schema: options_schema::<MastodonOptions>(),
            account_settings: vec![
                n("max_characters", "Characters per status", "Read from the server when connecting."),
                n("max_media_attachments", "Files per status", "Read from the server when connecting."),
                n("characters_reserved_per_url", "Characters a link counts as", "Read from the server when connecting."),
                n("image_size_limit", "Largest image (bytes)", "Read from the server when connecting."),
                n("video_size_limit", "Largest video (bytes)", "Read from the server when connecting."),
                n("description_limit", "Longest alternative text", "Read from the server when connecting."),
            ],
            before_you_start: vec![
                "Nothing on Mastodon's side limits this connector: no review and no paid plan. Each server sets its own limits (characters, files and sizes), which Sendcast reads when you connect.".into(),
            ],
            setup_steps: vec![
                "Sign in to your Mastodon server on the web and open Preferences → Development → New application.".into(),
                "Name it (for example Sendcast) and tick only the scopes profile (on servers older than 4.3, read:accounts), write:statuses and write:media. Leave the redirect address as it is and submit.".into(),
                "Open the new application, copy \"Your access token\", and enter it in Sendcast with your server's address (for example https://mastodon.social).".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/mastodon.provider.ts (read at b4b7d80, 2026-12-05)".into(),
                "Postiz libraries/nestjs-libraries/src/integrations/social/mastodon.custom.provider.ts (read at b4b7d80, 2026-12-05)".into(),
                "siar rust/src/providers/mastodon.rs (read at b77f938, 2026-12-05)".into(),
                "siar rust/src/meta/platforms.json, the mastodon entry (read at b77f938, 2026-12-05)".into(),
            ],
            hosts: vec![ENTERED_ADDRESS.into()],
        }
    }

    async fn connect_credentials(
        &self,
        http: &reqwest::Client,
        fields: &Value,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let base = normalise_address(fields["server"].as_str().unwrap_or_default())?;
        let token = fields["access_token"].as_str().unwrap_or_default().trim().to_string();
        if token.is_empty() {
            return Err(ConnectorError::invalid("Enter the access token").hint(SCOPES_HINT));
        }
        let me = self.me(http, &base, &token).await.map_err(|mut e| {
            if e.class == ErrorClass::Credentials && e.hint.is_none() {
                e.hint = Some(format!("{SCOPES_HINT}. Guide: {GUIDE}"));
            }
            e
        })?;
        let id = id_of(&me["id"]).ok_or_else(|| missing("account id"))?;
        let username = me["username"].as_str().unwrap_or_default().to_string();
        let limits = self.limits(http, &base, &token).await?;
        let host = host_of(&base);
        Ok(vec![NewAccount {
            external_id: format!("{host}:{id}"),
            name: me["display_name"].as_str().filter(|s| !s.is_empty()).unwrap_or(&username).to_string(),
            handle: Some(format!("{username}@{host}")),
            picture: me["avatar"].as_str().map(String::from),
            secret: json!({"server": base, "access_token": token}),
            expires_in: None,
            has_refresh: false,
            settings: limits.to_settings(),
        }])
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        _account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        let base = Self::base(secret)?;
        self.me(http, &base, secret["access_token"].as_str().unwrap_or_default()).await.map(|_| ())
    }

    fn validate_settings(&self, settings: &Value) -> Vec<Problem> {
        let mut p = vec![];
        for k in [
            "max_characters",
            "max_media_attachments",
            "characters_reserved_per_url",
            "image_size_limit",
            "video_size_limit",
            "description_limit",
        ] {
            let v = &settings[k];
            if !v.is_null() && number(v).is_none_or(|n| n == 0) {
                p.push(Problem::new("bad_setting", format!("{k} must be a whole number above 0")).at(k));
            }
        }
        p
    }

    fn count(&self, text: &str, account: &AccountView) -> Count {
        let l = Limits::from_settings(&account.settings);
        Count { length: length(text, l.characters_reserved_per_url), limit: l.max_characters as usize }
    }

    async fn validate(&self, cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let l = Limits::from_settings(&cx.account.settings);
        let mut problems = vec![];
        let warning = content.options["content_warning"].as_str().unwrap_or_default();
        let warning_len = length(warning, l.characters_reserved_per_url);
        if let Some(lang) = content.options["language"].as_str() {
            let ok = (2..=3).contains(&lang.len()) && lang.bytes().all(|b| b.is_ascii_lowercase());
            if !ok {
                problems.push(
                    Problem::new("bad_option", format!("'{lang}' is not an ISO 639 language code"))
                        .at("options.language")
                        .hint("Use a two-letter code such as en, de or uk."),
                );
            }
        }
        for (i, part) in content.parts.iter().enumerate() {
            let at = |f: &str| format!("parts[{i}]{f}");
            let n = length(&part.text, l.characters_reserved_per_url);
            if warning_len > 0 && n + warning_len > l.max_characters as usize {
                problems.push(
                    Problem::new(
                        "text_too_long",
                        format!(
                            "This server allows {} characters, counting the content warning; the text and the warning count {}",
                            l.max_characters,
                            n + warning_len
                        ),
                    )
                    .at(at(".text")),
                );
            }
            if part.media.len() as u64 > l.max_media_attachments {
                problems.push(
                    Problem::new(
                        "too_many_media",
                        format!(
                            "This server takes at most {} files per status; this has {}",
                            l.max_media_attachments,
                            part.media.len()
                        ),
                    )
                    .at(at(".media")),
                );
            }
            for (j, m) in part.media.iter().enumerate() {
                let here = at(&format!(".media[{j}]"));
                let max = if m.kind == MediaKind::Video { l.video_size_limit } else { l.image_size_limit };
                if m.size > max {
                    problems.push(
                        Problem::new(
                            "media_too_large",
                            format!(
                                "{} is {:.1} MB; this server takes up to {:.1} MB",
                                m.name,
                                m.size as f64 / MB as f64,
                                max as f64 / MB as f64
                            ),
                        )
                        .at(here.clone()),
                    );
                }
                if !l.supported_mime_types.is_empty() && !l.supported_mime_types.contains(&m.mime) {
                    problems.push(
                        Problem::new(
                            "media_type_not_supported",
                            format!("This server does not take {} files ({})", m.mime, m.name),
                        )
                        .at(here.clone()),
                    );
                }
                if m.alt.as_ref().is_some_and(|a| a.chars().count() as u64 > l.description_limit) {
                    problems.push(
                        Problem::new(
                            "alt_too_long",
                            format!(
                                "This server takes alternative text up to {} characters",
                                l.description_limit
                            ),
                        )
                        .at(format!("{here}.alt")),
                    );
                }
            }
        }
        problems
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        let files: Vec<MediaFile> = cx.content.parts.iter().flat_map(|p| p.media.clone()).collect();
        for f in &files {
            if !progress.media.contains_key(&f.id) {
                self.upload(cx, &mut progress, f).await?;
            }
        }
        if progress.media.values().any(|u| !u.ready) {
            cx.mark_processing()?;
            return Ok(Outcome::Processing { poll_after_secs: 5 });
        }
        self.post_parts(cx, &mut progress).await
    }

    async fn poll(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        let base = Self::base(&cx.secret)?;
        let auth = cx.bearer()?;
        let waiting: Vec<(String, String)> =
            progress.media.iter().filter(|(_, u)| !u.ready).map(|(k, u)| (k.clone(), u.id.clone())).collect();
        for (key, id) in waiting {
            let answer =
                send(cx.http.get(format!("{base}/api/v1/media/{id}")).header("authorization", &auth), false)
                    .await;
            match answer {
                // 206: still processing.
                Ok(a) if a.status == 206 => {}
                Ok(_) => {
                    if let Some(u) = progress.media.get_mut(&key) {
                        u.ready = true;
                    }
                }
                Err(mut e) if e.class == ErrorClass::Invalid => {
                    // 404 (gone) or 422 (could not be processed): nothing is public; a retry uploads
                    // the file again.
                    progress.media.remove(&key);
                    cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                    e.message = format!("{NAME} could not process the file: {}", e.message);
                    return Err(e);
                }
                Err(e) => return Err(e),
            }
        }
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        if progress.media.values().any(|u| !u.ready) {
            return Ok(Outcome::Processing { poll_after_secs: 5 });
        }
        self.post_parts(cx, &mut progress).await
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        p.posting.is_none() && p.parts.is_empty()
    }

    fn published_partly(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.parts.is_empty()
    }
}

#[cfg(test)]
mod tests;
