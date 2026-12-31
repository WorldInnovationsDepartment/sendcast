//! Dribbble: a browser login with the person's own Dribbble app (scopes `public upload`), then one
//! shot per target: a title, one image of exactly 400×300 or 800×600, a description and up to 12
//! tags. Dribbble only lets apps with upload access create shots. Guide:
//! `docs/connectors/dribbble.md`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::errors::send_json;
use super::*;
use crate::error::Problem;
use crate::media::MediaKind;

const NAME: &str = "Dribbble";
pub const WWW: &str = "https://dribbble.com";
pub const API: &str = "https://api.dribbble.com";
const SCOPES: &str = "public upload";
const MB: u64 = 1024 * 1024;
const READ_CHUNK: usize = 256 * 1024;
/// Most tags a shot takes (Dribbble's "Create a shot").
pub const MAX_TAGS: usize = 12;
/// The only image sizes Dribbble accepts for a shot.
const SIZES: &[(u32, u32)] = &[(400, 300), (800, 600)];
/// The guide section on upload access, linked from upload refusals.
pub const UPLOAD_ACCESS: &str = "docs/connectors/dribbble.md#upload-access";

/// Options of a Dribbble target. The target's text becomes the shot's description.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DribbbleOptions {
    /// The shot's title (required).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Up to 12 tags.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Publish the shot as Low Profile (shown on your profile, not in Dribbble's feeds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low_profile: Option<bool>,
}

/// Saved around the one request that creates the shot.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// Set just before the shot is sent: if the answer is lost, a restart must not send it again.
    #[serde(default)]
    posting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shot: Option<String>,
}

pub struct Dribbble {
    www: String,
    api: String,
}

impl Default for Dribbble {
    fn default() -> Self {
        Dribbble::new(WWW, API)
    }
}

impl Dribbble {
    /// A connector talking to stand-ins instead of Dribbble (tests).
    pub fn new(www: &str, api: &str) -> Dribbble {
        Dribbble { www: www.trim_end_matches('/').into(), api: api.trim_end_matches('/').into() }
    }

    async fn user(&self, http: &reqwest::Client, access: &str) -> Result<Value, ConnectorError> {
        send_json(NAME, http.get(format!("{}/v2/user", self.api)).bearer_auth(access)).await.map_err(explain)
    }
}

pub fn shot_url(id: &str) -> String {
    format!("https://dribbble.com/shots/{id}")
}

fn upload_hint() -> String {
    format!(
        "Dribbble only lets apps with upload access create shots. See {} for how to ask Dribbble for it.",
        guide_url(UPLOAD_ACCESS)
    )
}

/// Add what the person can do about a refusal: upload access, or an account that cannot upload.
fn explain(mut e: ConnectorError) -> ConnectorError {
    let m = e.message.to_lowercase();
    if m.contains("application_suspended") {
        e.hint = Some(
            "Dribbble suspended your app; check it at https://dribbble.com/account/applications.".into(),
        );
    } else if e.message.contains(" answered 403") || m.contains("scope") || m.contains("upload") {
        e.hint = Some(upload_hint());
    }
    e
}

fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("{NAME}'s answer had no {what}"))
}

#[async_trait]
impl Connector for Dribbble {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "dribbble".into(),
            name: NAME.into(),
            summary: "Publishes shots (title, one image, description and tags) to your Dribbble profile".into(),
            login: LoginKind::Oauth,
            login_fields: vec![],
            oauth: Some(OauthInfo {
                scopes: SCOPES.split(' ').map(String::from).collect(),
                developer_portal: "https://dribbble.com/account/applications".into(),
                client_id_label: "Client ID".into(),
                client_secret_label: "Client Secret".into(),
            }),
            text: TextRules { max: 40_000, counting: Counting::Chars, required: false },
            media: MediaRules {
                kinds: vec![MediaKind::Image],
                max_images: 1,
                max_videos: 0,
                mix: false,
                max_image_bytes: 8 * MB,
                max_video_bytes: 0,
                max_video_secs: None,
                image_types: vec!["image/jpeg".into(), "image/png".into(), "image/gif".into()],
                video_types: vec![],
                max_documents: 0,
                max_document_bytes: 0,
                documents_mix: false,
                public_links: vec![],
            },
            thread: None,
            processing_timeout_secs: 60,
            options_schema: options_schema::<DribbbleOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "Dribbble only lets approved apps create shots: a new app gets read access (the public scope) and must ask Dribbble for upload access before Sendcast can publish. Approval is Dribbble's decision and is not guaranteed; see the guide's \"Upload access\" section.".into(),
                "Your Dribbble account must be allowed to upload shots (a player or a team account; Dribbble shows this as can_upload_shot). Sendcast warns on targets of accounts that cannot.".into(),
                "Every shot needs exactly one image of 400×300 or 800×600 pixels, at most 8 MB, in JPEG, PNG or GIF. Video shots cannot be created through the API.".into(),
                "Dribbble allows 60 requests a minute and 1,440 a day for each user.".into(),
            ],
            setup_steps: vec![
                "Open https://dribbble.com/account/applications and choose Register a new application.".into(),
                "Enter a name, a description and your Sendcast address as the website, and enter {redirect_uri} as the Callback URL.".into(),
                "Ask Dribbble for upload access for the app (see the guide's \"Upload access\" section) and wait for the answer.".into(),
                "Copy the Client ID and the Client Secret from the application's page into Sendcast.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: "docs/connectors/dribbble.md".into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/dribbble.provider.ts (read at b4b7d80, 2026-12-06)".into(),
                "siar: no Dribbble provider in rust/src/providers/ (checked at b77f938, 2026-12-06)".into(),
            ],
            hosts: vec!["dribbble.com".into(), "api.dribbble.com".into()],
        }
    }

    fn authorize_url(
        &self,
        app: &AppKeys,
        redirect_uri: &str,
        state: &str,
        _challenge: &str,
    ) -> Result<String, ConnectorError> {
        let url = reqwest::Url::parse_with_params(
            &format!("{}/oauth/authorize", self.www),
            &[
                ("client_id", app.client_id.as_str()),
                ("redirect_uri", redirect_uri),
                ("scope", SCOPES),
                ("state", state),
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
        _verifier: &str,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let token = send_json(
            NAME,
            http.post(format!("{}/oauth/token", self.www)).form(&[
                ("client_id", app.client_id.as_str()),
                ("client_secret", app.client_secret.as_str()),
                ("code", code),
                ("redirect_uri", redirect_uri),
            ]),
        )
        .await
        .map_err(|mut e| {
            if e.class == ErrorClass::Invalid {
                e.class = ErrorClass::Credentials;
            }
            e
        })?;
        if let Some(err) = token["error"].as_str() {
            let said = token["error_description"].as_str().unwrap_or(err);
            return Err(ConnectorError::credentials(format!("{NAME} refused the login: {said}")));
        }
        let granted = token["scope"].as_str().unwrap_or("");
        if !granted.split([' ', ',', '+']).any(|s| s == "upload") {
            return Err(ConnectorError::invalid(
                "Dribbble did not grant permission to upload shots (upload)",
            )
            .hint(upload_hint()));
        }
        let access = token["access_token"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| missing("access token"))?;
        let me = self.user(http, access).await?;
        let id = match &me["id"] {
            Value::Number(n) => n.to_string(),
            Value::String(s) if !s.is_empty() => s.clone(),
            _ => return Err(missing("user id")),
        };
        Ok(vec![NewAccount {
            external_id: id,
            name: me["name"].as_str().or(me["login"].as_str()).unwrap_or("Dribbble").to_string(),
            handle: me["login"].as_str().map(String::from),
            picture: me["avatar_url"].as_str().map(String::from),
            // Dribbble's tokens do not expire and come without a refresh token.
            secret: json!({"access_token": access}),
            expires_in: None,
            has_refresh: false,
            settings: json!({"can_upload_shot": me["can_upload_shot"].as_bool().unwrap_or(true)}),
        }])
    }

    // `refresh` keeps the default `Ok(None)`: Dribbble documents no refresh grant and no expiry.

    async fn check(
        &self,
        http: &reqwest::Client,
        _account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        self.user(http, secret["access_token"].as_str().unwrap_or_default()).await.map(|_| ())
    }

    fn warnings(&self, account: &AccountView, _content: &TargetContent) -> Vec<Problem> {
        if account.settings["can_upload_shot"].as_bool() == Some(false) {
            return vec![
                Problem::new(
                    "dribbble_cannot_upload",
                    "Dribbble said this account cannot upload shots when it was connected",
                )
                .hint("Shots need a player or team account. Reconnect after the account can upload."),
            ];
        }
        vec![]
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let mut problems = vec![];
        let options: DribbbleOptions = serde_json::from_value(content.options.clone()).unwrap_or_default();
        if options.title.as_deref().is_none_or(|t| t.trim().is_empty()) {
            problems
                .push(Problem::new("title_required", "A Dribbble shot needs a title").at("options.title"));
        }
        if options.tags.len() > MAX_TAGS {
            problems.push(
                Problem::new(
                    "too_many_tags",
                    format!("Dribbble takes at most {MAX_TAGS} tags; this target has {}", options.tags.len()),
                )
                .at("options.tags"),
            );
        }
        let images: Vec<(usize, &MediaFile)> = content
            .parts
            .first()
            .map(|p| p.media.iter().enumerate().filter(|(_, m)| m.kind == MediaKind::Image).collect())
            .unwrap_or_default();
        match images.first() {
            None => problems.push(
                Problem::new("image_required", "A Dribbble shot needs one image")
                    .at("parts[0].media")
                    .hint("Attach one JPEG, PNG or GIF of 400×300 or 800×600 pixels."),
            ),
            Some((j, m)) => {
                if let (Some(w), Some(h)) = (m.width, m.height)
                    && !SIZES.contains(&(w, h))
                {
                    problems.push(
                        Problem::new(
                            "image_size",
                            format!(
                                "{} is {w}×{h}; a Dribbble shot must be 400×300 or 800×600 pixels",
                                m.name
                            ),
                        )
                        .at(format!("parts[0].media[{j}]")),
                    );
                }
            }
        }
        problems
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let Some(id) = &progress.shot {
            return Ok(Outcome::Published { url: Some(shot_url(id)), id: id.clone() });
        }
        if progress.posting {
            return Err(ConnectorError::unknown(
                "A shot was sent to Dribbble but its answer was lost; check your Dribbble profile before publishing again",
            ));
        }
        let auth = cx.bearer()?;
        let options: DribbbleOptions = serde_json::from_value(cx.content.options.clone()).unwrap_or_default();
        let part = cx.content.parts.first().cloned().unwrap_or(Part { text: String::new(), media: vec![] });
        let image = part
            .media
            .iter()
            .find(|m| m.kind == MediaKind::Image)
            .ok_or_else(|| ConnectorError::invalid("A Dribbble shot needs one image"))?;
        let reader = image.reader(READ_CHUNK).await?;
        let file = reqwest::multipart::Part::stream_with_length(
            reqwest::Body::wrap_stream(reader.into_stream()),
            image.size,
        )
        .file_name(image.name.clone())
        .mime_str(&image.mime)
        .map_err(|e| ConnectorError::unknown(e.to_string()))?;
        let mut form = reqwest::multipart::Form::new()
            .text("title", options.title.clone().unwrap_or_default())
            .part("image", file);
        if !part.text.trim().is_empty() {
            form = form.text("description", part.text.clone());
        }
        for t in options.tags.iter().filter(|t| !t.trim().is_empty()) {
            form = form.text("tags[]", t.trim().to_string());
        }
        if options.low_profile == Some(true) {
            form = form.text("low_profile", "true");
        }

        progress.posting = true;
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        let sent = cx
            .http
            .post(format!("{}/v2/shots", self.api))
            .header("authorization", &auth)
            .multipart(form)
            .send()
            .await;
        let resp = match sent {
            Ok(r) => r,
            Err(e) if e.is_connect() => {
                progress.posting = false;
                cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                return Err(ConnectorError::from_reqwest(NAME, &e));
            }
            Err(e) => {
                return Err(ConnectorError::unknown(format!(
                    "{NAME}: {}; the shot may or may not have been created",
                    crate::connectors::errors::plain(&e)
                )));
            }
        };
        let status = resp.status().as_u16();
        let retry_after = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok());
        let location = resp.headers().get("location").and_then(|v| v.to_str().ok()).map(String::from);
        let text = crate::connectors::errors::read_text(resp).await.unwrap_or_default();
        if !(200..300).contains(&status) {
            // Refused: nothing was created, so a retry may send it again.
            progress.posting = false;
            cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
            let mut e = ConnectorError::from_status(NAME, status, &said(&text), retry_after);
            if status == 403 {
                e.hint = Some(upload_hint());
            } else {
                e = explain(e);
            }
            return Err(e);
        }
        let id = location
            .as_deref()
            .and_then(|l| l.trim_end_matches('/').rsplit('/').next())
            .filter(|s| !s.is_empty())
            .map(String::from)
            .ok_or_else(|| missing("Location of the new shot; it may be on your profile"))?;
        progress.shot = Some(id.clone());
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        Ok(Outcome::Published { url: Some(shot_url(&id)), id })
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.posting && p.shot.is_none()
    }
}

/// Dribbble's own words from an error body: `message` and each `errors[].attribute message`.
fn said(text: &str) -> String {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return text.to_string() };
    let mut out = v["message"].as_str().unwrap_or_default().to_string();
    if let Some(errs) = v["errors"].as_array() {
        let list: Vec<String> = errs
            .iter()
            .map(|e| {
                format!(
                    "{} {}",
                    e["attribute"].as_str().unwrap_or_default(),
                    e["message"].as_str().unwrap_or_default()
                )
                .trim()
                .to_string()
            })
            .collect();
        if !list.is_empty() {
            out = format!("{out} {}", list.join("; ")).trim().to_string();
        }
    }
    if out.is_empty() { text.to_string() } else { out }
}

#[cfg(test)]
mod tests;
