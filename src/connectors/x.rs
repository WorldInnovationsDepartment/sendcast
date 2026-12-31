//! X (design decision 11): a browser login with PKCE through the person's own X app, posts and
//! hand-written threads through `POST /2/tweets`, media through the v2 chunked upload. Length is
//! counted the way X counts it (`count`). Guide: `docs/connectors/x.md`.

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::error::Problem;
use crate::media::MediaKind;

pub mod analytics;
pub mod count;

const NAME: &str = "X";
pub const WWW: &str = "https://x.com";
pub const API: &str = "https://api.x.com";
const SCOPES: &str = "tweet.read tweet.write users.read offline.access media.write";
const GUIDE: &str = "docs/connectors/x.md";
const MB: u64 = 1024 * 1024;
/// Size of one appended piece of a file (X recommends 5 MB or less).
const SEGMENT: u64 = 4 * MB;
const READ_CHUNK: usize = 1024 * 1024;
const ALT_MAX: usize = 1000;

/// Options of an X target (none yet).
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct XOptions {}

/// Saved after each step: uploads, then each published part of the thread.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// Media id → its upload on X.
    #[serde(default)]
    media: BTreeMap<String, Upload>,
    /// X media ids still being processed.
    #[serde(default)]
    processing: Vec<String>,
    /// Published parts, in order. A retry continues after the last one.
    #[serde(default)]
    parts: Vec<PublishedPart>,
    /// The index of the part being posted: if the answer is lost, a restart must not post again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    posting: Option<usize>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Upload {
    id: String,
    /// Pieces appended so far.
    #[serde(default)]
    segments: u64,
    #[serde(default)]
    finalized: bool,
    #[serde(default)]
    alt_done: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PublishedPart {
    id: String,
    url: String,
}

pub struct X {
    www: String,
    api: String,
}

impl Default for X {
    fn default() -> Self {
        X::new(WWW, API)
    }
}

impl X {
    /// A connector talking to stand-ins instead of X (tests).
    pub fn new(www: &str, api: &str) -> X {
        X { www: www.trim_end_matches('/').into(), api: api.trim_end_matches('/').into() }
    }

    fn url(&self, path: &str) -> String {
        format!("{}/2/{path}", self.api)
    }

    async fn me(&self, http: &reqwest::Client, access: &str) -> Result<Value, ConnectorError> {
        send(
            http.get(self.url("users/me"))
                .query(&[("user.fields", "profile_image_url,verified_type,subscription_type")])
                .bearer_auth(access),
        )
        .await
    }

    async fn token(
        &self,
        http: &reqwest::Client,
        app: &AppKeys,
        form: &[(&str, &str)],
    ) -> Result<Value, ConnectorError> {
        let mut form = form.to_vec();
        form.push(("client_id", &app.client_id));
        send(
            http.post(self.url("oauth2/token"))
                .basic_auth(&app.client_id, Some(&app.client_secret))
                .form(&form),
        )
        .await
    }

    /// Initialise, append every piece not sent yet, finalise and set the alternative text.
    async fn upload(
        &self,
        cx: &mut PublishCx,
        progress: &mut Progress,
        f: &MediaFile,
    ) -> Result<(), ConnectorError> {
        let auth = cx.bearer()?;
        if !progress.media.contains_key(&f.id) {
            let category = match (f.kind, f.mime.as_str()) {
                (MediaKind::Video, _) => "tweet_video",
                (_, "image/gif") => "tweet_gif",
                _ => "tweet_image",
            };
            let init = send(
                cx.http
                    .post(self.url("media/upload/initialize"))
                    .header("authorization", &auth)
                    .json(&json!({"media_type": f.mime, "total_bytes": f.size, "media_category": category})),
            )
            .await?;
            let id = init["data"]["id"].as_str().ok_or_else(|| missing("a media id"))?.to_string();
            progress.media.insert(f.id.clone(), Upload { id, ..Default::default() });
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        }
        let up = progress.media[&f.id].clone();
        let pieces = f.size.div_ceil(SEGMENT).max(1);
        for i in up.segments..pieces {
            let start = i * SEGMENT;
            let len = SEGMENT.min(f.size - start);
            let reader = f.range_reader(READ_CHUNK, start, len).await?;
            let piece = reqwest::multipart::Part::stream_with_length(
                reqwest::Body::wrap_stream(reader.into_stream()),
                len,
            )
            .file_name(f.name.clone())
            .mime_str("application/octet-stream")
            .map_err(|e| ConnectorError::unknown(e.to_string()))?;
            let form =
                reqwest::multipart::Form::new().text("segment_index", i.to_string()).part("media", piece);
            send(
                cx.http
                    .post(self.url(&format!("media/upload/{}/append", up.id)))
                    .header("authorization", &auth)
                    .multipart(form),
            )
            .await?;
            if let Some(u) = progress.media.get_mut(&f.id) {
                u.segments = i + 1;
            }
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        }
        if !up.finalized {
            let fin = send(
                cx.http
                    .post(self.url(&format!("media/upload/{}/finalize", up.id)))
                    .header("authorization", &auth),
            )
            .await?;
            if let Some(u) = progress.media.get_mut(&f.id) {
                u.finalized = true;
            }
            if matches!(fin["data"]["processing_info"]["state"].as_str(), Some("pending" | "in_progress")) {
                progress.processing.push(up.id.clone());
            }
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        }
        let alt = f.alt.clone().filter(|a| !a.trim().is_empty());
        if let Some(alt) = alt.filter(|_| f.kind == MediaKind::Image && !up.alt_done) {
            send(
                cx.http
                    .post(self.url("media/metadata"))
                    .header("authorization", &auth)
                    .json(&json!({"id": up.id, "metadata": {"alt_text": {"text": alt}}})),
            )
            .await?;
            if let Some(u) = progress.media.get_mut(&f.id) {
                u.alt_done = true;
            }
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        }
        Ok(())
    }

    /// Post every part not posted yet, each as a reply to the previous one.
    async fn post_parts(
        &self,
        cx: &mut PublishCx,
        progress: &mut Progress,
    ) -> Result<Outcome, ConnectorError> {
        let auth = cx.bearer()?;
        let parts = cx.content.parts.clone();
        let total = parts.len();
        for (i, part) in parts.iter().enumerate().skip(progress.parts.len()) {
            let mut body = json!({"text": part.text});
            let ids: Vec<&str> =
                part.media.iter().filter_map(|m| progress.media.get(&m.id)).map(|u| u.id.as_str()).collect();
            if !ids.is_empty() {
                body["media"] = json!({"media_ids": ids});
            }
            if let Some(prev) = progress.parts.last() {
                body["reply"] = json!({"in_reply_to_tweet_id": prev.id});
            }
            progress.posting = Some(i);
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
            let answer =
                send(cx.http.post(self.url("tweets")).header("authorization", &auth).json(&body)).await;
            let r = match answer {
                Ok(r) => r,
                Err(mut e) => {
                    // Refused, so this part is not public: a retry may post it.
                    progress.posting = None;
                    cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
                    if total > 1 {
                        e.message = format!("part {} of {total}: {}", i + 1, e.message);
                    }
                    return Err(e);
                }
            };
            let id = r["data"]["id"].as_str().ok_or_else(|| missing("the new post's id"))?.to_string();
            progress.parts.push(PublishedPart { url: post_url(cx.account.handle.as_deref(), &id), id });
            progress.posting = None;
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        }
        let first =
            progress.parts.first().ok_or_else(|| ConnectorError::invalid("the target has no parts"))?;
        Ok(Outcome::Published { id: first.id.clone(), url: Some(first.url.clone()) })
    }
}

fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("{NAME}'s answer had no {what}"))
}

pub fn post_url(handle: Option<&str>, id: &str) -> String {
    match handle {
        Some(h) if !h.is_empty() => format!("https://x.com/{h}/status/{id}"),
        _ => format!("https://x.com/i/web/status/{id}"),
    }
}

/// Send a request to X: like `send_json`, but reads X's rate-limit reset time and explains
/// refusals caused by the app's access level or credits.
async fn send(req: reqwest::RequestBuilder) -> Result<Value, ConnectorError> {
    let resp = req.send().await.map_err(|e| ConnectorError::from_reqwest(NAME, &e))?;
    let status = resp.status().as_u16();
    let header = |k: &str| {
        resp.headers().get(k).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<i64>().ok())
    };
    let retry_after = header("retry-after").map(|s| s.max(0) as u64).or_else(|| {
        header("x-rate-limit-reset")
            .map(|reset| (reset - chrono::Utc::now().timestamp()).clamp(1, 900) as u64)
    });
    let text = crate::connectors::errors::read_text(resp)
        .await
        .map_err(|e| ConnectorError::from_reqwest(NAME, &e))?;
    if !(200..300).contains(&status) {
        return Err(explain(ConnectorError::from_status(NAME, status, &text, retry_after), status));
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text)
        .map_err(|_| ConnectorError::unknown(format!("{NAME} sent an answer that is not JSON")))
}

/// The classified error of a refused answer to a request that makes something public.
fn refusal(a: &super::errors::Answer) -> ConnectorError {
    let header =
        |k: &str| a.headers.get(k).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<i64>().ok());
    let retry_after = header("retry-after").map(|s| s.max(0) as u64).or_else(|| {
        header("x-rate-limit-reset")
            .map(|reset| (reset - chrono::Utc::now().timestamp()).clamp(1, 900) as u64)
    });
    explain(ConnectorError::from_status(NAME, a.status, &a.text, retry_after), a.status)
}

/// Name the app's access level or credits as the cause when X refuses for that reason.
fn explain(mut e: ConnectorError, status: u16) -> ConnectorError {
    let m = e.message.to_lowercase();
    let access = m.contains("client-forbidden")
        || m.contains("not enrolled")
        || m.contains("client-not-enrolled")
        || m.contains("access level")
        || m.contains("oauth1-permissions")
        || m.contains("not permitted to perform this action");
    let credits = status == 402 || m.contains("credits") || m.contains("usage-capped");
    if (status == 403 && access) || credits {
        e.class = ErrorClass::Invalid;
        let cause = if credits {
            "Your X app has no credits left for posting, or its usage cap was reached"
        } else {
            "Your X app's access level does not allow posting"
        };
        e.hint = Some(format!(
            "{cause}. Check the app's plan and credits in the X developer console (https://console.x.com), then retry. Setup guide: {GUIDE}"
        ));
    }
    e
}

#[async_trait]
impl Connector for X {
    fn analytics(&self) -> Analytics {
        Analytics { auto: Some(AutoAnalytics { paid: true, needs: vec![] }), import: None }
    }

    fn analytics_cost(&self, posts_per_month: i64) -> Option<CostEstimate> {
        Some(analytics::cost(posts_per_month))
    }

    /// `tweet.read` and `users.read` come with every login; an older login without a recorded
    /// scope had them too.
    fn analytics_permitted(&self, secret: &Value) -> bool {
        secret["scope"].as_str().is_none_or(|s| s.split(' ').any(|x| x == "tweet.read"))
    }

    async fn discover_posts(
        &self,
        cx: &AnalyticsCx,
        at: &Discovery,
    ) -> Result<Page<FoundPost>, ConnectorError> {
        analytics::discover(self, cx, at).await
    }

    async fn post_numbers(
        &self,
        cx: &AnalyticsCx,
        posts: &[TrackedRef],
    ) -> Result<Vec<PostNumbers>, ConnectorError> {
        analytics::numbers(self, cx, posts).await
    }

    async fn account_numbers(
        &self,
        cx: &AnalyticsCx,
        _from_day: &str,
        to_day: &str,
    ) -> Result<Vec<crate::analytics::AccountDay>, ConnectorError> {
        analytics::followers(self, cx, to_day).await
    }

    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "x".into(),
            name: NAME.into(),
            summary: "Posts text, threads, images and video to your X account".into(),
            login: LoginKind::Oauth,
            login_fields: vec![],
            oauth: Some(OauthInfo {
                scopes: SCOPES.split(' ').map(String::from).collect(),
                developer_portal: "https://console.x.com".into(),
                client_id_label: "OAuth 2.0 Client ID".into(),
                client_secret_label: "OAuth 2.0 Client Secret".into(),
            }),
            text: TextRules { max: count::MAX, counting: Counting::XWeighted, required: false },
            media: MediaRules {
                kinds: vec![MediaKind::Image, MediaKind::Video],
                max_images: 4,
                max_videos: 1,
                mix: false,
                // GIFs may be 15 MB; other images 5 MB (checked in `validate`).
                max_image_bytes: 15 * MB,
                max_video_bytes: 8 * 1024 * MB,
                max_video_secs: Some(20 * 60),
                image_types: vec!["image/jpeg".into(), "image/png".into(), "image/gif".into(), "image/webp".into()],
                video_types: vec!["video/mp4".into(), "video/quicktime".into()],
                max_documents: 0,
                max_document_bytes: 0,
                documents_mix: false,
                public_links: vec![],
            },
            thread: Some(ThreadRules { max_parts: 25 }),
            processing_timeout_secs: 30 * 60,
            options_schema: options_schema::<XOptions>(),
            account_settings: vec![
                Field::new(
                    "long_posts",
                    "Long posts",
                    FieldKind::Bool,
                    false,
                    "The account may post up to 25,000 characters (X Premium). Set at login from the account's subscription.",
                )
                .default(json!(false)),
            ],
            before_you_start: vec![
                "X charges per request, and your app needs credits or a plan that allows creating posts. A post with a link costs more than one without; see the guide for the current prices.".into(),
                "Posts longer than 280 counted characters need an X Premium subscription on the account.".into(),
            ],
            setup_steps: vec![
                "Open the X developer console (https://console.x.com), create a project and an app, and give the app credits or a plan that allows creating posts.".into(),
                "In the app's User authentication settings choose OAuth 2.0, type \"Web App, Automated App or Bot\" (a confidential client), and permissions \"Read and write\".".into(),
                "Add {redirect_uri} as the Callback URI / Redirect URL, and any website address.".into(),
                "Copy the OAuth 2.0 Client ID and Client Secret into Sendcast.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Verified {
                date: "2026-12-05".into(),
                guide_section: "First real posts".into(),
            },
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/x.provider.ts (read for the first change, by 2026-12-05)".into(),
                "siar X connector (read for the first change, by 2026-12-05)".into(),
            ],
            hosts: vec!["x.com".into(), "api.x.com".into()],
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
            &format!("{}/i/oauth2/authorize", self.www),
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
                app,
                &[
                    ("grant_type", "authorization_code"),
                    ("code", code),
                    ("redirect_uri", redirect_uri),
                    ("code_verifier", verifier),
                ],
            )
            .await?;
        let granted = token["scope"].as_str().unwrap_or(SCOPES);
        if !granted.split(' ').any(|s| s == "tweet.write") {
            return Err(ConnectorError::invalid("X did not grant permission to post (tweet.write)").hint(
                "Set the app's permissions to \"Read and write\" in its User authentication settings, then connect again.",
            ));
        }
        let access = token["access_token"].as_str().unwrap_or_default().to_string();
        let me = self.me(http, &access).await?;
        let u = &me["data"];
        let id = u["id"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| missing("user id"))?;
        Ok(vec![NewAccount {
            external_id: id.to_string(),
            name: u["name"].as_str().unwrap_or("X account").to_string(),
            handle: u["username"].as_str().map(String::from),
            picture: u["profile_image_url"].as_str().map(String::from),
            has_refresh: token["refresh_token"].is_string(),
            expires_in: token["expires_in"].as_i64(),
            secret: token,
            settings: json!({"long_posts": long_posts(u)}),
        }])
    }

    async fn refresh(
        &self,
        http: &reqwest::Client,
        app: Option<&AppKeys>,
        secret: &Value,
    ) -> Result<Option<Renewed>, ConnectorError> {
        let Some(rt) = secret["refresh_token"].as_str() else { return Ok(None) };
        let app = app.ok_or_else(|| ConnectorError::credentials("the X app keys are missing"))?;
        let token = self
            .token(http, app, &[("grant_type", "refresh_token"), ("refresh_token", rt)])
            .await
            .map_err(|mut e| {
                if e.class == ErrorClass::Invalid {
                    e.class = ErrorClass::Credentials;
                }
                e
            })?;
        let mut secret = token.clone();
        // X replaces the refresh token on each use; keep the old one only if none came back.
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
        self.me(http, secret["access_token"].as_str().unwrap_or_default()).await.map(|_| ())
    }

    fn count(&self, text: &str, account: &AccountView) -> Count {
        let v = &account.settings["long_posts"];
        let long = v.as_bool().unwrap_or(v.as_str() == Some("true"));
        Count { length: count::weighted_length(text), limit: if long { count::LONG_MAX } else { count::MAX } }
    }

    fn comments(&self) -> Option<CommentRules> {
        Some(CommentRules { max: count::MAX, counting: Counting::XWeighted })
    }

    /// A reply follows the account's limit, like the post (long posts with Premium).
    fn count_comment(&self, text: &str, account: &AccountView) -> Count {
        self.count(text, account)
    }

    fn check_comment(&self, _: &AccountView, _: &TargetContent, text: &str) -> (Vec<Problem>, Vec<Problem>) {
        if !count::has_link(text) {
            return (vec![], vec![]);
        }
        let w = Problem::new(
            "x_link_price",
            "X charges more for a reply with a link ($0.20 instead of $0.015 per post at the prices checked on 2026-12-05)",
        )
        .at("comment.text")
        .hint(format!("This does not stop the reply. Current prices: {GUIDE}"));
        (vec![], vec![w])
    }

    /// Reply to the post: to its last part, so a thread's reply comes after the whole thread.
    async fn comment(&self, cx: &mut CommentCx) -> Result<Outcome, ConnectorError> {
        let progress: Progress = serde_json::from_value(cx.post_progress.clone()).unwrap_or_default();
        let to = progress.parts.last().map(|p| p.id.clone()).unwrap_or_else(|| cx.post_id.clone());
        let body = json!({"text": cx.text, "reply": {"in_reply_to_tweet_id": to}});
        let req = cx.http.post(self.url("tweets")).header("authorization", cx.bearer()?).json(&body);
        cx.sending()?;
        let answer = super::errors::send_creating(NAME, req).await?;
        if !answer.ok() {
            return Err(refusal(&answer));
        }
        let r = answer.json(NAME)?;
        let id = r["data"]["id"].as_str().ok_or_else(|| missing("the reply's id"))?.to_string();
        Ok(Outcome::Published { url: Some(post_url(cx.account.handle.as_deref(), &id)), id })
    }

    fn warnings(&self, _account: &AccountView, content: &TargetContent) -> Vec<Problem> {
        content
            .parts
            .iter()
            .enumerate()
            .filter(|(_, p)| count::has_link(&p.text))
            .map(|(i, _)| {
                Problem::new(
                    "x_link_price",
                    "X charges more for a post with a link ($0.20 instead of $0.015 per post at the prices checked on 2026-12-05)",
                )
                .at(format!("parts[{i}].text"))
                .hint(format!("This does not stop the post. Current prices: {GUIDE}"))
            })
            .collect()
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let mut problems = vec![];
        for (i, part) in content.parts.iter().enumerate() {
            let images: Vec<&MediaFile> = part.media.iter().filter(|m| m.kind == MediaKind::Image).collect();
            if images.len() > 1 && images.iter().any(|m| m.mime == "image/gif") {
                problems.push(
                    Problem::new(
                        "gif_not_alone",
                        "An X post takes one animated GIF on its own, not with other images",
                    )
                    .at(format!("parts[{i}].media")),
                );
            }
            for (j, m) in part.media.iter().enumerate() {
                let at = format!("parts[{i}].media[{j}]");
                if m.kind == MediaKind::Image && m.mime != "image/gif" && m.size > 5 * MB {
                    problems.push(
                        Problem::new(
                            "media_too_large",
                            format!("X takes images up to 5 MB (GIFs up to 15 MB); {} is larger", m.name),
                        )
                        .at(at.clone()),
                    );
                }
                if m.alt.as_ref().is_some_and(|a| a.chars().count() > ALT_MAX) {
                    problems.push(
                        Problem::new(
                            "alt_too_long",
                            format!("X takes alternative text up to {ALT_MAX} characters"),
                        )
                        .at(format!("{at}.alt")),
                    );
                }
            }
        }
        problems
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        let files: Vec<MediaFile> = cx.content.parts.iter().flat_map(|p| p.media.clone()).collect();
        for f in &files {
            let done = progress.media.get(&f.id).is_some_and(|u| {
                u.finalized
                    && (u.alt_done
                        || f.kind != MediaKind::Image
                        || f.alt.as_ref().is_none_or(|a| a.trim().is_empty()))
            });
            if !done {
                self.upload(cx, &mut progress, f).await?;
            }
        }
        if !progress.processing.is_empty() {
            cx.mark_processing()?;
            return Ok(Outcome::Processing { poll_after_secs: 5 });
        }
        self.post_parts(cx, &mut progress).await
    }

    async fn poll(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        let auth = cx.bearer()?;
        let mut still = vec![];
        let mut wait = 5;
        for id in &progress.processing {
            let st = send(
                cx.http
                    .get(self.url("media/upload"))
                    .query(&[("command", "STATUS"), ("media_id", id)])
                    .header("authorization", &auth),
            )
            .await?;
            let info = &st["data"]["processing_info"];
            match info["state"].as_str() {
                Some("succeeded") | None => {}
                Some("failed") => {
                    let why = info["error"]["message"]
                        .as_str()
                        .or(info["error"]["name"].as_str())
                        .unwrap_or("no reason given");
                    return Err(ConnectorError::invalid(format!("X could not process the media: {why}")));
                }
                _ => {
                    wait = info["check_after_secs"].as_u64().unwrap_or(5).clamp(1, 60);
                    still.push(id.clone());
                }
            }
        }
        progress.processing = still;
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        if !progress.processing.is_empty() {
            return Ok(Outcome::Processing { poll_after_secs: wait });
        }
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

/// Whether X lets the account post long text: a paid subscription or a blue check.
fn long_posts(user: &Value) -> bool {
    let sub = user["subscription_type"].as_str().unwrap_or("None");
    (sub != "None" && !sub.is_empty()) || user["verified_type"].as_str() == Some("blue")
}

#[cfg(test)]
mod tests;
