//! MeWe: MeWe's browser login for standalone apps (`/login` with the app id, back with a
//! `loginRequestToken`), exchanged for an API token with the app id and API key MeWe issued to
//! the person, stored as the app keys. Posts with text and photos go to the person's timeline or
//! to one of their groups. Guide: `docs/connectors/mewe.md`.

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::error::Problem;
use crate::media::MediaKind;

const NAME: &str = "MeWe";
pub const HOST: &str = "https://mewe.com";
const GUIDE: &str = "docs/connectors/mewe.md";
const MB: u64 = 1024 * 1024;
const READ_CHUNK: usize = 256 * 1024;
/// The most pages of groups read when listing them.
const GROUP_PAGES: usize = 20;

/// Options of a MeWe target.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MeWeOptions {
    /// The group to post in, one of the groups you belong to. Left out: your own timeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-choices" = "groups"))]
    pub group: Option<String>,
}

/// Saved after each step: each uploaded photo, then the post.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// Media id → MeWe photo id.
    #[serde(default)]
    photos: BTreeMap<String, String>,
    /// Set before the post request: if its answer is lost, a restart must not post again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    posting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

pub struct MeWe {
    host: String,
}

impl Default for MeWe {
    fn default() -> Self {
        MeWe::new(HOST)
    }
}

impl MeWe {
    /// A connector talking to a stand-in instead of MeWe (tests).
    pub fn new(host: &str) -> MeWe {
        MeWe { host: host.trim_end_matches('/').into() }
    }

    fn get(&self, http: &reqwest::Client, path: &str, secret: &Value) -> reqwest::RequestBuilder {
        authed(http.get(format!("{}{path}", self.host)), secret)
    }

    async fn me(&self, http: &reqwest::Client, secret: &Value) -> Result<Value, ConnectorError> {
        send(self.get(http, "/api/dev/me", secret), false).await
    }
}

/// Every API request carries the app id; requests for a user carry their API token.
fn authed(req: reqwest::RequestBuilder, secret: &Value) -> reqwest::RequestBuilder {
    req.header("x-app-id", secret["app_id"].as_str().unwrap_or_default())
        .bearer_auth(secret["access_token"].as_str().unwrap_or_default())
}

/// Send a request. Every answer outside 2xx becomes a classified error carrying MeWe's own
/// message (`{"id": …, "message": …}`). `may_arrive`: a failure after the request may have reached
/// MeWe is `Unknown`.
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
        let said = body["message"].as_str().map(String::from).unwrap_or(text);
        let mut e = ConnectorError::from_status(NAME, status, &said, retry_after);
        if status == 420 {
            // "Enhance Your Calm": MeWe's rate limit.
            e.class = ErrorClass::Temporary;
            e.retry_after = e.retry_after.or(Some(60));
        }
        if status == 403
            && let Some(perms) = body["requiredPermissions"].as_array().filter(|a| !a.is_empty())
        {
            let perms: Vec<&str> = perms.iter().filter_map(Value::as_str).collect();
            e.hint = Some(format!(
                "The login did not grant {}. Check that your MeWe app has these permissions, then reconnect the account. Guide: {GUIDE}",
                perms.join(", ")
            ));
        }
        return Err(e);
    }
    if body.is_null() && !text.trim().is_empty() {
        return Err(ConnectorError::unknown(format!("{NAME} sent an answer that is not JSON")));
    }
    Ok(body)
}

fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("{NAME}'s answer had no {what}"))
}

#[async_trait]
impl Connector for MeWe {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "mewe".into(),
            name: NAME.into(),
            summary: "Posts text and photos to your MeWe timeline or to one of your MeWe groups".into(),
            login: LoginKind::Oauth,
            login_fields: vec![],
            oauth: Some(OauthInfo {
                scopes: vec!["user_profile".into(), "user_groups".into(), "post_content".into()],
                developer_portal: "https://dev.mewe.com".into(),
                client_id_label: "App ID".into(),
                client_secret_label: "API key".into(),
            }),
            // MeWe documents no limit; the value Postiz declares.
            text: TextRules { max: 63_206, counting: Counting::Chars, required: true },
            media: MediaRules {
                kinds: vec![MediaKind::Image],
                max_images: 10,
                max_videos: 0,
                mix: false,
                max_image_bytes: 20 * MB,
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
            options_schema: options_schema::<MeWeOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "MeWe must approve you before you can use its API: you apply to the MeWe Developer Program with your MeWe account, MeWe reviews the application, and only then can you create an app and get its app id and API key. Approval for individuals is not guaranteed, and without the keys this connector cannot connect.".into(),
                "Each login must also be approved by you in MeWe. If you come back to Sendcast before approving it, Sendcast says so and you connect again after approving.".into(),
                "MeWe's API token expires (at the time MeWe gives at login) and cannot be renewed: the account then shows \"reconnect\" and you log in again.".into(),
                "Posts carry text and photos only; MeWe's API takes no video uploads.".into(),
            ],
            setup_steps: vec![
                "Apply to MeWe's developer program at https://dev.mewe.com and wait until MeWe approves you.".into(),
                "In MeWe's developer portal create a Standalone app with the permissions user_profile, user_groups and post_content, and add {redirect_uri} as its redirect address.".into(),
                "Copy the app id and the API key MeWe issued and enter them in Sendcast as the App ID and API key.".into(),
                "Connect MeWe in Sendcast, sign in on MeWe and approve the request; then come back to Sendcast.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/mewe.provider.ts (read at b4b7d80, 2026-12-06)".into(),
                "siar: none; siar has no MeWe provider (checked at b77f938, 2026-12-06)".into(),
            ],
            hosts: vec!["mewe.com".into()],
        }
    }

    fn authorize_url(
        &self,
        app: &AppKeys,
        redirect_uri: &str,
        state: &str,
        _challenge: &str,
    ) -> Result<String, ConnectorError> {
        // MeWe's standalone login takes no PKCE challenge; `state` comes back unchanged.
        let url = reqwest::Url::parse_with_params(
            &format!("{}/login", self.host),
            &[("client_id", app.client_id.as_str()), ("redirect_uri", redirect_uri), ("state", state)],
        )
        .map_err(|e| ConnectorError::unknown(e.to_string()))?;
        Ok(url.to_string())
    }

    fn login_error_hint(&self, error: &str, _description: &str) -> Option<String> {
        (error == "access_denied")
            .then(|| "The request was refused on MeWe. Connect again and approve it in MeWe.".to_string())
    }

    /// `code` is the `loginRequestToken` MeWe put in the redirect address.
    async fn complete_login(
        &self,
        http: &reqwest::Client,
        app: &AppKeys,
        _redirect_uri: &str,
        code: &str,
        _verifier: &str,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        if code.is_empty() {
            return Err(ConnectorError::invalid("MeWe sent no login request token back"));
        }
        let t = send(
            http.get(format!("{}/api/dev/token", self.host))
                .query(&[("loginRequestToken", code)])
                .header("x-app-id", &app.client_id)
                .header("x-api-key", &app.client_secret),
            false,
        )
        .await?;
        let token = t["apiToken"].as_str().filter(|s| !s.is_empty());
        if t["pending"].as_bool() == Some(true) || token.is_none() {
            return Err(ConnectorError::invalid("the login is still waiting for your approval in MeWe").hint(
                "Nothing was saved and nothing failed on MeWe. Approve Sendcast's request in the MeWe app (its notifications), then connect again.",
            ));
        }
        let secret = json!({"access_token": token, "app_id": app.client_id, "expires_at": t["expiresAt"]});
        let me = self.me(http, &secret).await?;
        let id = me["userId"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| missing("user id"))?;
        let name = me["name"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| {
            format!("{} {}", me["firstName"].as_str().unwrap_or(""), me["lastName"].as_str().unwrap_or(""))
                .trim()
                .to_string()
        });
        let expires_in = t["expiresAt"]
            .as_str()
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|at| at.timestamp() - chrono::Utc::now().timestamp());
        Ok(vec![NewAccount {
            external_id: id.to_string(),
            name,
            handle: me["handle"].as_str().filter(|s| !s.is_empty()).map(String::from),
            picture: me["profilePhoto"]["small"].as_str().filter(|s| s.starts_with("http")).map(String::from),
            secret,
            expires_in,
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
        self.me(http, secret).await.map(|_| ())
    }

    async fn choices(
        &self,
        cx: &ValidateCx<'_>,
        source: &str,
        _options: &Value,
    ) -> Result<Vec<Choice>, ConnectorError> {
        if source != "groups" {
            return Ok(vec![]);
        }
        let secret = cx
            .secret
            .ok_or_else(|| ConnectorError::credentials("no API token is stored for this account"))?;
        let mut out = vec![];
        let mut path = "/api/dev/groups".to_string();
        for _ in 0..GROUP_PAGES {
            let page = send(self.get(cx.http, &path, secret), false).await?;
            for g in page["groups"].as_array().into_iter().flatten() {
                if let Some(id) = g["groupId"].as_str() {
                    out.push(Choice::new(id, g["name"].as_str().unwrap_or(id)));
                }
            }
            match page["nextPage"].as_str().filter(|n| n.starts_with('/')) {
                Some(next) => path = next.to_string(),
                None => break,
            }
        }
        Ok(out)
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let o: MeWeOptions = serde_json::from_value(content.options.clone()).unwrap_or_default();
        match o.group {
            Some(g) if g.trim().is_empty() => vec![
                Problem::new("group_empty", "The group is empty")
                    .at("options.group")
                    .hint("Choose one of your groups, or leave the option out to post to your timeline."),
            ],
            _ => vec![],
        }
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let Some(id) = progress.id.clone() {
            return Ok(Outcome::Published { id, url: progress.url.clone() });
        }
        let o: MeWeOptions = serde_json::from_value(cx.content.options.clone()).unwrap_or_default();
        let part = cx
            .content
            .parts
            .first()
            .cloned()
            .ok_or_else(|| ConnectorError::invalid("the target has no text"))?;

        // 1. Upload each photo not uploaded yet, saving its id.
        for f in part.media.iter().filter(|m| m.kind == MediaKind::Image) {
            if progress.photos.contains_key(&f.id) {
                continue;
            }
            let reader = f.reader(READ_CHUNK).await?;
            let file = reqwest::multipart::Part::stream_with_length(
                reqwest::Body::wrap_stream(reader.into_stream()),
                f.size,
            )
            .file_name(f.name.clone())
            .mime_str(&f.mime)
            .map_err(|e| ConnectorError::unknown(e.to_string()))?;
            let r = send(
                authed(cx.http.post(format!("{}/api/dev/photo/upload", self.host)), &cx.secret)
                    .multipart(reqwest::multipart::Form::new().part("file", file)),
                false,
            )
            .await
            .map_err(|mut e| {
                e.message = format!("uploading {}: {}", f.name, e.message);
                e
            })?;
            let id =
                r["id"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| missing("photo id"))?.to_string();
            progress.photos.insert(f.id.clone(), id);
            cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        }

        // 2. The post: to a group, or to the timeline. MeWe answers 204 with no post id.
        let mut body = json!({"text": part.text});
        let ids: Vec<&str> =
            part.media.iter().filter_map(|m| progress.photos.get(&m.id)).map(String::as_str).collect();
        if !ids.is_empty() {
            // A comma-separated list of photo ids, as MeWe's API reference describes it.
            body["uploadedPhotoIds"] = json!(ids.join(","));
        }
        let (path, id, url) = match o.group.as_deref().filter(|g| !g.trim().is_empty()) {
            Some(g) => (
                format!("/api/dev/group/{g}/post"),
                format!("group:{g}:{}", cx.content.target_id),
                format!("https://mewe.com/group/{g}"),
            ),
            None => (
                "/api/dev/me/post".to_string(),
                format!("timeline:{}", cx.content.target_id),
                match cx.account.handle.as_deref() {
                    Some(h) => format!("https://mewe.com/{h}/posts"),
                    None => "https://mewe.com".to_string(),
                },
            ),
        };
        progress.posting = true;
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        let answer =
            send(authed(cx.http.post(format!("{}{path}", self.host)), &cx.secret).json(&body), true).await;
        if let Err(e) = answer {
            if e.class != ErrorClass::Unknown {
                // Refused, so nothing is public: a retry may post it.
                progress.posting = false;
                cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
            }
            return Err(e);
        }
        progress.posting = false;
        progress.id = Some(id.clone());
        progress.url = Some(url.clone());
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        Ok(Outcome::Published { id, url: Some(url) })
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.posting && p.id.is_none()
    }
}

#[cfg(test)]
mod tests;
