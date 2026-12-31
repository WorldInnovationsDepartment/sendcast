//! Slack (design decision 6): a bot token and a channel id entered by the person, checked with
//! `auth.test` and `conversations.info` before saving. Text goes out with `chat.postMessage`.
//! Files go through Slack's external upload flow: `files.getUploadURLExternal` for each file, the
//! bytes to the address it returns, then one `files.completeUploadExternal` shares every file
//! with the text as one message in the channel. Guide: `docs/connectors/slack.md`.

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::error::Problem;
use crate::media::MediaKind;

const NAME: &str = "Slack";
pub const API: &str = "https://slack.com/api";
const GUIDE: &str = "docs/connectors/slack.md";
/// Slack recommends at most 4,000 characters of text (longer text is truncated at 40,000).
pub const TEXT_MAX: usize = 4000;
pub const FILES_MAX: usize = 10;
const FILE_BYTES: u64 = 1024 * 1024 * 1024;
const ALT_MAX: usize = 1000;
const READ_CHUNK: usize = 1024 * 1024;
/// How many times to ask Slack where the shared files' message is before using the file's address.
const SHARE_POLLS: u32 = 10;
/// The scopes the bot token needs.
pub const SCOPES: &[&str] = &["chat:write", "files:write", "files:read", "channels:read", "groups:read"];

/// Saved after each step: uploads, then the message.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// Media id → the Slack file it was uploaded as. Uploaded files are private until shared.
    #[serde(default)]
    files: BTreeMap<String, String>,
    /// The message (or the share of the files) was requested; if its answer is lost, the message
    /// may be in the channel.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    sending: bool,
    /// The files were shared to the channel.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    shared: bool,
    /// The message's timestamp, Slack's message id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ts: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file_permalink: Option<String>,
    #[serde(default)]
    polls: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

pub struct Slack {
    api: String,
}

impl Default for Slack {
    fn default() -> Self {
        Slack::new(API)
    }
}

/// How a request should be sent.
enum Body {
    Query(Vec<(&'static str, String)>),
    Form(Vec<(&'static str, String)>),
    Json(Value),
}

/// A network failure. `sent`: the request may have published, so its outcome is unknown.
fn net_error(e: reqwest::Error, sent: bool) -> ConnectorError {
    let e = e.without_url();
    let class = if sent && !e.is_connect() { ErrorClass::Unknown } else { ErrorClass::Temporary };
    let mut err = ConnectorError::new(class, format!("{NAME}: {e}"));
    if class == ErrorClass::Unknown {
        err.hint = Some("The message may already be in the channel. Check it before retrying.".into());
    }
    err
}

fn invite_hint() -> String {
    "Invite the bot to the channel (type /invite @your-bot in it), then try again.".into()
}

/// Classify Slack's `error` code.
fn slack_error(method: &str, error: &str, needed: Option<&str>, retry_after: Option<u64>) -> ConnectorError {
    let message = format!("{NAME} refused {method}: {error}");
    let mut e = match error {
        "invalid_auth" | "not_authed" | "token_revoked" | "token_expired" | "account_inactive" => {
            ConnectorError::credentials(message)
                .hint(format!("The bot token no longer works. Reinstall the app to the workspace and connect again. Guide: {GUIDE}"))
        }
        "ratelimited" => ConnectorError::temporary(message),
        "internal_error" | "service_unavailable" => ConnectorError::temporary(message),
        // Slack says part of the operation may have succeeded.
        "fatal_error" | "request_timeout" => ConnectorError::unknown(message)
            .hint("The message may already be in the channel. Check it before retrying."),
        "not_in_channel" | "channel_not_found" => ConnectorError::invalid(message).hint(invite_hint()),
        "is_archived" => ConnectorError::invalid(message).hint("The channel is archived. Unarchive it or connect another channel."),
        "missing_scope" => ConnectorError::invalid(message).hint(format!(
            "The bot token lacks the scope {}. Add it under OAuth & Permissions, reinstall the app, and connect again.",
            needed.unwrap_or("Slack named")
        )),
        _ => ConnectorError::invalid(message),
    };
    e.retry_after = retry_after;
    e
}

impl Slack {
    /// A connector talking to a stand-in instead of Slack (tests).
    pub fn new(api: &str) -> Slack {
        Slack { api: api.trim_end_matches('/').into() }
    }

    /// Call a Web API method and classify the answer. Returns the body and the token's scopes
    /// when Slack sends them (`x-oauth-scopes`).
    async fn call(
        &self,
        http: &reqwest::Client,
        token: &str,
        method: &str,
        body: Body,
        posts: bool,
    ) -> Result<(Value, Option<String>), ConnectorError> {
        let url = format!("{}/{method}", self.api);
        let req = match body {
            Body::Query(q) => http.get(url).query(&q),
            Body::Form(f) => http.post(url).form(&f),
            Body::Json(v) => http.post(url).json(&v),
        };
        let resp = req.bearer_auth(token).send().await.map_err(|e| net_error(e, posts))?;
        let status = resp.status().as_u16();
        let header = |k: &str| resp.headers().get(k).and_then(|v| v.to_str().ok()).map(String::from);
        let retry_after = header("retry-after").and_then(|v| v.trim().parse::<u64>().ok());
        let scopes = header("x-oauth-scopes");
        let text = crate::connectors::errors::read_text(resp).await.map_err(|e| net_error(e, posts))?;
        let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if status == 429 {
            let error = body["error"].as_str().unwrap_or("ratelimited");
            let mut e = slack_error(method, error, None, retry_after);
            e.class = ErrorClass::Temporary;
            return Err(e);
        }
        if !(200..300).contains(&status) {
            return Err(ConnectorError::from_status(NAME, status, &text, retry_after));
        }
        if body["ok"].as_bool() != Some(true) {
            let error = body["error"].as_str().unwrap_or("no error code given");
            return Err(slack_error(method, error, body["needed"].as_str(), retry_after));
        }
        Ok((body, scopes))
    }

    async fn permalink(
        &self,
        http: &reqwest::Client,
        token: &str,
        channel: &str,
        ts: &str,
    ) -> Result<String, ConnectorError> {
        let (r, _) = self
            .call(
                http,
                token,
                "chat.getPermalink",
                Body::Query(vec![("channel", channel.into()), ("message_ts", ts.into())]),
                false,
            )
            .await?;
        r["permalink"]
            .as_str()
            .map(String::from)
            .ok_or_else(|| ConnectorError::unknown("Slack's answer had no permalink"))
    }

    /// Get an upload address for one file and send its bytes there. Returns the file id.
    async fn upload(&self, cx: &PublishCx, token: &str, f: &MediaFile) -> Result<String, ConnectorError> {
        let mut form = vec![("filename", f.name.clone()), ("length", f.size.to_string())];
        if let Some(alt) = f.alt.as_ref().filter(|a| !a.trim().is_empty()) {
            form.push(("alt_txt", alt.clone()));
        }
        let (r, _) =
            self.call(&cx.http, token, "files.getUploadURLExternal", Body::Form(form), false).await?;
        let address = r["upload_url"]
            .as_str()
            .ok_or_else(|| ConnectorError::unknown("Slack's answer had no upload_url"))?;
        let file_id =
            r["file_id"].as_str().ok_or_else(|| ConnectorError::unknown("Slack's answer had no file_id"))?;
        let reader = f.reader(READ_CHUNK).await?;
        let resp = cx
            .http
            .post(address)
            .header("content-type", "application/octet-stream")
            .header("content-length", f.size.to_string())
            .body(reqwest::Body::wrap_stream(reader.into_stream()))
            .send()
            .await
            .map_err(|e| net_error(e, false))?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            let text = crate::connectors::errors::read_text(resp).await.unwrap_or_default();
            return Err(ConnectorError::from_status(NAME, status, &text, None));
        }
        Ok(file_id.to_string())
    }

    /// Where the shared files' message is: its timestamp from the file's shares in the channel.
    fn share_ts(file: &Value, channel: &str) -> Option<String> {
        ["public", "private"]
            .iter()
            .find_map(|kind| file["shares"][kind][channel][0]["ts"].as_str().map(String::from))
    }

    async fn finish(
        &self,
        cx: &mut PublishCx,
        progress: &mut Progress,
        token: &str,
        channel: &str,
    ) -> Result<Outcome, ConnectorError> {
        let ts =
            progress.ts.clone().ok_or_else(|| ConnectorError::unknown("no message timestamp is saved"))?;
        let url = self.permalink(&cx.http, token, channel, &ts).await?;
        progress.url = Some(url.clone());
        cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        Ok(Outcome::Published { id: ts, url: Some(url) })
    }

    /// Ask Slack for the message of the shared files, or settle on the file's own address after
    /// [`SHARE_POLLS`] attempts.
    async fn find_share(
        &self,
        cx: &mut PublishCx,
        progress: &mut Progress,
        token: &str,
        channel: &str,
    ) -> Result<Outcome, ConnectorError> {
        let first = progress
            .files
            .values()
            .next()
            .cloned()
            .ok_or_else(|| ConnectorError::unknown("no uploaded file is saved"))?;
        let (r, _) = self
            .call(&cx.http, token, "files.info", Body::Query(vec![("file", first.clone())]), false)
            .await?;
        if let Some(ts) = Self::share_ts(&r["file"], channel) {
            progress.ts = Some(ts);
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
            return self.finish(cx, progress, token, channel).await;
        }
        progress.polls += 1;
        if progress.polls >= SHARE_POLLS {
            progress.url =
                progress.file_permalink.clone().or_else(|| r["file"]["permalink"].as_str().map(String::from));
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
            return Ok(Outcome::Published { id: first, url: progress.url.clone() });
        }
        cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        cx.mark_processing()?;
        Ok(Outcome::Processing { poll_after_secs: 3 })
    }
}

#[async_trait]
impl Connector for Slack {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "slack".into(),
            name: NAME.into(),
            summary: "Posts messages with images and videos to a Slack channel through your own Slack app's bot".into(),
            login: LoginKind::Credentials,
            login_fields: vec![
                Field::new("bot_token", "Bot token", FieldKind::Secret, true, "The Bot User OAuth Token from your app's OAuth & Permissions page (xoxb-…)"),
                Field::new(
                    "channel",
                    "Channel id",
                    FieldKind::Text,
                    true,
                    "The channel's id, such as C0123456789: open the channel's details; the id is at the bottom",
                ),
            ],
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
            processing_timeout_secs: 120,
            options_schema: options_schema::<NoOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "You need permission to install apps in the Slack workspace, or a workspace admin who approves your app.".into(),
                "The bot must be invited to the channel before you connect it, or Sendcast refuses to connect.".into(),
                "The workspace's own file rules apply: an admin may have turned off file uploads or limited their size.".into(),
            ],
            setup_steps: vec![
                "Create a Slack app at https://api.slack.com/apps (From scratch) in your workspace.".into(),
                "Under OAuth & Permissions, add the bot token scopes chat:write, files:write, files:read, channels:read and groups:read.".into(),
                "Install the app to the workspace and copy the Bot User OAuth Token (xoxb-…).".into(),
                "In the channel, type /invite @your-app to add the bot, and copy the channel id from the channel's details.".into(),
                "Enter the bot token and the channel id in Sendcast.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Verified {
                date: "2026-12-08".into(),
                guide_section: "First real posts".into(),
            },
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/slack.provider.ts (read at b4b7d80, 2026-12-05)".into(),
                "siar rust/src/providers/chat.rs (read at b77f938, 2026-12-05)".into(),
            ],
            hosts: vec!["slack.com".into(), "files.slack.com".into()],
        }
    }

    async fn connect_credentials(
        &self,
        http: &reqwest::Client,
        fields: &Value,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let token = fields["bot_token"].as_str().unwrap_or_default().trim().to_string();
        let channel =
            fields["channel"].as_str().unwrap_or_default().trim().trim_start_matches('#').to_string();
        if token.is_empty() || channel.is_empty() {
            return Err(ConnectorError::invalid("Enter the bot token and the channel id"));
        }
        let (auth, scopes) = self.call(http, &token, "auth.test", Body::Json(json!({})), false).await?;
        if let Some(scopes) = scopes {
            let granted: Vec<&str> = scopes.split(',').map(str::trim).collect();
            let missing: Vec<&str> =
                ["chat:write", "files:write"].into_iter().filter(|s| !granted.contains(s)).collect();
            if !missing.is_empty() {
                return Err(ConnectorError::invalid(format!("The bot token may not post: it lacks {}", missing.join(" and "))).hint(
                    "Add the scopes under OAuth & Permissions, reinstall the app to the workspace, and connect again.",
                ));
            }
        }
        let (info, _) = self
            .call(http, &token, "conversations.info", Body::Query(vec![("channel", channel.clone())]), false)
            .await
            .map_err(|mut e| {
                if e.message.ends_with("channel_not_found") {
                    e.message = format!(
                        "{NAME} cannot see the channel {channel}: the bot is not in it, or the id is wrong"
                    );
                }
                e
            })?;
        let ch = &info["channel"];
        let name = ch["name"].as_str().unwrap_or(&channel).to_string();
        if ch["is_archived"].as_bool() == Some(true) {
            return Err(ConnectorError::invalid(format!("#{name} is archived"))
                .hint("Unarchive it or connect another channel."));
        }
        if ch["is_member"].as_bool() != Some(true) {
            return Err(ConnectorError::invalid(format!("The bot is not in #{name}")).hint(invite_hint()));
        }
        let team = auth["team"].as_str().unwrap_or("Slack");
        let team_id = auth["team_id"].as_str().unwrap_or_default();
        Ok(vec![NewAccount {
            external_id: format!("{team_id}:{channel}"),
            name: format!("{team} #{name}"),
            handle: Some(format!("#{name}")),
            picture: None,
            secret: json!({"bot_token": token, "channel": channel}),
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
        let channel = secret["channel"].as_str().unwrap_or_default();
        self.call(http, token, "auth.test", Body::Json(json!({})), false).await?;
        let (info, _) = self
            .call(http, token, "conversations.info", Body::Query(vec![("channel", channel.into())]), false)
            .await?;
        if info["channel"]["is_member"].as_bool() == Some(true) {
            Ok(())
        } else {
            Err(ConnectorError::invalid(format!("The bot is no longer in {}", account.name))
                .hint(invite_hint()))
        }
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let mut problems = vec![];
        for (i, part) in content.parts.iter().enumerate() {
            if part.media.len() > FILES_MAX {
                problems.push(
                    Problem::new(
                        "too_many_media",
                        format!(
                            "A Slack message takes at most {FILES_MAX} files; this has {}",
                            part.media.len()
                        ),
                    )
                    .at(format!("parts[{i}].media")),
                );
            }
            for (j, m) in part.media.iter().enumerate() {
                if m.alt.as_ref().is_some_and(|a| a.chars().count() > ALT_MAX) {
                    problems.push(
                        Problem::new(
                            "alt_too_long",
                            format!("Slack takes alternative text up to {ALT_MAX} characters"),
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
        if let Some(url) = &progress.url {
            let id =
                progress.ts.clone().or_else(|| progress.files.values().next().cloned()).unwrap_or_default();
            return Ok(Outcome::Published { id, url: Some(url.clone()) });
        }
        let token = cx.secret["bot_token"]
            .as_str()
            .ok_or_else(|| ConnectorError::credentials("no bot token is stored for this account"))?
            .to_string();
        let channel = cx.secret["channel"].as_str().unwrap_or_default().to_string();
        let part = cx
            .content
            .parts
            .first()
            .cloned()
            .ok_or_else(|| ConnectorError::invalid("the target has no parts"))?;

        if progress.ts.is_some() {
            return self.finish(cx, &mut progress, &token, &channel).await;
        }

        if part.media.is_empty() {
            progress.sending = true;
            cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
            let body = json!({"channel": channel, "text": part.text});
            let answer = self.call(&cx.http, &token, "chat.postMessage", Body::Json(body), true).await;
            let (r, _) = match answer {
                Ok(r) => r,
                Err(e) => {
                    if e.class != ErrorClass::Unknown {
                        progress.sending = false;
                        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                    }
                    return Err(e);
                }
            };
            let ts = r["ts"].as_str().ok_or_else(|| {
                ConnectorError::unknown("Slack's answer had no ts; the message may be in the channel")
            })?;
            progress.ts = Some(ts.to_string());
            progress.sending = false;
            cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
            return self.finish(cx, &mut progress, &token, &channel).await;
        }

        if !progress.shared {
            for f in &part.media {
                if progress.files.contains_key(&f.id) {
                    continue;
                }
                let file_id = self.upload(cx, &token, f).await?;
                progress.files.insert(f.id.clone(), file_id);
                cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
            }
            let files: Vec<Value> = part
                .media
                .iter()
                .filter_map(|f| progress.files.get(&f.id).map(|id| json!({"id": id, "title": f.name})))
                .collect();
            let mut body = json!({"files": files, "channel_id": channel});
            if !part.text.trim().is_empty() {
                body["initial_comment"] = json!(part.text);
            }
            progress.sending = true;
            cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
            let answer =
                self.call(&cx.http, &token, "files.completeUploadExternal", Body::Json(body), true).await;
            let (r, _) = match answer {
                Ok(r) => r,
                Err(e) => {
                    if e.class != ErrorClass::Unknown {
                        progress.sending = false;
                        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                    }
                    return Err(e);
                }
            };
            progress.sending = false;
            progress.shared = true;
            progress.file_permalink = r["files"][0]["permalink"].as_str().map(String::from);
            progress.ts = Self::share_ts(&r["files"][0], &channel);
            cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
            if progress.ts.is_some() {
                return self.finish(cx, &mut progress, &token, &channel).await;
            }
        }
        // Slack shares files in the background: ask where the message is.
        self.find_share(cx, &mut progress, &token, &channel).await
    }

    async fn poll(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        self.publish(cx).await
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.sending && !p.shared && p.ts.is_none()
    }
}

#[cfg(test)]
mod tests;
