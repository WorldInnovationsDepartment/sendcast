//! Telegram (design decision 6): a bot token and a chat entered by the person, checked with
//! `getMe`, `getChat` and `getChatMember` before saving. Text goes out with `sendMessage`, one file
//! with `sendPhoto`, `sendVideo` or `sendDocument`, and two to ten files as one album with `sendMediaGroup`, the
//! text as the caption of the first item. Guide: `docs/connectors/telegram.md`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::error::Problem;
use crate::media::MediaKind;

const NAME: &str = "Telegram";
pub const API: &str = "https://api.telegram.org";
const GUIDE: &str = "docs/connectors/telegram.md";
/// Text of a message alone (`sendMessage`: 1-4096 characters after entities parsing).
pub const TEXT_MAX: usize = 4096;
/// Caption of a photo, video or album (0-1024 characters after entities parsing).
pub const CAPTION_MAX: usize = 1024;
/// Items of one album (`sendMediaGroup`: 2-10 items).
pub const ALBUM_MAX: usize = 10;
/// Photos uploaded through multipart (10 MB), other files (50 MB).
const PHOTO_BYTES: u64 = 10_000_000;
const FILE_BYTES: u64 = 50_000_000;
const READ_CHUNK: usize = 256 * 1024;
const ADD_BOT: &str =
    "Add the bot to the chat as an admin with the right to post messages, then connect again.";

/// Options of a Telegram target.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TelegramOptions {
    /// Send without a notification sound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub silent: Option<bool>,
}

/// Saved before and after the one step that changes the chat.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// The message request was sent; if its answer is lost, the message may be in the chat.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    sending: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

pub struct Telegram {
    api: String,
}

impl Default for Telegram {
    fn default() -> Self {
        Telegram::new(API)
    }
}

impl Telegram {
    /// A connector talking to a stand-in instead of Telegram (tests).
    pub fn new(api: &str) -> Telegram {
        Telegram { api: api.trim_end_matches('/').into() }
    }

    fn url(&self, token: &str, method: &str) -> String {
        format!("{}/bot{token}/{method}", self.api)
    }

    async fn call(
        &self,
        http: &reqwest::Client,
        token: &str,
        method: &str,
        body: Value,
    ) -> Result<Value, ConnectorError> {
        send(http.post(self.url(token, method)).json(&body), false).await
    }
}

/// The chat as Telegram's `chat_id` takes it: a numeric id, or `@name` from a name or a t.me link.
fn chat_id(entered: &str) -> String {
    let s = entered.trim();
    let s = s
        .strip_prefix("https://t.me/")
        .or_else(|| s.strip_prefix("http://t.me/"))
        .or_else(|| s.strip_prefix("t.me/"))
        .unwrap_or(s)
        .trim_end_matches('/');
    let numeric = s.strip_prefix('-').unwrap_or(s);
    let is_id = !numeric.is_empty() && numeric.bytes().all(|b| b.is_ascii_digit());
    if is_id || s.starts_with('@') { s.to_string() } else { format!("@{s}") }
}

/// Whether a chat member may post: an owner, a channel admin with the right to post messages, a
/// group admin or member, or a restricted member still allowed to send messages.
fn may_post(chat: &Value, member: &Value) -> bool {
    let channel = chat["type"].as_str() == Some("channel");
    match member["status"].as_str() {
        Some("creator") => true,
        Some("administrator") => !channel || member["can_post_messages"].as_bool() == Some(true),
        Some("member") => !channel && chat["permissions"]["can_send_messages"].as_bool() != Some(false),
        Some("restricted") => {
            !channel
                && member["is_member"].as_bool() == Some(true)
                && member["can_send_messages"].as_bool() == Some(true)
        }
        _ => false,
    }
}

/// The message's address: `t.me/<name>/<id>` in a public chat, `t.me/c/<id>/<id>` in a private
/// supergroup or channel (opens for its members), none otherwise.
fn message_url(username: Option<&str>, chat_id: &str, message_id: &str) -> Option<String> {
    match username.filter(|u| !u.is_empty()) {
        Some(u) => Some(format!("https://t.me/{u}/{message_id}")),
        None => chat_id.strip_prefix("-100").map(|rest| format!("https://t.me/c/{rest}/{message_id}")),
    }
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// A network failure. `sent`: the request may have reached Telegram, so its outcome is unknown.
/// The address holds the bot token, so it is left out of the message.
fn net_error(e: reqwest::Error, sent: bool) -> ConnectorError {
    let e = e.without_url();
    let class = if sent && !e.is_connect() { ErrorClass::Unknown } else { ErrorClass::Temporary };
    let mut err = ConnectorError::new(class, format!("{NAME}: {e}"));
    if class == ErrorClass::Unknown {
        err.hint = Some("The message may already be in the chat. Check the chat before retrying.".into());
    }
    err
}

/// Send a Bot API request and classify Telegram's answer (`ok`, `description`, `error_code`,
/// `parameters.retry_after`). `posts`: the request publishes, so a lost answer is `Unknown`.
async fn send(req: reqwest::RequestBuilder, posts: bool) -> Result<Value, ConnectorError> {
    let resp = req.send().await.map_err(|e| net_error(e, posts))?;
    let status = resp.status().as_u16();
    let text = crate::connectors::errors::read_text(resp).await.map_err(|e| net_error(e, posts))?;
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if (200..300).contains(&status) && body["ok"].as_bool() == Some(true) {
        return Ok(body["result"].clone());
    }
    let description =
        body["description"].as_str().map(String::from).unwrap_or_else(|| text.chars().take(400).collect());
    let retry_after = body["parameters"]["retry_after"].as_u64();
    let code = body["error_code"].as_u64().map(|c| c as u16).unwrap_or(status);
    let mut e = ConnectorError::from_status(NAME, code, &description, retry_after);
    e.message = format!("{NAME} answered {code}: {description}");
    let lower = description.to_lowercase();
    if code == 403 || lower.contains("chat not found") {
        // The bot was removed from the chat, blocked, or the chat is gone: the account needs fixing.
        e.class = ErrorClass::Credentials;
        e.hint = Some(ADD_BOT.into());
    } else if let Some(to) = body["parameters"]["migrate_to_chat_id"].as_i64() {
        e.class = ErrorClass::Credentials;
        e.hint =
            Some(format!("The group became a supergroup with the id {to}. Connect it again with that id."));
    } else if code == 401 || code == 404 {
        e.class = ErrorClass::Credentials;
        e.hint = Some(format!(
            "The bot token no longer works. Create a new one with @BotFather and connect again. Guide: {GUIDE}"
        ));
    }
    Err(e)
}

fn method_and_field(f: &MediaFile) -> (&'static str, &'static str) {
    match f.kind {
        MediaKind::Video => ("sendVideo", "video"),
        MediaKind::Document => ("sendDocument", "document"),
        _ => ("sendPhoto", "photo"),
    }
}

async fn file_part(f: &MediaFile) -> Result<reqwest::multipart::Part, ConnectorError> {
    let reader = f.reader(READ_CHUNK).await?;
    reqwest::multipart::Part::stream_with_length(reqwest::Body::wrap_stream(reader.into_stream()), f.size)
        .file_name(f.name.clone())
        .mime_str(&f.mime)
        .map_err(|e| ConnectorError::unknown(e.to_string()))
}

#[async_trait]
impl Connector for Telegram {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "telegram".into(),
            name: NAME.into(),
            summary: "Posts text, photos and videos to a Telegram channel or group through your own bot".into(),
            login: LoginKind::Credentials,
            login_fields: vec![
                Field::new("bot_token", "Bot token", FieldKind::Secret, true, "The token @BotFather gave you, like 123456:ABC-DEF…"),
                Field::new(
                    "chat",
                    "Chat",
                    FieldKind::Text,
                    true,
                    "A public channel or group as @name, or a private chat's numeric id such as -1001234567890",
                ),
            ],
            oauth: None,
            text: TextRules { max: TEXT_MAX, counting: Counting::Chars, required: false },
            media: MediaRules {
                kinds: vec![MediaKind::Image, MediaKind::Video, MediaKind::Document],
                max_images: ALBUM_MAX,
                max_videos: ALBUM_MAX,
                mix: true,
                max_image_bytes: PHOTO_BYTES,
                max_video_bytes: FILE_BYTES,
                max_video_secs: None,
                image_types: vec!["image/jpeg".into(), "image/png".into(), "image/webp".into()],
                video_types: vec!["video/mp4".into()],
                max_documents: 1,
                max_document_bytes: FILE_BYTES,
                documents_mix: false,
                public_links: vec![],
            },
            thread: None,
            processing_timeout_secs: 60,
            options_schema: options_schema::<TelegramOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "The bot must be an admin of the channel with the right to post messages (or a member of the group), or Sendcast refuses to connect.".into(),
                "Files are uploaded through the Bot API: photos up to 10 MB, videos up to 50 MB.".into(),
                "With photos or videos the text is a caption, which Telegram limits to 1,024 characters; text alone may have 4,096.".into(),
            ],
            setup_steps: vec![
                "In Telegram, open @BotFather, send /newbot, choose a name and a username, and copy the bot token it gives you.".into(),
                "Add the bot to your channel or group as an admin, with the right to post messages.".into(),
                "Enter the bot token and the chat (@name for a public chat, the numeric id for a private one) in Sendcast.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/telegram.provider.ts (read at b4b7d80, 2026-12-05)".into(),
                "siar rust/src/providers/chat.rs (read at b77f938, 2026-12-05)".into(),
            ],
            hosts: vec!["api.telegram.org".into()],
        }
    }

    async fn connect_credentials(
        &self,
        http: &reqwest::Client,
        fields: &Value,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let token = fields["bot_token"].as_str().unwrap_or_default().trim().to_string();
        let entered = fields["chat"].as_str().unwrap_or_default();
        if token.is_empty() || entered.trim().is_empty() {
            return Err(ConnectorError::invalid("Enter the bot token and the chat"));
        }
        let me = self.call(http, &token, "getMe", json!({})).await?;
        let bot_id = me["id"]
            .as_i64()
            .ok_or_else(|| ConnectorError::unknown("Telegram's getMe answer had no bot id"))?;
        let chat = self.call(http, &token, "getChat", json!({"chat_id": chat_id(entered)})).await.map_err(
            |mut e| {
                if e.hint.as_deref() == Some(ADD_BOT) {
                    e.class = ErrorClass::Invalid;
                }
                e
            },
        )?;
        let id = chat["id"]
            .as_i64()
            .ok_or_else(|| ConnectorError::unknown("Telegram's getChat answer had no chat id"))?;
        let member =
            self.call(http, &token, "getChatMember", json!({"chat_id": id, "user_id": bot_id})).await?;
        let title = chat["title"]
            .as_str()
            .map(String::from)
            .or_else(|| chat["username"].as_str().map(|u| format!("@{u}")))
            .unwrap_or_else(|| id.to_string());
        if !may_post(&chat, &member) {
            return Err(ConnectorError::invalid(format!(
                "The bot cannot post in {title} (its status there is {})",
                member["status"].as_str().unwrap_or("unknown")
            ))
            .hint(ADD_BOT));
        }
        Ok(vec![NewAccount {
            external_id: id.to_string(),
            name: title,
            handle: chat["username"].as_str().map(String::from),
            picture: None,
            secret: json!({"bot_token": token, "chat_id": id}),
            expires_in: None,
            has_refresh: false,
            settings: json!({}),
        }])
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        let token = secret["bot_token"].as_str().unwrap_or_default();
        let me = self.call(http, token, "getMe", json!({})).await?;
        let chat = self.call(http, token, "getChat", json!({"chat_id": secret["chat_id"]})).await?;
        let member = self
            .call(http, token, "getChatMember", json!({"chat_id": secret["chat_id"], "user_id": me["id"]}))
            .await?;
        if may_post(&chat, &member) {
            Ok(())
        } else {
            Err(ConnectorError::credentials(format!("The bot can no longer post in {}", account.name))
                .hint(ADD_BOT))
        }
    }

    fn count(&self, text: &str, _account: &AccountView) -> Count {
        Count { length: utf16_len(text), limit: TEXT_MAX }
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let mut problems = vec![];
        for (i, part) in content.parts.iter().enumerate() {
            let n = part.media.len();
            if n > 0 {
                let length = utf16_len(&part.text);
                if length > CAPTION_MAX {
                    problems.push(
                        Problem::new(
                            "caption_too_long",
                            format!("Telegram allows a caption of {CAPTION_MAX} characters with photos or videos; this text counts {length}"),
                        )
                        .at(format!("parts[{i}].text"))
                        .hint(format!("Shorten it by {} characters, or post the text without media.", length - CAPTION_MAX)),
                    );
                }
            }
            if n > ALBUM_MAX {
                problems.push(
                    Problem::new(
                        "too_many_media",
                        format!("A Telegram album holds at most {ALBUM_MAX} photos and videos; this has {n}"),
                    )
                    .at(format!("parts[{i}].media")),
                );
            }
            for (j, m) in part.media.iter().enumerate() {
                if let (MediaKind::Image, Some(w), Some(h)) = (m.kind, m.width, m.height) {
                    let (big, small) = (w.max(h), w.min(h).max(1));
                    if w + h > 10_000 || big / small > 20 {
                        problems.push(
                            Problem::new(
                                "image_dimensions",
                                format!("Telegram takes photos whose width and height add up to at most 10,000 with a ratio of at most 20; {} is {w}×{h}", m.name),
                            )
                            .at(format!("parts[{i}].media[{j}]")),
                        );
                    }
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
        let token = cx.secret["bot_token"]
            .as_str()
            .ok_or_else(|| ConnectorError::credentials("no bot token is stored for this account"))?
            .to_string();
        let chat = cx.secret["chat_id"].clone();
        let chat_str = chat
            .as_i64()
            .map(|n| n.to_string())
            .or_else(|| chat.as_str().map(String::from))
            .unwrap_or_default();
        let part = cx
            .content
            .parts
            .first()
            .cloned()
            .ok_or_else(|| ConnectorError::invalid("the target has no parts"))?;
        let silent = cx.content.options["silent"].as_bool().unwrap_or(false);
        let text = part.text.clone();

        let req = match part.media.len() {
            0 => {
                let mut body = json!({"chat_id": chat, "text": text});
                if silent {
                    body["disable_notification"] = json!(true);
                }
                cx.http.post(self.url(&token, "sendMessage")).json(&body)
            }
            1 => {
                let f = &part.media[0];
                let (method, field) = method_and_field(f);
                let mut form = reqwest::multipart::Form::new().text("chat_id", chat_str.clone());
                if !text.trim().is_empty() {
                    form = form.text("caption", text.clone());
                }
                if silent {
                    form = form.text("disable_notification", "true");
                }
                form = form.part(field, file_part(f).await?);
                cx.http.post(self.url(&token, method)).multipart(form)
            }
            _ => {
                let mut items = vec![];
                let mut form = reqwest::multipart::Form::new().text("chat_id", chat_str.clone());
                if silent {
                    form = form.text("disable_notification", "true");
                }
                for (i, f) in part.media.iter().enumerate() {
                    let mut item =
                        json!({"type": method_and_field(f).1, "media": format!("attach://file{i}")});
                    if i == 0 && !text.trim().is_empty() {
                        item["caption"] = json!(text);
                    }
                    items.push(item);
                    form = form.part(format!("file{i}"), file_part(f).await?);
                }
                form = form.text("media", Value::Array(items).to_string());
                cx.http.post(self.url(&token, "sendMediaGroup")).multipart(form)
            }
        };

        progress.sending = true;
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        let result = match send(req, true).await {
            Ok(r) => r,
            Err(e) => {
                if e.class != ErrorClass::Unknown {
                    // Telegram answered with a refusal: nothing is in the chat.
                    progress.sending = false;
                    cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                }
                return Err(e);
            }
        };
        // An album answers with every message; the first one stands for the target.
        let first = if result.is_array() { result[0].clone() } else { result };
        let id = first["message_id"].as_i64().map(|n| n.to_string()).ok_or_else(|| {
            ConnectorError::unknown("Telegram's answer had no message id; the message may be in the chat")
        })?;
        let username =
            first["chat"]["username"].as_str().map(String::from).or_else(|| cx.account.handle.clone());
        let url = message_url(username.as_deref(), &chat_str, &id);
        progress = Progress { sending: false, message_id: Some(id.clone()), url: url.clone() };
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        Ok(Outcome::Published { id, url })
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.sending && p.message_id.is_none()
    }
}

#[cfg(test)]
mod tests;
