//! YouTube (task 8.3): a browser login through the person's own Google project (app family
//! `google`, shared with Google Business Profile), one video per target sent with YouTube's
//! resumable upload, then an optional thumbnail and playlist. The last byte YouTube confirmed is
//! saved after every piece, so a restart continues the upload. Guide: `docs/connectors/youtube.md`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::google::{self, GoogleOauth, Probe, Session};
use super::*;
use crate::error::Problem;
use crate::media::MediaKind;

const NAME: &str = "YouTube";
const GUIDE: &str = "docs/connectors/youtube.md";
pub const API: &str = "https://www.googleapis.com";
const UPLOAD_SCOPE: &str = "https://www.googleapis.com/auth/youtube.upload";
const MANAGE_SCOPE: &str = "https://www.googleapis.com/auth/youtube.force-ssl";
/// The permissions a login must grant: publishing fails without them.
const SCOPES: &[&str] = &[UPLOAD_SCOPE, MANAGE_SCOPE];
/// Read-only YouTube Analytics, needed to collect watch time and channel days. Asked for at
/// login but not required: a channel connected without it still publishes.
pub const ANALYTICS_SCOPE: &str = "https://www.googleapis.com/auth/yt-analytics.readonly";
const LOGIN_SCOPES: &[&str] = &[UPLOAD_SCOPE, MANAGE_SCOPE, ANALYTICS_SCOPE];
pub const ANALYTICS_API: &str = "https://youtubeanalytics.googleapis.com";
const MB: u64 = 1024 * 1024;
const GB: u64 = 1024 * MB;
/// Bytes sent per upload request: a multiple of 256 KiB, as YouTube asks.
const PIECE: u64 = 8 * MB;
const READ_CHUNK: usize = 256 * 1024;
/// YouTube's limits (videos resource, checked on 2026-12-06).
pub const TITLE_MAX: usize = 100;
pub const DESCRIPTION_MAX: usize = 5000;
pub const TAGS_MAX: usize = 500;
/// The category used when none is chosen: 22, People & Blogs.
const DEFAULT_CATEGORY: &str = "22";
/// Seconds between processing checks before the thumbnail is set, and how many checks to make
/// before setting it anyway (YouTube may ignore a Short's thumbnail set before processing ends).
const PROCESSING_POLL_SECS: u64 = 15;
const PROCESSING_POLLS: u32 = 40;

/// Who can watch the video.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Privacy {
    /// Anyone (YouTube's default).
    #[default]
    Public,
    /// Anyone with the link.
    Unlisted,
    /// Only you and people you choose.
    Private,
}

impl Privacy {
    fn as_str(self) -> &'static str {
        match self {
            Privacy::Public => "public",
            Privacy::Unlisted => "unlisted",
            Privacy::Private => "private",
        }
    }
}

/// Options of a YouTube target. The target's text is the video's description.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct YouTubeOptions {
    /// The video's title, up to 100 characters, without `<` or `>`.
    pub title: String,
    /// Whether the video is made for kids. YouTube asks every channel to say so for each video.
    pub made_for_kids: bool,
    /// Who can watch it: public (default), unlisted or private.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub privacy: Option<Privacy>,
    /// Tags. Together they may take 500 characters, counting a comma between tags and quotes
    /// around a tag with a space.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// The video category, one of the categories YouTube lets you assign in your channel's
    /// country. People & Blogs (22) when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-choices" = "categories"))]
    pub category: Option<String>,
    /// A playlist of your channel to add the video to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-choices" = "playlists"))]
    pub playlist: Option<String>,
    /// Whether subscribers are notified of the new video (default yes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify_subscribers: Option<bool>,
}

/// Saved after each step. Nothing is on the channel until the last byte of the upload arrives.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// The resumable upload session and the last byte YouTube confirmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    upload: Option<Session>,
    /// The created video's id: from here on the video is on the channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    video: Option<String>,
    /// Processing checks made while waiting to set the thumbnail.
    #[serde(default)]
    polls: u32,
    #[serde(default)]
    thumbnail_done: bool,
    /// Set before the playlist request: a retry first asks whether the video is already there.
    #[serde(default)]
    playlist_adding: bool,
    #[serde(default)]
    playlist_done: bool,
}

impl Progress {
    fn value(&self) -> Value {
        serde_json::to_value(self).unwrap_or_default()
    }
}

pub struct YouTube {
    oauth: GoogleOauth,
    api: String,
    analytics_api: String,
    piece: u64,
}

impl Default for YouTube {
    fn default() -> Self {
        YouTube {
            oauth: GoogleOauth::default(),
            api: API.into(),
            analytics_api: ANALYTICS_API.into(),
            piece: PIECE,
        }
    }
}

impl YouTube {
    /// A connector talking to one stand-in for Google's login, token and API hosts (tests), sending
    /// the upload in pieces of `piece` bytes.
    pub fn new(base: &str, piece: u64) -> YouTube {
        let base = base.trim_end_matches('/');
        YouTube { oauth: GoogleOauth::new(base, base), api: base.into(), analytics_api: base.into(), piece }
    }

    fn data(&self, path: &str) -> String {
        format!("{}/youtube/v3/{path}", self.api)
    }

    fn upload_url(&self, path: &str) -> String {
        format!("{}/upload/youtube/v3/{path}", self.api)
    }

    async fn channels(&self, http: &reqwest::Client, access: &str) -> Result<Vec<Value>, ConnectorError> {
        let r = google::send(
            NAME,
            http.get(self.data("channels"))
                .bearer_auth(access)
                .query(&[("part", "snippet"), ("mine", "true")]),
        )
        .await
        .map_err(explain)?;
        Ok(r["items"].as_array().cloned().unwrap_or_default())
    }

    /// Send what is missing of the video. Returns the created video resource.
    async fn upload(
        &self,
        cx: &mut PublishCx,
        progress: &mut Progress,
        file: &MediaFile,
        opts: &YouTubeOptions,
    ) -> Result<Value, ConnectorError> {
        let auth = cx.bearer()?;
        let http = cx.http.clone();
        for _ in 0..2 {
            let mut session = match progress.upload.clone() {
                None => {
                    let url = format!(
                        "{}?uploadType=resumable&part=snippet,status&notifySubscribers={}",
                        self.upload_url("videos"),
                        opts.notify_subscribers.unwrap_or(true)
                    );
                    let meta = metadata(opts, &cx.content);
                    let url = google::start_session(NAME, &http, &url, &auth, &meta, file.size, &file.mime)
                        .await
                        .map_err(explain)?;
                    let s = Session { url, size: file.size, confirmed: 0 };
                    progress.upload = Some(s.clone());
                    cx.save_progress(progress.value())?;
                    s
                }
                Some(mut s) => {
                    // Ask the session what it holds: an earlier run may have stopped mid-piece, or
                    // even finished without saving the answer.
                    match google::probe(NAME, &http, &auth, &s).await.map_err(explain)? {
                        Probe::Done(v) => return Ok(v),
                        Probe::Expired => {
                            progress.upload = None;
                            cx.save_progress(progress.value())?;
                            continue;
                        }
                        Probe::Missing { confirmed } => {
                            if confirmed != s.confirmed {
                                s.confirmed = confirmed;
                                progress.upload = Some(s.clone());
                                cx.save_progress(progress.value())?;
                            }
                            s
                        }
                    }
                }
            };
            let result = google::send_pieces(NAME, &http, &auth, &mut session, file, self.piece, |s| {
                let p = Progress { upload: Some(s.clone()), ..Default::default() };
                cx.save_progress(p.value())
            })
            .await
            .map_err(explain)?;
            progress.upload = Some(session);
            match result {
                Probe::Done(v) => return Ok(v),
                Probe::Expired => {
                    progress.upload = None;
                    cx.save_progress(progress.value())?;
                }
                Probe::Missing { .. } => {
                    return Err(ConnectorError::temporary(
                        "YouTube holds every byte but sent no video yet; the upload is checked again on retry",
                    ));
                }
            }
        }
        Err(ConnectorError::temporary(
            "YouTube's upload session expired twice; the upload starts again on retry",
        ))
    }

    async fn set_thumbnail(
        &self,
        cx: &PublishCx,
        video: &str,
        image: &MediaFile,
    ) -> Result<(), ConnectorError> {
        let reader = image.reader(READ_CHUNK).await?;
        google::send(
            NAME,
            cx.http
                .post(self.upload_url("thumbnails/set"))
                .query(&[("videoId", video), ("uploadType", "media")])
                .header("authorization", cx.bearer()?)
                .header("content-type", &image.mime)
                .header("content-length", image.size)
                .body(reqwest::Body::wrap_stream(reader.into_stream())),
        )
        .await
        .map(|_| ())
        .map_err(|e| {
            let e = explain(e);
            let m = e.message.to_lowercase();
            if e.class == ErrorClass::Invalid && (m.contains("forbidden") || m.contains("thumbnail")) {
                e.hint("Custom thumbnails need a channel with verified features (youtube.com/verify). The video is published; set the thumbnail in YouTube Studio, or verify the channel and retry.")
            } else {
                e
            }
        })
    }

    async fn in_playlist(&self, cx: &PublishCx, playlist: &str, video: &str) -> Result<bool, ConnectorError> {
        let r = google::send(
            NAME,
            cx.http.get(self.data("playlistItems")).header("authorization", cx.bearer()?).query(&[
                ("part", "id"),
                ("playlistId", playlist),
                ("videoId", video),
            ]),
        )
        .await
        .map_err(explain)?;
        Ok(r["items"].as_array().is_some_and(|a| !a.is_empty()))
    }

    /// The steps after the upload: thumbnail (once processing allows it) and playlist.
    async fn finish(&self, cx: &mut PublishCx, progress: &mut Progress) -> Result<Outcome, ConnectorError> {
        let video = progress.video.clone().ok_or_else(|| ConnectorError::unknown("no uploaded video"))?;
        let opts = options(&cx.content)?;
        if let Some(image) = thumbnail_of(&cx.content).filter(|_| !progress.thumbnail_done) {
            self.set_thumbnail(cx, &video, &image).await?;
            progress.thumbnail_done = true;
            cx.save_progress(progress.value())?;
        }
        if let Some(playlist) = opts.playlist.filter(|p| !p.trim().is_empty() && !progress.playlist_done) {
            let already = progress.playlist_adding && self.in_playlist(cx, &playlist, &video).await?;
            if !already {
                progress.playlist_adding = true;
                cx.save_progress(progress.value())?;
                let body = json!({"snippet": {"playlistId": playlist, "resourceId": {"kind": "youtube#video", "videoId": video}}});
                google::send(
                    NAME,
                    cx.http
                        .post(self.data("playlistItems"))
                        .query(&[("part", "snippet")])
                        .header("authorization", cx.bearer()?)
                        .json(&body),
                )
                .await
                .map_err(explain)?;
            }
            progress.playlist_done = true;
            cx.save_progress(progress.value())?;
        }
        Ok(published(&video))
    }

    /// Whether YouTube is still processing the video (`processingDetails.processingStatus`).
    async fn processing(&self, cx: &PublishCx, video: &str) -> Result<bool, ConnectorError> {
        let r = google::send(
            NAME,
            cx.http
                .get(self.data("videos"))
                .header("authorization", cx.bearer()?)
                .query(&[("part", "processingDetails"), ("id", video)]),
        )
        .await
        .map_err(explain)?;
        let item = &r["items"][0];
        // Not listed yet right after the upload: still processing.
        Ok(item.is_null() || item["processingDetails"]["processingStatus"].as_str() == Some("processing"))
    }
}

fn options(content: &TargetContent) -> Result<YouTubeOptions, ConnectorError> {
    serde_json::from_value(content.options.clone())
        .map_err(|e| ConnectorError::invalid(format!("the YouTube options are not valid: {e}")))
}

fn video_of(content: &TargetContent) -> Option<MediaFile> {
    content.parts.first()?.media.iter().find(|m| m.kind == MediaKind::Video).cloned()
}

fn thumbnail_of(content: &TargetContent) -> Option<MediaFile> {
    content.parts.first()?.media.iter().find(|m| m.kind == MediaKind::Image).cloned()
}

fn published(video: &str) -> Outcome {
    Outcome::Published { id: video.into(), url: Some(format!("https://www.youtube.com/watch?v={video}")) }
}

/// The video resource sent when the upload starts.
fn metadata(opts: &YouTubeOptions, content: &TargetContent) -> Value {
    let description = content.parts.first().map(|p| p.text.clone()).unwrap_or_default();
    let mut snippet = json!({
        "title": opts.title.trim(),
        "description": description,
        "categoryId": opts.category.clone().filter(|c| !c.trim().is_empty()).unwrap_or_else(|| DEFAULT_CATEGORY.into()),
    });
    let tags: Vec<&str> = opts.tags.iter().map(|t| t.trim()).filter(|t| !t.is_empty()).collect();
    if !tags.is_empty() {
        snippet["tags"] = json!(tags);
    }
    json!({
        "snippet": snippet,
        "status": {
            "privacyStatus": opts.privacy.unwrap_or_default().as_str(),
            "selfDeclaredMadeForKids": opts.made_for_kids,
        },
    })
}

/// How YouTube counts tags against its 500-character limit: each tag, a separator between tags,
/// and two quote marks around a tag containing a space.
pub fn tags_length(tags: &[String]) -> usize {
    let tags: Vec<&str> = tags.iter().map(|t| t.trim()).filter(|t| !t.is_empty()).collect();
    let chars: usize = tags.iter().map(|t| t.chars().count() + if t.contains(' ') { 2 } else { 0 }).sum();
    chars + tags.len().saturating_sub(1)
}

/// YouTube's limit for a comment's text.
pub const COMMENT_MAX: usize = 10_000;

/// Explain a refused comment.
fn comment_refusal(mut e: ConnectorError) -> ConnectorError {
    let m = &e.message;
    if m.contains("commentsDisabled") {
        e.class = ErrorClass::Invalid;
        e.hint = Some(
            "Comments are off for this video: turn them on in YouTube Studio, then retry the comment.".into(),
        );
    } else if m.contains("ineligibleAccount") {
        e.hint = Some("YouTube does not let this account comment yet: open YouTube with it, check that its channel can comment, then retry.".into());
    } else if m.contains("processingFailure") || m.contains("videoNotFound") {
        e.hint = Some("YouTube could not find the video yet; retry the comment in a few minutes.".into());
    }
    explain(e)
}

/// Add what the person can do about a refusal YouTube explains.
fn explain(mut e: ConnectorError) -> ConnectorError {
    let m = e.message.clone();
    if m.contains("youtubeSignupRequired") {
        e.hint = Some(
            "This Google account has no YouTube channel yet: create one at youtube.com, then reconnect."
                .into(),
        );
    } else if m.contains("invalidTitle") || m.contains("invalidDescription") {
        e.hint = Some("YouTube refuses titles over 100 and descriptions over 5,000 characters, and the characters < and >.".into());
    } else if m.contains("invalidTags") {
        e.hint = Some("YouTube takes at most 500 characters of tags in total.".into());
    } else if m.contains("invalidCategoryId") {
        e.hint = Some("Choose a category from the list for your channel's country.".into());
    } else if m.contains("playlistNotFound") || m.contains("playlistItemsNotAccessible") {
        e.hint = Some(
            "Choose one of your channel's playlists; the video is published without it until you retry."
                .into(),
        );
    }
    e
}

/// The warning shown on public and unlisted targets (spec: "YouTube's audit limit is stated where
/// it applies"). YouTube lifted the private-only rule for unaudited projects on 2 November 2026;
/// the warning says what still applies.
pub const AUDIT_WARNING: &str = "Uploads from Google projects that had not passed YouTube's API audit were kept private until YouTube lifted that rule on 2 November 2026. The channel's own upload defaults can still keep a video private, so check its privacy in YouTube Studio after it is published";

#[async_trait]
impl Connector for YouTube {
    fn analytics(&self) -> Analytics {
        Analytics {
            auto: Some(AutoAnalytics { paid: false, needs: vec![ANALYTICS_SCOPE.into()] }),
            import: None,
        }
    }

    fn analytics_permitted(&self, secret: &Value) -> bool {
        secret["scope"].as_str().is_some_and(|s| s.split(' ').any(|x| x == ANALYTICS_SCOPE))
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
        from_day: &str,
        to_day: &str,
    ) -> Result<Vec<crate::analytics::AccountDay>, ConnectorError> {
        analytics::channel_days(self, cx, from_day, to_day).await
    }

    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "youtube".into(),
            name: NAME.into(),
            summary: "Uploads a video with its title, description, tags, thumbnail and playlist to your YouTube channel".into(),
            login: LoginKind::Oauth,
            login_fields: vec![],
            oauth: Some(OauthInfo {
                scopes: LOGIN_SCOPES.iter().map(|s| s.to_string()).collect(),
                developer_portal: google::CONSOLE.into(),
                client_id_label: "Client ID".into(),
                client_secret_label: "Client secret".into(),
            }),
            text: TextRules { max: DESCRIPTION_MAX, counting: Counting::Chars, required: false },
            media: MediaRules {
                kinds: vec![MediaKind::Video, MediaKind::Image],
                max_images: 1,
                max_videos: 1,
                mix: true,
                max_image_bytes: 50 * MB,
                max_video_bytes: 256 * GB,
                max_video_secs: None,
                image_types: vec!["image/jpeg".into(), "image/png".into()],
                video_types: vec!["video/mp4".into(), "video/quicktime".into()],
                max_documents: 0,
                max_document_bytes: 0,
                documents_mix: false,
                public_links: vec![],
            },
            thread: None,
            processing_timeout_secs: 30 * 60,
            options_schema: options_schema::<YouTubeOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "YouTube and Google Business Profile share one Google Cloud project of your own. Its keys are entered once; the second Google connector only needs its redirect address added to the same project (see docs/connectors/google.md).".into(),
                "A project whose OAuth consent screen is left in testing mode loses access seven days after each login, and the account then shows \"reconnect\". Publish the app on the consent screen to avoid this; Google then shows an \"unverified app\" warning on the login, which you can pass for your own channel.".into(),
                "YouTube's API audit: uploads from unaudited projects were kept private until YouTube lifted that rule on 2 November 2026. Sendcast still warns on public and unlisted targets, because the channel's own upload defaults can keep a video private.".into(),
                "Each Google project can upload about 100 videos a day by default; a refused upload over the quota says when to try again. Custom thumbnails need a channel with verified features (youtube.com/verify).".into(),
                "The login covers the channel of the Google account or brand account you pick on Google's screen. To connect another channel, connect again and pick it.".into(),
            ],
            setup_steps: vec![
                "Set up the shared Google project once, following docs/connectors/google.md: a project, its OAuth consent screen and an OAuth client of type Web application. Skip this if you did it for Google Business Profile.".into(),
                "In APIs & Services → Library, enable YouTube Data API v3 for the project, and YouTube Analytics API if you want analytics.".into(),
                "Open the OAuth client (Google Auth Platform → Clients) and add {redirect_uri} under Authorized redirect URIs.".into(),
                "On the consent screen's Data access page, add the scopes youtube.upload, youtube.force-ssl and yt-analytics.readonly (the last is for analytics only). While the app is in testing, add your Google account under Audience → Test users.".into(),
                "Enter the client's Client ID and Client secret in Sendcast (once for both Google connectors), connect YouTube and pick your channel on Google's screen.".into(),
            ],
            app_family: Some(google::FAMILY.into()),
            choose_accounts: true,
            guide: GUIDE.into(),
            verification: Verification::Verified {
                date: "2026-12-08".into(),
                guide_section: "First real posts".into(),
            },
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/youtube.provider.ts (read at b4b7d80, 2026-12-06)".into(),
                "siar rust/src/providers/youtube.rs (read at b77f938, 2026-12-06)".into(),
            ],
            hosts: vec![
                "accounts.google.com".into(),
                "oauth2.googleapis.com".into(),
                "www.googleapis.com".into(),
                "youtubeanalytics.googleapis.com".into(),
            ],
        }
    }

    fn authorize_url(
        &self,
        app: &AppKeys,
        redirect_uri: &str,
        state: &str,
        challenge: &str,
    ) -> Result<String, ConnectorError> {
        self.oauth.authorize_url(app, redirect_uri, state, challenge, LOGIN_SCOPES)
    }

    fn login_error_hint(&self, error: &str, _description: &str) -> Option<String> {
        (error == "access_denied").then(|| {
            "If Google said the app has not completed verification, add your Google account under OAuth consent screen → Audience → Test users, or publish the app, then connect again.".into()
        })
    }

    async fn complete_login(
        &self,
        http: &reqwest::Client,
        app: &AppKeys,
        redirect_uri: &str,
        code: &str,
        verifier: &str,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let token = self.oauth.exchange(NAME, http, app, redirect_uri, code, verifier, SCOPES).await?;
        let access = token["access_token"].as_str().unwrap_or_default();
        let channels = self.channels(http, access).await?;
        if channels.is_empty() {
            return Err(ConnectorError::invalid("This Google account has no YouTube channel")
                .hint("Create a channel at youtube.com, or connect again and pick the account or brand account that owns your channel."));
        }
        Ok(channels
            .iter()
            .map(|c| NewAccount {
                external_id: c["id"].as_str().unwrap_or_default().into(),
                name: c["snippet"]["title"].as_str().unwrap_or("YouTube channel").into(),
                handle: c["snippet"]["customUrl"].as_str().map(String::from),
                picture: c["snippet"]["thumbnails"]["default"]["url"].as_str().map(String::from),
                secret: google::secret_of(&token),
                expires_in: token["expires_in"].as_i64(),
                has_refresh: token["refresh_token"].is_string(),
                settings: json!({"country": c["snippet"]["country"].as_str().unwrap_or("US")}),
            })
            .collect())
    }

    async fn refresh(
        &self,
        http: &reqwest::Client,
        app: Option<&AppKeys>,
        secret: &Value,
    ) -> Result<Option<Renewed>, ConnectorError> {
        self.oauth.refresh(NAME, http, app, secret).await
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        let access = secret["access_token"].as_str().unwrap_or_default();
        let channels = self.channels(http, access).await?;
        if channels.iter().any(|c| c["id"].as_str() == Some(account.external_id.as_str())) {
            Ok(())
        } else {
            Err(ConnectorError::credentials(
                "this login no longer covers the channel; reconnect and pick it on Google's screen",
            ))
        }
    }

    fn warnings(&self, _account: &AccountView, content: &TargetContent) -> Vec<Problem> {
        let privacy = content.options["privacy"].as_str().unwrap_or("public");
        if privacy == "public" || privacy == "unlisted" {
            vec![
                Problem::new("youtube_audit", AUDIT_WARNING)
                    .at("options.privacy")
                    .hint(format!("See {}", guide_url(GUIDE))),
            ]
        } else {
            vec![]
        }
    }

    async fn choices(
        &self,
        cx: &ValidateCx<'_>,
        source: &str,
        _options: &Value,
    ) -> Result<Vec<Choice>, ConnectorError> {
        let token = cx
            .secret
            .and_then(|s| s["access_token"].as_str())
            .ok_or_else(|| ConnectorError::credentials("the account's credentials are not available"))?;
        match source {
            "playlists" => {
                let mut out = vec![];
                let mut page: Option<String> = None;
                for _ in 0..10 {
                    let mut q = vec![
                        ("part", "snippet".to_string()),
                        ("mine", "true".into()),
                        ("maxResults", "50".into()),
                    ];
                    if let Some(p) = &page {
                        q.push(("pageToken", p.clone()));
                    }
                    let r =
                        google::send(NAME, cx.http.get(self.data("playlists")).bearer_auth(token).query(&q))
                            .await
                            .map_err(explain)?;
                    for p in r["items"].as_array().into_iter().flatten() {
                        if let Some(id) = p["id"].as_str() {
                            out.push(Choice::new(id, p["snippet"]["title"].as_str().unwrap_or(id)));
                        }
                    }
                    page = r["nextPageToken"].as_str().map(String::from);
                    if page.is_none() {
                        break;
                    }
                }
                Ok(out)
            }
            "categories" => {
                let region = cx.account.settings["country"].as_str().filter(|c| c.len() == 2).unwrap_or("US");
                let r = google::send(
                    NAME,
                    cx.http
                        .get(self.data("videoCategories"))
                        .bearer_auth(token)
                        .query(&[("part", "snippet"), ("regionCode", region)]),
                )
                .await
                .map_err(explain)?;
                Ok(r["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|c| c["snippet"]["assignable"].as_bool().unwrap_or(true))
                    .filter_map(|c| {
                        let id = c["id"].as_str()?;
                        Some(Choice::new(id, c["snippet"]["title"].as_str().unwrap_or(id)))
                    })
                    .collect())
            }
            _ => Ok(vec![]),
        }
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let mut problems = vec![];
        if video_of(content).is_none() {
            problems.push(
                Problem::new("video_required", "YouTube needs one video")
                    .at("parts[0].media")
                    .hint("Attach one MP4 or MOV video; an image is used as its thumbnail."),
            );
        }
        let title = content.options["title"].as_str().unwrap_or_default().trim().to_string();
        let n = title.chars().count();
        if n > TITLE_MAX {
            problems.push(
                Problem::new(
                    "title_too_long",
                    format!("YouTube takes titles up to {TITLE_MAX} characters; this one has {n}"),
                )
                .at("options.title"),
            );
        }
        if title.contains(['<', '>']) {
            problems.push(
                Problem::new("bad_option", "A YouTube title cannot contain < or >").at("options.title"),
            );
        }
        if content.parts.first().is_some_and(|p| p.text.contains(['<', '>'])) {
            problems.push(
                Problem::new("bad_text", "A YouTube description cannot contain < or >").at("parts[0].text"),
            );
        }
        let tags: Vec<String> = content.options["tags"]
            .as_array()
            .map(|a| a.iter().filter_map(|t| t.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let len = tags_length(&tags);
        if len > TAGS_MAX {
            problems.push(
                Problem::new(
                    "tags_too_long",
                    format!("YouTube takes {TAGS_MAX} characters of tags in total; these count {len}"),
                )
                .at("options.tags")
                .hint("A comma between tags counts, and a tag with a space counts two more for its quotes."),
            );
        }
        problems
    }

    fn comments(&self) -> Option<CommentRules> {
        Some(CommentRules { max: COMMENT_MAX, counting: Counting::Chars })
    }

    fn check_comment(
        &self,
        _: &AccountView,
        content: &TargetContent,
        _: &str,
    ) -> (Vec<Problem>, Vec<Problem>) {
        let mut problems = vec![];
        if content.options["made_for_kids"].as_bool() == Some(true) {
            problems.push(
                Problem::new(
                    "youtube_comment_made_for_kids",
                    "YouTube turns comments off on videos made for kids",
                )
                .at("comment")
                .hint("Remove the comment, or untick \"made for kids\" if the video is not."),
            );
        }
        if content.options["privacy"].as_str() == Some("private") {
            problems.push(
                Problem::new("youtube_comment_private", "YouTube takes no comments on a private video")
                    .at("comment")
                    .hint("Make the video public or unlisted, or remove the comment."),
            );
        }
        (problems, vec![])
    }

    /// Wait until YouTube has processed the video, then add a top-level comment.
    async fn comment(&self, cx: &mut CommentCx) -> Result<Outcome, ConnectorError> {
        let r = google::send(
            NAME,
            cx.http
                .get(self.data("videos"))
                .header("authorization", cx.bearer()?)
                .query(&[("part", "processingDetails"), ("id", cx.post_id.as_str())]),
        )
        .await
        .map_err(explain)?;
        let item = &r["items"][0];
        let status = item["processingDetails"]["processingStatus"].as_str();
        if item.is_null() || status == Some("processing") {
            return Ok(Outcome::Processing { poll_after_secs: 60 });
        }
        let body = json!({"snippet": {
            "videoId": cx.post_id,
            "topLevelComment": {"snippet": {"textOriginal": cx.text}},
        }});
        let req = cx
            .http
            .post(self.data("commentThreads"))
            .query(&[("part", "snippet")])
            .header("authorization", cx.bearer()?)
            .json(&body);
        cx.sending()?;
        let answer = super::errors::send_creating(NAME, req).await?;
        if !answer.ok() {
            return Err(comment_refusal(google::classify(
                NAME,
                answer.status,
                &answer.text,
                answer.retry_after(),
            )));
        }
        let thread = answer.json(NAME)?;
        let id = thread["id"]
            .as_str()
            .ok_or_else(|| ConnectorError::unknown("YouTube's answer had no comment id"))?;
        let url = format!("https://www.youtube.com/watch?v={}&lc={id}", cx.post_id);
        Ok(Outcome::Published { id: id.into(), url: Some(url) })
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if progress.video.is_none() {
            let opts = options(&cx.content)?;
            let file =
                video_of(&cx.content).ok_or_else(|| ConnectorError::invalid("YouTube needs one video"))?;
            let video = self.upload(cx, &mut progress, &file, &opts).await?;
            if video["status"]["uploadStatus"].as_str() == Some("rejected") {
                let reason = video["status"]["rejectionReason"].as_str().unwrap_or("no reason given");
                return Err(ConnectorError::invalid(format!("YouTube rejected the upload: {reason}")));
            }
            let id = video["id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ConnectorError::unknown("YouTube's answer to the upload had no video id"))?;
            progress.video = Some(id.to_string());
            progress.upload = None;
            cx.save_progress(progress.value())?;
        }
        if thumbnail_of(&cx.content).is_some() && !progress.thumbnail_done {
            // YouTube may ignore a thumbnail set before processing ends; wait for it first.
            cx.mark_processing()?;
            return Ok(Outcome::Processing { poll_after_secs: PROCESSING_POLL_SECS });
        }
        self.finish(cx, &mut progress).await
    }

    async fn poll(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        let Some(video) = progress.video.clone() else { return self.publish(cx).await };
        if thumbnail_of(&cx.content).is_some()
            && !progress.thumbnail_done
            && progress.polls < PROCESSING_POLLS
        {
            let still = self.processing(cx, &video).await?;
            if still {
                progress.polls += 1;
                cx.save_progress(progress.value())?;
                return Ok(Outcome::Processing { poll_after_secs: PROCESSING_POLL_SECS });
            }
        }
        self.finish(cx, &mut progress).await
    }

    /// True until the video exists. An interrupted upload is safe to run again: the session is
    /// asked what it holds, and YouTube creates the video only when the last byte arrives.
    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        p.video.is_none()
    }

    /// The video is on the channel; only the thumbnail or playlist may be missing.
    fn published_partly(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        p.video.is_some()
    }
}

mod analytics;

#[cfg(test)]
mod tests;
