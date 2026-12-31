//! Twitch: a browser login with PKCE through the person's own Twitch app, renewed with the refresh
//! token. A target becomes a message in the person's own channel chat (`POST /helix/chat/messages`)
//! or an announcement with a colour (`POST /helix/chat/announcements`), not a post on a profile.
//! Guide: `docs/connectors/twitch.md`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::error::Problem;

const NAME: &str = "Twitch";
pub const ID: &str = "https://id.twitch.tv";
pub const API: &str = "https://api.twitch.tv";
const GUIDE: &str = "docs/connectors/twitch.md";
/// Only what sending chat messages and announcements needs.
const SCOPES: &str = "user:write:chat moderator:manage:announcements";
/// Send Chat Message and Send Chat Announcement: at most 500 characters.
pub const MAX: usize = 500;

/// Options of a Twitch target.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TwitchOptions {
    /// Send the text as a highlighted announcement instead of an ordinary chat message.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub announcement: bool,
    /// The announcement's colour (announcements only). Left out: the channel's accent colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<AnnouncementColor>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AnnouncementColor {
    Primary,
    Blue,
    Green,
    Orange,
    Purple,
}

impl AnnouncementColor {
    fn as_str(self) -> &'static str {
        match self {
            AnnouncementColor::Primary => "primary",
            AnnouncementColor::Blue => "blue",
            AnnouncementColor::Green => "green",
            AnnouncementColor::Orange => "orange",
            AnnouncementColor::Purple => "purple",
        }
    }
}

/// Saved around the one step: `sending` before the request, the result after it.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    sending: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

pub struct Twitch {
    id: String,
    api: String,
}

impl Default for Twitch {
    fn default() -> Self {
        Twitch::new(ID, API)
    }
}

impl Twitch {
    /// A connector talking to stand-ins instead of Twitch (tests).
    pub fn new(id: &str, api: &str) -> Twitch {
        Twitch { id: id.trim_end_matches('/').into(), api: api.trim_end_matches('/').into() }
    }

    async fn token(&self, http: &reqwest::Client, form: &[(&str, &str)]) -> Result<Value, ConnectorError> {
        send(http.post(format!("{}/oauth2/token", self.id)).form(form), false).await
    }

    async fn user(
        &self,
        http: &reqwest::Client,
        client_id: &str,
        access: &str,
    ) -> Result<Value, ConnectorError> {
        let r = send(
            http.get(format!("{}/helix/users", self.api)).bearer_auth(access).header("client-id", client_id),
            false,
        )
        .await?;
        let u = r["data"][0].clone();
        if u["id"].as_str().is_none_or(str::is_empty) {
            return Err(ConnectorError::unknown(format!("{NAME}'s answer had no user id")));
        }
        Ok(u)
    }
}

/// Send a request. Every answer outside 2xx becomes a classified error with Twitch's own message.
/// `may_arrive`: a failure after the request may have reached Twitch is `Unknown`.
async fn send(req: reqwest::RequestBuilder, may_arrive: bool) -> Result<Value, ConnectorError> {
    let resp = req.send().await.map_err(|e| {
        let mut err = ConnectorError::from_reqwest(NAME, &e);
        if may_arrive && !e.is_connect() {
            err.class = ErrorClass::Unknown;
            err.message = format!("{}; the message may or may not have been sent", err.message);
        }
        err
    })?;
    let status = resp.status().as_u16();
    let h = resp.headers();
    let retry_after = h
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .or_else(|| {
            // Twitch's `Ratelimit-Reset` is the epoch second when the bucket refills.
            let reset = h.get("ratelimit-reset")?.to_str().ok()?.trim().parse::<i64>().ok()?;
            Some((reset - chrono::Utc::now().timestamp()).clamp(1, 900) as u64)
        });
    let text = crate::connectors::errors::read_text(resp).await.map_err(|e| {
        let mut err = ConnectorError::from_reqwest(NAME, &e);
        if may_arrive {
            err.class = ErrorClass::Unknown;
        }
        err
    })?;
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        let said = body["message"].as_str().map(String::from).unwrap_or(text);
        return Err(ConnectorError::from_status(NAME, status, &said, retry_after));
    }
    if body.is_null() && !text.trim().is_empty() {
        return Err(ConnectorError::unknown(format!("{NAME} sent an answer that is not JSON")));
    }
    Ok(body)
}

fn str_of<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}

#[async_trait]
impl Connector for Twitch {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "twitch".into(),
            name: NAME.into(),
            summary: "Sends each post as a chat message or an announcement in your own Twitch channel's chat, not as a post on a profile".into(),
            login: LoginKind::Oauth,
            login_fields: vec![],
            oauth: Some(OauthInfo {
                scopes: SCOPES.split(' ').map(String::from).collect(),
                developer_portal: "https://dev.twitch.tv/console/apps".into(),
                client_id_label: "Client ID".into(),
                client_secret_label: "Client Secret".into(),
            }),
            text: TextRules { max: MAX, counting: Counting::Chars, required: true },
            media: MediaRules::none(),
            thread: None,
            processing_timeout_secs: 60,
            options_schema: options_schema::<TwitchOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "A Twitch target is sent as a chat message, or as an announcement, in your own channel's chat. It is not a post on a profile: it shows in chat like any message, and people who are not in the chat then do not see it.".into(),
                "Registering a Twitch app needs two-factor authentication turned on for your Twitch account. There is no app review.".into(),
                "Your channel's chat settings still apply: slow mode, followers-only or subscribers-only chat, AutoMod and a message identical to one sent less than 30 seconds earlier can stop a message, and Sendcast reports Twitch's reason.".into(),
            ],
            setup_steps: vec![
                "Turn on two-factor authentication for your Twitch account (Settings → Security and Privacy), then open the Twitch developer console (https://dev.twitch.tv/console/apps) and choose Register Your Application.".into(),
                "Name the app (the name must be unique on Twitch), add {redirect_uri} as an OAuth Redirect URL, choose the category Chat Bot and the client type Confidential, and create it.".into(),
                "Open the app with Manage, copy the Client ID, choose New Secret and copy the Client Secret, and enter both in Sendcast.".into(),
                "Connect Twitch in Sendcast and sign in as the channel's owner; Twitch asks to let the app send chat messages and announcements.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/twitch.provider.ts (read at b4b7d80, 2026-12-06)".into(),
                "siar: none; siar has no Twitch provider (checked at b77f938, 2026-12-06)".into(),
            ],
            hosts: vec!["id.twitch.tv".into(), "api.twitch.tv".into()],
        }
    }

    fn authorize_url(
        &self,
        app: &AppKeys,
        redirect_uri: &str,
        state: &str,
        challenge: &str,
    ) -> Result<String, ConnectorError> {
        let url = reqwest::Url::parse_with_params(
            &format!("{}/oauth2/authorize", self.id),
            &[
                ("response_type", "code"),
                ("client_id", app.client_id.as_str()),
                ("redirect_uri", redirect_uri),
                ("scope", SCOPES),
                ("state", state),
                ("code_challenge", challenge),
                ("code_challenge_method", "S256"),
            ],
        )
        .map_err(|e| ConnectorError::unknown(e.to_string()))?;
        Ok(url.to_string())
    }

    async fn complete_login(
        &self,
        http: &reqwest::Client,
        app: &AppKeys,
        redirect_uri: &str,
        code: &str,
        verifier: &str,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let token = self
            .token(
                http,
                &[
                    ("client_id", &app.client_id),
                    ("client_secret", &app.client_secret),
                    ("code", code),
                    ("code_verifier", verifier),
                    ("grant_type", "authorization_code"),
                    ("redirect_uri", redirect_uri),
                ],
            )
            .await?;
        let granted: Vec<&str> = token["scope"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if let Some(missing) = SCOPES.split(' ').find(|s| !granted.is_empty() && !granted.contains(s)) {
            return Err(ConnectorError::invalid(format!("Twitch did not grant the permission {missing}"))
                .hint("Approve every permission Sendcast asks for, then connect again."));
        }
        let access = str_of(&token, "access_token").to_string();
        let u = self.user(http, &app.client_id, &access).await?;
        let mut secret = token.clone();
        secret["client_id"] = json!(app.client_id);
        Ok(vec![NewAccount {
            external_id: str_of(&u, "id").into(),
            name: u["display_name"].as_str().filter(|s| !s.is_empty()).unwrap_or(str_of(&u, "login")).into(),
            handle: u["login"].as_str().map(String::from),
            picture: u["profile_image_url"].as_str().filter(|s| !s.is_empty()).map(String::from),
            has_refresh: token["refresh_token"].is_string(),
            expires_in: token["expires_in"].as_i64(),
            secret,
            settings: json!({}),
        }])
    }

    async fn refresh(
        &self,
        http: &reqwest::Client,
        app: Option<&AppKeys>,
        secret: &Value,
    ) -> Result<Option<Renewed>, ConnectorError> {
        let Some(rt) = secret["refresh_token"].as_str() else { return Ok(None) };
        let app = app.ok_or_else(|| ConnectorError::credentials("the Twitch app keys are missing"))?;
        let token = self
            .token(
                http,
                &[
                    ("client_id", &app.client_id),
                    ("client_secret", &app.client_secret),
                    ("grant_type", "refresh_token"),
                    ("refresh_token", rt),
                ],
            )
            .await
            .map_err(|mut e| {
                // `400 Invalid refresh token`: the person changed their password or disconnected
                // the app, so only a new login helps.
                if e.class == ErrorClass::Invalid {
                    e.class = ErrorClass::Credentials;
                }
                e
            })?;
        let mut renewed = token.clone();
        if !renewed["refresh_token"].is_string() {
            renewed["refresh_token"] = json!(rt);
        }
        renewed["client_id"] = json!(app.client_id);
        Ok(Some(Renewed { has_refresh: true, expires_in: token["expires_in"].as_i64(), secret: renewed }))
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        _account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        self.user(http, str_of(secret, "client_id"), str_of(secret, "access_token")).await.map(|_| ())
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let o: TwitchOptions = serde_json::from_value(content.options.clone()).unwrap_or_default();
        let mut p = vec![];
        if o.color.is_some() && !o.announcement {
            p.push(
                Problem::new("color_without_announcement", "A colour applies only to an announcement")
                    .at("options.color")
                    .hint("Set announcement to true, or leave the colour out."),
            );
        }
        p
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let Some(id) = progress.id.clone() {
            return Ok(Outcome::Published { id, url: progress.url.clone() });
        }
        let o: TwitchOptions = serde_json::from_value(cx.content.options.clone()).unwrap_or_default();
        let auth = cx.bearer()?;
        let client_id = str_of(&cx.secret, "client_id").to_string();
        let me = cx.account.external_id.clone();
        let text = cx.content.parts.first().map(|p| p.text.clone()).unwrap_or_default();
        let url = format!("https://www.twitch.tv/{}", cx.account.handle.clone().unwrap_or_default());

        progress.sending = true;
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        let answer = if o.announcement {
            let color = o.color.unwrap_or(AnnouncementColor::Primary).as_str();
            send(
                cx.http
                    .post(format!("{}/helix/chat/announcements", self.api))
                    .query(&[("broadcaster_id", &me), ("moderator_id", &me)])
                    .header("authorization", &auth)
                    .header("client-id", &client_id)
                    .json(&json!({"message": text, "color": color})),
                true,
            )
            .await
        } else {
            send(
                cx.http
                    .post(format!("{}/helix/chat/messages", self.api))
                    .header("authorization", &auth)
                    .header("client-id", &client_id)
                    .json(&json!({"broadcaster_id": me, "sender_id": me, "message": text})),
                true,
            )
            .await
        };
        let body = match answer {
            Ok(b) => b,
            Err(e) => {
                if e.class != ErrorClass::Unknown {
                    // Refused: nothing reached the chat, so a retry may send it.
                    cx.save_progress(json!({}))?;
                }
                return Err(e);
            }
        };
        let id = if o.announcement {
            // Announcements answer 204 with no id.
            format!("announcement:{}", cx.content.target_id)
        } else {
            let d = &body["data"][0];
            if d["is_sent"].as_bool() == Some(false) {
                cx.save_progress(json!({}))?;
                let code = d["drop_reason"]["code"].as_str().unwrap_or("dropped");
                let why = d["drop_reason"]["message"].as_str().unwrap_or("no reason given");
                return Err(ConnectorError::invalid(format!("Twitch dropped the message ({code}): {why}")));
            }
            d["message_id"]
                .as_str()
                .map(String::from)
                .unwrap_or_else(|| format!("message:{}", cx.content.target_id))
        };
        cx.save_progress(json!({"id": id, "url": url}))?;
        Ok(Outcome::Published { id, url: Some(url) })
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.sending && p.id.is_none()
    }
}

#[cfg(test)]
mod tests;
