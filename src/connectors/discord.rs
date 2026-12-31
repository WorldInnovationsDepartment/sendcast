//! Discord (design decision 6): a channel webhook the person creates, checked with "Get Webhook
//! with Token" before saving and stored as a secret. Each post is one "Execute Webhook" request
//! with `wait=true`: JSON for text, multipart (`payload_json` and `files[n]`) with attachments.
//! A forum channel's webhook creates a thread named by the `thread_name` option.
//! Guide: `docs/connectors/discord.md`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::error::Problem;
use crate::media::MediaKind;

const NAME: &str = "Discord";
pub const API: &str = "https://discord.com/api/v10";
const GUIDE: &str = "docs/connectors/discord.md";
pub const TEXT_MAX: usize = 2000;
pub const FILES_MAX: usize = 10;
/// The default upload limit per file (20 MiB); servers with boosts may allow more.
const FILE_BYTES: u64 = 20 * 1024 * 1024;
/// The largest request when sending a message (25 MiB), files included.
const REQUEST_BYTES: u64 = 25 * 1024 * 1024;
const USERNAME_MAX: usize = 80;
const THREAD_NAME_MAX: usize = 100;
const DESCRIPTION_MAX: usize = 1024;
const READ_CHUNK: usize = 256 * 1024;
const NEW_WEBHOOK: &str = "The webhook was deleted or its address changed. Create a new webhook in the channel's settings (Integrations → Webhooks) and connect again.";
/// Hosts a webhook address may have.
const WEBHOOK_HOSTS: &[&str] = &["discord.com", "discordapp.com", "ptb.discord.com", "canary.discord.com"];

/// Options of a Discord target.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiscordOptions {
    /// The name the message shows instead of the webhook's own name (up to 80 characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// The title of the new thread, for a forum or media channel's webhook (up to 100
    /// characters). Required there; refused by Discord elsewhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_name: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// The message request was sent; if its answer is lost, the message may be in the channel.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    sending: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

pub struct Discord {
    api: String,
}

impl Default for Discord {
    fn default() -> Self {
        Discord::new(API)
    }
}

impl Discord {
    /// A connector talking to a stand-in instead of Discord (tests).
    pub fn new(api: &str) -> Discord {
        Discord { api: api.trim_end_matches('/').into() }
    }

    fn webhook(&self, id: &str, token: &str) -> String {
        format!("{}/webhooks/{id}/{token}", self.api)
    }
}

/// The webhook id and token from an address such as
/// `https://discord.com/api/webhooks/<id>/<token>` (with or without an API version).
pub fn parse_webhook(address: &str) -> Option<(String, String)> {
    let url = reqwest::Url::parse(address.trim()).ok()?;
    if url.scheme() != "https" || !WEBHOOK_HOSTS.contains(&url.host_str()?) {
        return None;
    }
    let segs: Vec<&str> = url.path_segments()?.filter(|s| !s.is_empty()).collect();
    let rest = match segs.as_slice() {
        ["api", v, rest @ ..] if v.starts_with('v') && v[1..].bytes().all(|b| b.is_ascii_digit()) => rest,
        ["api", rest @ ..] => rest,
        _ => return None,
    };
    match rest {
        ["webhooks", id, token] if id.bytes().all(|b| b.is_ascii_digit()) && !token.is_empty() => {
            Some((id.to_string(), token.to_string()))
        }
        _ => None,
    }
}

/// A network failure. The address holds the webhook token, so it is left out of the message.
fn net_error(e: reqwest::Error, sent: bool) -> ConnectorError {
    let e = e.without_url();
    let class = if sent && !e.is_connect() { ErrorClass::Unknown } else { ErrorClass::Temporary };
    let mut err = ConnectorError::new(class, format!("{NAME}: {e}"));
    if class == ErrorClass::Unknown {
        err.hint = Some("The message may already be in the channel. Check it before retrying.".into());
    }
    err
}

/// Send a request and classify Discord's answer (`code`, `message`, `retry_after`).
async fn send(req: reqwest::RequestBuilder, posts: bool) -> Result<Value, ConnectorError> {
    let resp = req.send().await.map_err(|e| net_error(e, posts))?;
    let status = resp.status().as_u16();
    let header_wait = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<f64>().ok());
    let text = crate::connectors::errors::read_text(resp).await.map_err(|e| net_error(e, posts))?;
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if (200..300).contains(&status) {
        return Ok(body);
    }
    let wait = body["retry_after"].as_f64().or(header_wait).map(|s| s.ceil().max(1.0) as u64);
    let mut e = ConnectorError::from_status(NAME, status, &text, wait);
    let code = body["code"].as_u64().unwrap_or(0);
    if let Some(m) = body["message"].as_str() {
        e.message = format!(
            "{NAME} answered {status}: {m}{}",
            if code > 0 { format!(" (code {code})") } else { String::new() }
        );
    }
    match (status, code) {
        (404, _) | (401, _) | (_, 10015) | (_, 50027) => {
            e.class = ErrorClass::Credentials;
            e.message = format!("{}; the account needs a new webhook", e.message);
            e.hint = Some(NEW_WEBHOOK.into());
        }
        (_, 220001) => {
            e.hint = Some(
                "This webhook posts to a forum channel: give the target a thread title (thread_name option)."
                    .into(),
            )
        }
        (_, 220003) => {
            e.hint = Some(
                "Only a forum or media channel's webhook can create a thread: remove the thread title."
                    .into(),
            )
        }
        _ => {}
    }
    Err(e)
}

fn options(content: &TargetContent) -> (Option<String>, Option<String>) {
    let s = |k: &str| content.options[k].as_str().map(str::trim).filter(|v| !v.is_empty()).map(String::from);
    (s("username"), s("thread_name"))
}

#[async_trait]
impl Connector for Discord {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "discord".into(),
            name: NAME.into(),
            summary: "Posts text, images and videos to a Discord channel through a channel webhook".into(),
            login: LoginKind::Credentials,
            login_fields: vec![Field::new(
                "webhook_url",
                "Webhook address",
                FieldKind::Secret,
                true,
                "From the channel's settings: Integrations → Webhooks → Copy Webhook URL",
            )],
            oauth: None,
            text: TextRules { max: TEXT_MAX, counting: Counting::Chars, required: false },
            media: MediaRules {
                kinds: vec![MediaKind::Image, MediaKind::Video, MediaKind::Document],
                max_images: FILES_MAX,
                max_videos: FILES_MAX,
                mix: true,
                max_image_bytes: FILE_BYTES,
                max_video_bytes: FILE_BYTES,
                max_video_secs: None,
                image_types: vec!["image/jpeg".into(), "image/png".into(), "image/gif".into(), "image/webp".into()],
                video_types: vec!["video/mp4".into(), "video/quicktime".into()],
                max_documents: FILES_MAX,
                max_document_bytes: FILE_BYTES,
                documents_mix: true,
                public_links: vec![],
            },
            thread: None,
            processing_timeout_secs: 60,
            options_schema: options_schema::<DiscordOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "You need the Manage Webhooks permission in the channel to create its webhook.".into(),
                "Anyone who has the webhook address can post to the channel; Sendcast stores it sealed, as a secret.".into(),
                "Each file may be up to 20 MiB unless the server's boost level allows more.".into(),
            ],
            setup_steps: vec![
                "In Discord, open the channel's settings (Edit Channel), then Integrations → Webhooks → New Webhook.".into(),
                "Give the webhook a name and picture; posts show them unless a target sets another display name.".into(),
                "Choose Copy Webhook URL and paste the address into Sendcast.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/discord.provider.ts (read at b4b7d80, 2026-12-05)".into(),
                "siar rust/src/providers/chat.rs (read at b77f938, 2026-12-05)".into(),
            ],
            hosts: vec!["discord.com".into()],
        }
    }

    async fn connect_credentials(
        &self,
        http: &reqwest::Client,
        fields: &Value,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let address = fields["webhook_url"].as_str().unwrap_or_default();
        let (id, token) = parse_webhook(address).ok_or_else(|| {
            ConnectorError::invalid("This is not a Discord webhook address")
                .hint("It looks like https://discord.com/api/webhooks/<number>/<token>. Copy it with Copy Webhook URL.")
        })?;
        let w = send(http.get(self.webhook(&id, &token)), false).await?;
        let channel = w["channel_id"].as_str().unwrap_or_default().to_string();
        let guild = w["guild_id"].as_str().unwrap_or_default().to_string();
        let name = w["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Discord webhook");
        Ok(vec![NewAccount {
            external_id: id.clone(),
            name: format!("{name} (channel {channel})"),
            handle: (!channel.is_empty()).then(|| channel.clone()),
            picture: w["avatar"].as_str().map(|a| format!("https://cdn.discordapp.com/avatars/{id}/{a}.png")),
            secret: json!({"webhook_id": id, "webhook_token": token, "channel_id": channel, "guild_id": guild}),
            expires_in: None,
            has_refresh: false,
            settings: json!({}),
        }])
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        _account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        let id = secret["webhook_id"].as_str().unwrap_or_default();
        let token = secret["webhook_token"].as_str().unwrap_or_default();
        send(http.get(self.webhook(id, token)), false).await.map(|_| ())
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let mut problems = vec![];
        let (username, thread_name) = options(content);
        if let Some(u) = username {
            let lower = u.to_lowercase();
            if u.chars().count() > USERNAME_MAX {
                problems.push(
                    Problem::new(
                        "username_too_long",
                        format!("Discord takes a display name of up to {USERNAME_MAX} characters"),
                    )
                    .at("options.username"),
                );
            }
            if lower.contains("discord") {
                problems.push(
                    Problem::new(
                        "username_not_allowed",
                        "Discord refuses display names containing \"discord\"",
                    )
                    .at("options.username"),
                );
            }
        }
        if thread_name.is_some_and(|t| t.chars().count() > THREAD_NAME_MAX) {
            problems.push(
                Problem::new(
                    "thread_name_too_long",
                    format!("Discord takes a thread title of up to {THREAD_NAME_MAX} characters"),
                )
                .at("options.thread_name"),
            );
        }
        for (i, part) in content.parts.iter().enumerate() {
            let total: u64 = part.media.iter().map(|m| m.size).sum();
            if total > REQUEST_BYTES {
                problems.push(
                    Problem::new(
                        "media_too_large",
                        format!(
                            "Discord takes at most 25 MiB in one message; these files add up to {:.1} MiB",
                            total as f64 / 1_048_576.0
                        ),
                    )
                    .at(format!("parts[{i}].media"))
                    .hint("Remove a file, or send it in another post."),
                );
            }
            if part.media.len() > FILES_MAX {
                problems.push(
                    Problem::new(
                        "too_many_media",
                        format!(
                            "A Discord message takes at most {FILES_MAX} attachments; this has {}",
                            part.media.len()
                        ),
                    )
                    .at(format!("parts[{i}].media")),
                );
            }
            for (j, m) in part.media.iter().enumerate() {
                if m.alt.as_ref().is_some_and(|a| a.chars().count() > DESCRIPTION_MAX) {
                    problems.push(
                        Problem::new(
                            "alt_too_long",
                            format!("Discord takes alternative text up to {DESCRIPTION_MAX} characters"),
                        )
                        .at(format!("parts[{i}].media[{j}].alt")),
                    );
                }
            }
        }
        problems
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let Some(id) = &progress.message_id {
            return Ok(Outcome::Published { id: id.clone(), url: progress.url.clone() });
        }
        let id = cx.secret["webhook_id"].as_str().unwrap_or_default().to_string();
        let token = cx.secret["webhook_token"].as_str().unwrap_or_default().to_string();
        if id.is_empty() || token.is_empty() {
            return Err(
                ConnectorError::credentials("no webhook is stored for this account").hint(NEW_WEBHOOK)
            );
        }
        let part = cx
            .content
            .parts
            .first()
            .cloned()
            .ok_or_else(|| ConnectorError::invalid("the target has no parts"))?;
        let (username, thread_name) = options(&cx.content);
        // Mentions in the text are shown but never notify anyone.
        let mut payload = json!({"content": part.text, "allowed_mentions": {"parse": []}});
        if let Some(u) = username {
            payload["username"] = json!(u);
        }
        if let Some(t) = thread_name {
            payload["thread_name"] = json!(t);
        }
        let address = format!("{}?wait=true", self.webhook(&id, &token));
        let req = if part.media.is_empty() {
            cx.http.post(&address).json(&payload)
        } else {
            let attachments: Vec<Value> = part
                .media
                .iter()
                .enumerate()
                .map(|(i, m)| {
                    let mut a = json!({"id": i, "filename": m.name});
                    if let Some(alt) = m.alt.as_ref().filter(|a| !a.trim().is_empty()) {
                        a["description"] = json!(alt);
                    }
                    a
                })
                .collect();
            payload["attachments"] = Value::Array(attachments);
            let mut form = reqwest::multipart::Form::new().text("payload_json", payload.to_string());
            for (i, m) in part.media.iter().enumerate() {
                let reader = m.reader(READ_CHUNK).await?;
                let file = reqwest::multipart::Part::stream_with_length(
                    reqwest::Body::wrap_stream(reader.into_stream()),
                    m.size,
                )
                .file_name(m.name.clone())
                .mime_str(&m.mime)
                .map_err(|e| ConnectorError::unknown(e.to_string()))?;
                form = form.part(format!("files[{i}]"), file);
            }
            cx.http.post(&address).multipart(form)
        };
        progress.sending = true;
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        let msg = match send(req, true).await {
            Ok(m) => m,
            Err(e) => {
                if e.class != ErrorClass::Unknown {
                    progress.sending = false;
                    cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                }
                return Err(e);
            }
        };
        let message_id = msg["id"].as_str().map(String::from).ok_or_else(|| {
            ConnectorError::unknown("Discord's answer had no message id; the message may be in the channel")
        })?;
        // In a forum, the message's channel is the new thread.
        let channel = msg["channel_id"].as_str().or(cx.secret["channel_id"].as_str()).unwrap_or_default();
        let guild = cx.secret["guild_id"].as_str().unwrap_or_default();
        let url = (!guild.is_empty() && !channel.is_empty())
            .then(|| format!("https://discord.com/channels/{guild}/{channel}/{message_id}"));
        progress = Progress { sending: false, message_id: Some(message_id.clone()), url: url.clone() };
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        Ok(Outcome::Published { id: message_id, url })
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.sending && p.message_id.is_none()
    }
}

#[cfg(test)]
mod tests;
