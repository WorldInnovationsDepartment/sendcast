//! Instagram with Instagram Login (design decisions 2 and 6), and the publishing steps both
//! Instagram connectors share: media containers, processing checks, `media_publish` and the first
//! comment. Instagram through a Facebook Page is in `instagram_facebook.rs` and differs only in its
//! login, its host and how video reaches Meta. Guide: `docs/connectors/instagram.md`.

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::meta::{self, Container, GRAPH_VERSION};
use super::*;
use crate::error::Problem;
use crate::imagefit::{self, FitImages};
use crate::media::MediaKind;

pub(crate) const NAME: &str = "Instagram";
pub(crate) const GUIDE: &str = "docs/connectors/instagram.md";
pub const WWW: &str = "https://www.instagram.com";
pub const API: &str = "https://api.instagram.com";
pub const GRAPH: &str = "https://graph.instagram.com";
/// The insights permission of Instagram Login, needed to collect numbers.
pub const INSIGHTS_SCOPE: &str = "instagram_business_manage_insights";

/// Both Instagram logins collect numbers automatically once `scope` is granted.
pub fn insights_analytics(scope: &str) -> Analytics {
    Analytics { auto: Some(AutoAnalytics { paid: false, needs: vec![scope.into()] }), import: None }
}
const SCOPES: &str = "instagram_business_basic,instagram_business_content_publish,instagram_business_manage_comments,instagram_business_manage_insights";

/// Whether a stored login granted `scope`. The granted permissions are kept in the secret's
/// `scope`, comma-separated; a login from before they were recorded has none.
pub fn granted(secret: &Value, scope: &str) -> bool {
    secret["scope"].as_str().is_some_and(|s| s.split([',', ' ']).any(|x| x.trim() == scope))
}

pub(crate) mod analytics;
const MB: u64 = 1024 * 1024;
const CAPTION_MAX: usize = 2200;
const HASHTAGS_MAX: usize = 30;
const MENTIONS_MAX: usize = 20;
const ALT_MAX: usize = 1000;

/// Options of an Instagram target (both logins).
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InstagramOptions {
    /// For a single video, which Instagram publishes as a reel: also show it in the main feed
    /// (default) or only in the Reels tab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share_to_feed: Option<bool>,
    /// A comment the account adds under the post right after publishing it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_comment: Option<String>,
    /// What to do with an image Instagram would refuse (not a JPEG, a ratio outside 4:5 to
    /// 1.91:1, over 8 MB): `off` refuses it (default); `pad` adds bands of `fit_background` on the
    /// short sides so the whole image shows; `crop` cuts the long side from both ends. Sendcast
    /// makes a JPEG copy at publish time and keeps the original for other targets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit_images: Option<FitImages>,
    /// The colour of the bands `pad` adds, and of transparent areas: `white` (default), `black`,
    /// `auto` (the image's average edge colour) or `#rrggbb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit_background: Option<String>,
    /// Treat 3:4 (ratio 0.75) as accepted instead of the documented 4:5 (0.8): such images are
    /// sent as they are, and `fit_images` pads or crops to 3:4 instead of 4:5. Meta's reference
    /// still says 4:5, but the Instagram app takes 3:4 and some schedulers report the API does
    /// too. If Instagram refuses a 3:4 image (error 2207009), leave this off. Default off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_3_4: Option<bool>,
}

/// What the target takes of an image: Meta's documented limits, or with `allow_3_4` a ratio of
/// 3:4 as the tallest.
pub(crate) fn image_limits(options: &Value) -> imagefit::Limits {
    let o: Option<InstagramOptions> = serde_json::from_value(options.clone()).ok();
    let mut l = imagefit::INSTAGRAM;
    if o.is_some_and(|o| o.allow_3_4 == Some(true)) {
        l.min_ratio = 0.75;
    }
    l
}

/// The fitting a target's options ask for, with what Instagram takes of an image.
pub(crate) fn image_fit(options: &Value) -> Option<(imagefit::Limits, imagefit::Plan)> {
    let o: InstagramOptions = serde_json::from_value(options.clone()).ok()?;
    imagefit::Plan::from_options(o.fit_images, o.fit_background.as_deref())
        .map(|p| (image_limits(options), p))
}

/// How the connector reaches Instagram.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Login {
    /// Through the Facebook Page linked to the account: graph.facebook.com with the Page token;
    /// video sent to rupload.facebook.com.
    Facebook,
    /// Instagram Login: graph.instagram.com with the Instagram user token; every file by address.
    Instagram,
}

/// Saved after each step. Containers are invisible until `media_publish`.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// Media id → its container.
    #[serde(default)]
    items: BTreeMap<String, Item>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    carousel: Option<String>,
    /// Set just before `media_publish`: if the answer is lost, a restart must not publish again.
    #[serde(default)]
    posting: bool,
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
struct Item {
    container: String,
    /// The video's bytes were sent to rupload.facebook.com (Facebook path).
    #[serde(default)]
    uploaded: bool,
}

/// The publishing steps both Instagram connectors share.
pub(crate) struct Core {
    pub login: Login,
    /// graph.facebook.com or graph.instagram.com.
    pub graph: String,
    /// rupload.facebook.com (Facebook path only).
    pub rupload: String,
}

impl Core {
    fn url(&self, path: &str) -> String {
        format!("{}/{GRAPH_VERSION}/{path}", self.graph)
    }

    fn token(cx: &PublishCx) -> Result<String, ConnectorError> {
        cx.secret["access_token"]
            .as_str()
            .map(String::from)
            .ok_or_else(|| ConnectorError::credentials("no access token is stored for this account"))
    }

    fn save(cx: &mut PublishCx, p: &Progress) -> Result<(), ConnectorError> {
        cx.save_progress(serde_json::to_value(p).unwrap_or_default())
    }

    fn options(cx: &PublishCx) -> InstagramOptions {
        serde_json::from_value(cx.content.options.clone()).unwrap_or_default()
    }

    /// Create the container of one file (and send a video's bytes on the Facebook path).
    async fn create(
        &self,
        cx: &mut PublishCx,
        p: &mut Progress,
        f: &MediaFile,
        single: bool,
        caption: &str,
    ) -> Result<(), ConnectorError> {
        let token = Self::token(cx)?;
        let ig = cx.account.external_id.clone();
        if !p.items.contains_key(&f.id) {
            let mut form: Vec<(&str, String)> = vec![];
            match f.kind {
                MediaKind::Video => {
                    if single {
                        form.push(("media_type", "REELS".into()));
                        form.push((
                            "share_to_feed",
                            Self::options(cx).share_to_feed.unwrap_or(true).to_string(),
                        ));
                    } else {
                        form.push(("media_type", "VIDEO".into()));
                    }
                    match self.login {
                        Login::Facebook => form.push(("upload_type", "resumable".into())),
                        Login::Instagram => form.push(("video_url", cx.links.url(f)?)),
                    }
                }
                _ => {
                    form.push(("image_url", cx.links.url(f)?));
                    if let Some(alt) = f.alt.as_ref().filter(|a| !a.trim().is_empty()) {
                        form.push(("alt_text", alt.clone()));
                    }
                }
            }
            if single {
                if !caption.is_empty() {
                    form.push(("caption", caption.to_string()));
                }
            } else {
                form.push(("is_carousel_item", "true".into()));
            }
            let r = meta::send(
                NAME,
                cx.http.post(self.url(&format!("{ig}/media"))).bearer_auth(&token).form(&form),
            )
            .await?;
            let id = r["id"].as_str().map(String::from).ok_or_else(|| missing("a container id"))?;
            p.items.insert(f.id.clone(), Item { container: id, uploaded: false });
            Self::save(cx, p)?;
        }
        let item = p.items[&f.id].clone();
        if self.login == Login::Facebook && f.kind == MediaKind::Video && !item.uploaded {
            let url = format!("{}/ig-api-upload/{GRAPH_VERSION}/{}", self.rupload, item.container);
            meta::rupload(NAME, &cx.http, &url, &token, f).await?;
            if let Some(i) = p.items.get_mut(&f.id) {
                i.uploaded = true;
            }
            Self::save(cx, p)?;
        }
        Ok(())
    }

    /// Ask where a container stands; a failed one stops the target with Meta's reason.
    async fn state(&self, cx: &PublishCx, container: &str, what: &str) -> Result<bool, ConnectorError> {
        let token = Self::token(cx)?;
        let st = meta::send(
            NAME,
            cx.http.get(self.url(container)).bearer_auth(&token).query(&[("fields", "status_code,status")]),
        )
        .await?;
        match meta::container_state(&st) {
            Container::Ready | Container::Published => Ok(true),
            Container::Working => Ok(false),
            Container::Failed(why) => {
                Err(ConnectorError::invalid(format!("{NAME} could not process {what}: {why}")))
            }
        }
    }

    pub async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut p: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if p.post.is_some() {
            return self.finish(cx, &mut p).await;
        }
        if p.posting {
            return Err(ConnectorError::unknown("the post may have been published, but its answer was lost")
                .hint("Check the Instagram account before publishing again."));
        }
        let part = cx
            .content
            .parts
            .first()
            .cloned()
            .ok_or_else(|| ConnectorError::invalid("the target has no content"))?;
        if part.media.is_empty() {
            return Err(ConnectorError::invalid("Instagram needs at least one image or video"));
        }
        let single = part.media.len() == 1;
        for f in &part.media {
            self.create(cx, &mut p, f, single, &part.text).await?;
        }
        let mut waiting = false;
        for f in &part.media {
            let c = p.items[&f.id].container.clone();
            if !self.state(cx, &c, &f.name).await? {
                waiting = true;
            }
        }
        if waiting {
            cx.mark_processing()?;
            return Ok(Outcome::Processing { poll_after_secs: 30 });
        }
        let creation = if single {
            p.items[&part.media[0].id].container.clone()
        } else {
            if p.carousel.is_none() {
                let token = Self::token(cx)?;
                let children: Vec<&str> =
                    part.media.iter().map(|m| p.items[&m.id].container.as_str()).collect();
                let mut form = vec![("media_type", "CAROUSEL".to_string()), ("children", children.join(","))];
                if !part.text.is_empty() {
                    form.push(("caption", part.text.clone()));
                }
                let r = meta::send(
                    NAME,
                    cx.http
                        .post(self.url(&format!("{}/media", cx.account.external_id)))
                        .bearer_auth(&token)
                        .form(&form),
                )
                .await?;
                p.carousel = Some(
                    r["id"].as_str().map(String::from).ok_or_else(|| missing("a carousel container id"))?,
                );
                Self::save(cx, &p)?;
            }
            let c = p.carousel.clone().unwrap_or_default();
            if !self.state(cx, &c, "the carousel").await? {
                cx.mark_processing()?;
                return Ok(Outcome::Processing { poll_after_secs: 30 });
            }
            c
        };
        let token = Self::token(cx)?;
        p.posting = true;
        Self::save(cx, &p)?;
        let r = meta::send_creating(
            NAME,
            cx.http
                .post(self.url(&format!("{}/media_publish", cx.account.external_id)))
                .bearer_auth(&token)
                .form(&[("creation_id", creation.as_str())]),
        )
        .await;
        let id = match r {
            Ok(r) => r["id"].as_str().map(String::from).ok_or_else(|| missing("the new post's id"))?,
            Err(e) => {
                if e.class != ErrorClass::Unknown {
                    p.posting = false;
                    Self::save(cx, &p)?;
                }
                return Err(e);
            }
        };
        p.post = Some(id.clone());
        p.posting = false;
        Self::save(cx, &p)?;
        p.url = meta::send(
            NAME,
            cx.http.get(self.url(&id)).bearer_auth(&token).query(&[("fields", "permalink")]),
        )
        .await
        .ok()
        .and_then(|v| v["permalink"].as_str().map(String::from));
        Self::save(cx, &p)?;
        self.finish(cx, &mut p).await
    }

    async fn finish(&self, cx: &mut PublishCx, p: &mut Progress) -> Result<Outcome, ConnectorError> {
        let id = p.post.clone().ok_or_else(|| ConnectorError::unknown("the post id was not saved"))?;
        let comment = Self::options(cx).first_comment.filter(|c| !c.trim().is_empty());
        if let (Some(text), None) = (comment, &p.comment) {
            if p.commenting {
                return Err(ConnectorError::unknown(
                    "the first comment may have been added, but its answer was lost",
                )
                .hint("Check the post; add the comment by hand if it is missing."));
            }
            let token = Self::token(cx)?;
            p.commenting = true;
            Self::save(cx, p)?;
            let r = meta::send_creating(
                NAME,
                cx.http
                    .post(self.url(&format!("{id}/comments")))
                    .bearer_auth(&token)
                    .form(&[("message", text.as_str())]),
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

    pub fn validate(&self, content: &TargetContent) -> Vec<Problem> {
        let mut out = vec![];
        let Some(part) = content.parts.first() else { return out };
        if part.media.is_empty() {
            out.push(
                Problem::new("media_required", "Instagram needs at least one image or video")
                    .at("parts[0].media")
                    .hint("Attach an image or a video; Instagram has no text-only posts."),
            );
        }
        match serde_json::from_value::<InstagramOptions>(content.options.clone()) {
            Err(e) => out.push(
                Problem::new("bad_option", format!("The Instagram options are not valid: {e}")).at("options"),
            ),
            Ok(o) => {
                if let Some(b) = o.fit_background.as_deref()
                    && imagefit::Background::parse(b).is_none()
                {
                    out.push(
                        Problem::new("bad_option", format!("'{b}' is not a colour for fit_background"))
                            .at("options.fit_background")
                            .hint("Use white, black, auto or a colour like #1a2b3c."),
                    );
                }
            }
        }
        let tags = part.text.split_whitespace().filter(|w| w.starts_with('#')).count();
        if tags > HASHTAGS_MAX {
            out.push(
                Problem::new(
                    "too_many_hashtags",
                    format!(
                        "An Instagram caption takes at most {HASHTAGS_MAX} hashtags; this one has {tags}"
                    ),
                )
                .at("parts[0].text"),
            );
        }
        let mentions = part.text.split_whitespace().filter(|w| w.starts_with('@') && w.len() > 1).count();
        if mentions > MENTIONS_MAX {
            out.push(
                Problem::new(
                    "too_many_mentions",
                    format!(
                        "An Instagram caption takes at most {MENTIONS_MAX} @ tags; this one has {mentions}"
                    ),
                )
                .at("parts[0].text"),
            );
        }
        for (j, m) in part.media.iter().enumerate() {
            let at = format!("parts[0].media[{j}]");
            if m.kind == MediaKind::Video
                && let Some(ms) = m.duration_ms
                && ms < 3_000
            {
                out.push(
                    Problem::new(
                        "video_too_short",
                        format!("Instagram takes videos of at least 3 seconds; {} lasts {} ms", m.name, ms),
                    )
                    .at(at.clone()),
                );
            }
            if m.alt.as_ref().is_some_and(|a| a.chars().count() > ALT_MAX) {
                out.push(
                    Problem::new(
                        "alt_too_long",
                        format!("Instagram takes alternative text up to {ALT_MAX} characters"),
                    )
                    .at(format!("{at}.alt")),
                );
            }
            if m.kind == MediaKind::Image && image_fit(&content.options).is_none() {
                out.extend(image_problems(m, &at, &image_limits(&content.options)));
            }
        }
        out
    }

    pub fn nothing_sent(progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.posting && p.post.is_none()
    }

    pub fn published_partly(progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        p.post.is_some()
    }
}

/// Why Instagram would refuse an image as it is, when the target does not ask for fitting.
fn image_problems(m: &MediaFile, at: &str, limits: &imagefit::Limits) -> Vec<Problem> {
    let hint = "Set the target's option fit_images to \"pad\" or \"crop\" and Sendcast prepares a JPEG copy for Instagram.";
    let mut out = vec![];
    if m.mime != limits.mime {
        out.push(
            Problem::new(
                "media_type_not_supported",
                format!("Instagram takes JPEG images only; {} is {}", m.name, m.mime),
            )
            .at(at.to_string())
            .hint(format!("Use a JPEG, or: {hint}")),
        );
    }
    if m.size > limits.max_bytes {
        out.push(
            Problem::new(
                "media_too_large",
                format!(
                    "{} is {:.1} MB; Instagram takes up to {} MB",
                    m.name,
                    m.size as f64 / MB as f64,
                    limits.max_bytes / MB
                ),
            )
            .at(at.to_string()),
        );
    }
    if !imagefit::ratio_ok(limits, m.width, m.height) {
        let (w, h) = (m.width.unwrap_or(0), m.height.unwrap_or(0));
        let low = if limits.min_ratio < 0.79 { "3:4" } else { "4:5" };
        out.push(
            Problem::new(
                "aspect_ratio",
                format!("Instagram takes images from {low} to 1.91:1; {} is {w}×{h}", m.name),
            )
            .at(at.to_string())
            .hint(format!("Crop or pad the image to 4:5 or wider, or: {hint}")),
        );
    }
    out
}

pub(crate) fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("{NAME}'s answer had no {what}"))
}

/// The refusal for a login without a professional Instagram account.
pub(crate) fn not_professional(facebook: bool) -> ConnectorError {
    let mut hint = "Switch the Instagram account to a professional account (Business or Creator) in the Instagram app: Settings → Account type and tools.".to_string();
    if facebook {
        hint.push_str(" Then link it to a Facebook Page you manage (Page settings → Linked accounts), and choose that Page when Facebook asks which Pages to share.");
    }
    ConnectorError::invalid(
        "Instagram publishing needs a professional Instagram account, and this login found none",
    )
    .hint(hint)
}

/// The declaration both Instagram connectors share; each sets its login, keys and hosts.
pub(crate) fn shared_descriptor() -> Descriptor {
    Descriptor {
        id: String::new(),
        name: String::new(),
        summary: String::new(),
        login: LoginKind::Oauth,
        login_fields: vec![],
        oauth: None,
        text: TextRules { max: CAPTION_MAX, counting: Counting::Chars, required: false },
        media: MediaRules {
            kinds: vec![MediaKind::Image, MediaKind::Video],
            max_images: 10,
            max_videos: 10,
            mix: true,
            // What Sendcast will prepare; `validate` holds a file sent as it is to 8 MB.
            max_image_bytes: 50 * MB,
            max_video_bytes: 300 * MB,
            max_video_secs: Some(15 * 60),
            // Instagram takes JPEG only; the others are accepted for `fit_images` to convert, and
            // refused by `validate` without it.
            image_types: ["image/jpeg", "image/png", "image/webp", "image/gif"].map(String::from).to_vec(),
            video_types: vec!["video/mp4".into(), "video/quicktime".into()],
            max_documents: 0,
            max_document_bytes: 0,
            documents_mix: false,
            // Instagram Login: Meta fetches images and video; the Facebook Page path narrows this.
            public_links: vec![MediaKind::Image, MediaKind::Video],
        },
        thread: None,
        processing_timeout_secs: 20 * 60,
        options_schema: options_schema::<InstagramOptions>(),
        account_settings: vec![],
        before_you_start: vec![],
        setup_steps: vec![],
        app_family: None,
        choose_accounts: false,
        guide: GUIDE.into(),
        verification: Verification::Unverified,
        references: vec![],
        hosts: vec![],
    }
}

pub struct Instagram {
    www: String,
    api: String,
    core: Core,
}

impl Default for Instagram {
    fn default() -> Self {
        Instagram::new(WWW, API, GRAPH)
    }
}

impl Instagram {
    /// A connector talking to stand-ins instead of Instagram (tests).
    pub fn new(www: &str, api: &str, graph: &str) -> Instagram {
        let t = |s: &str| s.trim_end_matches('/').to_string();
        Instagram {
            www: t(www),
            api: t(api),
            core: Core { login: Login::Instagram, graph: t(graph), rupload: String::new() },
        }
    }

    async fn me(&self, http: &reqwest::Client, token: &str) -> Result<Value, ConnectorError> {
        meta::send(
            NAME,
            http.get(self.core.url("me"))
                .bearer_auth(token)
                .query(&[("fields", "user_id,username,name,account_type,profile_picture_url")]),
        )
        .await
    }
}

#[async_trait]
impl Connector for Instagram {
    fn analytics(&self) -> Analytics {
        insights_analytics(INSIGHTS_SCOPE)
    }

    fn analytics_permitted(&self, secret: &Value) -> bool {
        granted(secret, INSIGHTS_SCOPE)
    }

    async fn discover_posts(
        &self,
        cx: &AnalyticsCx,
        at: &Discovery,
    ) -> Result<Page<FoundPost>, ConnectorError> {
        analytics::discover(&self.core, cx, at).await
    }

    async fn post_numbers(
        &self,
        cx: &AnalyticsCx,
        posts: &[TrackedRef],
    ) -> Result<Vec<PostNumbers>, ConnectorError> {
        analytics::numbers(&self.core, cx, posts).await
    }

    async fn account_numbers(
        &self,
        cx: &AnalyticsCx,
        from_day: &str,
        to_day: &str,
    ) -> Result<Vec<crate::analytics::AccountDay>, ConnectorError> {
        analytics::account_days(&self.core, cx, from_day, to_day).await
    }

    fn descriptor(&self) -> Descriptor {
        let mut d = shared_descriptor();
        d.id = "instagram".into();
        d.name = "Instagram (Instagram Login)".into();
        d.summary = "Posts images, carousels and reels to an Instagram professional account, logging in with Instagram".into();
        d.oauth = Some(OauthInfo {
            scopes: SCOPES.split(',').map(String::from).collect(),
            developer_portal: "https://developers.facebook.com/apps".into(),
            client_id_label: "Instagram App ID".into(),
            client_secret_label: "Instagram App Secret".into(),
        });
        d.before_you_start = vec![
            "Only Instagram professional accounts (Business or Creator) can be published to; personal accounts are refused.".into(),
            "You need your own Meta app. In development mode it publishes only for Instagram accounts added as testers of the app; publishing for anyone else needs Meta's App Review.".into(),
            "Meta fetches every image and video from Sendcast's public address through signed links valid for 2 days, so SENDCAST_PUBLIC_URL must be an https address Meta can reach.".into(),
            "Instagram allows 100 API-published posts per account in 24 hours (a carousel counts as one), images in JPEG only, and has no text-only posts.".into(),
        ];
        d.setup_steps = vec![
            "Create the Meta app as described in the shared Meta setup (docs/connectors/meta.md), with the Instagram use case and API setup with Instagram login.".into(),
            "Under API setup with Instagram login → Set up Instagram business login, add {redirect_uri} as a redirect URL.".into(),
            "Add the permissions instagram_business_basic, instagram_business_content_publish, instagram_business_manage_comments and instagram_business_manage_insights (for analytics), and add your Instagram account as an Instagram tester (App roles) while the app is in development mode.".into(),
            "Copy the Instagram App ID and Instagram App Secret (shown on the same page, not the Meta App ID) into Sendcast.".into(),
            "Check that SENDCAST_PUBLIC_URL is this instance's https address, reachable from the internet, then connect.".into(),
        ];
        d.references = vec![
            "Postiz libraries/nestjs-libraries/src/integrations/social/instagram.standalone.provider.ts (read at b4b7d80, 2026-12-06)".into(),
            "Postiz libraries/nestjs-libraries/src/integrations/social/instagram.provider.ts (read at b4b7d80, 2026-12-06)".into(),
            "siar rust/src/providers/instagram.rs (read at b77f938, 2026-12-06)".into(),
        ];
        d.hosts = vec!["www.instagram.com".into(), "api.instagram.com".into(), "graph.instagram.com".into()];
        d
    }

    fn authorize_url(
        &self,
        app: &AppKeys,
        redirect_uri: &str,
        state: &str,
        _challenge: &str,
    ) -> Result<String, ConnectorError> {
        reqwest::Url::parse_with_params(
            &format!("{}/oauth/authorize", self.www),
            &[
                ("client_id", app.client_id.as_str()),
                ("redirect_uri", redirect_uri),
                ("response_type", "code"),
                ("scope", SCOPES),
                ("state", state),
            ],
        )
        .map(|u| u.to_string())
        .map_err(|e| ConnectorError::unknown(e.to_string()))
    }

    async fn complete_login(
        &self,
        http: &reqwest::Client,
        app: &AppKeys,
        redirect_uri: &str,
        code: &str,
        _verifier: &str,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let short = meta::send(
            NAME,
            http.post(format!("{}/oauth/access_token", self.api)).form(&[
                ("client_id", app.client_id.as_str()),
                ("client_secret", app.client_secret.as_str()),
                ("grant_type", "authorization_code"),
                ("redirect_uri", redirect_uri),
                ("code", code),
            ]),
        )
        .await?;
        let short = if short["data"].is_array() { short["data"][0].clone() } else { short };
        let short_token = short["access_token"].as_str().ok_or_else(|| missing("access token"))?;
        let long = meta::send(
            NAME,
            http.get(format!("{}/access_token", self.core.graph)).query(&[
                ("grant_type", "ig_exchange_token"),
                ("client_secret", app.client_secret.as_str()),
                ("access_token", short_token),
            ]),
        )
        .await?;
        let token =
            long["access_token"].as_str().ok_or_else(|| missing("long-lived access token"))?.to_string();
        let me = self.me(http, &token).await?;
        let kind = me["account_type"].as_str().unwrap_or("BUSINESS");
        if !matches!(kind, "BUSINESS" | "MEDIA_CREATOR" | "CREATOR") {
            return Err(not_professional(false));
        }
        let id = me["user_id"]
            .as_str()
            .map(String::from)
            .or_else(|| me["user_id"].as_i64().map(|n| n.to_string()))
            .or_else(|| me["id"].as_str().map(String::from))
            .ok_or_else(|| missing("user id"))?;
        Ok(vec![NewAccount {
            name: me["name"]
                .as_str()
                .filter(|n| !n.is_empty())
                .or(me["username"].as_str())
                .unwrap_or("Instagram")
                .to_string(),
            handle: me["username"].as_str().map(String::from),
            picture: me["profile_picture_url"].as_str().map(String::from),
            secret: {
                let mut s = json!({"access_token": token, "user_id": id});
                // Instagram Login answers the code with the permissions the person granted.
                let perms = match &short["permissions"] {
                    Value::String(p) => Some(p.clone()),
                    Value::Array(a) => Some(a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(",")),
                    _ => None,
                };
                if let Some(p) = perms {
                    s["scope"] = json!(p);
                }
                s
            },
            external_id: id,
            expires_in: meta::renew_by(Some(long["expires_in"].as_i64().unwrap_or(5_184_000))),
            has_refresh: true,
            settings: json!({}),
        }])
    }

    async fn refresh(
        &self,
        http: &reqwest::Client,
        _app: Option<&AppKeys>,
        secret: &Value,
    ) -> Result<Option<Renewed>, ConnectorError> {
        let url = format!("{}/refresh_access_token", self.core.graph);
        meta::refresh_long_lived(NAME, http, &url, "ig_refresh_token", secret).await
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        _account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        self.me(http, secret["access_token"].as_str().unwrap_or_default()).await.map(|_| ())
    }

    fn image_fit(&self, options: &Value) -> Option<(crate::imagefit::Limits, crate::imagefit::Plan)> {
        image_fit(options)
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        self.core.validate(content)
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        self.core.publish(cx).await
    }

    async fn poll(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        self.core.publish(cx).await
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        Core::nothing_sent(progress)
    }

    fn published_partly(&self, progress: &Value) -> bool {
        Core::published_partly(progress)
    }
}

#[cfg(test)]
pub(crate) mod tests;
