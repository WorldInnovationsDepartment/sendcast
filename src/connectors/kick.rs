//! Kick: a browser login with PKCE through the person's own Kick app, renewed with the refresh
//! token. A target becomes a chat message in the person's own channel (`POST /public/v1/chat`),
//! not a post on a profile. Text is counted in graphemes, as Kick counts it (`count`).
//! Guide: `docs/connectors/kick.md`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use unicode_segmentation::UnicodeSegmentation;

use super::*;
use crate::error::Problem;

const NAME: &str = "Kick";
pub const ID: &str = "https://id.kick.com";
pub const API: &str = "https://api.kick.com";
const GUIDE: &str = "docs/connectors/kick.md";
/// `chat:write` sends; `user:read` and `channel:read` name the account and its channel address.
const SCOPES: &str = "user:read channel:read chat:write";
/// Post Chat Message: `content` up to 500 grapheme clusters and 2048 bytes of UTF-8.
pub const MAX: usize = 500;
pub const MAX_BYTES: usize = 2048;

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

pub struct Kick {
    id: String,
    api: String,
}

impl Default for Kick {
    fn default() -> Self {
        Kick::new(ID, API)
    }
}

impl Kick {
    /// A connector talking to stand-ins instead of Kick (tests).
    pub fn new(id: &str, api: &str) -> Kick {
        Kick { id: id.trim_end_matches('/').into(), api: api.trim_end_matches('/').into() }
    }

    async fn token(&self, http: &reqwest::Client, form: &[(&str, &str)]) -> Result<Value, ConnectorError> {
        send(http.post(format!("{}/oauth/token", self.id)).form(form), false).await
    }

    /// The signed-in user (`user_id`, `name`, `profile_picture`).
    async fn user(&self, http: &reqwest::Client, access: &str) -> Result<Value, ConnectorError> {
        let r = send(http.get(format!("{}/public/v1/users", self.api)).bearer_auth(access), false).await?;
        let u = if r["data"].is_array() { r["data"][0].clone() } else { r["data"].clone() };
        if u["user_id"].as_i64().is_none() && u["user_id"].as_str().is_none() {
            return Err(ConnectorError::unknown(format!("{NAME}'s answer had no user id")));
        }
        Ok(u)
    }
}

fn id_text(v: &Value) -> String {
    v.as_i64().map(|n| n.to_string()).or_else(|| v.as_str().map(String::from)).unwrap_or_default()
}

/// Send a request. Every answer outside 2xx becomes a classified error with Kick's own message.
/// `may_arrive`: a failure after the request may have reached Kick is `Unknown`.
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
    let retry_after = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    let text = crate::connectors::errors::read_text(resp).await.map_err(|e| {
        let mut err = ConnectorError::from_reqwest(NAME, &e);
        if may_arrive {
            err.class = ErrorClass::Unknown;
        }
        err
    })?;
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        let said = body["message"].as_str().or(body["error"].as_str()).map(String::from).unwrap_or(text);
        return Err(ConnectorError::from_status(NAME, status, &said, retry_after));
    }
    if body.is_null() && !text.trim().is_empty() {
        return Err(ConnectorError::unknown(format!("{NAME} sent an answer that is not JSON")));
    }
    Ok(body)
}

#[async_trait]
impl Connector for Kick {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "kick".into(),
            name: NAME.into(),
            summary: "Sends each post as a chat message in your own Kick channel's chat, not as a post on a profile".into(),
            login: LoginKind::Oauth,
            login_fields: vec![],
            oauth: Some(OauthInfo {
                scopes: SCOPES.split(' ').map(String::from).collect(),
                developer_portal: "https://kick.com/settings/developer".into(),
                client_id_label: "Client ID".into(),
                client_secret_label: "Client Secret".into(),
            }),
            text: TextRules { max: MAX, counting: Counting::Chars, required: true },
            media: MediaRules::none(),
            thread: None,
            processing_timeout_secs: 60,
            options_schema: options_schema::<NoOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "A Kick target is sent as a chat message in your own channel's chat. It is not a post on a profile: it shows in chat like any message, and people who are not in the chat then do not see it.".into(),
                "Creating a Kick app needs two-factor authentication turned on for your Kick account, and the app must follow Kick's Developer Terms. There is no app review.".into(),
            ],
            setup_steps: vec![
                "Turn on two-factor authentication in your Kick account settings, then open Settings → Developer (https://kick.com/settings/developer) and create an app.".into(),
                "Add {redirect_uri} as the app's redirect URL and turn on the scopes Read user information (user:read), Read channel information (channel:read) and Write to chat (chat:write).".into(),
                "Copy the app's Client ID and Client Secret and enter both in Sendcast.".into(),
                "Connect Kick in Sendcast and sign in as the channel's owner.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/kick.provider.ts (read at b4b7d80, 2026-12-06)".into(),
                "siar: none; siar has no Kick provider (checked at b77f938, 2026-12-06)".into(),
            ],
            hosts: vec!["id.kick.com".into(), "api.kick.com".into()],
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
            &format!("{}/oauth/authorize", self.id),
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
                    ("code", code),
                    ("client_id", &app.client_id),
                    ("client_secret", &app.client_secret),
                    ("redirect_uri", redirect_uri),
                    ("grant_type", "authorization_code"),
                    ("code_verifier", verifier),
                ],
            )
            .await?;
        if let Some(granted) = token["scope"].as_str().filter(|s| !s.is_empty())
            && !granted.split(' ').any(|s| s == "chat:write")
        {
            return Err(ConnectorError::invalid(
                "Kick did not grant permission to write to chat (chat:write)",
            )
            .hint("Turn on the chat:write scope in your Kick app's settings, then connect again."));
        }
        let access = token["access_token"].as_str().unwrap_or_default().to_string();
        let u = self.user(http, &access).await?;
        let user_id = id_text(&u["user_id"]);
        let channels =
            send(http.get(format!("{}/public/v1/channels", self.api)).bearer_auth(&access), false).await?;
        let slug = channels["data"][0]["slug"].as_str().filter(|s| !s.is_empty()).map(String::from);
        let name = u["name"].as_str().unwrap_or("Kick channel").to_string();
        Ok(vec![NewAccount {
            external_id: user_id,
            handle: slug.or_else(|| Some(name.to_lowercase())),
            name,
            picture: u["profile_picture"].as_str().filter(|s| !s.is_empty()).map(String::from),
            has_refresh: token["refresh_token"].is_string(),
            expires_in: token["expires_in"]
                .as_i64()
                .or_else(|| token["expires_in"].as_str().and_then(|s| s.parse().ok())),
            secret: token,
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
        let app = app.ok_or_else(|| ConnectorError::credentials("the Kick app keys are missing"))?;
        let token = self
            .token(
                http,
                &[
                    ("refresh_token", rt),
                    ("client_id", &app.client_id),
                    ("client_secret", &app.client_secret),
                    ("grant_type", "refresh_token"),
                ],
            )
            .await
            .map_err(|mut e| {
                // A refused refresh token can only be replaced by a new login.
                if e.class == ErrorClass::Invalid {
                    e.class = ErrorClass::Credentials;
                }
                e
            })?;
        let mut renewed = token.clone();
        if !renewed["refresh_token"].is_string() {
            renewed["refresh_token"] = json!(rt);
        }
        let expires_in = token["expires_in"]
            .as_i64()
            .or_else(|| token["expires_in"].as_str().and_then(|s| s.parse().ok()));
        Ok(Some(Renewed { has_refresh: true, expires_in, secret: renewed }))
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        _account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        self.user(http, secret["access_token"].as_str().unwrap_or_default()).await.map(|_| ())
    }

    fn count(&self, text: &str, _account: &AccountView) -> Count {
        Count { length: text.graphemes(true).count(), limit: MAX }
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        content
            .parts
            .iter()
            .enumerate()
            .filter(|(_, p)| p.text.len() > MAX_BYTES)
            .map(|(i, p)| {
                Problem::new(
                    "text_too_long",
                    format!(
                        "Kick takes a chat message of at most {MAX_BYTES} bytes of UTF-8; this one has {}",
                        p.text.len()
                    ),
                )
                .at(format!("parts[{i}].text"))
                .hint("Shorten the message; emoji and non-Latin letters take several bytes each.")
            })
            .collect()
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let Some(id) = progress.id.clone() {
            return Ok(Outcome::Published { id, url: progress.url.clone() });
        }
        let auth = cx.bearer()?;
        let text = cx.content.parts.first().map(|p| p.text.clone()).unwrap_or_default();
        let broadcaster: Value =
            cx.account.external_id.parse::<i64>().map(Value::from).unwrap_or(json!(cx.account.external_id));
        let url = format!("https://kick.com/{}", cx.account.handle.clone().unwrap_or_default());

        progress.sending = true;
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        let answer = send(
            cx.http
                .post(format!("{}/public/v1/chat", self.api))
                .header("authorization", &auth)
                .json(&json!({"type": "user", "content": text, "broadcaster_user_id": broadcaster})),
            true,
        )
        .await;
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
        let d = &body["data"];
        if d["is_sent"].as_bool() == Some(false) {
            cx.save_progress(json!({}))?;
            let why = body["message"].as_str().unwrap_or("no reason given");
            return Err(ConnectorError::invalid(format!("Kick did not send the message: {why}")));
        }
        let id = d["message_id"]
            .as_str()
            .map(String::from)
            .unwrap_or_else(|| format!("message:{}", cx.content.target_id));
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
