//! LinkedIn personal profile (design decision 10): a browser login with the person's own app
//! ("Sign In with LinkedIn using OpenID Connect" and "Share on LinkedIn"), then the versioned
//! Posts API with images and video uploaded first. Guide: `docs/connectors/linkedin.md`.

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::errors::send_json;
use super::*;
use crate::error::Problem;
use crate::media::MediaKind;

const NAME: &str = "LinkedIn";
pub const WWW: &str = "https://www.linkedin.com";
pub const API: &str = "https://api.linkedin.com";
/// The Posts API version (`LinkedIn-Version`, YYYYMM) this connector was checked against.
const VERSION: &str = "202611";
const SCOPES: &str = "openid profile w_member_social";
const MB: u64 = 1024 * 1024;
/// Part of a video read at a time while it is sent.
const READ_CHUNK: usize = 1024 * 1024;

/// Options of a LinkedIn target.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkedInOptions {
    /// Who can see the post: anyone (default), or only your connections.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<LinkedInVisibility>,
    /// A title for a video post.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_title: Option<String>,
    /// The title shown on a document carousel; the file name when not set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document_title: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LinkedInVisibility {
    Public,
    Connections,
}

/// Saved after each step. Uploads are invisible on LinkedIn until a post refers to them.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// Media id → LinkedIn image URN.
    #[serde(default)]
    images: BTreeMap<String, String>,
    /// Images uploaded; a personal token cannot ask whether they are ready, so the post waits one
    /// polling interval for LinkedIn to process them.
    #[serde(default)]
    images_settling: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    video: Option<VideoProgress>,
    /// The LinkedIn document URN of an uploaded PDF; the post waits until LinkedIn has processed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    document: Option<String>,
    /// Set just before the post is created: if the answer is lost, a restart must not post again.
    #[serde(default)]
    posting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    post: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct VideoProgress {
    urn: String,
    #[serde(default)]
    upload_token: String,
    /// The parts LinkedIn asked for: (address, first byte, last byte).
    parts: Vec<(String, u64, u64)>,
    /// ETags of the parts sent so far, in order.
    #[serde(default)]
    etags: Vec<String>,
    #[serde(default)]
    finalized: bool,
}

pub struct LinkedIn {
    pub(crate) www: String,
    api: String,
    /// Whether the login also asks for the permission to comment (`SENDCAST_LINKEDIN_COMMENTS`).
    pub(crate) comments: bool,
    /// Adds the step that fixes a refusal LinkedIn explains; the Company Page connector names its
    /// own product.
    explain: fn(ConnectorError) -> ConnectorError,
}

impl Default for LinkedIn {
    fn default() -> Self {
        LinkedIn::new(WWW, API)
    }
}

impl LinkedIn {
    /// A connector talking to stand-ins instead of LinkedIn (tests).
    pub fn new(www: &str, api: &str) -> LinkedIn {
        LinkedIn::explained_by(www, api, explain)
    }

    /// The same client with other hints for refusals (the Company Page connector).
    pub(crate) fn explained_by(
        www: &str,
        api: &str,
        explain: fn(ConnectorError) -> ConnectorError,
    ) -> LinkedIn {
        LinkedIn {
            www: www.trim_end_matches('/').into(),
            api: api.trim_end_matches('/').into(),
            explain,
            comments: std::env::var(COMMENTS_VAR).is_ok_and(|v| !v.is_empty() && v != "0"),
        }
    }

    /// The same client asking for the permission to comment or not (tests, the test instance).
    pub fn with_comments(mut self, on: bool) -> LinkedIn {
        self.comments = on;
        self
    }

    /// The scopes a login asks for: `base`, and the permission to comment when it is enabled.
    pub(crate) fn scopes(&self, base: &str, comment_scope: &str) -> String {
        if self.comments { format!("{base} {comment_scope}") } else { base.to_string() }
    }

    /// Post `cx.text` as a comment under the post `cx.post_id`, as `actor` (a member or Page URN).
    pub(crate) async fn comment_as(
        &self,
        cx: &mut CommentCx,
        actor: &str,
        name: &str,
    ) -> Result<Outcome, ConnectorError> {
        let post = cx.post_id.clone();
        let req = self
            .rest(
                &cx.http,
                reqwest::Method::POST,
                &format!("socialActions/{}/comments", urlencode(&post)),
                &cx.bearer()?,
            )
            .json(&json!({"actor": actor, "object": post, "message": {"text": cx.text}}));
        cx.sending()?;
        let answer = super::errors::send_creating(name, req).await?;
        if !answer.ok() {
            return Err(comment_refusal((self.explain)(answer.error(name)), name));
        }
        let body = answer.json(name)?;
        let header_id = answer.headers.get("x-restli-id").and_then(|v| v.to_str().ok()).map(String::from);
        let comment_urn = body["commentUrn"].as_str().map(String::from);
        let id = comment_urn
            .clone()
            .or_else(|| body["id"].as_str().map(String::from))
            .or(header_id)
            .ok_or_else(|| missing("comment id"))?;
        let url = match &comment_urn {
            Some(c) => format!("{}?commentUrn={}", post_url(&post), urlencode(c)),
            None => post_url(&post),
        };
        Ok(Outcome::Published { id, url: Some(url) })
    }

    pub(crate) fn rest(
        &self,
        http: &reqwest::Client,
        method: reqwest::Method,
        path: &str,
        auth: &str,
    ) -> reqwest::RequestBuilder {
        http.request(method, format!("{}/rest/{path}", self.api))
            .header("authorization", auth)
            .header("linkedin-version", VERSION)
            .header("x-restli-protocol-version", "2.0.0")
    }

    async fn profile(&self, http: &reqwest::Client, access: &str) -> Result<Value, ConnectorError> {
        send_json(NAME, http.get(format!("{}/v2/userinfo", self.api)).bearer_auth(access))
            .await
            .map_err(self.explain)
    }

    /// Upload an image (`asset` "image") or a document ("document") in one request: initialise,
    /// then send the file to the address LinkedIn gives. Returns the asset's URN.
    async fn upload_asset(
        &self,
        cx: &PublishCx,
        owner: &str,
        f: &MediaFile,
        asset: &str,
    ) -> Result<String, ConnectorError> {
        let auth = cx.bearer()?;
        let init = send_json(
            NAME,
            self.rest(&cx.http, reqwest::Method::POST, &format!("{asset}s?action=initializeUpload"), &auth)
                .json(&json!({"initializeUploadRequest": {"owner": owner}})),
        )
        .await
        .map_err(self.explain)?;
        let a = if asset == "image" { "an" } else { "a" };
        let url = init["value"]["uploadUrl"]
            .as_str()
            .ok_or_else(|| missing(&format!("{a} {asset} upload address")))?;
        let urn =
            init["value"][asset].as_str().ok_or_else(|| missing(&format!("{a} {asset} id")))?.to_string();
        let reader = f.reader(READ_CHUNK).await?;
        send_json(
            NAME,
            cx.http
                .put(url)
                .header("authorization", &auth)
                .header("content-type", &f.mime)
                .header("content-length", f.size)
                .body(reqwest::Body::wrap_stream(reader.into_stream())),
        )
        .await
        .map_err(self.explain)?;
        Ok(urn)
    }

    /// Initialise, send every part not sent yet, then finalise. Progress is saved after each part.
    async fn upload_video(
        &self,
        cx: &mut PublishCx,
        progress: &mut Progress,
        owner: &str,
        f: &MediaFile,
    ) -> Result<(), ConnectorError> {
        let auth = cx.bearer()?;
        if progress.video.is_none() {
            let init = send_json(
                NAME,
                self.rest(&cx.http, reqwest::Method::POST, "videos?action=initializeUpload", &auth).json(
                    &json!({
                        "initializeUploadRequest": {
                            "owner": owner,
                            "fileSizeBytes": f.size,
                            "uploadCaptions": false,
                            "uploadThumbnail": false,
                        }
                    }),
                ),
            )
            .await
            .map_err(self.explain)?;
            let v = &init["value"];
            let parts = v["uploadInstructions"]
                .as_array()
                .ok_or_else(|| missing("upload instructions"))?
                .iter()
                .map(|p| {
                    (
                        p["uploadUrl"].as_str().unwrap_or_default().to_string(),
                        p["firstByte"].as_u64().unwrap_or(0),
                        p["lastByte"].as_u64().unwrap_or(0),
                    )
                })
                .collect();
            progress.video = Some(VideoProgress {
                urn: v["video"].as_str().ok_or_else(|| missing("a video id"))?.to_string(),
                upload_token: v["uploadToken"].as_str().unwrap_or_default().to_string(),
                parts,
                etags: vec![],
                finalized: false,
            });
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        }
        let video = progress.video.clone().unwrap_or_default();
        for (i, (url, first, last)) in video.parts.iter().enumerate().skip(video.etags.len()) {
            let len = last + 1 - first;
            let reader = f.range_reader(READ_CHUNK, *first, len).await?;
            let resp = cx
                .http
                .put(url)
                .header("authorization", &auth)
                .header("content-type", "application/octet-stream")
                .header("content-length", len)
                .body(reqwest::Body::wrap_stream(reader.into_stream()))
                .send()
                .await
                .map_err(|e| ConnectorError::from_reqwest(NAME, &e))?;
            let status = resp.status().as_u16();
            let etag = resp.headers().get("etag").and_then(|v| v.to_str().ok()).map(String::from);
            if !(200..300).contains(&status) {
                let body = crate::connectors::errors::read_text(resp).await.unwrap_or_default();
                return Err(ConnectorError::from_status(NAME, status, &body, None));
            }
            let etag = etag.ok_or_else(|| missing(&format!("an ETag for video part {}", i + 1)))?;
            if let Some(v) = progress.video.as_mut() {
                v.etags.push(etag);
            }
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        }
        let video = progress.video.clone().unwrap_or_default();
        if !video.finalized {
            send_json(
                NAME,
                self.rest(&cx.http, reqwest::Method::POST, "videos?action=finalizeUpload", &auth).json(
                    &json!({
                        "finalizeUploadRequest": {
                            "video": video.urn,
                            "uploadToken": video.upload_token,
                            "uploadedPartIds": video.etags,
                        }
                    }),
                ),
            )
            .await
            .map_err(self.explain)?;
            if let Some(v) = progress.video.as_mut() {
                v.finalized = true;
            }
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        }
        Ok(())
    }

    async fn create_post(
        &self,
        cx: &mut PublishCx,
        progress: &mut Progress,
        author: &str,
        visibility: &str,
    ) -> Result<Outcome, ConnectorError> {
        let auth = cx.bearer()?;
        let part = cx.content.parts.first().cloned().unwrap_or(Part { text: String::new(), media: vec![] });
        let options: LinkedInOptions = serde_json::from_value(cx.content.options.clone()).unwrap_or_default();
        let mut body = json!({
            "author": author,
            "commentary": little_text(&part.text),
            "visibility": visibility,
            "distribution": {"feedDistribution": "MAIN_FEED", "targetEntities": [], "thirdPartyDistributionChannels": []},
            "lifecycleState": "PUBLISHED",
            "isReshareDisabledByAuthor": false,
        });
        let alt = |m: &MediaFile| m.alt.clone().filter(|a| !a.trim().is_empty());
        let images: Vec<&MediaFile> = part.media.iter().filter(|m| m.kind == MediaKind::Image).collect();
        if let Some(urn) = &progress.document {
            let file = part.media.iter().find(|m| m.kind == MediaKind::Document);
            let title = options
                .document_title
                .clone()
                .filter(|t| !t.trim().is_empty())
                .or_else(|| file.map(|f| f.name.clone()))
                .unwrap_or_else(|| "Document".into());
            body["content"] = json!({"media": {"title": title, "id": urn}});
        } else if let Some(v) = &progress.video {
            let mut media = json!({"id": v.urn});
            if let Some(t) = options.video_title.filter(|t| !t.trim().is_empty()) {
                media["title"] = json!(t);
            }
            body["content"] = json!({"media": media});
        } else if images.len() == 1 {
            let mut media = json!({"id": progress.images[&images[0].id]});
            if let Some(a) = alt(images[0]) {
                media["altText"] = json!(a);
            }
            body["content"] = json!({"media": media});
        } else if images.len() > 1 {
            let list: Vec<Value> = images
                .iter()
                .map(|m| {
                    let mut i = json!({"id": progress.images[&m.id]});
                    if let Some(a) = alt(m) {
                        i["altText"] = json!(a);
                    }
                    i
                })
                .collect();
            body["content"] = json!({"multiImage": {"images": list}});
        }
        progress.posting = true;
        cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        let resp = self
            .rest(&cx.http, reqwest::Method::POST, "posts", &auth)
            .json(&body)
            .send()
            .await
            .map_err(|e| ConnectorError::from_reqwest(NAME, &e))?;
        let status = resp.status().as_u16();
        let id = resp.headers().get("x-restli-id").and_then(|v| v.to_str().ok()).map(String::from);
        let text = crate::connectors::errors::read_text(resp).await.unwrap_or_default();
        if !(200..300).contains(&status) {
            // The post was refused, so nothing is public: a retry may post.
            progress.posting = false;
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
            return Err((self.explain)(ConnectorError::from_status(NAME, status, &text, None)));
        }
        let id = id.ok_or_else(|| missing("the new post's id"))?;
        progress.post = Some(id.clone());
        cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        Ok(Outcome::Published { url: Some(post_url(&id)), id })
    }
}

fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("{NAME}'s answer had no {what}"))
}

fn person_urn(id: &str) -> String {
    if id.starts_with("urn:") { id.to_string() } else { format!("urn:li:person:{id}") }
}

/// Turns LinkedIn's comments on (`1`) for both LinkedIn connectors: logins then ask for the
/// permission to comment, which comes with the Community Management API product.
pub const COMMENTS_VAR: &str = "SENDCAST_LINKEDIN_COMMENTS";
/// The permission to comment as a member.
pub const MEMBER_COMMENT_SCOPE: &str = "w_member_social_feed";
/// LinkedIn's limit for a comment's text.
pub const COMMENT_MAX: usize = 1250;

/// Whether a login was granted `scope`: logins record what LinkedIn granted in `settings.granted`.
pub(crate) fn granted(account: &AccountView, scope: &str) -> bool {
    account.settings["granted"].as_str().is_some_and(|g| g.split([' ', ',']).any(|s| s == scope))
}

/// The problem of a comment on an account whose login may not comment.
pub(crate) fn comment_permission_problem(scope: &str, guide: &str) -> Problem {
    Problem::new(
        "linkedin_comment_permission",
        format!("This LinkedIn login may not comment: LinkedIn did not grant {scope}"),
    )
    .at("comment")
    .hint(format!(
        "Add the \"Community Management API\" product to your LinkedIn app, set {COMMENTS_VAR}=1, restart Sendcast and connect the account again ({guide})."
    ))
}

/// Explain a refused comment: a refusal for a missing permission names the product to add.
fn comment_refusal(mut e: ConnectorError, name: &str) -> ConnectorError {
    let m = e.message.to_lowercase();
    if e.class == ErrorClass::Invalid
        && (m.contains("403") || m.contains("permission") || m.contains("access_denied"))
    {
        e.hint = Some(format!(
            "{name} refused the comment. Commenting needs the Community Management API product and {COMMENTS_VAR}=1; connect the account again after adding it."
        ));
    }
    e
}

pub fn post_url(urn: &str) -> String {
    format!("https://www.linkedin.com/feed/update/{urn}/")
}

/// Add the step that fixes a refusal LinkedIn explains (a product missing from the app).
fn explain(mut e: ConnectorError) -> ConnectorError {
    let m = e.message.to_lowercase();
    if m.contains("w_member_social") || (e.class == ErrorClass::Invalid && m.contains("access_denied")) {
        e.hint = Some(
            "Add the product \"Share on LinkedIn\" to your app (Products tab at https://www.linkedin.com/developers/apps), then reconnect."
                .into(),
        );
    } else if m.contains("openid") || m.contains("profile") && m.contains("scope") {
        e.hint = Some(
            "Add the product \"Sign In with LinkedIn using OpenID Connect\" to your app (Products tab), then reconnect."
                .into(),
        );
    }
    e
}

/// Text in LinkedIn's "little" format: reserved characters escaped, `#word` as a hashtag.
pub fn little_text(s: &str) -> String {
    const RESERVED: &str = "\\|{}@[]()<>#*_~";
    let escape = |t: &str| {
        let mut o = String::with_capacity(t.len());
        for c in t.chars() {
            if RESERVED.contains(c) {
                o.push('\\');
            }
            o.push(c);
        }
        o
    };
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len() + 16);
    let mut plain = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let starts_word = i == 0 || chars[i - 1].is_whitespace();
        if c == '#' && starts_word {
            let tag: String =
                chars[i + 1..].iter().take_while(|c| c.is_alphanumeric() || **c == '_').collect();
            // A tag of digits only stays text ("#1"), as LinkedIn does not make it a hashtag.
            if tag.chars().any(char::is_alphabetic) {
                out.push_str(&escape(&plain));
                plain.clear();
                out.push_str(&format!("{{hashtag|\\#|{}}}", escape(&tag)));
                i += 1 + tag.chars().count();
                continue;
            }
        }
        plain.push(c);
        i += 1;
    }
    out.push_str(&escape(&plain));
    out
}

#[async_trait]
impl Connector for LinkedIn {
    fn analytics(&self) -> Analytics {
        Analytics {
            auto: None,
            import: Some(ImportKind {
                name: "creator analytics export".into(),
                extension: "xlsx".into(),
                how: "On LinkedIn, open Analytics from your profile, choose Content, set the period and select Export".into(),
            }),
        }
    }

    fn import_export(&self, file: &std::path::Path) -> Result<Imported, ConnectorError> {
        export::read(file)
    }

    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "linkedin".into(),
            name: NAME.into(),
            summary: "Posts text, images and video to your LinkedIn personal profile".into(),
            login: LoginKind::Oauth,
            login_fields: vec![],
            oauth: Some(OauthInfo {
                scopes: SCOPES.split(' ').map(String::from).collect(),
                developer_portal: "https://www.linkedin.com/developers/apps".into(),
                client_id_label: "Client ID".into(),
                client_secret_label: "Primary Client Secret".into(),
            }),
            text: TextRules { max: 3000, counting: Counting::Chars, required: false },
            media: MediaRules {
                kinds: vec![MediaKind::Image, MediaKind::Video, MediaKind::Document],
                max_images: 20,
                max_videos: 1,
                mix: false,
                max_image_bytes: 10 * MB,
                max_video_bytes: 500 * MB,
                max_video_secs: Some(30 * 60),
                image_types: vec!["image/jpeg".into(), "image/png".into(), "image/gif".into()],
                video_types: vec!["video/mp4".into()],
                max_documents: 1,
                max_document_bytes: 100 * MB,
                documents_mix: false,
                public_links: vec![],
            },
            thread: None,
            processing_timeout_secs: 30 * 60,
            options_schema: options_schema::<LinkedInOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "This connector posts to your personal profile only. Company Pages need the LinkedIn Company Page connector and an app of their own.".into(),
                "LinkedIn asks for a Company Page to associate with the developer app, and a page admin must verify the app before products can be added. Any page you administer works.".into(),
                "LinkedIn gives most apps no refresh token: access lasts about 60 days, and Sendcast shows \"reconnect soon\" a week before it ends.".into(),
            ],
            setup_steps: vec![
                "Open https://www.linkedin.com/developers/apps and choose Create app. LinkedIn asks for a Company Page to associate; any page you administer works, including a small one made for this.".into(),
                "On the Products tab add \"Sign In with LinkedIn using OpenID Connect\" and \"Share on LinkedIn\". Both are granted at once.".into(),
                "On the Auth tab add {redirect_uri} under Authorized redirect URLs.".into(),
                "Copy the Client ID and the Primary Client Secret from the Auth tab into Sendcast.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: "docs/connectors/linkedin.md".into(),
            verification: Verification::Verified {
                date: "2026-12-05".into(),
                guide_section: "First real posts".into(),
            },
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/linkedin.provider.ts (read for the first change, by 2026-12-05)".into(),
                "siar LinkedIn connector (read for the first change, by 2026-12-05)".into(),
            ],
            hosts: vec!["www.linkedin.com".into(), "api.linkedin.com".into()],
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
            &format!("{}/oauth/v2/authorization", self.www),
            &[
                ("response_type", "code"),
                ("client_id", app.client_id.as_str()),
                ("redirect_uri", redirect_uri),
                ("state", state),
                ("scope", self.scopes(SCOPES, MEMBER_COMMENT_SCOPE).as_str()),
            ],
        )
        .map_err(|e| ConnectorError::unknown(e.to_string()))?;
        Ok(url.to_string())
    }

    fn login_error_hint(&self, error: &str, description: &str) -> Option<String> {
        let e = explain(ConnectorError::invalid(format!("{error}: {description}")));
        e.hint.or_else(|| {
            (error == "unauthorized_scope_error").then(|| {
                "Add the products \"Sign In with LinkedIn using OpenID Connect\" and \"Share on LinkedIn\" to your app, then connect again.".into()
            })
        })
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
            http.post(format!("{}/oauth/v2/accessToken", self.www)).form(&[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", redirect_uri),
                ("client_id", &app.client_id),
                ("client_secret", &app.client_secret),
            ]),
        )
        .await
        .map_err(self.explain)?;
        let requested = self.scopes(SCOPES, MEMBER_COMMENT_SCOPE);
        let granted = token["scope"].as_str().unwrap_or(&requested).to_string();
        if !granted.split([' ', ',']).any(|s| s == "w_member_social") {
            return Err(ConnectorError::invalid(
                "LinkedIn did not grant permission to post (w_member_social)",
            )
            .hint("Add the product \"Share on LinkedIn\" to your app (Products tab), then connect again."));
        }
        let access = token["access_token"].as_str().unwrap_or_default().to_string();
        let me = self.profile(http, &access).await?;
        let sub = me["sub"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| missing("member id"))?;
        Ok(vec![NewAccount {
            external_id: sub.to_string(),
            name: me["name"].as_str().unwrap_or("LinkedIn member").to_string(),
            handle: None,
            picture: me["picture"].as_str().map(String::from),
            has_refresh: token["refresh_token"].is_string(),
            expires_in: token["expires_in"].as_i64(),
            settings: json!({ "granted": granted }),
            secret: token,
        }])
    }

    async fn refresh(
        &self,
        http: &reqwest::Client,
        app: Option<&AppKeys>,
        secret: &Value,
    ) -> Result<Option<Renewed>, ConnectorError> {
        let Some(rt) = secret["refresh_token"].as_str() else { return Ok(None) };
        let app = app.ok_or_else(|| ConnectorError::credentials("the LinkedIn app keys are missing"))?;
        let token = send_json(
            NAME,
            http.post(format!("{}/oauth/v2/accessToken", self.www)).form(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", rt),
                ("client_id", &app.client_id),
                ("client_secret", &app.client_secret),
            ]),
        )
        .await
        .map_err(|mut e| {
            if e.class == ErrorClass::Invalid {
                e.class = ErrorClass::Credentials;
            }
            e
        })?;
        let mut secret = token.clone();
        // LinkedIn may answer a refresh without repeating the refresh token; keep the old one.
        if !secret["refresh_token"].is_string() {
            secret["refresh_token"] = json!(rt);
        }
        Ok(Some(Renewed { has_refresh: true, expires_in: token["expires_in"].as_i64(), secret }))
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        _account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        let access = secret["access_token"].as_str().unwrap_or_default();
        self.profile(http, access).await.map(|_| ())
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let mut problems = vec![];
        for (i, part) in content.parts.iter().enumerate() {
            for (j, m) in part.media.iter().enumerate() {
                if m.kind == MediaKind::Video && m.duration_ms.is_some_and(|d| d < 3000) {
                    problems.push(
                        Problem::new(
                            "video_too_short",
                            format!("{} is shorter than 3 s, the shortest video LinkedIn takes", m.name),
                        )
                        .at(format!("parts[{i}].media[{j}]")),
                    );
                }
            }
        }
        problems
    }

    fn comments(&self) -> Option<CommentRules> {
        Some(CommentRules { max: COMMENT_MAX, counting: Counting::Chars })
    }

    fn check_comment(
        &self,
        account: &AccountView,
        _: &TargetContent,
        _: &str,
    ) -> (Vec<Problem>, Vec<Problem>) {
        if granted(account, MEMBER_COMMENT_SCOPE) {
            return (vec![], vec![]);
        }
        (vec![comment_permission_problem(MEMBER_COMMENT_SCOPE, "docs/connectors/linkedin.md")], vec![])
    }

    async fn comment(&self, cx: &mut CommentCx) -> Result<Outcome, ConnectorError> {
        let actor = person_urn(&cx.account.external_id);
        self.comment_as(cx, &actor, NAME).await
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let (owner, visibility) = profile_author(cx);
        self.publish_as(cx, &owner, visibility).await
    }

    async fn poll(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let (owner, visibility) = profile_author(cx);
        self.poll_as(cx, &owner, visibility).await
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.posting && p.post.is_none()
    }
}

/// The member posting and the visibility chosen in the target's options.
fn profile_author(cx: &PublishCx) -> (String, &'static str) {
    let options: LinkedInOptions = serde_json::from_value(cx.content.options.clone()).unwrap_or_default();
    let visibility = match options.visibility {
        Some(LinkedInVisibility::Connections) => "CONNECTIONS",
        _ => "PUBLIC",
    };
    (person_urn(&cx.account.external_id), visibility)
}

impl LinkedIn {
    /// Publish as `owner` (a person or an organization URN) with `visibility`.
    pub(crate) async fn publish_as(
        &self,
        cx: &mut PublishCx,
        owner: &str,
        visibility: &str,
    ) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let Some(id) = &progress.post {
            return Ok(Outcome::Published { url: Some(post_url(id)), id: id.clone() });
        }
        let media: Vec<MediaFile> = cx.content.parts.first().map(|p| p.media.clone()).unwrap_or_default();
        if let Some(video) = media.iter().find(|m| m.kind == MediaKind::Video) {
            self.upload_video(cx, &mut progress, owner, video).await?;
            cx.mark_processing()?;
            return Ok(Outcome::Processing { poll_after_secs: 10 });
        }
        if let Some(doc) = media.iter().find(|m| m.kind == MediaKind::Document) {
            if progress.document.is_none() {
                let urn = self.upload_asset(cx, owner, doc, "document").await?;
                progress.document = Some(urn);
                cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
            }
            cx.mark_processing()?;
            return Ok(Outcome::Processing { poll_after_secs: 5 });
        }
        let mut uploaded = false;
        for f in media.iter().filter(|m| m.kind == MediaKind::Image) {
            if progress.images.contains_key(&f.id) {
                continue;
            }
            let urn = self.upload_asset(cx, owner, f, "image").await?;
            progress.images.insert(f.id.clone(), urn);
            uploaded = true;
            cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        }
        if uploaded {
            progress.images_settling = true;
            cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
            cx.mark_processing()?;
            return Ok(Outcome::Processing { poll_after_secs: 5 });
        }
        self.create_post(cx, &mut progress, owner, visibility).await
    }

    /// Continue a publish waiting for LinkedIn to process its media.
    pub(crate) async fn poll_as(
        &self,
        cx: &mut PublishCx,
        owner: &str,
        visibility: &str,
    ) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let Some(id) = &progress.post {
            return Ok(Outcome::Published { url: Some(post_url(id)), id: id.clone() });
        }
        if let Some(urn) = progress.document.clone() {
            let auth = cx.bearer()?;
            let path = format!("documents/{}", urlencode(&urn));
            let st = send_json(NAME, self.rest(&cx.http, reqwest::Method::GET, &path, &auth))
                .await
                .map_err(self.explain)?;
            match st["status"].as_str() {
                Some("AVAILABLE") => {}
                Some("PROCESSING_FAILED") => {
                    return Err(ConnectorError::invalid(
                        "LinkedIn could not process the document; check that it opens and has at most 300 pages",
                    ));
                }
                _ => return Ok(Outcome::Processing { poll_after_secs: 10 }),
            }
        } else if let Some(v) = progress.video.clone().filter(|v| v.finalized) {
            let auth = cx.bearer()?;
            let path = format!("videos/{}", urlencode(&v.urn));
            let st = send_json(NAME, self.rest(&cx.http, reqwest::Method::GET, &path, &auth))
                .await
                .map_err(self.explain)?;
            match st["status"].as_str() {
                Some("AVAILABLE") => {}
                Some("PROCESSING_FAILED") => {
                    let reason = st["processingFailureReason"].as_str().unwrap_or("no reason given");
                    return Err(ConnectorError::invalid(format!(
                        "LinkedIn could not process the video: {reason}"
                    )));
                }
                _ => return Ok(Outcome::Processing { poll_after_secs: 10 }),
            }
        } else if progress.video.is_some() {
            // The upload stopped before it was finalised; continue it.
            return self.publish_as(cx, owner, visibility).await;
        }
        progress.images_settling = false;
        self.create_post(cx, &mut progress, owner, visibility).await
    }
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

mod export;

#[cfg(test)]
mod tests;
