//! The connector contract (design decision 3). A connector is one type implementing
//! [`Connector`], listed once in [`BUILTIN`]. Its [`Descriptor`] drives validation, the composer's
//! fields, the API description and the CLI help; nothing outside the connector changes when one is
//! added.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::Problem;
use crate::media::{ChunkReader, MediaKind};

pub mod article;
pub mod banned;
pub mod bluesky;
pub mod dev;
pub mod discord;
pub mod dribbble;
pub mod errors;
pub mod facebook_page;
pub mod fake;
pub mod farcaster;
pub mod git_site;
pub mod google;
pub mod google_business;
pub mod guides;
pub mod hashnode;
pub mod instagram;
pub mod instagram_facebook;
pub mod kick;
pub mod lemmy;
pub mod linkedin;
pub mod linkedin_page;
pub mod listmonk;
pub mod mastodon;
pub mod medium;
pub mod meta;
pub mod mewe;
pub mod moltbook;
pub mod nostr;
pub mod pinterest;
pub mod reddit;
pub mod skool;
pub mod slack;
pub mod telegram;
pub mod threads;
pub mod tiktok;
pub mod tumblr;
pub mod twitch;
pub mod whop;
pub mod wordpress;
pub mod x;
pub mod youtube;

pub use errors::{ConnectorError, ErrorClass};

// ---------------------------------------------------------------------------------------------
// Declaration

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LoginKind {
    /// A browser login with the platform, using the person's own developer app.
    Oauth,
    /// Credentials the person enters, checked against the platform before saving.
    Credentials,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Text,
    Secret,
    Url,
    Number,
    Bool,
    Textarea,
}

/// One input of a login form or of an account's settings.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Field {
    pub name: String,
    pub label: String,
    pub kind: FieldKind,
    pub required: bool,
    pub help: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
}

impl Field {
    pub fn new(name: &str, label: &str, kind: FieldKind, required: bool, help: &str) -> Field {
        Field { name: name.into(), label: label.into(), kind, required, help: help.into(), default: None }
    }
    pub fn default(mut self, v: Value) -> Field {
        self.default = Some(v);
        self
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Counting {
    /// Unicode characters (grapheme-insensitive code points).
    Chars,
    /// X's weighted count: most scripts weigh 2, links weigh 23.
    XWeighted,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TextRules {
    /// Default limit; a connector may raise it per account (X long posts).
    pub max: usize,
    pub counting: Counting,
    /// Whether a target must have text.
    pub required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct MediaRules {
    pub kinds: Vec<MediaKind>,
    pub max_images: usize,
    pub max_videos: usize,
    /// Whether images and video may be combined in one post or part.
    pub mix: bool,
    pub max_image_bytes: u64,
    pub max_video_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_video_secs: Option<u32>,
    pub image_types: Vec<String>,
    pub video_types: Vec<String>,
    /// Most PDF documents per post or part; 0 when the connector takes none.
    #[serde(default)]
    pub max_documents: usize,
    #[serde(default)]
    pub max_document_bytes: u64,
    /// Whether a document may be combined with images or video in one post or part.
    #[serde(default)]
    pub documents_mix: bool,
    /// Kinds of media the platform fetches from a public link instead of taking an upload. A
    /// target with such media is refused unless the instance's public address is https
    /// (`crate::links`); the connector gets the links from `PublishCx::links`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub public_links: Vec<MediaKind>,
}

impl MediaRules {
    pub fn none() -> MediaRules {
        MediaRules {
            kinds: vec![],
            max_images: 0,
            max_videos: 0,
            mix: false,
            max_image_bytes: 0,
            max_video_bytes: 0,
            max_video_secs: None,
            image_types: vec![],
            video_types: vec![],
            max_documents: 0,
            max_document_bytes: 0,
            documents_mix: false,
            public_links: vec![],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ThreadRules {
    /// Most parts one target may have.
    pub max_parts: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct OauthInfo {
    pub scopes: Vec<String>,
    /// Where the person creates their developer app.
    pub developer_portal: String,
    /// Labels for the two app keys, as the platform names them.
    pub client_id_label: String,
    pub client_secret_label: String,
}

/// Whether real posts from a Sendcast instance are recorded in the connector's guide.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(tag = "label", rename_all = "snake_case")]
pub enum Verification {
    /// Real posts are recorded in the guide's "First real posts" section.
    Verified {
        /// When the first real post was published (`YYYY-MM-DD`).
        date: String,
        /// The guide section holding the record.
        guide_section: String,
    },
    /// Built from the platform's documentation and the studied references; passes its stand-in
    /// tests, not yet confirmed with real posts.
    Unverified,
}

impl Verification {
    pub fn is_verified(&self) -> bool {
        matches!(self, Verification::Verified { .. })
    }
    /// The short label: `verified` or `unverified`.
    pub fn label(&self) -> &'static str {
        if self.is_verified() { "verified" } else { "unverified" }
    }
    /// The badge text shown to people.
    pub fn badge(&self) -> &'static str {
        if self.is_verified() { "Verified" } else { "Not yet verified in Sendcast" }
    }
}

/// Where the guides are published: the repository's main branch.
pub const DOCS_BASE: &str = "https://github.com/WorldInnovationsDepartment/sendcast/blob/main/";

/// The address of a guide given by its path in the repository.
pub fn guide_url(path: &str) -> String {
    if path.starts_with("http") { path.to_string() } else { format!("{DOCS_BASE}{path}") }
}

/// The entry in [`Descriptor::hosts`] for a connector that calls an address the person enters
/// (a Mastodon server, a WordPress site).
pub const ENTERED_ADDRESS: &str = "the address the person enters";

/// Everything a connector accepts, declared once.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Descriptor {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub login: LoginKind,
    /// Inputs of the credentials form (credentials login only).
    pub login_fields: Vec<Field>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oauth: Option<OauthInfo>,
    pub text: TextRules,
    pub media: MediaRules,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadRules>,
    /// Longest wait for the platform to process media, in seconds.
    pub processing_timeout_secs: u64,
    /// JSON Schema of the per-target options, generated from the connector's options type.
    pub options_schema: Value,
    /// Editable per-account settings (a site's layout), if any.
    pub account_settings: Vec<Field>,
    /// What can stop or limit the person, shown before the setup steps: platform reviews, account
    /// types, paid plans, risks to the account, behaviour that differs from an ordinary post. When
    /// nothing does, one item says so. The guide's "Before you start" lists the same items.
    pub before_you_start: Vec<String>,
    /// Steps that prepare the platform side, shown in the connection flow. `{redirect_uri}` is
    /// replaced with this instance's redirect address.
    pub setup_steps: Vec<String>,
    /// The developer app family whose app keys this connector uses (`meta` for Facebook, both
    /// Instagram logins and Threads). `None`: the connector's own keys, stored under its id.
    #[serde(default)]
    pub app_family: Option<String>,
    /// When a login finds several accounts (Pages, channels, locations), the person chooses which
    /// to save instead of saving them all.
    #[serde(default)]
    pub choose_accounts: bool,
    /// Path of the connector's guide in the repository.
    pub guide: String,
    /// Whether real posts are recorded in the guide.
    pub verification: Verification,
    /// The reference implementations read to confirm the platform's behaviour, each with the
    /// version or date read (`"Postiz bluesky.provider.ts (read at v2.x, 2026-12-05)"`), or one
    /// entry starting with `none` when there are none.
    pub references: Vec<String>,
    /// The platform API hosts the connector sends requests to, or [`ENTERED_ADDRESS`] for a
    /// platform on an address the person enters.
    pub hosts: Vec<String>,
}

impl Descriptor {
    /// Names of the required parts this declaration lacks; empty when complete.
    pub fn missing_parts(&self) -> Vec<String> {
        let mut m = vec![];
        let blank = |s: &str| s.trim().is_empty();
        if blank(&self.id) || !self.id.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
            m.push("id (lowercase letters and underscores)".into());
        }
        if blank(&self.name) {
            m.push("name".into());
        }
        if blank(&self.summary) {
            m.push("summary".into());
        }
        match self.login {
            LoginKind::Oauth => match &self.oauth {
                None => m.push("oauth (scopes and developer portal)".into()),
                Some(o) if o.scopes.is_empty() || blank(&o.developer_portal) => {
                    m.push("oauth.scopes and oauth.developer_portal".into())
                }
                _ => {}
            },
            LoginKind::Credentials => {
                if self.login_fields.is_empty() {
                    m.push("login_fields".into());
                }
            }
        }
        if self.text.max == 0 {
            m.push("text.max".into());
        }
        let media_declared = self.media.max_images + self.media.max_videos > 0;
        if media_declared && self.media.kinds.is_empty() {
            m.push("media.kinds".into());
        }
        if self.media.max_images > 0 && (self.media.max_image_bytes == 0 || self.media.image_types.is_empty())
        {
            m.push("media.max_image_bytes and media.image_types".into());
        }
        if self.media.max_videos > 0 && (self.media.max_video_bytes == 0 || self.media.video_types.is_empty())
        {
            m.push("media.max_video_bytes and media.video_types".into());
        }
        if self.processing_timeout_secs == 0 {
            m.push("processing_timeout_secs".into());
        }
        if self.options_schema.get("type").and_then(Value::as_str) != Some("object") {
            m.push("options_schema (an object schema)".into());
        }
        if self.before_you_start.is_empty() {
            m.push("before_you_start (or one item saying nothing limits the connector)".into());
        }
        if self.setup_steps.is_empty() {
            m.push("setup_steps".into());
        }
        if blank(&self.guide) {
            m.push("guide".into());
        }
        if self.references.is_empty() || self.references.iter().any(|r| blank(r)) {
            m.push("references (the studied references, or one entry starting with \"none\")".into());
        }
        if self.hosts.is_empty() || self.hosts.iter().any(|h| blank(h)) {
            m.push("hosts (the platform API hosts it calls)".into());
        }
        if let Verification::Verified { date, guide_section } = &self.verification
            && (blank(date) || blank(guide_section))
        {
            m.push("verification (date and guide section of the first real posts)".into());
        }
        m
    }

    /// `(option, source)` for every option whose values come from the platform.
    pub fn choice_options(&self) -> Vec<(String, String)> {
        self.options_schema
            .get("properties")
            .and_then(Value::as_object)
            .map(|o| {
                o.iter()
                    .filter_map(|(k, v)| {
                        let src = v.get(X_CHOICES).or_else(|| v.get("items").and_then(|i| i.get(X_CHOICES)));
                        src.and_then(Value::as_str).map(|s| (k.clone(), s.to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Whether the platform values of `option` are an open list ([`X_CHOICES_OPEN`]).
    pub fn choices_open(&self, option: &str) -> bool {
        let Some(p) = self.options_schema.get("properties").and_then(|o| o.get(option)) else {
            return false;
        };
        let open = |v: &Value| v.get(X_CHOICES_OPEN).and_then(Value::as_bool).unwrap_or(false);
        open(p) || p.get("items").is_some_and(open)
    }

    /// Names of the declared options.
    pub fn option_names(&self) -> Vec<String> {
        self.options_schema
            .get("properties")
            .and_then(Value::as_object)
            .map(|o| o.keys().cloned().collect())
            .unwrap_or_default()
    }
}

/// The JSON Schema of an options type, inlined so the composer and CLI can read it directly.
pub fn options_schema<T: schemars::JsonSchema>() -> Value {
    let settings = schemars::generate::SchemaSettings::draft2020_12().with(|s| {
        s.inline_subschemas = true;
    });
    let schema = settings.into_generator().into_root_schema_for::<T>();
    let mut v = serde_json::to_value(schema).unwrap_or_else(|_| json!({}));
    if let Some(o) = v.as_object_mut() {
        o.remove("$schema");
        o.remove("title");
    }
    v
}

/// The schema keyword that marks an option whose allowed values come from the platform for an
/// account (design decision 3). Its value names the source passed to [`Connector::choices`]:
/// `#[schemars(extend("x-choices" = "boards"))]`.
pub const X_CHOICES: &str = "x-choices";

/// Schema mark beside [`X_CHOICES`] for an open list: the platform's values are suggestions
/// (communities the account follows, tags it uses), and any other typed value is accepted.
/// Validation does not refuse a value missing from an open list; the connector checks it itself.
pub const X_CHOICES_OPEN: &str = "x-choices-open";

/// One allowed value of an option whose values come from the platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

impl Choice {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Choice {
        Choice { value: value.into(), label: label.into() }
    }
}

/// Options type for connectors that take none.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoOptions {}

// ---------------------------------------------------------------------------------------------
// What a connector works on

/// An account as a connector sees it: no secrets.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountView {
    pub id: String,
    pub external_id: String,
    pub name: String,
    pub handle: Option<String>,
    pub settings: Value,
}

/// A media file attached to a part, with what was read from its header.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaFile {
    pub id: String,
    pub name: String,
    pub kind: MediaKind,
    pub mime: String,
    pub size: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
    pub alt: Option<String>,
    /// Where the bytes are on disk (absent while only validating a file that is gone).
    #[serde(skip)]
    pub path: Option<PathBuf>,
}

impl MediaFile {
    /// A reader that yields the file in chunks of `chunk` bytes, never the whole file.
    pub async fn reader(&self, chunk: usize) -> Result<ChunkReader, ConnectorError> {
        let path = self.path.as_ref().ok_or_else(|| {
            ConnectorError::invalid(format!("the file of {} is no longer stored", self.name))
        })?;
        ChunkReader::open(path, chunk)
            .await
            .map_err(|e| ConnectorError::unknown(format!("reading {}: {e}", self.name)))
    }

    /// A reader of `len` bytes from `start`, for platforms that take a file in given parts.
    pub async fn range_reader(
        &self,
        chunk: usize,
        start: u64,
        len: u64,
    ) -> Result<ChunkReader, ConnectorError> {
        let path = self.path.as_ref().ok_or_else(|| {
            ConnectorError::invalid(format!("the file of {} is no longer stored", self.name))
        })?;
        ChunkReader::open_range(path, chunk, start, len)
            .await
            .map_err(|e| ConnectorError::unknown(format!("reading {}: {e}", self.name)))
    }
}

/// One post of a target: the whole content, or one part of a thread.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Part {
    pub text: String,
    pub media: Vec<MediaFile>,
}

/// The content one target will publish, resolved from shared or own content.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetContent {
    pub target_id: String,
    pub parts: Vec<Part>,
    pub options: Value,
    /// The scheduled time, or now for publish-now.
    pub publish_at: Option<i64>,
    /// The instance's time zone offset at `publish_at`, for dates written in content.
    #[serde(default)]
    pub utc_offset_secs: i32,
}

/// Text the composer can insert into a target's text for one attached file (a site's image or
/// video element pointing at the address the file will have).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct Snippet {
    pub media_id: String,
    pub address: String,
    pub text: String,
}

/// An account created by a login.
#[derive(Debug, Clone)]
pub struct NewAccount {
    pub external_id: String,
    pub name: String,
    pub handle: Option<String>,
    pub picture: Option<String>,
    pub secret: Value,
    /// Seconds until access expires, if the platform said.
    pub expires_in: Option<i64>,
    pub has_refresh: bool,
    pub settings: Value,
}

/// Renewed credentials from a refresh.
#[derive(Debug, Clone)]
pub struct Renewed {
    pub secret: Value,
    /// Seconds until the renewed access expires.
    pub expires_in: Option<i64>,
    pub has_refresh: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppKeys {
    pub client_id: String,
    pub client_secret: String,
}

/// How a publish or poll step ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Published {
        id: String,
        url: Option<String>,
    },
    /// The platform is processing media; poll again after this many seconds.
    Processing {
        poll_after_secs: u64,
    },
}

/// Saves a target's progress (called after each step that changes the platform's state).
pub trait ProgressSink: Send + Sync {
    fn save(&self, progress: &Value) -> Result<(), ConnectorError>;
    /// Moves the target to `processing` (the scheduler also does this on [`Outcome::Processing`]).
    fn processing(&self) -> Result<(), ConnectorError> {
        Ok(())
    }
}

/// What `publish` and `poll` receive.
pub struct PublishCx {
    pub http: reqwest::Client,
    pub account: AccountView,
    pub secret: Value,
    pub app: Option<AppKeys>,
    pub content: TargetContent,
    pub progress: Value,
    pub sink: Arc<dyn ProgressSink>,
    /// Signed public links to the target's media, for platforms that fetch files themselves.
    pub links: crate::links::MediaLinks,
}

impl PublishCx {
    /// Store progress so a retry continues instead of repeating a step.
    pub fn save_progress(&mut self, progress: Value) -> Result<(), ConnectorError> {
        self.sink.save(&progress)?;
        self.progress = progress;
        Ok(())
    }
    pub fn mark_processing(&self) -> Result<(), ConnectorError> {
        self.sink.processing()
    }
    pub fn bearer(&self) -> Result<String, ConnectorError> {
        self.secret
            .get("access_token")
            .and_then(Value::as_str)
            .map(|t| format!("Bearer {t}"))
            .ok_or_else(|| ConnectorError::credentials("no access token is stored for this account"))
    }
}

/// What `validate` receives.
pub struct ValidateCx<'a> {
    pub http: &'a reqwest::Client,
    pub account: &'a AccountView,
    /// Present when the account's credentials are available (checks that need the platform).
    pub secret: Option<&'a Value>,
}

/// How a connector counts one part's text for an account.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct Count {
    pub length: usize,
    pub limit: usize,
}

// ---------------------------------------------------------------------------------------------
// Analytics (change add-post-analytics)

/// What a connector offers for analytics. Declared by [`Connector::analytics`], which defaults to
/// none, so connectors without analytics need no change.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Analytics {
    /// Numbers collected from the platform on a schedule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto: Option<AutoAnalytics>,
    /// A platform export the person uploads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import: Option<ImportKind>,
}

impl Analytics {
    pub fn none() -> Analytics {
        Analytics::default()
    }
    pub fn is_none(&self) -> bool {
        self.auto.is_none() && self.import.is_none()
    }
    /// The short label of the catalogue's Analytics column.
    pub fn label(&self) -> String {
        let auto = self
            .auto
            .as_ref()
            .map(|a| if a.paid { "Automatic (paid reads)".to_string() } else { "Automatic".to_string() });
        let import = self.import.as_ref().map(|i| format!("Import ({})", i.name));
        match (auto, import) {
            (None, None) => "None".into(),
            (Some(a), None) => a,
            (None, Some(i)) => i,
            (Some(a), Some(i)) => format!("{a}, {i}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AutoAnalytics {
    /// Whether every read costs money, so collection is off until the person turns it on.
    pub paid: bool,
    /// Permissions the login must have granted for collection (empty when publishing's suffice).
    pub needs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ImportKind {
    /// The export's name as the platform calls it.
    pub name: String,
    /// The file's extension, such as `xlsx`.
    pub extension: String,
    /// Where on the platform the person downloads it.
    pub how: String,
}

/// A connector's declaration with its analytics support: what `list-connectors` and
/// `get-connector` show.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Declaration {
    #[serde(flatten)]
    pub descriptor: Descriptor,
    pub analytics: Analytics,
    /// Whether the connector posts a comment under its own published post, and its text rules.
    #[serde(default)]
    pub comments: Option<CommentRules>,
}

impl Declaration {
    pub fn of(c: &dyn Connector) -> Declaration {
        Declaration { descriptor: c.descriptor(), analytics: c.analytics(), comments: c.comments() }
    }
}

// ---------------------------------------------------------------------------------------------
// Comments (change add-post-comments)

/// What a connector accepts as a comment under its own post.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CommentRules {
    /// Longest comment, counted by `counting`.
    pub max: usize,
    pub counting: Counting,
}

/// What `comment` receives: the published post and the comment's text with its links resolved.
pub struct CommentCx {
    pub http: reqwest::Client,
    pub account: AccountView,
    pub secret: Value,
    pub app: Option<AppKeys>,
    /// The platform's id of the published post (the target's result).
    pub post_id: String,
    pub post_url: Option<String>,
    /// The target's publishing progress (an X thread's parts).
    pub post_progress: Value,
    /// The target's options (a YouTube video's privacy).
    pub options: Value,
    pub text: String,
    pub progress: Value,
    pub sink: Arc<dyn ProgressSink>,
}

impl CommentCx {
    pub fn bearer(&self) -> Result<String, ConnectorError> {
        self.secret
            .get("access_token")
            .and_then(Value::as_str)
            .map(|t| format!("Bearer {t}"))
            .ok_or_else(|| ConnectorError::credentials("no access token is stored for this account"))
    }
    pub fn save_progress(&mut self, progress: Value) -> Result<(), ConnectorError> {
        self.sink.save(&progress)?;
        self.progress = progress;
        Ok(())
    }
    /// Record that the request making the comment public is about to be sent: if its answer is
    /// lost, the comment needs attention instead of being posted again.
    pub fn sending(&mut self) -> Result<(), ConnectorError> {
        let mut p = if self.progress.is_object() { self.progress.clone() } else { json!({}) };
        p["sending"] = json!(true);
        self.save_progress(p)
    }
}

fn no_comments() -> ConnectorError {
    ConnectorError::invalid("this connector does not post comments")
}

/// What the analytics methods receive.
pub struct AnalyticsCx {
    pub http: reqwest::Client,
    pub account: AccountView,
    pub secret: Value,
    pub app: Option<AppKeys>,
    pub now: i64,
}

impl AnalyticsCx {
    pub fn bearer(&self) -> Result<String, ConnectorError> {
        self.secret
            .get("access_token")
            .and_then(Value::as_str)
            .map(|t| format!("Bearer {t}"))
            .ok_or_else(|| ConnectorError::credentials("no access token is stored for this account"))
    }
}

/// Where discovery starts and stops.
#[derive(Debug, Clone, Default)]
pub struct Discovery {
    /// Only posts published at or after this time are wanted.
    pub since: i64,
    /// The cursor of the previous page, `None` for the first.
    pub cursor: Option<String>,
    /// The newest post already tracked: a connector that lists newest first may stop there.
    pub newest_known: Option<String>,
}

/// One page of an account's posts, newest first.
#[derive(Debug, Clone, Default)]
pub struct Page<T> {
    pub items: Vec<T>,
    /// The cursor of the next page; `None` when there is no more.
    pub next: Option<String>,
}

/// A post found on the account.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FoundPost {
    /// The platform's id (normalised by the core).
    pub external_id: String,
    pub url: Option<String>,
    pub kind: Option<String>,
    pub text: Option<String>,
    pub published_at: i64,
}

/// A tracked post whose numbers are wanted.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackedRef {
    pub external_id: String,
    pub kind: Option<String>,
    pub published_at: i64,
}

/// One post's numbers from the platform.
#[derive(Debug, Clone, PartialEq)]
pub struct PostNumbers {
    pub external_id: String,
    pub numbers: crate::analytics::Numbers,
    /// The platform may still be counting (Instagram within 48 hours).
    pub partial: bool,
}

/// A post read from an export.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImportedPost {
    pub external_id: String,
    pub url: Option<String>,
    pub kind: Option<String>,
    /// Absent when the export gives no date for it.
    pub published_at: Option<i64>,
    pub numbers: crate::analytics::Numbers,
}

/// What an export holds, parsed without touching the store (design §2.3).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Imported {
    /// The period the export covers (`YYYY-MM-DD`).
    pub period_from: Option<String>,
    pub period_to: Option<String>,
    pub posts: Vec<ImportedPost>,
    pub days: Vec<crate::analytics::AccountDay>,
    /// Values or rows that could not be read, each with the reason.
    pub skipped: Vec<String>,
}

/// The monthly cost of collecting an account's analytics, for a platform that charges per read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CostEstimate {
    /// Posts per month the estimate assumes.
    pub posts_per_month: i64,
    pub reads_per_month: i64,
    /// In US dollars.
    pub usd_per_month: f64,
    /// The rate used and when it was checked: "estimate at X's published rate on 2026-12-08".
    pub rate: String,
}

fn no_analytics() -> ConnectorError {
    ConnectorError::invalid("this connector does not collect analytics")
}

// ---------------------------------------------------------------------------------------------
// The trait

#[async_trait]
pub trait Connector: Send + Sync + 'static {
    fn descriptor(&self) -> Descriptor;

    /// OAuth: the address to open in the browser.
    fn authorize_url(
        &self,
        _app: &AppKeys,
        _redirect_uri: &str,
        _state: &str,
        _code_challenge: &str,
    ) -> Result<String, ConnectorError> {
        Err(ConnectorError::invalid("this connector does not use a browser login"))
    }

    /// OAuth: exchange the code and return the accounts the login covers.
    async fn complete_login(
        &self,
        _http: &reqwest::Client,
        _app: &AppKeys,
        _redirect_uri: &str,
        _code: &str,
        _code_verifier: &str,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        Err(ConnectorError::invalid("this connector does not use a browser login"))
    }

    /// OAuth: what the person can do about an error the platform put in the redirect address
    /// (`error`, `error_description`), such as a product missing from their app.
    fn login_error_hint(&self, _error: &str, _description: &str) -> Option<String> {
        None
    }

    /// Credentials: check what the person entered and return the accounts it covers.
    async fn connect_credentials(
        &self,
        _http: &reqwest::Client,
        _fields: &Value,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        Err(ConnectorError::invalid("this connector uses a browser login"))
    }

    /// The `external_id` a stored account has now, when the way it is built has changed since it
    /// was saved. `stored` is the id it was saved with. Reconnecting then finds the right account.
    fn current_external_id(&self, stored: &str, _secret: &Value) -> String {
        stored.to_string()
    }

    /// Renew access. `Ok(None)` when the platform cannot renew it.
    async fn refresh(
        &self,
        _http: &reqwest::Client,
        _app: Option<&AppKeys>,
        _secret: &Value,
    ) -> Result<Option<Renewed>, ConnectorError> {
        Ok(None)
    }

    /// Call the platform to confirm the credentials still work.
    async fn check(
        &self,
        http: &reqwest::Client,
        account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError>;

    /// Check and normalise an account's settings when they are saved (a site's layout).
    fn validate_settings(&self, _settings: &Value) -> Vec<Problem> {
        vec![]
    }

    /// Lines describing where a sample post would go with the account's settings (shown by
    /// "Test connection"). Empty for connectors without settings.
    fn settings_sample(&self, _account: &AccountView, _now: i64) -> Vec<String> {
        vec![]
    }

    /// Text the composer can insert for each attached file. Empty for most connectors.
    fn insert_snippets(&self, _account: &AccountView, _content: &TargetContent) -> Vec<Snippet> {
        vec![]
    }

    /// Count one part's text for an account. The default counts characters against `text.max`.
    fn count(&self, text: &str, _account: &AccountView) -> Count {
        Count { length: text.chars().count(), limit: self.descriptor().text.max }
    }

    /// Notes that do not stop publishing (a higher price for posts with links). Paths are relative
    /// to the target, like problems.
    fn warnings(&self, _account: &AccountView, _content: &TargetContent) -> Vec<Problem> {
        vec![]
    }

    /// Fill defaults into the options (a slug from the title) before validation and publishing.
    fn normalise_options(&self, _options: &mut Value, _content: &TargetContent) {}

    /// The allowed values of an option marked with [`X_CHOICES`], for the account in `cx`.
    /// `source` is the mark's value; `options` are the target's other options, for values that
    /// depend on them (a subreddit's flairs). Values are fetched when asked for and not stored.
    async fn choices(
        &self,
        _cx: &ValidateCx<'_>,
        _source: &str,
        _options: &Value,
    ) -> Result<Vec<Choice>, ConnectorError> {
        Ok(vec![])
    }

    /// Checks beyond the declaration. Paths are relative to the target (`options.slug`, `parts[1]`).
    async fn validate(&self, _cx: &ValidateCx<'_>, _content: &TargetContent) -> Vec<Problem> {
        vec![]
    }

    /// Run the publishing steps, saving progress after each one that changes the platform.
    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError>;

    /// Ask the platform about media it is processing, finishing the post when it is ready.
    async fn poll(&self, _cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        Err(ConnectorError::unknown("this connector does not process media after upload"))
    }

    /// After a restart: whether `progress` proves nothing reached the platform.
    fn nothing_sent(&self, progress: &Value) -> bool {
        progress.as_object().is_none_or(|o| o.is_empty())
    }

    /// Whether part of the content is already public (a thread stopped midway).
    fn published_partly(&self, _progress: &Value) -> bool {
        false
    }

    /// What the connector offers for analytics. Default: nothing.
    fn analytics(&self) -> Analytics {
        Analytics::none()
    }

    /// For a platform that charges per read: what collecting would cost a month for an account
    /// that publishes `posts_per_month` posts.
    fn analytics_cost(&self, _posts_per_month: i64) -> Option<CostEstimate> {
        None
    }

    /// Whether the account's login granted what collection needs (read from the scopes recorded
    /// in its secret at login). Default: not permitted.
    fn analytics_permitted(&self, _secret: &Value) -> bool {
        false
    }

    /// One page of the account's posts, newest first.
    async fn discover_posts(
        &self,
        _cx: &AnalyticsCx,
        _at: &Discovery,
    ) -> Result<Page<FoundPost>, ConnectorError> {
        Err(no_analytics())
    }

    /// The numbers of these posts. The connector batches the requests; a post it cannot read is
    /// left out of the answer.
    async fn post_numbers(
        &self,
        _cx: &AnalyticsCx,
        _posts: &[TrackedRef],
    ) -> Result<Vec<PostNumbers>, ConnectorError> {
        Err(no_analytics())
    }

    /// The account's numbers per day from `from_day` to `to_day` (`YYYY-MM-DD`, inclusive).
    async fn account_numbers(
        &self,
        _cx: &AnalyticsCx,
        _from_day: &str,
        _to_day: &str,
    ) -> Result<Vec<crate::analytics::AccountDay>, ConnectorError> {
        Err(no_analytics())
    }

    /// Parse an export file. Pure: the core writes what it returns.
    fn import_export(&self, _file: &std::path::Path) -> Result<Imported, ConnectorError> {
        Err(ConnectorError::invalid("this connector does not import an export"))
    }

    /// Whether the published address answers only some time after publishing (a site rebuilt
    /// after the commit). A comment linking to it waits until the address answers.
    fn published_address_lags(&self) -> bool {
        false
    }

    /// Whether the connector posts a comment under its own published post. Default: no.
    fn comments(&self) -> Option<CommentRules> {
        None
    }

    /// Count a comment's text (links already replaced by stand-ins of their assumed length).
    fn count_comment(&self, text: &str, _account: &AccountView) -> Count {
        let max = self.comments().map(|r| r.max).unwrap_or(0);
        let length = match self.comments().map(|r| r.counting) {
            Some(Counting::XWeighted) => x::count::weighted_length(text),
            _ => text.chars().count(),
        };
        Count { length, limit: max }
    }

    /// Problems and warnings of a comment beyond its length, paths relative to the target
    /// (`comment.text`). `content` is the target's own content and options.
    fn check_comment(
        &self,
        _account: &AccountView,
        _content: &TargetContent,
        _text: &str,
    ) -> (Vec<Problem>, Vec<Problem>) {
        (vec![], vec![])
    }

    /// Post the comment under the published post. Call `cx.sending()` just before the request
    /// that makes it public. `Outcome::Processing` asks to be called again later.
    async fn comment(&self, _cx: &mut CommentCx) -> Result<Outcome, ConnectorError> {
        Err(no_comments())
    }
}

// ---------------------------------------------------------------------------------------------
// Registry

/// Constructors of every built-in connector, in the order they are listed.
pub const BUILTIN: &[fn() -> Arc<dyn Connector>] = &[
    || Arc::new(linkedin::LinkedIn::default()),
    || Arc::new(x::X::default()),
    || Arc::new(git_site::GitSite::default()),
    || Arc::new(wordpress::WordPress),
    || Arc::new(dev::Dev),
    || Arc::new(skool::Skool::default()),
    || Arc::new(moltbook::Moltbook::default()),
    || Arc::new(telegram::Telegram::default()),
    || Arc::new(discord::Discord::default()),
    || Arc::new(slack::Slack::default()),
    || Arc::new(bluesky::Bluesky::default()),
    || Arc::new(farcaster::Farcaster::default()),
    || Arc::new(mastodon::Mastodon),
    || Arc::new(lemmy::Lemmy),
    || Arc::new(hashnode::Hashnode::default()),
    || Arc::new(medium::Medium::default()),
    || Arc::new(listmonk::Listmonk),
    || Arc::new(reddit::Reddit::default()),
    || Arc::new(tumblr::Tumblr::default()),
    || Arc::new(dribbble::Dribbble::default()),
    || Arc::new(facebook_page::FacebookPage::default()),
    || Arc::new(instagram_facebook::InstagramFacebook::default()),
    || Arc::new(instagram::Instagram::default()),
    || Arc::new(threads::Threads::default()),
    || Arc::new(linkedin_page::LinkedInPage::default()),
    || Arc::new(tiktok::TikTok::default()),
    || Arc::new(pinterest::Pinterest::default()),
    || Arc::new(whop::Whop::default()),
    || Arc::new(mewe::MeWe::default()),
    || Arc::new(twitch::Twitch::default()),
    || Arc::new(kick::Kick::default()),
    || Arc::new(youtube::YouTube::default()),
    || Arc::new(google_business::GoogleBusiness::default()),
    || Arc::new(nostr::Nostr::default()),
];

#[derive(Clone)]
pub struct Registry {
    connectors: Vec<Arc<dyn Connector>>,
}

impl Registry {
    /// Every built-in connector, plus the fake connector when `SENDCAST_FAKE_CONNECTOR` names a
    /// stand-in address (for demos and browser tests).
    pub fn builtin() -> Registry {
        let mut connectors: Vec<Arc<dyn Connector>> = BUILTIN.iter().map(|f| f()).collect();
        if let Ok(base) = std::env::var("SENDCAST_FAKE_CONNECTOR")
            && !base.is_empty()
        {
            connectors.push(Arc::new(fake::Fake::new(&base)));
        }
        Registry { connectors }
    }

    pub fn with(connectors: Vec<Arc<dyn Connector>>) -> Registry {
        Registry { connectors }
    }

    pub fn get(&self, id: &str) -> Option<Arc<dyn Connector>> {
        self.connectors.iter().find(|c| c.descriptor().id == id).cloned()
    }

    pub fn all(&self) -> &[Arc<dyn Connector>] {
        &self.connectors
    }

    pub fn ids(&self) -> Vec<String> {
        self.connectors.iter().map(|c| c.descriptor().id).collect()
    }
}

/// Whether the address points at this machine, where plain http does not leave it.
pub fn is_loopback(url: &reqwest::Url) -> bool {
    let host = url.host_str().unwrap_or("");
    let ip = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost") || ip.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Whether the address names this machine or a private network: a loopback or private IP address,
/// or a `.local` name.
pub fn is_private(url: &reqwest::Url) -> bool {
    let host = url.host_str().unwrap_or("").trim_matches(['[', ']']).to_ascii_lowercase();
    is_loopback(url)
        || host.ends_with(".local")
        || match host.parse::<std::net::IpAddr>() {
            Ok(std::net::IpAddr::V4(ip)) => ip.is_private(),
            Ok(std::net::IpAddr::V6(ip)) => ip.is_unique_local(),
            Err(_) => false,
        }
}

/// Whether the address names a host on the public internet, as far as the name alone tells: not a
/// private, link-local or other special IP address, and not a name without a dot.
pub fn is_public(url: &reqwest::Url) -> bool {
    use std::net::IpAddr;
    let host = url.host_str().unwrap_or("").trim_matches(['[', ']']).trim_end_matches('.').to_string();
    let v4 = |ip: std::net::Ipv4Addr| {
        let shared = ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]);
        !(ip.is_private()
            || ip.is_loopback()
            || ip.is_link_local()
            || ip.is_unspecified()
            || ip.is_broadcast()
            || ip.is_multicast()
            || shared)
    };
    if is_private(url) {
        return false;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => v4(ip),
        Ok(IpAddr::V6(ip)) => match ip.to_ipv4_mapped() {
            Some(ip) => v4(ip),
            None => {
                !(ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() || ip.is_unicast_link_local())
            }
        },
        Err(_) => host.contains('.') && !host.ends_with(".localhost") && !host.ends_with(".internal"),
    }
}

/// Whether the address is never a platform's server: link-local, where cloud machines answer with
/// their own credentials, or no real address at all.
fn is_reserved(url: &reqwest::Url) -> bool {
    use std::net::IpAddr;
    let v4 = |ip: std::net::Ipv4Addr| ip.is_link_local() || ip.is_unspecified() || ip.is_multicast();
    match url.host_str().unwrap_or("").trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => v4(ip),
        Ok(IpAddr::V6(ip)) => {
            ip.is_unspecified()
                || ip.is_multicast()
                || ip.is_unicast_link_local()
                || ip.to_ipv4_mapped().is_some_and(v4)
        }
        Err(_) => false,
    }
}

/// Where plain http is accepted for an entered server. Credentials go with every request, and
/// over http anyone on the way can read them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlainHttp {
    /// Only on this machine.
    ThisMachine,
    /// Also on a private network: a private IP address, a `.local` name or a name without a dot
    /// (a container's).
    PrivateNetwork,
}

/// Check the address of a server the person entered, before credentials are sent to it.
pub fn check_server(url: &reqwest::Url, http: PlainHttp) -> Result<(), ConnectorError> {
    let host = url.host_str().unwrap_or("");
    if is_reserved(url) {
        return Err(ConnectorError::invalid(format!("{host} is not the address of a server")));
    }
    let near = match http {
        PlainHttp::ThisMachine => is_loopback(url),
        PlainHttp::PrivateNetwork => is_private(url) || (!host.contains('.') && !host.starts_with('[')),
    };
    match url.scheme() {
        "https" => Ok(()),
        "http" if near => Ok(()),
        "http" => {
            let only = match http {
                PlainHttp::ThisMachine => "on this machine",
                PlainHttp::PrivateNetwork => "on this machine or a private network",
            };
            Err(ConnectorError::invalid(format!("http://{host} is not an https address")).hint(format!(
                "Your credentials are sent with every request, so the server must use https; plain http is accepted only {only}."
            )))
        }
        _ => Err(ConnectorError::invalid(format!("{host} is not an http or https address"))),
    }
}

/// The same check for a stored address, from before the rule or changed since.
pub fn check_stored_server(platform: &str, base: &str, http: PlainHttp) -> Result<(), ConnectorError> {
    reqwest::Url::parse(base)
        .map_err(|_| ConnectorError::credentials("the stored server address is not valid"))
        .and_then(|u| check_server(&u, http))
        .map_err(|e| {
            ConnectorError::credentials(format!("{platform}: {}, so nothing is sent to it", e.message))
                .hint("Reconnect the account with the server's https:// address.")
        })
}

/// The shared HTTP client: rustls, bounded timeouts, a plain user agent. Requests carry
/// credentials to servers that people enter, so it follows a redirect only to the same server, and
/// never from https to http. To download a file from anywhere, use [`download_client`].
pub fn http_client() -> reqwest::Client {
    client(reqwest::redirect::Policy::custom(|a| {
        let Some(from) = a.previous().last().cloned() else { return a.follow() };
        let to = a.url();
        let same_host = from.host_str() == to.host_str();
        let same = same_host && from.scheme() == to.scheme() && from.port() == to.port();
        let to_https = same_host
            && from.scheme() == "http"
            && to.scheme() == "https"
            && from.port().is_none()
            && to.port().is_none();
        if a.previous().len() > 10 {
            a.error("too many redirects")
        } else if same || to_https {
            a.follow()
        } else {
            let to = format!("{}://{}", to.scheme(), to.host_str().unwrap_or_default());
            a.error(format!("the server redirects to {to}, which Sendcast does not follow"))
        }
    }))
}

/// A client for files and pages at public addresses, requested without credentials: it follows
/// redirects to other hosts, but never from https to http, nor from a public host to one that is
/// not.
pub fn download_client() -> reqwest::Client {
    client(reqwest::redirect::Policy::custom(|a| {
        let Some(from) = a.previous().last().cloned() else { return a.follow() };
        if a.previous().len() > 10 {
            a.error("too many redirects")
        } else if (from.scheme() == "https" && a.url().scheme() != "https")
            || (is_public(&from) && !is_public(a.url()))
        {
            a.error("the server redirects to an address that is not safe to follow")
        } else {
            a.follow()
        }
    }))
}

fn client(redirects: reqwest::redirect::Policy) -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(redirects)
        .user_agent(concat!("sendcast/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(300))
        .pool_max_idle_per_host(1)
        .build()
        .expect("http client")
}

#[cfg(test)]
mod comments_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_declaration_is_complete() {
        let mut all: Vec<Arc<dyn Connector>> = BUILTIN.iter().map(|f| f()).collect();
        all.push(Arc::new(fake::Fake::new("http://127.0.0.1:1")));
        let mut ids = std::collections::HashSet::new();
        for c in all {
            let d = c.descriptor();
            assert!(d.missing_parts().is_empty(), "connector {} lacks: {:?}", d.id, d.missing_parts());
            assert!(ids.insert(d.id.clone()), "duplicate connector id {}", d.id);
        }
    }

    #[test]
    fn incomplete_declaration_is_caught() {
        let mut d = fake::Fake::new("http://x").descriptor();
        d.setup_steps.clear();
        d.oauth = None;
        d.options_schema = json!({});
        let m = d.missing_parts();
        assert!(m.iter().any(|p| p.starts_with("setup_steps")));
        assert!(m.iter().any(|p| p.starts_with("oauth")));
        assert!(m.iter().any(|p| p.starts_with("options_schema")));
    }

    #[test]
    fn declaration_without_hosts_or_references_is_caught() {
        let mut d = fake::Fake::new("http://x").descriptor();
        d.hosts.clear();
        d.references.clear();
        d.verification = Verification::Verified { date: String::new(), guide_section: String::new() };
        let m = d.missing_parts();
        assert!(m.iter().any(|p| p.starts_with("hosts")), "{m:?}");
        assert!(m.iter().any(|p| p.starts_with("references")), "{m:?}");
        assert!(m.iter().any(|p| p.starts_with("verification")), "{m:?}");
    }

    #[test]
    fn builtin_labels() {
        let label = |id: &str| {
            BUILTIN.iter().map(|f| f().descriptor()).find(|d| d.id == id).unwrap().verification.label()
        };
        assert_eq!(label("linkedin"), "verified");
        assert_eq!(label("x"), "verified");
        assert_eq!(label("git_site"), "verified");
        assert_eq!(label("slack"), "verified");
        assert_eq!(label("youtube"), "verified");
    }

    #[tokio::test]
    async fn redirects_stay_on_the_server_the_person_entered() {
        use crate::testing::{Reply, Standin};
        let (a, b) = (Standin::start().await, Standin::start().await);
        b.on("GET", "/x", |_| Reply::ok(json!({"internal": true})));
        let to = format!("{}/x?token=secret", b.base);
        a.on("GET", "/away", move |_| Reply::redirect(&to));
        a.on("GET", "/here", |_| Reply::redirect("/there"));
        a.on("GET", "/there", |_| Reply::ok(json!({"ok": true})));
        a.on("GET", "/loop", |_| Reply::redirect("/loop"));
        let http = http_client();
        let get = |p: &str| errors::send_json("X", http.get(format!("{}{p}", a.base)));
        assert_eq!(get("/here").await.unwrap()["ok"], true);
        assert!(get("/loop").await.is_err());
        let e = get("/away").await.unwrap_err();
        assert_eq!(e.class, ErrorClass::Invalid);
        assert!(e.message.contains("redirects to http://127.0.0.1") && !e.message.contains("secret"), "{e}");
        assert!(b.requests().is_empty(), "the other server was not contacted");
        // Downloads may move between hosts.
        let r = download_client().get(format!("{}/away", a.base)).send().await.unwrap();
        assert!(r.status().is_success());
    }

    #[test]
    fn plain_http_and_reserved_addresses() {
        let check = |u: &str, h| check_server(&reqwest::Url::parse(u).unwrap(), h).is_ok();
        use PlainHttp::*;
        for ok in
            ["https://x.example", "https://192.168.1.4", "https://nas", "http://localhost:1", "http://[::1]"]
        {
            assert!(check(ok, ThisMachine), "{ok}");
        }
        for near in
            ["http://192.168.1.4:9000", "http://listmonk:9000", "http://nas.local", "http://[fd00::1]"]
        {
            assert!(check(near, PrivateNetwork) && !check(near, ThisMachine), "{near}");
        }
        for bad in [
            "http://x.example",
            "http://8.8.8.8",
            "http://[2001:db8::1]",
            "http://169.254.169.254",
            "https://169.254.169.254",
            "https://[fe80::1]",
            "https://[::ffff:169.254.169.254]",
            "http://0.0.0.0:9000",
        ] {
            assert!(!check(bad, PrivateNetwork), "{bad}");
        }
        let public = |u: &str| is_public(&reqwest::Url::parse(u).unwrap());
        assert!(public("https://relay.example.com") && public("wss://8.8.8.8"));
        for not in
            ["https://10.0.0.1", "https://nas", "https://a.local", "https://[::1]", "https://100.64.0.1"]
        {
            assert!(!public(not), "{not}");
        }
    }
}
