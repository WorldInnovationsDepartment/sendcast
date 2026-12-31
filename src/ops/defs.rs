//! Every operation. Inputs reject unknown fields so a typo is reported, not ignored.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Op, op};
use crate::app::App;
use crate::core::accounts;
use crate::core::groups;
use crate::core::oauth;
use crate::core::posts::{self, ListFilter, Mode, PostInput, Saved, TargetInput};
use crate::core::time::{parse_with_offset, to_rfc3339};
use crate::core::validation::{MediaRef, TargetReport};
use crate::error::{Error, Problem, Result};

// ---------------------------------------------------------------------------------------------
// Inputs and outputs

/// A post's content and targets. Give `post_id` to change an existing post.
#[derive(Debug, Clone, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PostCommand {
    /// The post to change; leave out to create one.
    #[serde(default)]
    pub post_id: Option<String>,
    /// Shared text for every target without its own content. In the CLI, `@file.md` reads a file.
    #[serde(default)]
    pub text: String,
    /// Shared media: ids from `stage-media`, each with optional `alt`.
    #[serde(default)]
    pub media: Vec<MediaRef>,
    /// Account ids (from `list-accounts`).
    #[serde(default)]
    pub accounts: Vec<String>,
    /// Group names or ids (from `list-groups`); expanded to their accounts now.
    #[serde(default)]
    pub groups: Vec<String>,
    /// Own content (`parts`) or `options` for some accounts.
    #[serde(default)]
    pub targets: Vec<TargetInput>,
    /// When to publish, with a UTC offset, for example 2027-01-10T08:00:00+02:00.
    #[serde(default)]
    pub at: Option<String>,
}

impl PostCommand {
    fn input(&self) -> PostInput {
        PostInput {
            text: self.text.clone(),
            media: self.media.clone(),
            accounts: self.accounts.clone(),
            groups: self.groups.clone(),
            targets: self.targets.clone(),
        }
    }
    fn time(&self, required: bool) -> std::result::Result<Option<i64>, Problem> {
        match &self.at {
            Some(s) => parse_with_offset(s, "at").map(Some),
            None if required => Err(Problem::new("missing_input", "A scheduled post needs a time")
                .at("at")
                .hint(format!("Give `at` with an offset, for example {}.", crate::core::time::EXAMPLE))),
            None => Ok(None),
        }
    }
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct Validation {
    /// True when every target can be scheduled.
    pub ok: bool,
    pub targets: Vec<TargetReport>,
    /// Every problem, with the target in its path.
    pub problems: Vec<Problem>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PostId {
    pub post_id: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TargetId {
    pub target_id: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reschedule {
    pub post_id: String,
    /// New time with a UTC offset.
    pub at: String,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Nothing {}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountId {
    pub account_id: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Disconnect {
    pub account_id: String,
    /// The number of targets that will be cancelled, as the first answer reported.
    #[serde(default)]
    pub confirm: Option<i64>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct Disconnected {
    pub account_id: String,
    pub cancelled_targets: i64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountSettings {
    pub account_id: String,
    /// The connector's account settings (see `get-connector`).
    pub settings: Value,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AppKeysInput {
    pub connector: String,
    pub client_id: String,
    /// Stored encrypted; never shown again.
    pub client_secret: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Connect {
    pub connector: String,
    /// For connectors with entered credentials: the login fields (see `get-connector`).
    #[serde(default)]
    pub fields: Option<Value>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectorId {
    pub connector: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PickAccounts {
    /// The waiting login's token, from `list-pending-logins`.
    pub pending: String,
    /// Platform ids (`external_id`) of the found accounts to save.
    pub accounts: Vec<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OptionValues {
    pub account_id: String,
    /// The option whose values come from the platform, such as `board` or `flair`.
    pub option: String,
    /// The target's other options, for values that depend on them (`{"subreddit": "rust"}`).
    #[serde(default)]
    pub options: Option<Value>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct ConnectorInfo {
    pub descriptor: crate::connectors::Descriptor,
    pub analytics: crate::connectors::Analytics,
    /// The redirect address to register with the platform (browser logins).
    pub redirect_uri: String,
    /// The platform-side steps, with this instance's addresses filled in.
    pub setup_steps: Vec<String>,
    pub has_app_keys: bool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewGroup {
    pub name: String,
    #[serde(default)]
    pub accounts: Vec<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GroupRef {
    /// Group name or id.
    pub group: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenameGroup {
    pub group: String,
    pub name: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateGroup {
    /// Group name or id.
    pub group: String,
    /// Account ids to add.
    #[serde(default)]
    pub add: Vec<String>,
    /// Account ids to remove.
    #[serde(default)]
    pub remove: Vec<String>,
    /// Replace the members with exactly these account ids.
    #[serde(default)]
    pub set: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StageMedia {
    /// A file on the machine running the instance (the CLI uploads local files in remote mode). For
    /// a file on your own computer over MCP, use `create-upload-link`.
    #[serde(default)]
    pub path: Option<String>,
    /// A web address to download from.
    #[serde(default)]
    pub url: Option<String>,
    /// Alternative text for an image.
    #[serde(default)]
    pub alt: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UploadLinkInput {
    /// Alternative text for the image that will be uploaded. Only for one file.
    #[serde(default)]
    pub alt: Option<String>,
    /// How many files the link takes, up to 100. Run the command once per file.
    #[serde(default = "one")]
    pub files: u32,
}

fn one() -> u32 {
    1
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaId {
    pub media_id: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaAlt {
    pub media_id: String,
    /// Alternative text; empty to remove it.
    pub alt: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TimeZone {
    /// IANA name, for example Europe/Kyiv.
    pub time_zone: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct McpSwitch {
    /// true to turn the MCP server on, false to turn it off.
    pub enabled: bool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnalyticsPosts {
    /// One account id.
    #[serde(default)]
    pub account: Option<String>,
    /// A group name or id: its accounts.
    #[serde(default)]
    pub group: Option<String>,
    /// Posts published in the last this many days. Ignored when `from` is given.
    #[serde(default)]
    pub days: Option<u32>,
    /// Start of the period: a date (2027-01-01) or a time with offset.
    #[serde(default)]
    pub from: Option<String>,
    /// End of the period, inclusive: a date or a time with offset. Default: now.
    #[serde(default)]
    pub to: Option<String>,
    /// The number to sort by, highest first; published_at is newest first.
    #[serde(default)]
    pub sort: crate::analytics::report::Sort,
    /// Most posts to return.
    #[serde(default = "default_analytics_limit")]
    pub limit: usize,
}

fn default_analytics_limit() -> usize {
    50
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnalyticsAccounts {
    /// One account id.
    #[serde(default)]
    pub account: Option<String>,
    /// A group name or id: its accounts.
    #[serde(default)]
    pub group: Option<String>,
    /// The last this many days. Ignored when `from` is given.
    #[serde(default)]
    pub days: Option<u32>,
    /// Start of the period: a date or a time with offset.
    #[serde(default)]
    pub from: Option<String>,
    /// End of the period, inclusive. Default: now.
    #[serde(default)]
    pub to: Option<String>,
    /// Include each day's numbers.
    #[serde(default)]
    pub daily: bool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrackedPostId {
    /// A tracked post id (`tp_…`) from analytics-posts.
    pub tracked_post_id: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnalyticsSet {
    pub account: String,
    /// Whether to collect this account's numbers.
    pub enabled: bool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountRef {
    pub account: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnalyticsImport {
    pub account: String,
    /// The export file on the machine running the instance (the CLI uploads local files in remote mode).
    pub path: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct Status {
    pub version: String,
    pub time_zone: String,
    pub listen: String,
    pub public_url: String,
    pub public_https: bool,
    pub setup_done: bool,
    /// Targets per state.
    pub targets: std::collections::BTreeMap<String, i64>,
    pub accounts: usize,
    pub media_used_bytes: u64,
    pub media_limit_bytes: u64,
    /// When the scheduler next has work.
    pub next_due: Option<String>,
    /// Where alerts about failures go, if anywhere.
    pub alerts: crate::core::alerts::AlertsView,
    /// Where the security limits of this version are described.
    pub security_doc: String,
    /// Whether the MCP server (`/mcp` and `sendcast mcp`) is on.
    pub mcp_enabled: bool,
    /// The MCP address over HTTP.
    pub mcp_url: String,
}

/// The operation that turns MCP on or off; it is not offered as an MCP tool.
pub const SET_MCP_SERVER: &str = "set-mcp-server";

/// Path, on the instance, of the security limits page (`docs/security.md`, embedded).
pub const SECURITY_PATH: &str = "/security";

// ---------------------------------------------------------------------------------------------

fn conn(app: &App, id: &str) -> Result<()> {
    app.registry.get(id).map(|_| ()).ok_or_else(|| oauth::unknown_connector(id))
}

async fn save_post(app: Arc<App>, cmd: PostCommand, mode: fn(Option<i64>) -> Option<Mode>) -> Result<Saved> {
    let mut problems = vec![];
    let required = matches!(mode(Some(0)), Some(Mode::Schedule(_)));
    let at = match cmd.time(required) {
        Ok(t) => t,
        Err(p) => {
            problems.push(p);
            None
        }
    };
    if !problems.is_empty() {
        // Report the time and every content problem together.
        if let Ok(reports) = posts::validate(&app, &cmd.input(), None).await {
            problems.extend(reports.into_iter().flat_map(|r| r.problems));
        }
        return Err(Error::invalid(problems));
    }
    let m = mode(at).ok_or_else(|| {
        Error::invalid(vec![Problem::new("bad_input", "This command does not take a time").at("at")])
    })?;
    posts::save(&app, cmd.post_id.as_deref(), &cmd.input(), m).await
}

pub fn all() -> Vec<Op> {
    let ex_post =
        json!({"text": "New track out today", "groups": ["Music"], "at": "2027-01-10T08:00:00+02:00"});
    vec![
        // ---- posts
        op(
            "posts",
            "validate-post",
            "Check a post for all its targets without saving or publishing anything",
            "Returns per-target counted lengths, limits and problems. Nothing is created.",
            false,
            json!({"text": "Hello", "accounts": ["acc_123"]}),
            |app: Arc<App>, cmd: PostCommand| async move {
                let mut problems = vec![];
                if let Err(p) = cmd.time(false) {
                    problems.push(p);
                }
                let targets = posts::validate(&app, &cmd.input(), None).await?;
                problems.extend(targets.iter().flat_map(|t| t.problems.clone()));
                Ok(Validation { ok: problems.is_empty(), targets, problems })
            },
        ),
        op(
            "posts",
            "save-draft",
            "Save a post as a draft, with an optional planned time",
            "A draft may still have problems; they are returned with it. Give post_id to update a draft.",
            true,
            json!({"text": "Idea for next week", "accounts": ["acc_123"]}),
            |app: Arc<App>, cmd: PostCommand| save_post(app, cmd, |at| Some(Mode::Draft(at))),
        ),
        op(
            "posts",
            "schedule-post",
            "Schedule a post for a time; every target must be valid",
            "All problems are returned at once when any target is invalid. Give post_id to change a post.",
            true,
            ex_post.clone(),
            |app: Arc<App>, cmd: PostCommand| save_post(app, cmd, |at| at.map(Mode::Schedule)),
        ),
        op(
            "posts",
            "publish-now",
            "Publish a post at once; every target must be valid",
            "Give post_id to publish an existing draft or scheduled post now.",
            true,
            json!({"post_id": "post_123"}),
            |app: Arc<App>, cmd: PostCommand| async move {
                if cmd.at.is_some() {
                    return Err(Error::invalid(vec![
                        Problem::new("bad_input", "publish-now takes no time")
                            .at("at")
                            .hint("Use schedule-post to publish at a time."),
                    ]));
                }
                if let (Some(id), true) =
                    (&cmd.post_id, cmd.accounts.is_empty() && cmd.groups.is_empty() && cmd.targets.is_empty())
                {
                    // Publish an existing post as it is.
                    let p = posts::get(&app, id)?;
                    let input = PostInput {
                        text: p.text.clone(),
                        media: p.media.clone(),
                        accounts: p
                            .targets
                            .iter()
                            .filter(|t| t.state.editable())
                            .map(|t| t.account_id.clone())
                            .collect(),
                        groups: vec![],
                        targets: p
                            .targets
                            .iter()
                            .filter(|t| t.state.editable())
                            .map(|t| TargetInput {
                                account: t.account_id.clone(),
                                parts: t.parts.clone(),
                                options: Some(t.options.clone()),
                                comment: t
                                    .comment
                                    .as_ref()
                                    .map(|c| crate::core::comments::CommentInput { text: c.text.clone() }),
                            })
                            .collect(),
                    };
                    return posts::save(&app, Some(id), &input, Mode::Now).await;
                }
                save_post(app, cmd, |_| Some(Mode::Now)).await
            },
        ),
        op(
            "posts",
            "edit-posts",
            "Change part of one or many posts that are not out yet: time, text, files, options",
            "Give only what changes; the rest stays, and a scheduled post stays scheduled. All edits are \
             saved together or, when any has a problem, none. Use dry_run to see the changes first.",
            true,
            json!({"edits": [
                {"post_id": "post_123", "swap_media": [{"from": "med_old", "to": "med_new"}]},
                {"post_id": "post_456", "shift_minutes": 60,
                 "targets": [{"account": "acc_123", "options": {"title": "New title"}}]}
            ], "dry_run": true}),
            |app: Arc<App>, i: crate::core::edits::EditPosts| async move {
                crate::core::edits::edit(&app, &i).await
            },
        ),
        op(
            "posts",
            "list-queue",
            "List what is coming up in short rows, soonest first, with search and pages",
            "Use this to find a post; get-post shows one in full. Times are in the instance's time zone.",
            false,
            json!({"search": "tier list", "limit": 50}),
            |app: Arc<App>, i: crate::core::queue::QueueFilter| async move { crate::core::queue::list(&app, &i) },
        ),
        op(
            "posts",
            "check-queue",
            "Look ahead for scheduled posts that will not go out, or look like a mistake",
            "Finds signed-out accounts, logins that end first, missing files, invalid posts, posts close \
             together, the same video or title twice, videos without a thumbnail, and each account's empty days.",
            false,
            json!({"days": 7}),
            |app: Arc<App>, i: crate::core::checkup::CheckQueue| async move {
                crate::core::checkup::check(&app, &i).await
            },
        ),
        op(
            "posts",
            "reschedule-post",
            "Move a post to a new time",
            "Targets not yet started use the new time.",
            true,
            json!({"post_id": "post_123", "at": "2027-01-11T09:30:00+02:00"}),
            |app: Arc<App>, i: Reschedule| async move {
                let at = parse_with_offset(&i.at, "at").map_err(|p| Error::invalid(vec![p]))?;
                posts::reschedule(&app, &i.post_id, at)
            },
        ),
        op(
            "posts",
            "cancel-post",
            "Cancel every target of a post that has not started",
            "Published targets are not removed from the platforms.",
            true,
            json!({"post_id": "post_123"}),
            |app: Arc<App>, i: PostId| async move { posts::cancel(&app, &i.post_id) },
        ),
        op(
            "posts",
            "cancel-target",
            "Cancel one target that has not started",
            "",
            true,
            json!({"target_id": "tgt_123"}),
            |app: Arc<App>, i: TargetId| async move { posts::cancel_target(&app, &i.target_id) },
        ),
        op(
            "posts",
            "retry-target",
            "Publish a failed, partial or needs-attention target again",
            "Starts over with fresh attempts; a partial thread continues from its first unpublished part.",
            true,
            json!({"target_id": "tgt_123"}),
            |app: Arc<App>, i: TargetId| async move { posts::retry_target(&app, &i.target_id) },
        ),
        op(
            "posts",
            "retry-comment",
            "Post a failed or needs-attention comment again",
            "Starts over with fresh attempts; the comment waits again if a post it links to is not published. Check the post first when the comment needs attention: it may already be there.",
            true,
            json!({"target_id": "tgt_123"}),
            |app: Arc<App>, i: TargetId| async move { crate::core::comments::retry(&app, &i.target_id) },
        ),
        op(
            "posts",
            "dismiss-target",
            "Take a failed, partial or needs-attention target off the attention list",
            "For a problem fixed by hand on the platform. The target keeps its state; it shows again if its state changes.",
            true,
            json!({"target_id": "tgt_123"}),
            |app: Arc<App>, i: TargetId| async move { posts::dismiss_target(&app, &i.target_id) },
        ),
        op(
            "posts",
            "get-post",
            "Show a post with its targets, their states and history",
            "",
            false,
            json!({"post_id": "post_123"}),
            |app: Arc<App>, i: PostId| async move { posts::get(&app, &i.post_id) },
        ),
        op(
            "posts",
            "list-posts",
            "List posts, newest first, optionally by time, account, group or state",
            "",
            false,
            json!({"from": "2027-01-01T00:00:00Z", "group": "Music"}),
            |app: Arc<App>, f: ListFilter| async move { posts::list(&app, &f) },
        ),
        op(
            "posts",
            "list-attention",
            "List targets that failed or need attention, and accounts to reconnect",
            "",
            false,
            json!({}),
            |app: Arc<App>, _: Nothing| async move { posts::attention(&app) },
        ),
        // ---- accounts
        op(
            "accounts",
            "list-accounts",
            "List connected accounts with their state and groups",
            "No token is ever shown.",
            false,
            json!({}),
            |app: Arc<App>, _: Nothing| async move { accounts::list(&app) },
        ),
        op(
            "accounts",
            "get-account",
            "Show one account: name, state and expiry",
            "",
            false,
            json!({"account_id": "acc_123"}),
            |app: Arc<App>, i: AccountId| async move { accounts::get(&app, &i.account_id) },
        ),
        op(
            "accounts",
            "check-account",
            "Ask the platform whether an account's credentials still work",
            "",
            true,
            json!({"account_id": "acc_123"}),
            |app: Arc<App>, i: AccountId| async move { accounts::check(&app, &i.account_id).await },
        ),
        op(
            "accounts",
            "list-pending-logins",
            "List logins waiting for an account choice, with the accounts each found",
            "A login that finds several Pages, channels or locations waits up to 15 minutes for a choice. Names and ids only; credentials are never shown.",
            false,
            json!({}),
            |app: Arc<App>, _: Nothing| async move { oauth::list_pending(&app) },
        ),
        op(
            "accounts",
            "pick-accounts",
            "Save the chosen accounts of a waiting login and discard the others",
            "Pass the login's token and the external ids of the accounts to keep.",
            true,
            json!({"pending": "the token from list-pending-logins", "accounts": ["1234567890"]}),
            |app: Arc<App>, i: PickAccounts| async move { oauth::pick(&app, &i.pending, &i.accounts) },
        ),
        op(
            "accounts",
            "list-option-values",
            "List the values an option takes for an account, fetched from the platform",
            "For options whose values come from the platform (marked x-choices in the connector's options schema): boards, subreddits, flairs, playlists. Each value has a value and a label.",
            false,
            json!({"account_id": "acc_123", "option": "flair", "options": {"subreddit": "rust"}}),
            |app: Arc<App>, i: OptionValues| async move {
                accounts::option_values(
                    &app,
                    &i.account_id,
                    &i.option,
                    i.options.as_ref().unwrap_or(&Value::Null),
                )
                .await
            },
        ),
        op(
            "accounts",
            "disconnect-account",
            "Disconnect an account: delete its credentials and cancel its unpublished targets",
            "The first call reports how many targets would be cancelled; repeat with confirm set to that number.",
            true,
            json!({"account_id": "acc_123", "confirm": 2}),
            |app: Arc<App>, i: Disconnect| async move {
                let n = accounts::disconnect(&app, &i.account_id, i.confirm)?;
                Ok(Disconnected { account_id: i.account_id, cancelled_targets: n })
            },
        ),
        op(
            "accounts",
            "update-account-settings",
            "Change an account's settings, such as a site's layout",
            "",
            true,
            json!({"account_id": "acc_123", "settings": {"article_path": "content/blog/{slug}.md"}}),
            |app: Arc<App>, i: AccountSettings| async move {
                accounts::update_settings(&app, &i.account_id, &i.settings)
            },
        ),
        op(
            "accounts",
            "list-platform-apps",
            "List the platforms whose developer app keys are entered",
            "Secrets are never shown.",
            false,
            json!({}),
            |app: Arc<App>, _: Nothing| async move { accounts::list_apps(&app) },
        ),
        op(
            "accounts",
            "set-platform-app",
            "Enter a platform's developer app keys",
            "No restart is needed.",
            true,
            json!({"connector": "x", "client_id": "abc", "client_secret": "from your developer portal"}),
            |app: Arc<App>, i: AppKeysInput| async move {
                conn(&app, &i.connector)?;
                accounts::save_app_keys(&app, &i.connector, &i.client_id, &i.client_secret)
            },
        ),
        op(
            "accounts",
            "connect-account",
            "Start connecting an account",
            "Browser logins return an address to open; entered credentials are checked and the account saved.",
            true,
            json!({"connector": "git_site", "fields": {"repository": "me/site", "branch": "main", "token": "github_pat_..."}}),
            |app: Arc<App>, i: Connect| async move { oauth::start(&app, &i.connector, i.fields.as_ref()).await },
        ),
        // ---- groups
        op(
            "groups",
            "list-groups",
            "List groups with their accounts",
            "",
            false,
            json!({}),
            |app: Arc<App>, _: Nothing| async move { groups::list(&app) },
        ),
        op(
            "groups",
            "create-group",
            "Create a group of accounts",
            "",
            true,
            json!({"name": "Music", "accounts": ["acc_123"]}),
            |app: Arc<App>, i: NewGroup| async move { groups::create(&app, &i.name, &i.accounts) },
        ),
        op(
            "groups",
            "rename-group",
            "Rename a group",
            "",
            true,
            json!({"group": "Music", "name": "Releases"}),
            |app: Arc<App>, i: RenameGroup| async move { groups::rename(&app, &i.group, &i.name) },
        ),
        op(
            "groups",
            "update-group",
            "Add or remove accounts of a group, or set them all",
            "Existing posts do not change.",
            true,
            json!({"group": "Music", "add": ["acc_456"]}),
            |app: Arc<App>, i: UpdateGroup| async move {
                groups::set_members(&app, &i.group, &i.add, &i.remove, i.set.as_deref())
            },
        ),
        op(
            "groups",
            "delete-group",
            "Delete a group",
            "Its accounts stay connected and no post changes.",
            true,
            json!({"group": "Music"}),
            |app: Arc<App>, i: GroupRef| async move { groups::delete(&app, &i.group) },
        ),
        // ---- media
        op(
            "media",
            "stage-media",
            "Store an image or video from a file path or a web address and return its id",
            "Use the id in a post's media. Files are streamed, never loaded whole.",
            true,
            json!({"path": "/home/me/cover.jpg", "alt": "Album cover"}),
            |app: Arc<App>, i: StageMedia| async move {
                let rec = match (&i.path, &i.url) {
                    (Some(p), None) => {
                        app.media.ingest_path(&app.store, std::path::Path::new(p)).await.map_err(|e| {
                            if e.errors.first().map(|p| p.code.as_str()) != Some("file_unreadable") {
                                return e;
                            }
                            e.with_hint(
                                "The path is read on the machine running Sendcast. For a file on your own \
                                 computer, call create-upload-link and run the command it returns.",
                            )
                        })?
                    }
                    (None, Some(u)) => app.media.ingest_url(&app.store, &app.downloads, u).await?,
                    _ => {
                        return Err(Error::invalid(vec![
                            Problem::new("bad_input", "Give either path or url")
                                .at("path")
                                .hint("sendcast stage-media --path ./photo.jpg"),
                        ]));
                    }
                };
                match i.alt {
                    Some(alt) => app.media.set_alt(&app.store, &rec.id, Some(&alt)),
                    None => Ok(rec),
                }
            },
        ),
        op(
            "media",
            "create-upload-link",
            "Make a one-time address that uploads a file from your own computer and returns its media",
            "For agents on another machine than the instance: run the returned command with the local \
             file's path in place of <file>; it streams the file (video too) and prints the stored media, \
             whose id goes in a post. No API token is needed on that machine. The link works for 15 \
             minutes and for one file, or for as many as `files` says: run the command once for each.",
            true,
            json!({"alt": "Album cover"}),
            |app: Arc<App>, i: UploadLinkInput| async move {
                crate::core::upload_links::create(&app, i.alt.as_deref(), i.files)
            },
        ),
        op(
            "media",
            "list-media",
            "List stored media, newest first",
            "",
            false,
            json!({}),
            |app: Arc<App>, _: Nothing| async move { app.media.list(&app.store) },
        ),
        op(
            "media",
            "get-media",
            "Show one stored file: type, size, dimensions, duration",
            "",
            false,
            json!({"media_id": "med_123"}),
            |app: Arc<App>, i: MediaId| async move { app.media.get(&app.store, &i.media_id) },
        ),
        op(
            "media",
            "set-media-alt",
            "Set an image's alternative text",
            "",
            true,
            json!({"media_id": "med_123", "alt": "A red guitar"}),
            |app: Arc<App>, i: MediaAlt| async move {
                app.media.get(&app.store, &i.media_id)?;
                let alt = Some(i.alt.trim()).filter(|a| !a.is_empty());
                app.media.set_alt(&app.store, &i.media_id, alt)
            },
        ),
        // ---- connectors
        op(
            "connectors",
            "list-connectors",
            "List connectors with their full declaration: limits, media rules, options",
            "",
            false,
            json!({}),
            |app: Arc<App>, _: Nothing| async move {
                Ok(app
                    .registry
                    .all()
                    .iter()
                    .map(|c| crate::connectors::Declaration::of(c.as_ref()))
                    .collect::<Vec<_>>())
            },
        ),
        op(
            "connectors",
            "get-connector",
            "Show one connector's declaration and the setup steps for this instance",
            "",
            false,
            json!({"connector": "linkedin"}),
            |app: Arc<App>, i: ConnectorId| async move {
                let c =
                    app.registry.get(&i.connector).ok_or_else(|| oauth::unknown_connector(&i.connector))?;
                Ok(ConnectorInfo {
                    descriptor: c.descriptor(),
                    analytics: c.analytics(),
                    redirect_uri: app.redirect_uri(&i.connector),
                    setup_steps: oauth::setup_steps(&app, &i.connector)?,
                    has_app_keys: accounts::app_keys(&app, &i.connector)?.is_some(),
                })
            },
        ),
        // ---- analytics
        op(
            "analytics",
            "analytics-posts",
            "List tracked posts with their latest numbers, filtered by account, group and period",
            "Every post on accounts with analytics, whether or not Sendcast published it. Numbers a platform \
             does not give are absent, not 0. post_id and target_id name the Sendcast post when there is one.",
            false,
            json!({"days": 7, "sort": "views", "limit": 10}),
            |app: Arc<App>, i: AnalyticsPosts| async move {
                let f = crate::analytics::report::Filter {
                    account: i.account,
                    group: i.group,
                    days: i.days,
                    from: i.from,
                    to: i.to,
                };
                crate::analytics::report::list_posts(&app, &f, i.sort, i.limit.clamp(1, 500))
            },
        ),
        op(
            "analytics",
            "analytics-post",
            "Show one tracked post with every snapshot of its numbers, oldest first",
            "",
            false,
            json!({"tracked_post_id": "tp_123"}),
            |app: Arc<App>, i: TrackedPostId| async move {
                crate::analytics::report::get_post(&app, &i.tracked_post_id)
            },
        ),
        op(
            "analytics",
            "analytics-accounts",
            "Show each account's followers, follower change and post totals for a period, with its analytics status",
            "Totals sum the latest numbers of the posts published in the period.",
            false,
            json!({"days": 30}),
            |app: Arc<App>, i: AnalyticsAccounts| async move {
                let f = crate::analytics::report::Filter {
                    account: i.account,
                    group: i.group,
                    days: i.days,
                    from: i.from,
                    to: i.to,
                };
                crate::analytics::report::accounts_report(&app, &f, i.daily)
            },
        ),
        op(
            "analytics",
            "analytics-set",
            "Turn analytics collection on or off for an account",
            "Turning it off stops requests and keeps everything collected. For a platform that charges per \
             read (X), the answer carries the monthly cost estimate.",
            true,
            json!({"account": "acc_123", "enabled": true}),
            |app: Arc<App>, i: AnalyticsSet| async move {
                crate::analytics::report::set(&app, &i.account, i.enabled)
            },
        ),
        op(
            "analytics",
            "analytics-collect",
            "Collect an account's analytics now",
            "Finds new posts and collects the numbers of every post still on its schedule. Refused, with the \
             time it is next allowed, within 15 minutes of the last collection.",
            true,
            json!({"account": "acc_123"}),
            |app: Arc<App>, i: AccountRef| async move {
                crate::analytics::collect::collect_now(&app, &i.account).await
            },
        ),
        op(
            "analytics",
            "analytics-scan",
            "Find every post an account ever published and collect each one's numbers once",
            "Up to 5,000 posts and a year of account numbers; posts newer than 90 days stay on their \
             schedule. Refused for a platform that charges per read (X), and within 15 minutes of the \
             last collection.",
            true,
            json!({"account": "acc_123"}),
            |app: Arc<App>, i: AccountRef| async move {
                crate::analytics::collect::scan_all(&app, &i.account).await
            },
        ),
        op(
            "analytics",
            "analytics-import",
            "Import a platform's analytics export (LinkedIn's creator analytics XLSX) for an account",
            "Up to 10 MB. Reports posts matched to Sendcast posts, added and skipped; the same file twice \
             is reported as already imported and adds nothing.",
            true,
            json!({"account": "acc_123", "path": "/home/me/Content_2027-01-14.xlsx"}),
            |app: Arc<App>, i: AnalyticsImport| async move {
                let path = std::path::PathBuf::from(&i.path);
                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                crate::analytics::import::import_file(&app, &i.account, &path, &name).await
            },
        ),
        // ---- instance
        op(
            "instance",
            "status",
            "Show the instance: version, addresses, counts, storage and the next due time",
            "",
            false,
            json!({}),
            |app: Arc<App>, _: Nothing| async move { status(&app) },
        ),
        op(
            "instance",
            "set-time-zone",
            "Change the time zone the composer shows times in",
            "",
            true,
            json!({"time_zone": "Europe/Kyiv"}),
            |app: Arc<App>, i: TimeZone| async move {
                let tz: chrono_tz::Tz = i.time_zone.parse().map_err(|_| {
                    Error::invalid(vec![
                        Problem::new("bad_time_zone", format!("'{}' is not a time zone", i.time_zone))
                            .at("time_zone")
                            .hint("Use an IANA name such as Europe/Kyiv."),
                    ])
                })?;
                app.set_setting("time_zone", tz.name())?;
                status(&app)
            },
        ),
        op(
            "instance",
            "set-alerts",
            "Send a message to an address when a post fails or an account needs reconnecting",
            "Works with ntfy, Slack and Discord webhooks, or any address that takes JSON. Also warns when a \
             post due within a day cannot go out. An empty url turns alerts off.",
            true,
            json!({"url": "https://ntfy.sh/my-long-random-topic"}),
            |app: Arc<App>, i: crate::core::alerts::SetAlerts| async move { crate::core::alerts::set(&app, &i) },
        ),
        op(
            "instance",
            "test-alert",
            "Send a test message to the alerts address",
            "",
            true,
            json!({}),
            |app: Arc<App>, _: Nothing| async move { crate::core::alerts::test(&app).await },
        ),
        op(
            "instance",
            SET_MCP_SERVER,
            "Turn the MCP server (`/mcp` and `sendcast mcp`) on or off",
            "It is on by default. This command is not offered as an MCP tool, so an agent cannot cut its own connection.",
            true,
            json!({"enabled": false}),
            |app: Arc<App>, i: McpSwitch| async move {
                app.set_mcp_enabled(i.enabled)?;
                status(&app)
            },
        ),
    ]
}

pub fn status(app: &App) -> Result<Status> {
    let targets = app.store.read(|c| {
        let mut st = c.prepare("SELECT state, COUNT(*) FROM targets GROUP BY state")?;
        Ok(st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    })?;
    Ok(Status {
        version: env!("CARGO_PKG_VERSION").into(),
        time_zone: app.time_zone().name().into(),
        listen: app.config.listen.to_string(),
        public_url: app.config.public_url.clone(),
        public_https: app.config.public_https(),
        setup_done: crate::core::auth::setup_done(app)?,
        targets,
        accounts: accounts::list(app)?.len(),
        media_used_bytes: app.media.used(&app.store)?,
        media_limit_bytes: app.config.storage_limit,
        next_due: crate::scheduler::next_wake(app)?.map(to_rfc3339),
        alerts: crate::core::alerts::view(app)?,
        security_doc: format!("{}{SECURITY_PATH}", app.config.public_url),
        mcp_enabled: app.mcp_enabled(),
        mcp_url: format!("{}/mcp", app.config.public_url),
    })
}
