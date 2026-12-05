//! Threads (design decisions 2 and 6): a Threads login with the Threads app id and secret of the
//! person's Meta app, long-lived tokens renewed about ten days before they expire, then posts
//! through containers: text, an image, a video or a carousel, hand-written threads as reply chains,
//! and who may reply. Meta fetches media from the account's public media address.
//! Guide: `docs/connectors/threads.md`; app setup: `docs/connectors/meta.md`.

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::meta::{self, Container, THREADS_VERSION};
use super::*;
use crate::error::Problem;
use crate::media::MediaKind;

const NAME: &str = "Threads";
const GUIDE: &str = "docs/connectors/threads.md";
pub const WWW: &str = "https://threads.com";
pub const GRAPH: &str = "https://graph.threads.com";
const SCOPES: &str = "threads_basic,threads_content_publish,threads_manage_replies";
const TEXT_MAX: usize = 500;
const MB: u64 = 1024 * 1024;

/// Options of a Threads target.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ThreadsOptions {
    /// Who may reply to the posts: everyone (default), accounts you follow, only accounts you
    /// mention, only you (parent post author) or your followers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_control: Option<ReplyControl>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReplyControl {
    Everyone,
    AccountsYouFollow,
    MentionedOnly,
    ParentPostAuthorOnly,
    FollowersOnly,
}

impl ReplyControl {
    fn as_str(self) -> &'static str {
        match self {
            ReplyControl::Everyone => "everyone",
            ReplyControl::AccountsYouFollow => "accounts_you_follow",
            ReplyControl::MentionedOnly => "mentioned_only",
            ReplyControl::ParentPostAuthorOnly => "parent_post_author_only",
            ReplyControl::FollowersOnly => "followers_only",
        }
    }
}

/// Saved after each step: containers of the part in progress, then each published part.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    #[serde(default)]
    parts: Vec<Done>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    current: Option<Current>,
    /// The part being published: if the answer is lost, a restart must not publish it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    posting: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Done {
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Current {
    index: usize,
    /// Media id → carousel item container.
    #[serde(default)]
    children: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    container: Option<String>,
}

pub struct Threads {
    www: String,
    graph: String,
}

impl Default for Threads {
    fn default() -> Self {
        Threads::new(WWW, GRAPH)
    }
}

impl Threads {
    /// A connector talking to stand-ins instead of Threads (tests).
    pub fn new(www: &str, graph: &str) -> Threads {
        Threads { www: www.trim_end_matches('/').into(), graph: graph.trim_end_matches('/').into() }
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{THREADS_VERSION}/{path}", self.graph)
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

    async fn me(&self, http: &reqwest::Client, token: &str) -> Result<Value, ConnectorError> {
        meta::send(
            NAME,
            http.get(self.url("me"))
                .bearer_auth(token)
                .query(&[("fields", "id,username,name,threads_profile_picture_url")]),
        )
        .await
    }

    fn address(cx: &PublishCx, f: &MediaFile) -> Result<String, ConnectorError> {
        meta::media_url(&cx.account.settings, f).ok_or_else(|| {
            ConnectorError::invalid(format!(
                "{NAME} fetches {} from a public address, and this account has no public media address",
                f.name
            ))
            .hint(format!("Enter the account's public media address in its settings. Guide: {GUIDE}"))
        })
    }

    async fn create(&self, cx: &PublishCx, form: Vec<(&str, String)>) -> Result<String, ConnectorError> {
        let token = Self::token(cx)?;
        let r = meta::send(
            NAME,
            cx.http
                .post(self.url(&format!("{}/threads", cx.account.external_id)))
                .bearer_auth(&token)
                .form(&form),
        )
        .await?;
        r["id"].as_str().map(String::from).ok_or_else(|| missing("a container id"))
    }

    async fn ready(&self, cx: &PublishCx, container: &str, what: &str) -> Result<bool, ConnectorError> {
        let token = Self::token(cx)?;
        let st = meta::send(
            NAME,
            cx.http.get(self.url(container)).bearer_auth(&token).query(&[("fields", "status,error_message")]),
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

    /// Bring one part from nothing to published, saving after each container and the publish.
    /// `Ok(false)` when Threads is still processing.
    async fn part(&self, cx: &mut PublishCx, p: &mut Progress, i: usize) -> Result<bool, ConnectorError> {
        let part = cx.content.parts[i].clone();
        let opts: ThreadsOptions = serde_json::from_value(cx.content.options.clone()).unwrap_or_default();
        if p.current.as_ref().is_none_or(|c| c.index != i) {
            p.current = Some(Current { index: i, ..Default::default() });
        }
        let carousel = part.media.len() > 1;
        if carousel {
            for f in &part.media {
                if p.current.as_ref().is_some_and(|c| c.children.contains_key(&f.id)) {
                    continue;
                }
                let mut form = vec![("is_carousel_item", "true".to_string())];
                match f.kind {
                    MediaKind::Video => {
                        form.push(("media_type", "VIDEO".into()));
                        form.push(("video_url", Self::address(cx, f)?));
                    }
                    _ => {
                        form.push(("media_type", "IMAGE".into()));
                        form.push(("image_url", Self::address(cx, f)?));
                        if let Some(alt) = f.alt.as_ref().filter(|a| !a.trim().is_empty()) {
                            form.push(("alt_text", alt.clone()));
                        }
                    }
                }
                let id = self.create(cx, form).await?;
                if let Some(c) = p.current.as_mut() {
                    c.children.insert(f.id.clone(), id);
                }
                Self::save(cx, p)?;
            }
            let children = p.current.as_ref().map(|c| c.children.clone()).unwrap_or_default();
            let mut waiting = false;
            for f in &part.media {
                if !self.ready(cx, &children[&f.id], &f.name).await? {
                    waiting = true;
                }
            }
            if waiting {
                return Ok(false);
            }
        }
        if p.current.as_ref().is_some_and(|c| c.container.is_none()) {
            let mut form: Vec<(&str, String)> = vec![];
            match (carousel, part.media.first()) {
                (true, _) => {
                    let children = p.current.as_ref().map(|c| c.children.clone()).unwrap_or_default();
                    let ids: Vec<&str> = part.media.iter().map(|m| children[&m.id].as_str()).collect();
                    form.push(("media_type", "CAROUSEL".into()));
                    form.push(("children", ids.join(",")));
                }
                (false, Some(f)) if f.kind == MediaKind::Video => {
                    form.push(("media_type", "VIDEO".into()));
                    form.push(("video_url", Self::address(cx, f)?));
                }
                (false, Some(f)) => {
                    form.push(("media_type", "IMAGE".into()));
                    form.push(("image_url", Self::address(cx, f)?));
                    if let Some(alt) = f.alt.as_ref().filter(|a| !a.trim().is_empty()) {
                        form.push(("alt_text", alt.clone()));
                    }
                }
                (false, None) => form.push(("media_type", "TEXT".into())),
            }
            if !part.text.is_empty() {
                form.push(("text", part.text.clone()));
            }
            if let Some(prev) = p.parts.last() {
                form.push(("reply_to_id", prev.id.clone()));
            }
            if let Some(rc) = opts.reply_control {
                form.push(("reply_control", rc.as_str().into()));
            }
            let id = self.create(cx, form).await?;
            if let Some(c) = p.current.as_mut() {
                c.container = Some(id);
            }
            Self::save(cx, p)?;
        }
        let container = p.current.as_ref().and_then(|c| c.container.clone()).unwrap_or_default();
        if !self.ready(cx, &container, "the post").await? {
            return Ok(false);
        }
        let token = Self::token(cx)?;
        p.posting = Some(i);
        Self::save(cx, p)?;
        let r = meta::send_creating(
            NAME,
            cx.http
                .post(self.url(&format!("{}/threads_publish", cx.account.external_id)))
                .bearer_auth(&token)
                .form(&[("creation_id", container.as_str())]),
        )
        .await;
        let id = match r {
            Ok(r) => r["id"].as_str().map(String::from).ok_or_else(|| missing("the new post's id"))?,
            Err(e) => {
                if e.class != ErrorClass::Unknown {
                    p.posting = None;
                    Self::save(cx, p)?;
                }
                return Err(e);
            }
        };
        p.parts.push(Done { id: id.clone(), url: None });
        p.current = None;
        p.posting = None;
        Self::save(cx, p)?;
        let url = meta::send(
            NAME,
            cx.http.get(self.url(&id)).bearer_auth(&token).query(&[("fields", "permalink")]),
        )
        .await
        .ok()
        .and_then(|v| v["permalink"].as_str().map(String::from));
        if let Some(d) = p.parts.last_mut() {
            d.url = url;
        }
        Self::save(cx, p)?;
        Ok(true)
    }
}

fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("{NAME}'s answer had no {what}"))
}

/// Threads counts text in characters, except that an emoji counts as its UTF-8 bytes.
pub fn threads_length(text: &str) -> usize {
    text.chars()
        .map(|c| {
            let cp = c as u32;
            let emoji = cp >= 0x1F000
                || (0x2600..=0x27BF).contains(&cp)
                || (0x2B00..=0x2BFF).contains(&cp)
                || cp == 0x200D
                || (0xFE00..=0xFE0F).contains(&cp);
            if emoji { c.len_utf8() } else { 1 }
        })
        .sum()
}

#[async_trait]
impl Connector for Threads {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "threads".into(),
            name: NAME.into(),
            summary: "Posts text, images, videos, carousels and threads to your Threads account".into(),
            login: LoginKind::Oauth,
            login_fields: vec![],
            oauth: Some(OauthInfo {
                scopes: SCOPES.split(',').map(String::from).collect(),
                developer_portal: "https://developers.facebook.com/apps".into(),
                client_id_label: "Threads App ID".into(),
                client_secret_label: "Threads App Secret".into(),
            }),
            text: TextRules { max: TEXT_MAX, counting: Counting::Chars, required: false },
            media: MediaRules {
                kinds: vec![MediaKind::Image, MediaKind::Video],
                max_images: 20,
                max_videos: 20,
                mix: true,
                max_image_bytes: 8 * MB,
                max_video_bytes: 1024 * MB,
                max_video_secs: Some(5 * 60),
                image_types: vec!["image/jpeg".into(), "image/png".into()],
                video_types: vec!["video/mp4".into(), "video/quicktime".into()],
                max_documents: 0,
                max_document_bytes: 0,
                documents_mix: false,
                public_links: vec![],
            },
            thread: Some(ThreadRules { max_parts: 20 }),
            processing_timeout_secs: 20 * 60,
            options_schema: options_schema::<ThreadsOptions>(),
            account_settings: vec![meta::media_address_field(NAME)],
            before_you_start: vec![
                "You need your own Meta app with the Threads use case. Until Meta grants advanced access to threads_content_publish through App Review, it can publish only for Threads accounts added as testers of the app.".into(),
                "Meta fetches every image and video from a public https address: to post media you must serve Sendcast's media folder to the internet and enter that address in the account's settings. Text posts need nothing more.".into(),
                "Threads allows 250 API-published posts and 1,000 replies per account in 24 hours. Meta asks people with private profiles to log in again every 90 days, whatever Sendcast renews.".into(),
            ],
            setup_steps: vec![
                "Create the Meta app with the Threads use case as described in the shared Meta setup (docs/connectors/meta.md).".into(),
                "In the Threads use case settings, add {redirect_uri} as the Redirect Callback URL (and as the uninstall and delete callback addresses if Meta asks for them).".into(),
                "Add the permissions threads_basic, threads_content_publish and threads_manage_replies, and invite your Threads account as a Threads tester (App roles), then accept the invitation in Threads (Settings → Account → Website permissions).".into(),
                "Copy the Threads App ID and Threads App Secret from the Threads use case settings (not the Meta App ID) into Sendcast.".into(),
                "Connect, then enter the account's public media address in its settings if you will post images or video.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/threads.provider.ts (read at b4b7d80, 2026-12-06)".into(),
                "siar rust/src/providers/threads.rs (read at b77f938, 2026-12-06)".into(),
            ],
            hosts: vec!["threads.com".into(), "graph.threads.com".into()],
        }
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
                ("scope", SCOPES),
                ("response_type", "code"),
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
            http.post(format!("{}/oauth/access_token", self.graph)).form(&[
                ("client_id", app.client_id.as_str()),
                ("client_secret", app.client_secret.as_str()),
                ("code", code),
                ("grant_type", "authorization_code"),
                ("redirect_uri", redirect_uri),
            ]),
        )
        .await?;
        let short = short["access_token"].as_str().ok_or_else(|| missing("access token"))?;
        let long = meta::send(
            NAME,
            http.get(format!("{}/access_token", self.graph)).query(&[
                ("grant_type", "th_exchange_token"),
                ("client_secret", app.client_secret.as_str()),
                ("access_token", short),
            ]),
        )
        .await?;
        let token =
            long["access_token"].as_str().ok_or_else(|| missing("long-lived access token"))?.to_string();
        let me = self.me(http, &token).await?;
        let id = me["id"].as_str().ok_or_else(|| missing("user id"))?.to_string();
        Ok(vec![NewAccount {
            name: me["name"]
                .as_str()
                .filter(|n| !n.is_empty())
                .or(me["username"].as_str())
                .unwrap_or("Threads")
                .to_string(),
            handle: me["username"].as_str().map(String::from),
            picture: me["threads_profile_picture_url"].as_str().map(String::from),
            secret: json!({"access_token": token, "user_id": id}),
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
        let url = format!("{}/refresh_access_token", self.graph);
        meta::refresh_long_lived(NAME, http, &url, "th_refresh_token", secret).await
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        _account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        self.me(http, secret["access_token"].as_str().unwrap_or_default()).await.map(|_| ())
    }

    fn validate_settings(&self, settings: &Value) -> Vec<Problem> {
        meta::check_media_address(settings)
    }

    fn count(&self, text: &str, _account: &AccountView) -> Count {
        Count { length: threads_length(text), limit: TEXT_MAX }
    }

    async fn validate(&self, cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let mut out = vec![];
        for (i, part) in content.parts.iter().enumerate() {
            if part.media.is_empty() && part.text.trim().is_empty() {
                out.push(
                    Problem::new("empty_post", "A Threads post needs text, an image or a video")
                        .at(format!("parts[{i}].text")),
                );
            }
        }
        out.extend(meta::media_address_problems(NAME, GUIDE, &cx.account.settings, content, |_| true));
        out
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut p: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        let total = cx.content.parts.len();
        for i in p.parts.len()..total {
            if p.posting == Some(i) {
                return Err(ConnectorError::unknown(format!(
                    "part {} of {total} may have been published, but its answer was lost",
                    i + 1
                ))
                .hint("Check the thread on Threads before publishing again."));
            }
            match self.part(cx, &mut p, i).await {
                Ok(true) => {}
                Ok(false) => {
                    cx.mark_processing()?;
                    return Ok(Outcome::Processing { poll_after_secs: 30 });
                }
                Err(mut e) => {
                    if total > 1 {
                        e.message = format!("part {} of {total}: {}", i + 1, e.message);
                    }
                    return Err(e);
                }
            }
        }
        let first = p.parts.first().ok_or_else(|| ConnectorError::invalid("the target has no parts"))?;
        Ok(Outcome::Published { id: first.id.clone(), url: first.url.clone() })
    }

    async fn poll(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        self.publish(cx).await
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        p.posting.is_none() && p.parts.is_empty()
    }

    fn published_partly(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.parts.is_empty()
    }
}

#[cfg(test)]
mod tests;
