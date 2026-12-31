//! Skool: no public API. The connector sends the two session cookie values the person copies
//! from their signed-in browser (`auth_token`, `client_id`) to the endpoints Skool's own web app
//! uses, as Postiz does. A post has a title, text and images and goes to a group and, optionally,
//! one of the group's categories. Guide: `docs/connectors/skool.md`.

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::media::MediaKind;

const NAME: &str = "Skool";
pub const API: &str = "https://api2.skool.com";
pub const WWW: &str = "https://www.skool.com";
const GUIDE: &str = "docs/connectors/skool.md";
const MB: u64 = 1024 * 1024;
const READ_CHUNK: usize = 256 * 1024;
/// The cookie values a connection needs, in the order the form asks for them.
pub const COOKIES: [&str; 2] = ["auth_token", "client_id"];

/// Options of a Skool target.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkoolOptions {
    /// The post's title (Skool requires one).
    pub title: String,
    /// The group to post in, one of the groups the account belongs to.
    #[schemars(extend("x-choices" = "groups"))]
    pub group: String,
    /// The group's category (Skool calls it a label). Leave out for the group's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-choices" = "categories"))]
    pub category: Option<String>,
}

/// Saved after each step: each file record and upload, then the post.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// Media id → its file on Skool.
    #[serde(default)]
    files: BTreeMap<String, FileUp>,
    /// Set while the post request is out: if its answer is lost, a restart must not post again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    posting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    post: Option<Posted>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct FileUp {
    id: String,
    /// Whether the bytes reached the storage address Skool gave.
    #[serde(default)]
    uploaded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Posted {
    id: String,
    url: String,
}

pub struct Skool {
    api: String,
    www: String,
}

impl Default for Skool {
    fn default() -> Self {
        Skool::new(API, WWW)
    }
}

impl Skool {
    /// A connector talking to stand-ins instead of Skool (tests).
    pub fn new(api: &str, www: &str) -> Skool {
        Skool { api: api.trim_end_matches('/').into(), www: www.trim_end_matches('/').into() }
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{path}", self.api)
    }

    async fn me(&self, http: &reqwest::Client, cookie: &str) -> Result<Value, ConnectorError> {
        send(http.get(self.url("self")).header("cookie", cookie), Step::Other).await
    }

    /// The groups the account belongs to (the first 100).
    async fn groups(
        &self,
        http: &reqwest::Client,
        cookie: &str,
        user: &str,
    ) -> Result<Vec<Choice>, ConnectorError> {
        let v = send(
            http.get(self.url(&format!("users/{user}/groups")))
                .query(&[("offset", "0"), ("limit", "100")])
                .header("cookie", cookie),
            Step::Other,
        )
        .await?;
        Ok(v["groups"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|g| {
                let id = id_text(&g["id"])?;
                let name =
                    g["metadata"]["display_name"].as_str().or(g["name"].as_str()).unwrap_or(&id).to_string();
                Some(Choice::new(id, name))
            })
            .collect())
    }

    /// The categories (labels) of a group: the group lists their ids, each is read for its name.
    async fn categories(
        &self,
        http: &reqwest::Client,
        cookie: &str,
        group: &str,
    ) -> Result<Vec<Choice>, ConnectorError> {
        let g = send(http.get(self.url(&format!("groups/{group}"))).header("cookie", cookie), Step::Other)
            .await?;
        let ids: Vec<String> = g["metadata"]["labels"]
            .as_str()
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        let mut out = vec![];
        for id in ids {
            let l = send(http.get(self.url(&format!("labels/{id}"))).header("cookie", cookie), Step::Other)
                .await?;
            let name = l["metadata"]["display_name"].as_str().unwrap_or(&id).to_string();
            out.push(Choice::new(id_text(&l["id"]).unwrap_or(id), name));
        }
        Ok(out)
    }

    /// Create a file record, then stream the bytes to the address Skool gives for it.
    async fn upload(
        &self,
        cx: &mut PublishCx,
        progress: &mut Progress,
        cookie: &str,
        f: &MediaFile,
    ) -> Result<(), ConnectorError> {
        let record = send(
            cx.http.post(self.url("files")).header("cookie", cookie).json(&json!({
                "file_name": f.name,
                "content_type": f.mime,
                "content_length": f.size,
                "content_disposition": "",
                "ref": "",
                "owner_id": cx.account.external_id,
                "large_thumbnail": false,
            })),
            Step::Other,
        )
        .await?;
        let id = record["file"]["id"].as_str().ok_or_else(|| missing("a file id"))?.to_string();
        let write_url = record["write_url"].as_str().ok_or_else(|| missing("an upload address"))?;
        progress.files.insert(f.id.clone(), FileUp { id, uploaded: false });
        save(cx, progress)?;

        let reader = f.reader(READ_CHUNK).await?;
        let mut put = cx
            .http
            .put(write_url)
            .header("content-type", record["content_type"].as_str().unwrap_or(&f.mime))
            .header("content-length", f.size)
            .body(reqwest::Body::wrap_stream(reader.into_stream()));
        if let Some(acl) = record["acl"].as_str().filter(|a| !a.is_empty()) {
            put = put.header("x-amz-acl", acl);
        }
        let resp = put.send().await.map_err(|e| ConnectorError::from_reqwest(NAME, &e))?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            let body = crate::connectors::errors::read_text(resp).await.unwrap_or_default();
            let mut e = ConnectorError::from_status(NAME, status, &body, None);
            // A storage address that is refused or expired: a retry asks Skool for a new one.
            if status == 403 {
                e.class = ErrorClass::Temporary;
            }
            e.message = format!("uploading {}: {}", f.name, e.message);
            return Err(e);
        }
        if let Some(u) = progress.files.get_mut(&f.id) {
            u.uploaded = true;
        }
        save(cx, progress)
    }
}

/// An id Skool gives as text or as a number.
fn id_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn save(cx: &mut PublishCx, progress: &Progress) -> Result<(), ConnectorError> {
    cx.save_progress(serde_json::to_value(progress).unwrap_or_default())
}

fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("{NAME}'s answer had no {what}"))
}

/// The `Cookie` header for stored or entered cookie values. Never put it in a message.
fn cookie_header(values: &Value) -> Result<String, ConnectorError> {
    let get = |k: &str| values.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("");
    if let Some(gone) = COOKIES.iter().find(|k| get(k).is_empty()) {
        return Err(ConnectorError::invalid(format!("The Skool cookie value {gone} is missing")).hint(
            format!(
                "Copy both cookie values, auth_token and client_id, from your browser. Setup guide: {GUIDE}"
            ),
        ));
    }
    Ok(format!("auth_token={}; client_id={}", get("auth_token"), get("client_id")))
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    /// Creating the post: a lost answer leaves the outcome unknown.
    Post,
    Other,
}

const RECONNECT: &str = "Skool no longer accepts the saved cookie. Sign in to Skool in your browser, copy fresh auth_token and client_id values and reconnect the account.";

/// Send a request to Skool and classify its answer. Skool documents no error format; the posting
/// rules it enforces are recognised by the phrases Postiz recognises.
async fn send(req: reqwest::RequestBuilder, step: Step) -> Result<Value, ConnectorError> {
    let resp = match req.send().await {
        Ok(r) => r,
        // The post may have arrived before the connection failed; only a refused connection proves
        // it did not.
        Err(e) if step == Step::Post && !e.is_connect() => {
            return Err(ConnectorError::unknown(format!(
                "{NAME} did not answer the post request ({}); check the group on Skool before retrying",
                crate::connectors::errors::plain(&e)
            )));
        }
        Err(e) => return Err(ConnectorError::from_reqwest(NAME, &e)),
    };
    let status = resp.status().as_u16();
    let retry_after = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    let text = crate::connectors::errors::read_text(resp)
        .await
        .map_err(|e| ConnectorError::from_reqwest(NAME, &e))?;
    if !(200..300).contains(&status) {
        return Err(classify(status, &text, retry_after, step));
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text)
        .map_err(|_| ConnectorError::unknown(format!("{NAME} sent an answer that is not JSON")))
}

fn classify(status: u16, body: &str, retry_after: Option<u64>, step: Step) -> ConnectorError {
    let mut e = ConnectorError::from_status(NAME, status, body, retry_after);
    let lower = body.to_lowercase();
    let closed = lower.contains("must be admin or level");
    let label = lower.contains("cannot post to this label");
    if closed || label {
        e.class = ErrorClass::Invalid;
        let why = if closed {
            "members cannot post in this category (only admins or members above a level can)"
        } else {
            "this category does not take posts from you"
        };
        e.message = format!("Skool refused the post: {why}. {}", e.message);
        e.hint =
            Some("Choose another category, or leave the category out to use the group's default.".into());
        return e;
    }
    // Skool documents no status codes. A refusal that names no posting rule is treated as a session
    // Skool no longer accepts, so the account shows "reconnect".
    if status == 401 || status == 403 {
        e.class = ErrorClass::Credentials;
        e.hint = Some(if step == Step::Post {
            format!(
                "{RECONNECT} If the cookie is fresh, check that the account is a member of the group. Setup guide: {GUIDE}"
            )
        } else {
            format!("{RECONNECT} Setup guide: {GUIDE}")
        });
    }
    e
}

#[async_trait]
impl Connector for Skool {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "skool".into(),
            name: NAME.into(),
            summary: "Posts a title, text and images to a Skool group you belong to, using your browser session".into(),
            login: LoginKind::Credentials,
            login_fields: vec![
                Field::new(
                    "auth_token",
                    "auth_token cookie",
                    FieldKind::Secret,
                    true,
                    "The value of the auth_token cookie of skool.com, copied from your browser's developer tools",
                ),
                Field::new(
                    "client_id",
                    "client_id cookie",
                    FieldKind::Secret,
                    true,
                    "The value of the client_id cookie of skool.com, copied from the same place",
                ),
            ],
            oauth: None,
            text: TextRules { max: 5000, counting: Counting::Chars, required: true },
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
            processing_timeout_secs: 60,
            options_schema: options_schema::<SkoolOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "Skool has no public API. This connector signs in with your browser's session cookie and uses the same requests as Skool's own website, which can change without notice.".into(),
                "Skool may treat this as a breach of its terms and act against the account, up to closing it. Use it only if you accept that risk.".into(),
                "The cookie stops working when you sign out of Skool or the session ends. The account then shows \"reconnect\" and you copy a fresh cookie.".into(),
            ],
            setup_steps: vec![
                "Sign in to https://www.skool.com in a desktop browser (Chrome, Edge, Firefox or Safari) with the account you will post from.".into(),
                "Open the browser's developer tools: F12, or Cmd+Option+I on a Mac (in Safari first turn on Settings → Advanced → Show features for web developers).".into(),
                "Open the cookies of skool.com: in Chrome and Edge Application → Storage → Cookies → https://www.skool.com; in Firefox and Safari Storage → Cookies → https://www.skool.com.".into(),
                "Find the cookie named auth_token, double-click its Value and copy it into the auth_token field here.".into(),
                "Find the cookie named client_id, copy its Value the same way into the client_id field, and connect. Sendcast checks the values with Skool before saving.".into(),
                "Close the developer tools without signing out of Skool: signing out ends the session and the cookie with it.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/skool.provider.ts (read at b4b7d80, 2026-12-05)".into(),
                "Postiz libraries/nestjs-libraries/src/dtos/posts/providers-settings/skool.dto.ts (read at b4b7d80, 2026-12-05)".into(),
                "Postiz apps/extension/src/providers/list/skool.provider.ts (read at b4b7d80, 2026-12-05)".into(),
                "Postiz apps/frontend/src/components/new-launch/providers/skool/skool.provider.tsx (read at b4b7d80, 2026-12-05)".into(),
                "siar: no Skool provider in rust/src/providers (checked at b77f938, 2026-12-05)".into(),
            ],
            hosts: vec!["api2.skool.com".into(), "the file storage address Skool returns for each upload".into()],
        }
    }

    async fn connect_credentials(
        &self,
        http: &reqwest::Client,
        fields: &Value,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let cookie = cookie_header(fields)?;
        let me = self.me(http, &cookie).await?;
        let id = me["id"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| missing("user id"))?;
        let full = format!(
            "{} {}",
            me["first_name"].as_str().unwrap_or_default(),
            me["last_name"].as_str().unwrap_or_default()
        );
        let handle = me["name"].as_str().filter(|s| !s.is_empty()).map(String::from);
        let name = Some(full.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| handle.clone())
            .unwrap_or_else(|| "Skool account".into());
        let text = |k: &str| fields[k].as_str().unwrap_or_default().trim().to_string();
        Ok(vec![NewAccount {
            external_id: id.to_string(),
            name,
            handle,
            picture: me["metadata"]["picture_profile"].as_str().filter(|s| !s.is_empty()).map(String::from),
            secret: json!({"auth_token": text("auth_token"), "client_id": text("client_id")}),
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
        let cookie = cookie_header(secret).map_err(|e| ConnectorError::credentials(e.message))?;
        self.me(http, &cookie).await.map(|_| ())
    }

    async fn choices(
        &self,
        cx: &ValidateCx<'_>,
        source: &str,
        options: &Value,
    ) -> Result<Vec<Choice>, ConnectorError> {
        let secret = cx
            .secret
            .ok_or_else(|| ConnectorError::credentials("no Skool cookie is stored for this account"))?;
        let cookie = cookie_header(secret).map_err(|e| ConnectorError::credentials(e.message))?;
        match source {
            "groups" => self.groups(cx.http, &cookie, &cx.account.external_id).await,
            "categories" => match options["group"].as_str().map(str::trim).filter(|g| !g.is_empty()) {
                Some(group) => self.categories(cx.http, &cookie, group).await,
                None => {
                    Err(ConnectorError::invalid("Choose the group first: its categories are listed for it"))
                }
            },
            _ => Ok(vec![]),
        }
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let Some(p) = &progress.post {
            return Ok(Outcome::Published { id: p.id.clone(), url: Some(p.url.clone()) });
        }
        let cookie = cookie_header(&cx.secret).map_err(|e| ConnectorError::credentials(e.message))?;
        let opts: SkoolOptions = serde_json::from_value(cx.content.options.clone())
            .map_err(|e| ConnectorError::invalid(format!("Skool options: {e}")))?;
        let part = cx
            .content
            .parts
            .first()
            .cloned()
            .ok_or_else(|| ConnectorError::invalid("the target has no content"))?;

        for f in part.media.iter().filter(|m| m.kind == MediaKind::Image) {
            if !progress.files.get(&f.id).is_some_and(|u| u.uploaded) {
                self.upload(cx, &mut progress, &cookie, f).await?;
            }
        }
        let attachments: Vec<&str> =
            part.media.iter().filter_map(|m| progress.files.get(&m.id)).map(|u| u.id.as_str()).collect();

        let mut metadata = json!({
            "title": opts.title.trim(),
            "content": part.text,
            "attachments": attachments.join(","),
            "action": 0,
            "video_ids": "",
        });
        if let Some(c) = opts.category.as_deref().map(str::trim).filter(|c| !c.is_empty() && *c != "none") {
            metadata["labels"] = json!(c);
        }
        let body = json!({"post_type": "generic", "group_id": opts.group.trim(), "metadata": metadata});
        progress.posting = true;
        save(cx, &progress)?;
        let answer = send(
            cx.http
                .post(self.url("posts"))
                .query(&[("follow", "true")])
                .header("cookie", &cookie)
                .json(&body),
            Step::Post,
        )
        .await;
        let r = match answer {
            Ok(r) => r,
            Err(e) if e.class == ErrorClass::Unknown => return Err(e),
            Err(e) => {
                // Refused, so nothing is public: a retry may post.
                progress.posting = false;
                save(cx, &progress)?;
                return Err(e);
            }
        };
        let id = match &r["id"] {
            Value::String(s) if !s.is_empty() => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => return Err(missing("the new post's id")),
        };
        // The address uses the group's slug when Skool gives one with the post, its id otherwise.
        let group = r["group"]["name"].as_str().unwrap_or(opts.group.trim()).to_string();
        let url = match r["name"].as_str().filter(|n| !n.is_empty()) {
            Some(slug) => format!("{}/{group}/{slug}", self.www),
            None => format!("{}/{group}", self.www),
        };
        progress.posting = false;
        progress.post = Some(Posted { id: id.clone(), url: url.clone() });
        save(cx, &progress)?;
        Ok(Outcome::Published { id, url: Some(url) })
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.posting && p.post.is_none()
    }
}

#[cfg(test)]
mod tests;
