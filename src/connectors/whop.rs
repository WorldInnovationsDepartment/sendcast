//! Whop: a browser login with PKCE through the person's own Whop app (OAuth 2.1 with OpenID
//! Connect), renewed with the rotating refresh token. Posts go to a forum of a company the person
//! manages: the forum is a value fetched from the platform (the forums of the account's
//! companies). Images are uploaded straight to Whop's storage first. Guide: `docs/connectors/whop.md`.

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::error::Problem;
use crate::media::MediaKind;

const NAME: &str = "Whop";
pub const API: &str = "https://api.whop.com";
const GUIDE: &str = "docs/connectors/whop.md";
const SCOPES: &str = "openid profile company:basic:read forum:read forum:post:create";
/// The API version pinned on every request (`Api-Version-Date`); the files endpoints need
/// 2026-08-21-1 or later.
const API_VERSION: &str = "2026-12-04-3";
const MB: u64 = 1024 * 1024;
const READ_CHUNK: usize = 256 * 1024;
/// The most companies and forums read for the forum list.
const PAGE: &str = "50";

/// Options of a Whop target.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WhopOptions {
    /// The forum to post in, one of the forums of the companies you manage (its experience id,
    /// `exp_…`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-choices" = "forums"))]
    pub forum: Option<String>,
    /// The post's title, shown above the text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// Saved after each step: each file's record, its upload, its readiness, then the post.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// Media id → the file on Whop.
    #[serde(default)]
    files: BTreeMap<String, Upload>,
    /// Set before the post request: if its answer is lost, a restart must not post again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    posting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Upload {
    id: String,
    #[serde(default)]
    uploaded: bool,
    #[serde(default)]
    ready: bool,
}

pub struct Whop {
    api: String,
}

impl Default for Whop {
    fn default() -> Self {
        Whop::new(API)
    }
}

impl Whop {
    /// A connector talking to a stand-in instead of Whop (tests).
    pub fn new(api: &str) -> Whop {
        Whop { api: api.trim_end_matches('/').into() }
    }

    fn v1(&self, path: &str) -> String {
        format!("{}/api/v1/{path}", self.api)
    }

    async fn token(&self, http: &reqwest::Client, body: Value) -> Result<Value, ConnectorError> {
        send(http.post(format!("{}/oauth/token", self.api)).json(&body), false).await
    }

    async fn userinfo(&self, http: &reqwest::Client, access: &str) -> Result<Value, ConnectorError> {
        let u = send(http.get(format!("{}/oauth/userinfo", self.api)).bearer_auth(access), false).await?;
        if u["sub"].as_str().is_none_or(str::is_empty) {
            return Err(missing("user id (sub)"));
        }
        Ok(u)
    }

    /// Ask Whop about every file not yet ready. A failed file is dropped from the progress so a
    /// retry uploads it again.
    async fn check_files(&self, cx: &mut PublishCx, progress: &mut Progress) -> Result<bool, ConnectorError> {
        let auth = cx.bearer()?;
        let pending: Vec<(String, String)> = progress
            .files
            .iter()
            .filter(|(_, u)| u.uploaded && !u.ready)
            .map(|(k, u)| (k.clone(), u.id.clone()))
            .collect();
        for (media, id) in pending {
            let f = send(
                versioned(cx.http.get(self.v1(&format!("files/{id}")))).header("authorization", &auth),
                false,
            )
            .await?;
            match f["upload_status"].as_str() {
                Some("ready") => {
                    if let Some(u) = progress.files.get_mut(&media) {
                        u.ready = true;
                    }
                }
                Some("failed") => {
                    progress.files.remove(&media);
                    cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
                    return Err(ConnectorError::invalid(format!(
                        "{NAME} could not process the uploaded file {id}"
                    )));
                }
                _ => {}
            }
        }
        cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        Ok(progress.files.values().all(|u| u.ready))
    }

    /// Post once every file is ready.
    async fn post(&self, cx: &mut PublishCx, progress: &mut Progress) -> Result<Outcome, ConnectorError> {
        let o: WhopOptions = serde_json::from_value(cx.content.options.clone()).unwrap_or_default();
        let forum = o
            .forum
            .clone()
            .filter(|f| !f.trim().is_empty())
            .ok_or_else(|| ConnectorError::invalid("no forum was chosen"))?;
        let part = cx
            .content
            .parts
            .first()
            .cloned()
            .ok_or_else(|| ConnectorError::invalid("the target has no text"))?;
        let mut body = json!({"experience_id": forum, "content": part.text});
        if let Some(t) = o.title.as_ref().filter(|t| !t.trim().is_empty()) {
            body["title"] = json!(t);
        }
        let attachments: Vec<Value> = part
            .media
            .iter()
            .filter_map(|m| progress.files.get(&m.id))
            .map(|u| json!({"id": u.id}))
            .collect();
        if !attachments.is_empty() {
            body["attachments"] = json!(attachments);
        }
        progress.posting = true;
        cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        let auth = cx.bearer()?;
        let answer = send(
            versioned(cx.http.post(self.v1("forum_posts"))).header("authorization", &auth).json(&body),
            true,
        )
        .await;
        let r = match answer {
            Ok(r) => r,
            Err(e) => {
                if e.class != ErrorClass::Unknown {
                    // Refused, so nothing is public: a retry may post it.
                    progress.posting = false;
                    cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
                }
                return Err(e);
            }
        };
        let id =
            r["id"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| missing("forum post id"))?.to_string();
        let url = format!("https://whop.com/experiences/{forum}/{id}");
        progress.posting = false;
        progress.id = Some(id.clone());
        progress.url = Some(url.clone());
        cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        Ok(Outcome::Published { id, url: Some(url) })
    }
}

fn versioned(req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    req.header("api-version-date", API_VERSION)
}

fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("{NAME}'s answer had no {what}"))
}

/// Send a request. Every answer outside 2xx becomes a classified error carrying Whop's own message
/// (`{"error": {"message": …}}`, or OAuth's `error_description`). `may_arrive`: a failure after the
/// request may have reached Whop is `Unknown`.
async fn send(req: reqwest::RequestBuilder, may_arrive: bool) -> Result<Value, ConnectorError> {
    let resp = req.send().await.map_err(|e| {
        let mut err = ConnectorError::from_reqwest(NAME, &e);
        if may_arrive && !e.is_connect() {
            err.class = ErrorClass::Unknown;
            err.message = format!("{}; the post may or may not have been published", err.message);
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
        let said = body["error"]["message"]
            .as_str()
            .or(body["error_description"].as_str())
            .or(body["error"].as_str())
            .or(body["message"].as_str())
            .map(String::from)
            .unwrap_or(text.clone());
        let mut e = ConnectorError::from_status(NAME, status, &said, retry_after);
        let raw = text.to_lowercase();
        if raw.contains("insufficient_scope") || raw.contains("invalid_grant") {
            e.class = ErrorClass::Credentials;
            e.hint = Some(format!(
                "Reconnect the account and approve every permission Sendcast asks for. Guide: {GUIDE}"
            ));
        } else if raw.contains("rate_limit_exceeded") {
            e.class = ErrorClass::Temporary;
        }
        return Err(e);
    }
    if body.is_null() && !text.trim().is_empty() {
        return Err(ConnectorError::unknown(format!("{NAME} sent an answer that is not JSON")));
    }
    Ok(body)
}

#[async_trait]
impl Connector for Whop {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "whop".into(),
            name: NAME.into(),
            summary: "Posts text and images to a forum of a Whop company you manage".into(),
            login: LoginKind::Oauth,
            login_fields: vec![],
            oauth: Some(OauthInfo {
                scopes: SCOPES.split(' ').map(String::from).collect(),
                developer_portal: "https://whop.com/dashboard/developer".into(),
                client_id_label: "Client ID (app_…)".into(),
                client_secret_label: "Client secret".into(),
            }),
            // Whop documents no limit for `content`; the value Postiz declares.
            text: TextRules { max: 50_000, counting: Counting::Chars, required: true },
            media: MediaRules {
                kinds: vec![MediaKind::Image],
                max_images: 10,
                max_videos: 0,
                mix: false,
                max_image_bytes: 25 * MB,
                max_video_bytes: 0,
                max_video_secs: None,
                image_types: vec!["image/jpeg".into(), "image/png".into(), "image/gif".into(), "image/webp".into()],
                video_types: vec![],
                max_documents: 0,
                max_document_bytes: 0,
                documents_mix: false,
                public_links: vec![],
            },
            thread: None,
            processing_timeout_secs: 10 * 60,
            options_schema: options_schema::<WhopOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "You need a Whop company (business account) that you own or manage, with at least one Forum app added to it; posts go to those forums, not to a personal profile.".into(),
                "Whop asks for no app review: your own app in Whop's developer dashboard is enough. Use a production app (whop.com), not a sandbox one, since the two share no accounts.".into(),
            ],
            setup_steps: vec![
                "Open Whop's developer dashboard (https://whop.com/dashboard/developer) and create an app, or select one you have.".into(),
                "In the app's OAuth section add {redirect_uri} as a redirect URI, and select the scopes openid, profile, company:basic:read, forum:read and forum:post:create.".into(),
                "Copy the Client ID (it looks like app_…) and the client secret into Sendcast.".into(),
                "Connect Whop in Sendcast, sign in on Whop and approve the permissions; then choose a forum on each target from the list Sendcast fetches.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/whop.provider.ts (read at b4b7d80, 2026-12-06)".into(),
                "siar: none; siar has no Whop provider (checked at b77f938, 2026-12-06)".into(),
            ],
            hosts: vec!["api.whop.com".into(), "upload.whop.com".into()],
        }
    }

    fn authorize_url(
        &self,
        app: &AppKeys,
        redirect_uri: &str,
        state: &str,
        challenge: &str,
    ) -> Result<String, ConnectorError> {
        // Whop's OIDC flow asks for a nonce; the state is unique per login, so it serves.
        let url = reqwest::Url::parse_with_params(
            &format!("{}/oauth/authorize", self.api),
            &[
                ("response_type", "code"),
                ("client_id", app.client_id.as_str()),
                ("redirect_uri", redirect_uri),
                ("scope", SCOPES),
                ("state", state),
                ("nonce", state),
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
                json!({
                    "grant_type": "authorization_code", "code": code, "redirect_uri": redirect_uri,
                    "client_id": app.client_id, "code_verifier": verifier,
                }),
            )
            .await?;
        let access = token["access_token"].as_str().unwrap_or_default();
        let u = self.userinfo(http, access).await?;
        let mut secret = json!({"access_token": access, "refresh_token": token["refresh_token"]});
        if let Some(scope) = token["scope"].as_str() {
            secret["scope"] = json!(scope);
        }
        let handle = u["preferred_username"].as_str().filter(|s| !s.is_empty()).map(String::from);
        Ok(vec![NewAccount {
            external_id: u["sub"].as_str().unwrap_or_default().into(),
            name: u["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(String::from)
                .or(handle.clone())
                .unwrap_or_else(|| "Whop".into()),
            handle,
            picture: u["picture"].as_str().filter(|s| !s.is_empty()).map(String::from),
            has_refresh: token["refresh_token"].is_string(),
            // Whop's access tokens last an hour.
            expires_in: token["expires_in"].as_i64().or(Some(3600)),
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
        let app = app.ok_or_else(|| ConnectorError::credentials("the Whop app keys are missing"))?;
        let token = self
            .token(
                http,
                json!({"grant_type": "refresh_token", "refresh_token": rt, "client_id": app.client_id}),
            )
            .await
            .map_err(|mut e| {
                if e.class == ErrorClass::Invalid {
                    e.class = ErrorClass::Credentials;
                }
                e
            })?;
        // Refresh tokens rotate on each use: keep the new one.
        let mut renewed = secret.clone();
        renewed["access_token"] = token["access_token"].clone();
        if token["refresh_token"].is_string() {
            renewed["refresh_token"] = token["refresh_token"].clone();
        }
        Ok(Some(Renewed {
            has_refresh: true,
            expires_in: token["expires_in"].as_i64().or(Some(3600)),
            secret: renewed,
        }))
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        _account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        self.userinfo(http, secret["access_token"].as_str().unwrap_or_default()).await.map(|_| ())
    }

    async fn choices(
        &self,
        cx: &ValidateCx<'_>,
        source: &str,
        _options: &Value,
    ) -> Result<Vec<Choice>, ConnectorError> {
        if source != "forums" {
            return Ok(vec![]);
        }
        let token = cx
            .secret
            .and_then(|s| s["access_token"].as_str())
            .ok_or_else(|| ConnectorError::credentials("no access token is stored for this account"))?;
        let companies = send(
            versioned(cx.http.get(self.v1("accounts"))).query(&[("first", PAGE)]).bearer_auth(token),
            false,
        )
        .await?;
        let mut out = vec![];
        for c in companies["data"].as_array().into_iter().flatten() {
            let Some(cid) = c["id"].as_str() else { continue };
            let cname = c["title"].as_str().unwrap_or(cid);
            let forums = send(
                versioned(cx.http.get(self.v1("forums")))
                    .query(&[("account_id", cid), ("first", PAGE)])
                    .bearer_auth(token),
                false,
            )
            .await?;
            for f in forums["data"].as_array().into_iter().flatten() {
                let Some(exp) = f["experience"]["id"].as_str() else { continue };
                let fname = f["experience"]["name"].as_str().unwrap_or(exp);
                out.push(Choice::new(exp, format!("{cname}: {fname}")));
            }
        }
        Ok(out)
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let o: WhopOptions = serde_json::from_value(content.options.clone()).unwrap_or_default();
        if o.forum.as_deref().is_none_or(|f| f.trim().is_empty()) {
            return vec![
                Problem::new("forum_required", "Choose the Whop forum to post in").at("options.forum").hint(
                    "List the forums of your companies with `sendcast list-option-values --option forum`.",
                ),
            ];
        }
        vec![]
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let Some(id) = progress.id.clone() {
            return Ok(Outcome::Published { id, url: progress.url.clone() });
        }
        let auth = cx.bearer()?;
        let files: Vec<MediaFile> = cx
            .content
            .parts
            .iter()
            .flat_map(|p| p.media.clone())
            .filter(|m| m.kind == MediaKind::Image)
            .collect();
        for f in &files {
            if progress.files.get(&f.id).is_some_and(|u| u.uploaded) {
                continue;
            }
            // A record whose bytes may not have arrived (a restart between the two steps) is left
            // behind, and a new one made.
            progress.files.remove(&f.id);
            // 1. The file record, with a presigned address for its bytes.
            {
                let r = send(
                    versioned(cx.http.post(self.v1("files")))
                        .header("authorization", &auth)
                        .json(&json!({"filename": f.name})),
                    false,
                )
                .await?;
                let id =
                    r["id"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| missing("file id"))?.to_string();
                let put = r["upload_url"].as_str().ok_or_else(|| missing("upload_url"))?.to_string();
                progress.files.insert(f.id.clone(), Upload { id, ..Default::default() });
                cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                // 2. The bytes, straight to storage, streamed from disk.
                let reader = f.reader(READ_CHUNK).await?;
                let mut req = cx
                    .http
                    .put(&put)
                    .header("content-length", f.size)
                    .body(reqwest::Body::wrap_stream(reader.into_stream()));
                for (k, v) in r["upload_headers"].as_object().into_iter().flatten() {
                    if let Some(v) = v.as_str() {
                        req = req.header(k.as_str(), v);
                    }
                }
                let sent = req.send().await.map_err(|e| ConnectorError::from_reqwest(NAME, &e))?;
                if !sent.status().is_success() {
                    let status = sent.status().as_u16();
                    let text = crate::connectors::errors::read_text(sent).await.unwrap_or_default();
                    // A refused upload leaves the record pending forever: start over on retry.
                    progress.files.remove(&f.id);
                    cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                    let mut e = ConnectorError::from_status(NAME, status, &text, None);
                    e.message = format!("uploading {}: {}", f.name, e.message);
                    if status == 403 {
                        e.class = ErrorClass::Temporary;
                    }
                    return Err(e);
                }
                if let Some(u) = progress.files.get_mut(&f.id) {
                    u.uploaded = true;
                }
                cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
            }
        }
        // 3. Wait until Whop has processed every file.
        if !self.check_files(cx, &mut progress).await? {
            cx.mark_processing()?;
            return Ok(Outcome::Processing { poll_after_secs: 5 });
        }
        self.post(cx, &mut progress).await
    }

    async fn poll(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if !self.check_files(cx, &mut progress).await? {
            return Ok(Outcome::Processing { poll_after_secs: 5 });
        }
        self.publish(cx).await
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.posting && p.id.is_none()
    }
}

#[cfg(test)]
mod tests;
