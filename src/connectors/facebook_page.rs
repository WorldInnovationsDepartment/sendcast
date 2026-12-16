//! Facebook Page (design decisions 2, 4 and 6): a Facebook Login with the person's own Meta app,
//! one account per chosen Page with its own Page access token, then posts through the Pages API:
//! text and link posts, up to 10 images, a feed video or a reel, and an optional first comment.
//! Guide: `docs/connectors/facebook-page.md`; app setup: `docs/connectors/meta.md`.

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::meta::{self, Container, GRAPH_VERSION, PostAs};
use super::*;
use crate::error::Problem;
use crate::media::MediaKind;

const NAME: &str = "Facebook";
const GUIDE: &str = "docs/connectors/facebook-page.md";
pub const WWW: &str = "https://www.facebook.com";
pub const GRAPH: &str = "https://graph.facebook.com";
pub const GRAPH_VIDEO: &str = "https://graph-video.facebook.com";
pub const RUPLOAD: &str = "https://rupload.facebook.com";
const SCOPES: &str = "pages_show_list,pages_read_engagement,pages_manage_posts,pages_manage_engagement";
const MB: u64 = 1024 * 1024;
const READ_CHUNK: usize = 1024 * 1024;
/// Page post text limit (see the guide: not stated in Meta's documentation).
const TEXT_MAX: usize = 63_206;

/// Options of a Facebook Page target.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FacebookOptions {
    /// Where the post goes: the feed (default), or a story with one photo or video and no text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_as: Option<PostAs>,
    /// How a video is published: as a feed video (default) or as a reel (vertical, 3 to 90 seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_as: Option<VideoAs>,
    /// A title for a video.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_title: Option<String>,
    /// A link shown with a preview under the text (posts without images or video).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// A comment the Page adds under the post right after publishing it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_comment: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VideoAs {
    #[default]
    Feed,
    Reel,
}

/// Saved after each step. Unpublished photos and a started reel or video story are invisible on the Page.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// Media id → unpublished Page photo id.
    #[serde(default)]
    photos: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reel: Option<Reel>,
    /// A started video story, saved like a reel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    story_video: Option<Reel>,
    /// Set just before the request that makes the post public: if the answer is lost, a restart
    /// must not post again.
    #[serde(default)]
    posting: bool,
    /// The published post (or video) id and its address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    post: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(default)]
    commenting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    comment: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Reel {
    video_id: String,
    #[serde(default)]
    uploaded: bool,
    /// Publishing was asked for; Meta publishes the reel when it has processed it.
    #[serde(default)]
    finished: bool,
}

pub struct FacebookPage {
    www: String,
    graph: String,
    video: String,
    rupload: String,
}

impl Default for FacebookPage {
    fn default() -> Self {
        FacebookPage::new(WWW, GRAPH, GRAPH_VIDEO, RUPLOAD)
    }
}

impl FacebookPage {
    /// A connector talking to stand-ins instead of Facebook (tests).
    pub fn new(www: &str, graph: &str, video: &str, rupload: &str) -> FacebookPage {
        let t = |s: &str| s.trim_end_matches('/').to_string();
        FacebookPage { www: t(www), graph: t(graph), video: t(video), rupload: t(rupload) }
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{GRAPH_VERSION}/{path}", self.graph)
    }

    fn page_id(cx: &PublishCx) -> String {
        cx.secret["page_id"].as_str().map(String::from).unwrap_or_else(|| cx.account.external_id.clone())
    }

    fn token(cx: &PublishCx) -> Result<String, ConnectorError> {
        cx.secret["access_token"]
            .as_str()
            .map(String::from)
            .ok_or_else(|| ConnectorError::credentials("no Page access token is stored for this account"))
    }

    fn save(cx: &mut PublishCx, p: &Progress) -> Result<(), ConnectorError> {
        cx.save_progress(serde_json::to_value(p).unwrap_or_default())
    }

    fn options(cx: &PublishCx) -> FacebookOptions {
        serde_json::from_value(cx.content.options.clone()).unwrap_or_default()
    }

    /// Upload one image as an unpublished Page photo; returns its id.
    async fn upload_photo(&self, cx: &PublishCx, f: &MediaFile) -> Result<String, ConnectorError> {
        let token = Self::token(cx)?;
        let reader = f.reader(READ_CHUNK).await?;
        let part = reqwest::multipart::Part::stream_with_length(
            reqwest::Body::wrap_stream(reader.into_stream()),
            f.size,
        )
        .file_name(f.name.clone())
        .mime_str(&f.mime)
        .map_err(|e| ConnectorError::unknown(e.to_string()))?;
        let form = reqwest::multipart::Form::new().text("published", "false").part("source", part);
        let r = meta::send(
            NAME,
            cx.http
                .post(self.url(&format!("{}/photos", Self::page_id(cx))))
                .bearer_auth(&token)
                .multipart(form),
        )
        .await?;
        r["id"].as_str().map(String::from).ok_or_else(|| missing("a photo id"))
    }

    /// Publish a feed video in one streamed request to graph-video.facebook.com.
    async fn post_feed_video(
        &self,
        cx: &PublishCx,
        f: &MediaFile,
        text: &str,
    ) -> Result<String, ConnectorError> {
        let token = Self::token(cx)?;
        let reader = f.reader(READ_CHUNK).await?;
        let part = reqwest::multipart::Part::stream_with_length(
            reqwest::Body::wrap_stream(reader.into_stream()),
            f.size,
        )
        .file_name(f.name.clone())
        .mime_str(&f.mime)
        .map_err(|e| ConnectorError::unknown(e.to_string()))?;
        let mut form = reqwest::multipart::Form::new().text("description", text.to_string());
        if let Some(t) = Self::options(cx).video_title.filter(|t| !t.trim().is_empty()) {
            form = form.text("title", t);
        }
        let form = form.part("source", part);
        let r = meta::send_creating(
            NAME,
            cx.http
                .post(format!("{}/{GRAPH_VERSION}/{}/videos", self.video, Self::page_id(cx)))
                .bearer_auth(&token)
                .multipart(form),
        )
        .await?;
        r["id"].as_str().map(String::from).ok_or_else(|| missing("a video id"))
    }

    /// Start, upload and finish a reel or a video story; Meta publishes it once processed.
    /// A story's finish answers with its post id; a reel is polled until published.
    async fn video_upload(
        &self,
        cx: &mut PublishCx,
        p: &mut Progress,
        f: &MediaFile,
        text: &str,
        story: bool,
    ) -> Result<Outcome, ConnectorError> {
        let token = Self::token(cx)?;
        let page = Self::page_id(cx);
        let edge = if story { "video_stories" } else { "video_reels" };
        if (if story { &p.story_video } else { &p.reel }).is_none() {
            let r = meta::send(
                NAME,
                cx.http
                    .post(self.url(&format!("{page}/{edge}")))
                    .bearer_auth(&token)
                    .json(&json!({"upload_phase": "start"})),
            )
            .await?;
            let id = r["video_id"]
                .as_str()
                .map(String::from)
                .ok_or_else(|| missing(if story { "a story video id" } else { "a reel video id" }))?;
            if story {
                p.story_video = Some(Reel { video_id: id, ..Default::default() });
            } else {
                p.reel = Some(Reel { video_id: id, ..Default::default() });
            }
            Self::save(cx, p)?;
        }
        let reel = (if story { &p.story_video } else { &p.reel }).clone().unwrap_or_default();
        if !reel.uploaded {
            let url = format!("{}/video-upload/{GRAPH_VERSION}/{}", self.rupload, reel.video_id);
            meta::rupload(NAME, &cx.http, &url, &token, f).await?;
            if let Some(r) = if story { p.story_video.as_mut() } else { p.reel.as_mut() } {
                r.uploaded = true;
            }
            Self::save(cx, p)?;
        }
        if !reel.finished {
            // A story finish takes only the video id; a reel finish also publishes it with its
            // description and title.
            let mut body = json!({"upload_phase": "finish", "video_id": reel.video_id});
            if !story {
                body["video_state"] = json!("PUBLISHED");
                body["description"] = json!(text);
                if let Some(t) = Self::options(cx).video_title.filter(|t| !t.trim().is_empty()) {
                    body["title"] = json!(t);
                }
            }
            p.posting = true;
            Self::save(cx, p)?;
            let r = meta::send_creating(
                NAME,
                cx.http.post(self.url(&format!("{page}/{edge}"))).bearer_auth(&token).json(&body),
            )
            .await;
            let r = match r {
                Ok(r) => r,
                Err(e) => {
                    if e.class != ErrorClass::Unknown {
                        p.posting = false;
                        Self::save(cx, p)?;
                    }
                    return Err(e);
                }
            };
            if let Some(r) = if story { p.story_video.as_mut() } else { p.reel.as_mut() } {
                r.finished = true;
            }
            p.posting = false;
            if story && let Some(id) = post_id(&r) {
                p.url = Some(format!("https://www.facebook.com/stories/{id}"));
                p.post = Some(id);
                Self::save(cx, p)?;
                return self.finish(cx, p).await;
            }
            Self::save(cx, p)?;
        }
        cx.mark_processing()?;
        Ok(Outcome::Processing { poll_after_secs: 10 })
    }

    /// Publish an uploaded unpublished photo as a story.
    async fn photo_story(
        &self,
        cx: &mut PublishCx,
        p: &mut Progress,
        photo_id: &str,
    ) -> Result<Outcome, ConnectorError> {
        let token = Self::token(cx)?;
        p.posting = true;
        Self::save(cx, p)?;
        let r = meta::send_creating(
            NAME,
            cx.http
                .post(self.url(&format!("{}/photo_stories", Self::page_id(cx))))
                .bearer_auth(&token)
                .json(&json!({"photo_id": photo_id})),
        )
        .await;
        let id = match r {
            Ok(r) => post_id(&r).ok_or_else(|| missing("the story post's id"))?,
            Err(e) => {
                if e.class != ErrorClass::Unknown {
                    p.posting = false;
                    Self::save(cx, p)?;
                }
                return Err(e);
            }
        };
        p.url = Some(format!("https://www.facebook.com/stories/{id}"));
        p.post = Some(id);
        p.posting = false;
        Self::save(cx, p)?;
        self.finish(cx, p).await
    }

    /// Create the feed post, with unpublished photos attached or a link.
    async fn feed(&self, cx: &mut PublishCx, p: &mut Progress, text: &str) -> Result<String, ConnectorError> {
        let token = Self::token(cx)?;
        let opts = Self::options(cx);
        let mut body = json!({"message": text, "published": true});
        let media: Vec<Value> = cx.content.parts[0]
            .media
            .iter()
            .filter_map(|m| p.photos.get(&m.id))
            .map(|id| json!({"media_fbid": id}))
            .collect();
        if !media.is_empty() {
            body["attached_media"] = json!(media);
        } else if let Some(l) = opts.link.filter(|l| !l.trim().is_empty()) {
            body["link"] = json!(l);
        }
        p.posting = true;
        Self::save(cx, p)?;
        let r = meta::send_creating(
            NAME,
            cx.http.post(self.url(&format!("{}/feed", Self::page_id(cx)))).bearer_auth(&token).json(&body),
        )
        .await;
        match r {
            Ok(r) => r["id"].as_str().map(String::from).ok_or_else(|| missing("the new post's id")),
            Err(e) => {
                if e.class != ErrorClass::Unknown {
                    p.posting = false;
                    Self::save(cx, p)?;
                }
                Err(e)
            }
        }
    }

    /// The post's address: asked from Facebook, or built from its id when that read fails.
    async fn permalink(&self, cx: &PublishCx, id: &str, fallback: String) -> String {
        let Ok(token) = Self::token(cx) else { return fallback };
        meta::send(NAME, cx.http.get(self.url(id)).bearer_auth(&token).query(&[("fields", "permalink_url")]))
            .await
            .ok()
            .and_then(|v| v["permalink_url"].as_str().map(String::from))
            .map(|u| if u.starts_with('/') { format!("https://www.facebook.com{u}") } else { u })
            .unwrap_or(fallback)
    }

    /// After the post: the first comment, then the outcome.
    async fn finish(&self, cx: &mut PublishCx, p: &mut Progress) -> Result<Outcome, ConnectorError> {
        let id = p.post.clone().ok_or_else(|| ConnectorError::unknown("the post id was not saved"))?;
        let opts = Self::options(cx);
        let comment = if opts.post_as.is_some_and(PostAs::is_story) {
            None
        } else {
            opts.first_comment.filter(|c| !c.trim().is_empty())
        };
        if let (Some(text), None) = (comment, &p.comment) {
            if p.commenting {
                return Err(ConnectorError::unknown(
                    "the first comment may have been added, but its answer was lost",
                )
                .hint("Check the post on the Page; add the comment by hand if it is missing."));
            }
            let token = Self::token(cx)?;
            p.commenting = true;
            Self::save(cx, p)?;
            let r = meta::send_creating(
                NAME,
                cx.http
                    .post(self.url(&format!("{id}/comments")))
                    .bearer_auth(&token)
                    .json(&json!({"message": text})),
            )
            .await;
            match r {
                Ok(r) => {
                    p.comment = Some(r["id"].as_str().unwrap_or("added").to_string());
                    p.commenting = false;
                    Self::save(cx, p)?;
                }
                Err(mut e) => {
                    if e.class != ErrorClass::Unknown {
                        p.commenting = false;
                        Self::save(cx, p)?;
                    }
                    e.message = format!("the post is published, but the first comment failed: {}", e.message);
                    return Err(e);
                }
            }
        }
        Ok(Outcome::Published { id, url: p.url.clone() })
    }
}

/// A story answer's `post_id`, which Meta sends as a string or a number.
fn post_id(r: &Value) -> Option<String> {
    r["post_id"].as_str().map(String::from).or_else(|| r["post_id"].as_i64().map(|n| n.to_string()))
}

fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("{NAME}'s answer had no {what}"))
}

#[async_trait]
impl Connector for FacebookPage {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "facebook_page".into(),
            name: "Facebook Page".into(),
            summary: "Posts text, links, images, videos, reels and stories to the Facebook Pages you manage".into(),
            login: LoginKind::Oauth,
            login_fields: vec![],
            oauth: Some(OauthInfo {
                scopes: SCOPES.split(',').map(String::from).collect(),
                developer_portal: "https://developers.facebook.com/apps".into(),
                client_id_label: "App ID".into(),
                client_secret_label: "App Secret".into(),
            }),
            text: TextRules { max: TEXT_MAX, counting: Counting::Chars, required: false },
            media: MediaRules {
                kinds: vec![MediaKind::Image, MediaKind::Video],
                max_images: 10,
                max_videos: 1,
                mix: false,
                max_image_bytes: 4 * MB,
                max_video_bytes: 1024 * MB,
                max_video_secs: Some(20 * 60),
                image_types: vec!["image/jpeg".into(), "image/png".into(), "image/gif".into(), "image/webp".into()],
                video_types: vec!["video/mp4".into(), "video/quicktime".into()],
                max_documents: 0,
                max_document_bytes: 0,
                documents_mix: false,
                public_links: vec![],
            },
            thread: None,
            processing_timeout_secs: 30 * 60,
            options_schema: options_schema::<FacebookOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "You need your own Meta app. While it is in development mode it can publish only to Pages of people who have a role on the app (you); publishing for anyone else needs Meta's App Review of each permission and a verified business.".into(),
                "Only Facebook Pages can be published to, not personal profiles or groups, and your Facebook user needs the Create content task on each Page.".into(),
                "Meta allows 30 reels per Page in 24 hours through the API.".into(),
                "A story (post_as: story) takes one photo or a vertical video of 3 to 60 seconds, carries no text, link or first comment, and disappears after 24 hours. It needs no permission beyond the ones above.".into(),
            ],
            setup_steps: vec![
                "Create the Meta app and add Facebook Login for Business as described in the shared Meta setup (docs/connectors/meta.md).".into(),
                "In Facebook Login for Business → Settings, add {redirect_uri} to Valid OAuth Redirect URIs.".into(),
                "Add the permissions pages_show_list, pages_read_engagement, pages_manage_posts and pages_manage_engagement (Use cases → Customize).".into(),
                "Copy the App ID and App Secret (App settings → Basic) into Sendcast. Instagram through a Facebook Page uses the same keys.".into(),
                "Connect, choose the Pages to share with the app, then choose which of them to save in Sendcast.".into(),
            ],
            app_family: Some(meta::FAMILY.into()),
            choose_accounts: true,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/facebook.provider.ts (read at b4b7d80, 2026-12-06)".into(),
                "siar rust/src/providers/facebook.rs (read at b77f938, 2026-12-06)".into(),
            ],
            hosts: vec![
                "www.facebook.com".into(),
                "graph.facebook.com".into(),
                "graph-video.facebook.com".into(),
                "rupload.facebook.com".into(),
            ],
        }
    }

    fn authorize_url(
        &self,
        app: &AppKeys,
        redirect_uri: &str,
        state: &str,
        _challenge: &str,
    ) -> Result<String, ConnectorError> {
        meta::facebook_dialog(&self.www, app, redirect_uri, state, SCOPES)
    }

    fn login_error_hint(&self, error: &str, description: &str) -> Option<String> {
        meta::login_hint(error, description)
    }

    async fn complete_login(
        &self,
        http: &reqwest::Client,
        app: &AppKeys,
        redirect_uri: &str,
        code: &str,
        _verifier: &str,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let user = meta::facebook_user_token(NAME, http, &self.graph, app, redirect_uri, code).await?;
        let pages = meta::all_pages(
            NAME,
            http,
            &self.url("me/accounts"),
            &user,
            "id,name,username,access_token,tasks,picture{url}",
        )
        .await?;
        let found: Vec<NewAccount> = pages
            .iter()
            .filter(|p| p["access_token"].is_string() && p["id"].is_string())
            .filter(|p| {
                p["tasks"].as_array().is_none_or(|t| t.iter().any(|x| x == "CREATE_CONTENT" || x == "MANAGE"))
            })
            .map(|p| {
                let id = p["id"].as_str().unwrap_or_default().to_string();
                NewAccount {
                    name: p["name"].as_str().unwrap_or("Facebook Page").to_string(),
                    handle: p["username"].as_str().map(String::from),
                    picture: p["picture"]["data"]["url"].as_str().map(String::from),
                    // A Page token obtained with a long-lived user token does not expire.
                    secret: json!({"access_token": p["access_token"], "page_id": id}),
                    external_id: id,
                    expires_in: None,
                    has_refresh: false,
                    settings: json!({}),
                }
            })
            .collect();
        if found.is_empty() {
            return Err(ConnectorError::invalid(
                "a Facebook Page is required: this login gave access to no Page you can post to",
            )
            .hint("Create a Page or ask its admin for the Create content task, then connect again and choose the Page when Facebook asks which Pages to share."));
        }
        Ok(found)
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        let page = secret["page_id"].as_str().unwrap_or(&account.external_id);
        let token = secret["access_token"].as_str().unwrap_or_default();
        meta::send(NAME, http.get(self.url(page)).bearer_auth(token).query(&[("fields", "id,name")]))
            .await
            .map(|_| ())
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let mut out = vec![];
        let opts: FacebookOptions = serde_json::from_value(content.options.clone()).unwrap_or_default();
        let Some(part) = content.parts.first() else { return out };
        let link = opts.link.as_deref().is_some_and(|l| !l.trim().is_empty());
        if let Some(l) = opts.link.as_deref().filter(|l| !l.trim().is_empty())
            && !(l.starts_with("https://") || l.starts_with("http://"))
        {
            out.push(
                Problem::new("bad_link", "The link must be an http or https address").at("options.link"),
            );
        }
        if link && !part.media.is_empty() {
            out.push(
                Problem::new("link_with_media", "A Facebook link post cannot carry images or video")
                    .at("options.link")
                    .hint("Remove the link option, or put the link in the text."),
            );
        }
        if part.text.trim().is_empty() && part.media.is_empty() && !link {
            out.push(
                Problem::new("empty_post", "A Facebook post needs text, a link, an image or a video")
                    .at("parts[0].text"),
            );
        }
        if opts.post_as.is_some_and(PostAs::is_story) {
            if part.media.len() != 1 {
                out.push(
                    Problem::new(
                        "story_media_count",
                        format!(
                            "A Facebook story takes exactly one photo or video; this target has {}",
                            part.media.len()
                        ),
                    )
                    .at("parts[0].media")
                    .hint("Keep one file, or publish to the feed (post_as: feed)."),
                );
            }
            if !part.text.trim().is_empty() {
                out.push(
                    Problem::new("story_text", "A Facebook story carries no text")
                        .at("parts[0].text")
                        .hint("Clear the text for this target, or publish to the feed (post_as: feed)."),
                );
            }
            if link {
                out.push(Problem::new("story_link", "A Facebook story takes no link").at("options.link"));
            }
            if opts.first_comment.as_deref().is_some_and(|c| !c.trim().is_empty()) {
                out.push(
                    Problem::new("story_first_comment", "A Facebook story takes no first comment")
                        .at("options.first_comment"),
                );
            }
            if opts.video_title.as_deref().is_some_and(|t| !t.trim().is_empty()) {
                out.push(
                    Problem::new("story_video_title", "A Facebook story video takes no title")
                        .at("options.video_title"),
                );
            }
            if opts.video_as == Some(VideoAs::Reel) {
                out.push(
                    Problem::new("story_video_as", "video_as: reel and post_as: story cannot be combined")
                        .at("options.video_as")
                        .hint("Remove video_as; post_as: story already chooses the story."),
                );
            }
            for (j, m) in part.media.iter().enumerate().filter(|(_, m)| m.kind == MediaKind::Video) {
                let at = format!("parts[0].media[{j}]");
                if let Some(ms) = m.duration_ms
                    && !(3_000..=60_000).contains(&ms)
                {
                    out.push(
                        Problem::new(
                            "story_video_duration",
                            format!(
                                "A Facebook story video lasts 3 to 60 seconds; {} lasts {} s",
                                m.name,
                                ms / 1000
                            ),
                        )
                        .at(at.clone()),
                    );
                }
                if let (Some(w), Some(h)) = (m.width, m.height)
                    && w >= h
                {
                    out.push(
                        Problem::new(
                            "story_not_vertical",
                            format!("A Facebook story video is vertical (9:16); {} is {w}×{h}", m.name),
                        )
                        .at(at)
                        .hint("Publish it as a feed video instead (post_as: feed)."),
                    );
                }
            }
        }
        if opts.video_as == Some(VideoAs::Reel) {
            for (j, m) in part.media.iter().enumerate().filter(|(_, m)| m.kind == MediaKind::Video) {
                let at = format!("parts[0].media[{j}]");
                if let Some(ms) = m.duration_ms
                    && !(3_000..=90_000).contains(&ms)
                {
                    out.push(
                        Problem::new(
                            "reel_duration",
                            format!(
                                "A Facebook reel lasts 3 to 90 seconds; {} lasts {} s",
                                m.name,
                                ms / 1000
                            ),
                        )
                        .at(at.clone()),
                    );
                }
                if let (Some(w), Some(h)) = (m.width, m.height)
                    && w >= h
                {
                    out.push(
                        Problem::new(
                            "reel_not_vertical",
                            format!("A Facebook reel is vertical (9:16); {} is {w}×{h}", m.name),
                        )
                        .at(at)
                        .hint("Publish it as a feed video instead (video_as: feed)."),
                    );
                }
            }
        }
        out
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut p: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if p.post.is_some() {
            return self.finish(cx, &mut p).await;
        }
        if p.posting {
            return Err(ConnectorError::unknown("the post may have been published, but its answer was lost")
                .hint("Check the Page before publishing again."));
        }
        let part = cx
            .content
            .parts
            .first()
            .cloned()
            .ok_or_else(|| ConnectorError::invalid("the target has no content"))?;
        let opts = Self::options(cx);
        if opts.post_as.is_some_and(PostAs::is_story) {
            if part.media.len() != 1 {
                return Err(ConnectorError::invalid("a Facebook story takes exactly one photo or video"));
            }
            let f = &part.media[0];
            if f.kind == MediaKind::Video {
                if p.story_video.as_ref().is_some_and(|r| r.finished) {
                    return self.poll(cx).await;
                }
                return self.video_upload(cx, &mut p, f, &part.text, true).await;
            }
            if !p.photos.contains_key(&f.id) {
                let id = self.upload_photo(cx, f).await?;
                p.photos.insert(f.id.clone(), id);
                Self::save(cx, &p)?;
            }
            let photo_id = p.photos[&f.id].clone();
            return self.photo_story(cx, &mut p, &photo_id).await;
        }
        if let Some(video) = part.media.iter().find(|m| m.kind == MediaKind::Video) {
            if opts.video_as == Some(VideoAs::Reel) {
                if p.reel.as_ref().is_some_and(|r| r.finished) {
                    return self.poll(cx).await;
                }
                return self.video_upload(cx, &mut p, video, &part.text, false).await;
            }
            p.posting = true;
            Self::save(cx, &p)?;
            let id = match self.post_feed_video(cx, video, &part.text).await {
                Ok(id) => id,
                Err(e) => {
                    if e.class != ErrorClass::Unknown {
                        p.posting = false;
                        Self::save(cx, &p)?;
                    }
                    return Err(e);
                }
            };
            p.url = Some(format!("https://www.facebook.com/{}/videos/{id}", Self::page_id(cx)));
            p.post = Some(id);
            p.posting = false;
            Self::save(cx, &p)?;
            return self.finish(cx, &mut p).await;
        }
        for f in part.media.iter().filter(|m| m.kind == MediaKind::Image) {
            if !p.photos.contains_key(&f.id) {
                let id = self.upload_photo(cx, f).await?;
                p.photos.insert(f.id.clone(), id);
                Self::save(cx, &p)?;
            }
        }
        let id = self.feed(cx, &mut p, &part.text).await?;
        p.post = Some(id.clone());
        p.posting = false;
        Self::save(cx, &p)?;
        let url = self.permalink(cx, &id, format!("https://www.facebook.com/{id}")).await;
        p.url = Some(url);
        Self::save(cx, &p)?;
        self.finish(cx, &mut p).await
    }

    async fn poll(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut p: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if p.post.is_some() {
            return self.finish(cx, &mut p).await;
        }
        let story = p.story_video.clone().filter(|r| r.finished);
        let Some(reel) = story.clone().or_else(|| p.reel.clone().filter(|r| r.finished)) else {
            return self.publish(cx).await;
        };
        let token = Self::token(cx)?;
        let st = meta::send(
            NAME,
            cx.http.get(self.url(&reel.video_id)).bearer_auth(&token).query(&[("fields", "status")]),
        )
        .await?;
        match meta::container_state(&st) {
            Container::Published => {
                p.url = Some(if story.is_some() {
                    format!("https://www.facebook.com/stories/{}", reel.video_id)
                } else {
                    format!("https://www.facebook.com/reel/{}", reel.video_id)
                });
                p.post = Some(reel.video_id.clone());
                Self::save(cx, &p)?;
                self.finish(cx, &mut p).await
            }
            Container::Failed(why) => Err(ConnectorError::invalid(format!(
                "Facebook could not publish the {}: {why}",
                if story.is_some() { "story" } else { "reel" }
            ))),
            Container::Ready | Container::Working => Ok(Outcome::Processing { poll_after_secs: 15 }),
        }
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.posting
            && p.post.is_none()
            && !p.reel.as_ref().is_some_and(|r| r.finished)
            && !p.story_video.as_ref().is_some_and(|r| r.finished)
    }

    fn published_partly(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        p.post.is_some()
    }
}

#[cfg(test)]
mod tests;
