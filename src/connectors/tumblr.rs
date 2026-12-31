//! Tumblr: a browser login with the person's own Tumblr app (OAuth 2, scopes `basic write
//! offline_access`). Every blog the login can post to is offered, and the person chooses which to
//! connect; each becomes its own account. A target becomes one post in the Neue Post Format (NPF):
//! an optional heading, the text as paragraphs, images and one video sent in the same multipart
//! request, and tags. Guide: `docs/connectors/tumblr.md`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::errors::send_json;
use super::*;
use crate::error::Problem;
use crate::media::MediaKind;

const NAME: &str = "Tumblr";
pub const WWW: &str = "https://www.tumblr.com";
pub const API: &str = "https://api.tumblr.com";
const SCOPES: &str = "basic write offline_access";
const MB: u64 = 1024 * 1024;
const READ_CHUNK: usize = 256 * 1024;
/// Longest NPF text block, in Unicode code points.
pub const TEXT_BLOCK: usize = 4096;

/// Options of a Tumblr target.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TumblrOptions {
    /// Tags for the post, without `#`. Tumblr separates tags with commas, so a tag cannot hold one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// A heading shown above the text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Published at once (default), saved as a draft, published privately, or added to the queue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<TumblrState>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TumblrState {
    Published,
    Draft,
    Private,
    Queue,
}

impl TumblrState {
    fn as_str(self) -> &'static str {
        match self {
            TumblrState::Published => "published",
            TumblrState::Draft => "draft",
            TumblrState::Private => "private",
            TumblrState::Queue => "queue",
        }
    }
}

/// Saved around the one request that creates the post (media travel inside it).
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// Set just before the post is sent: if the answer is lost, a restart must not send it again.
    #[serde(default)]
    posting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    post: Option<String>,
}

pub struct Tumblr {
    www: String,
    api: String,
}

impl Default for Tumblr {
    fn default() -> Self {
        Tumblr::new(WWW, API)
    }
}

impl Tumblr {
    /// A connector talking to stand-ins instead of Tumblr (tests).
    pub fn new(www: &str, api: &str) -> Tumblr {
        Tumblr { www: www.trim_end_matches('/').into(), api: api.trim_end_matches('/').into() }
    }

    async fn user_info(&self, http: &reqwest::Client, access: &str) -> Result<Value, ConnectorError> {
        send_json(NAME, http.get(format!("{}/v2/user/info", self.api)).bearer_auth(access))
            .await
            .map_err(|e| classify(e, false))
    }

    async fn token(&self, http: &reqwest::Client, form: &[(&str, &str)]) -> Result<Value, ConnectorError> {
        send_json(NAME, http.post(format!("{}/v2/oauth2/token", self.api)).form(form)).await.map_err(
            |mut e| {
                // A refused code or refresh token means the login must be done again.
                if e.class == ErrorClass::Invalid {
                    e.class = ErrorClass::Credentials;
                }
                e
            },
        )
    }
}

/// The blog's address of a post.
pub fn post_url(blog: &str, id: &str) -> String {
    format!("https://www.tumblr.com/{blog}/{id}")
}

fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("{NAME}'s answer had no {what}"))
}

/// Tumblr's own words from an error body: the `errors[].title` (with its subcode) or `meta.msg`.
fn said(text: &str) -> String {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return text.to_string() };
    let list: Vec<String> = v["errors"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    let t = e["title"].as_str().or(e["detail"].as_str())?;
                    Some(match e["code"].as_u64() {
                        Some(c) => format!("{t} ({c})"),
                        None => t.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    if !list.is_empty() {
        return list.join("; ");
    }
    v["meta"]["msg"].as_str().map(String::from).unwrap_or_else(|| text.to_string())
}

/// Add what the person can do about Tumblr's subcodes. `posting`: the error came from creating a
/// post.
fn classify(mut e: ConnectorError, posting: bool) -> ConnectorError {
    let has = |code: &str| e.message.contains(&format!("({code})"));
    if has("8023") || has("8004") || has("8011") {
        e.hint = Some("Tumblr's daily limit for this account is reached; publish again tomorrow.".into());
    } else if has("8010") {
        // Another video is still being transcoded: this clears on its own.
        e.class = ErrorClass::Temporary;
        e.retry_after = e.retry_after.or(Some(120));
    } else if has("8022") {
        e.hint = Some("The blog's queue is full (1,000 posts); publish or delete queued posts first.".into());
    } else if posting && e.message.contains(" answered 404") {
        e.hint = Some(
            "Tumblr no longer finds this blog; it may have been renamed or deleted. Reconnect it.".into(),
        );
    }
    e
}

/// The text as NPF text blocks: paragraphs split on blank lines, each at most 4,096 code points.
pub fn text_blocks(text: &str) -> Vec<Value> {
    let mut out = vec![];
    for para in text.split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
        let chars: Vec<char> = para.chars().collect();
        for chunk in chars.chunks(TEXT_BLOCK) {
            out.push(json!({"type": "text", "text": chunk.iter().collect::<String>()}));
        }
    }
    out
}

#[async_trait]
impl Connector for Tumblr {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "tumblr".into(),
            name: NAME.into(),
            summary: "Posts text, images and video with tags to the Tumblr blogs you choose".into(),
            login: LoginKind::Oauth,
            login_fields: vec![],
            oauth: Some(OauthInfo {
                scopes: SCOPES.split(' ').map(String::from).collect(),
                developer_portal: "https://www.tumblr.com/oauth/apps".into(),
                client_id_label: "OAuth Consumer Key".into(),
                client_secret_label: "Secret Key".into(),
            }),
            text: TextRules { max: 100_000, counting: Counting::Chars, required: false },
            media: MediaRules {
                kinds: vec![MediaKind::Image, MediaKind::Video],
                max_images: 30,
                max_videos: 1,
                mix: true,
                max_image_bytes: 10 * MB,
                max_video_bytes: 500 * MB,
                max_video_secs: Some(10 * 60),
                image_types: vec!["image/jpeg".into(), "image/png".into(), "image/gif".into()],
                video_types: vec!["video/mp4".into()],
                max_documents: 0,
                max_document_bytes: 0,
                documents_mix: false,
                public_links: vec![],
            },
            thread: None,
            processing_timeout_secs: 60,
            options_schema: options_schema::<TumblrOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "Tumblr does not review apps: any Tumblr account can register one, and it works at once.".into(),
                "Tumblr limits each account to 250 posts, 250 images, 20 videos and 60 minutes of video a day, and each app to 1,000 requests an hour and 5,000 a day.".into(),
                "Access lasts about 40 minutes and Sendcast renews it with a refresh token. Tumblr replaces the refresh token at each renewal, so if you connect several blogs from one login and one blog's renewal fails, reconnect and choose all those blogs again.".into(),
            ],
            setup_steps: vec![
                "Open https://www.tumblr.com/oauth/apps and choose Register application.".into(),
                "Fill in the application name, website, description and email, and enter your Sendcast address as the Default callback URL.".into(),
                "Enter {redirect_uri} as the OAuth2 redirect URL, then register the application.".into(),
                "Copy the OAuth Consumer Key and the Secret Key into Sendcast.".into(),
            ],
            app_family: None,
            choose_accounts: true,
            guide: "docs/connectors/tumblr.md".into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/tumblr.provider.ts (read at b4b7d80, 2026-12-06)".into(),
                "siar: no Tumblr provider in rust/src/providers/ (checked at b77f938, 2026-12-06)".into(),
            ],
            hosts: vec!["www.tumblr.com".into(), "api.tumblr.com".into()],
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
            &format!("{}/oauth2/authorize", self.www),
            &[
                ("client_id", app.client_id.as_str()),
                ("response_type", "code"),
                ("scope", SCOPES),
                ("state", state),
                ("redirect_uri", redirect_uri),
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
        let token = self
            .token(
                http,
                &[
                    ("grant_type", "authorization_code"),
                    ("code", code),
                    ("client_id", &app.client_id),
                    ("client_secret", &app.client_secret),
                    ("redirect_uri", redirect_uri),
                ],
            )
            .await?;
        let granted = token["scope"].as_str().unwrap_or(SCOPES);
        if !granted.split([' ', ',']).any(|s| s == "write") {
            return Err(ConnectorError::invalid("Tumblr did not grant permission to post (write)")
                .hint("Allow Sendcast to post on your behalf when Tumblr asks, then connect again."));
        }
        let access = token["access_token"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| missing("access token"))?;
        let info = self.user_info(http, access).await?;
        let blogs = info["response"]["user"]["blogs"].as_array().cloned().unwrap_or_default();
        if blogs.is_empty() {
            return Err(ConnectorError::invalid("This Tumblr account has no blog it can post to"));
        }
        let secret = json!({
            "access_token": access,
            "refresh_token": token["refresh_token"],
        });
        Ok(blogs
            .iter()
            .filter_map(|b| {
                let name = b["name"].as_str().filter(|s| !s.is_empty())?;
                // The uuid stays the same when a blog is renamed; the name is the fallback.
                let id = b["uuid"].as_str().filter(|s| !s.is_empty()).unwrap_or(name);
                Some(NewAccount {
                    external_id: id.to_string(),
                    name: b["title"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or(name).to_string(),
                    handle: Some(name.to_string()),
                    picture: Some(format!("{API}/v2/blog/{name}.tumblr.com/avatar/128")),
                    secret: secret.clone(),
                    expires_in: token["expires_in"].as_i64(),
                    has_refresh: token["refresh_token"].is_string(),
                    settings: json!({"blog": name, "url": b["url"], "primary": b["primary"].as_bool().unwrap_or(false)}),
                })
            })
            .collect())
    }

    async fn refresh(
        &self,
        http: &reqwest::Client,
        app: Option<&AppKeys>,
        secret: &Value,
    ) -> Result<Option<Renewed>, ConnectorError> {
        let Some(rt) = secret["refresh_token"].as_str() else { return Ok(None) };
        let app = app.ok_or_else(|| ConnectorError::credentials("the Tumblr app keys are missing"))?;
        let token = self
            .token(
                http,
                &[
                    ("grant_type", "refresh_token"),
                    ("refresh_token", rt),
                    ("client_id", &app.client_id),
                    ("client_secret", &app.client_secret),
                ],
            )
            .await
            .map_err(|e| {
                e.hint(
                    "Tumblr refused to renew access. If several blogs were connected from one login, renewing one replaces the others' refresh token: reconnect and choose all those blogs again.",
                )
            })?;
        let access = token["access_token"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| missing("access token"))?;
        // Tumblr answers a renewal with a new refresh token; keep the old one only if none came.
        let new_rt = token["refresh_token"].as_str().unwrap_or(rt);
        Ok(Some(Renewed {
            secret: json!({"access_token": access, "refresh_token": new_rt}),
            expires_in: token["expires_in"].as_i64(),
            has_refresh: true,
        }))
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        _account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        self.user_info(http, secret["access_token"].as_str().unwrap_or_default()).await.map(|_| ())
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let options: TumblrOptions = serde_json::from_value(content.options.clone()).unwrap_or_default();
        let mut problems = vec![];
        for (i, t) in options.tags.iter().enumerate() {
            if t.contains(',') {
                problems.push(
                    Problem::new(
                        "tag_has_comma",
                        format!("The tag '{t}' holds a comma; Tumblr separates tags with commas"),
                    )
                    .at(format!("options.tags[{i}]"))
                    .hint("Split it into two tags or remove the comma."),
                );
            }
        }
        let empty = content.parts.iter().all(|p| p.text.trim().is_empty() && p.media.is_empty())
            && options.title.as_deref().is_none_or(|t| t.trim().is_empty());
        if empty {
            problems.push(
                Problem::new("empty_post", "A Tumblr post needs text, a title or media").at("parts[0]"),
            );
        }
        problems
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        let blog = cx.account.settings["blog"]
            .as_str()
            .or(cx.account.handle.as_deref())
            .unwrap_or(&cx.account.external_id)
            .to_string();
        if let Some(id) = &progress.post {
            return Ok(Outcome::Published { url: Some(post_url(&blog, id)), id: id.clone() });
        }
        if progress.posting {
            return Err(ConnectorError::unknown(
                "A post was sent to Tumblr but its answer was lost; check the blog before publishing again",
            ));
        }
        let auth = cx.bearer()?;
        let options: TumblrOptions = serde_json::from_value(cx.content.options.clone()).unwrap_or_default();
        let part = cx.content.parts.first().cloned().unwrap_or(Part { text: String::new(), media: vec![] });

        let mut content = vec![];
        if let Some(t) = options.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            content.push(json!({"type": "text", "subtype": "heading1", "text": t}));
        }
        content.extend(text_blocks(&part.text));
        let mut form = reqwest::multipart::Form::new();
        let mut files = vec![];
        for (i, m) in part.media.iter().enumerate() {
            let identifier = format!("media-{i}");
            let mut media = json!({"type": m.mime, "identifier": identifier});
            if let (Some(w), Some(h)) = (m.width, m.height) {
                media["width"] = json!(w);
                media["height"] = json!(h);
            }
            match m.kind {
                MediaKind::Video => {
                    content.push(json!({"type": "video", "provider": "tumblr", "media": media}))
                }
                _ => {
                    let mut block = json!({"type": "image", "media": [media]});
                    if let Some(alt) = m.alt.as_deref().filter(|a| !a.trim().is_empty()) {
                        block["alt_text"] = json!(alt);
                    }
                    content.push(block);
                }
            }
            files.push((identifier, m.clone()));
        }
        let mut body = json!({
            "content": content,
            "state": options.state.unwrap_or(TumblrState::Published).as_str(),
        });
        let tags: Vec<&str> =
            options.tags.iter().map(|t| t.trim().trim_start_matches('#')).filter(|t| !t.is_empty()).collect();
        if !tags.is_empty() {
            body["tags"] = json!(tags.join(","));
        }

        let url = format!("{}/v2/blog/{}/posts", self.api, cx.account.external_id);
        let req = if files.is_empty() {
            cx.http.post(&url).header("authorization", &auth).json(&body)
        } else {
            let json_part = reqwest::multipart::Part::text(body.to_string())
                .mime_str("application/json")
                .map_err(|e| ConnectorError::unknown(e.to_string()))?;
            form = form.part("json", json_part);
            for (identifier, m) in &files {
                let reader = m.reader(READ_CHUNK).await?;
                let file = reqwest::multipart::Part::stream_with_length(
                    reqwest::Body::wrap_stream(reader.into_stream()),
                    m.size,
                )
                .file_name(m.name.clone())
                .mime_str(&m.mime)
                .map_err(|e| ConnectorError::unknown(e.to_string()))?;
                form = form.part(identifier.clone(), file);
            }
            cx.http.post(&url).header("authorization", &auth).multipart(form)
        };

        progress.posting = true;
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) if e.is_connect() => {
                progress.posting = false;
                cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                return Err(ConnectorError::from_reqwest(NAME, &e));
            }
            Err(e) => {
                return Err(ConnectorError::unknown(format!(
                    "{NAME}: {}; the post may or may not have been created",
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
        let text = crate::connectors::errors::read_text(resp).await.unwrap_or_default();
        if !(200..300).contains(&status) {
            // Refused: Tumblr created nothing, so a retry may send it again.
            progress.posting = false;
            cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
            return Err(classify(ConnectorError::from_status(NAME, status, &said(&text), retry_after), true));
        }
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let r = &v["response"];
        let id = r["id_string"]
            .as_str()
            .map(String::from)
            .or_else(|| r["id"].as_str().map(String::from))
            .or_else(|| r["id"].as_u64().map(|n| n.to_string()))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| missing("id for the new post; it may be on the blog"))?;
        progress.post = Some(id.clone());
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        Ok(Outcome::Published { url: Some(post_url(&blog, &id)), id })
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.posting && p.post.is_none()
    }
}

#[cfg(test)]
mod tests;
