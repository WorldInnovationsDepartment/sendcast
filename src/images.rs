//! Image generation (`docs/images.md`): four providers set up once per instance, one generation
//! at a time as an in-memory job, and the result stored as ordinary media.
//!
//! Key providers (`openai`, `google`) call an HTTP API with a key sealed by the vault. Command
//! providers (`codex`, `agy`) run that CLI on this machine, with its own sign-in, in a fresh empty
//! folder, and take the image file it leaves there. Only the prompt and the shape leave the
//! instance.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use base64::Engine;
use bytes::Bytes;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::app::App;
use crate::core::time::to_rfc3339;
use crate::error::{Error, ErrorKind, Problem, Result};
use crate::media::MediaRecord;

/// The `settings` key of the default provider.
pub const DEFAULT_SETTING: &str = "image_provider";
pub const DEFAULT_OPENAI_MODEL: &str = "gpt-image-1";
pub const DEFAULT_GOOGLE_MODEL: &str = "gemini-2.5-flash-image";
/// Longest prompt accepted, in characters.
pub const MAX_PROMPT: usize = 4000;
/// How long a finished job can still be asked for.
const KEEP_FINISHED: Duration = Duration::from_secs(3600);

// ---------------------------------------------------------------------------------------------
// Providers

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Openai,
    Google,
    Codex,
    Agy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    /// An API key entered in Sendcast.
    Key,
    /// A CLI on the instance's machine, with its own sign-in.
    Command,
}

impl Provider {
    pub const ALL: [Provider; 4] = [Provider::Openai, Provider::Google, Provider::Codex, Provider::Agy];

    pub fn id(self) -> &'static str {
        match self {
            Provider::Openai => "openai",
            Provider::Google => "google",
            Provider::Codex => "codex",
            Provider::Agy => "agy",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Provider::Openai => "OpenAI",
            Provider::Google => "Google",
            Provider::Codex => "codex",
            Provider::Agy => "agy",
        }
    }
    pub fn kind(self) -> ProviderKind {
        match self {
            Provider::Openai | Provider::Google => ProviderKind::Key,
            Provider::Codex | Provider::Agy => ProviderKind::Command,
        }
    }
    pub fn parse(s: &str) -> Option<Provider> {
        Provider::ALL.into_iter().find(|p| p.id() == s.trim().to_lowercase())
    }
    /// How long a generation usually takes, for people waiting on it.
    pub fn typical(self) -> &'static str {
        match self {
            Provider::Openai => "usually takes 20 to 60 seconds",
            Provider::Google => "usually takes 10 to 30 seconds",
            Provider::Codex | Provider::Agy => "usually takes 1 to 2 minutes",
        }
    }
    /// The program name looked for on this machine.
    fn program(self) -> &'static str {
        self.id()
    }
}

fn unknown_provider(s: &str) -> Error {
    Error::invalid(vec![
        Problem::new("unknown_image_provider", format!("There is no image provider '{s}'"))
            .at("provider")
            .hint("Use openai, google, codex or agy (see `sendcast list-image-providers`)."),
    ])
}

/// One provider as listed: never its key.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct ProviderInfo {
    pub provider: Provider,
    pub name: String,
    pub kind: ProviderKind,
    /// Whether it can generate now: a key is saved, or the command was found.
    pub ready: bool,
    /// Whether generations that name no provider use it.
    pub default: bool,
    /// The last four characters of the saved key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_hint: Option<String>,
    /// The command that will run (found or given).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Whether `command` was given rather than found.
    pub command_given: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// How long a generation usually takes.
    pub typical: String,
    /// Why it is not ready, when it is not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// codex only: the skills installed for it, to name in `generate-image --skill`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<Skill>,
}

/// A codex skill found on this machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct Skill {
    pub name: String,
    /// The start of the skill's own description.
    pub description: String,
}

/// The folders codex skills are looked for in: `$CODEX_HOME/skills` (or `~/.codex/skills`) with its
/// built-in `.system` skills, and `~/.agents/skills`.
pub fn default_skill_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let codex =
        std::env::var_os("CODEX_HOME").map(PathBuf::from).or_else(|| home.as_ref().map(|h| h.join(".codex")));
    let mut dirs = vec![];
    if let Some(c) = codex {
        dirs.push(c.join("skills"));
        dirs.push(c.join("skills/.system"));
    }
    if let Some(h) = home {
        dirs.push(h.join(".agents/skills"));
    }
    dirs
}

/// A skill name as codex mentions it: letters, digits, `-`, `_` and `:`.
fn valid_skill_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 64
        && n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':'))
}

/// Read `name` and `description` from a SKILL.md front matter.
fn read_skill(path: &Path) -> Option<Skill> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut lines = text.lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    let (mut name, mut description) = (None, String::new());
    for l in lines {
        if l.trim() == "---" {
            break;
        }
        let unquote = |v: &str| v.trim().trim_matches('"').trim_matches('\'').to_string();
        if let Some(v) = l.strip_prefix("name:") {
            name = Some(unquote(v));
        } else if let Some(v) = l.strip_prefix("description:") {
            description = unquote(v);
        }
    }
    let name = name.filter(|n| valid_skill_name(n))?;
    let mut d: String = description.chars().take(160).collect();
    if description.chars().count() > 160 {
        d.push('…');
    }
    Some(Skill { name, description: d })
}

struct Row {
    secret: Option<Vec<u8>>,
    key_hint: Option<String>,
    command: Option<String>,
    model: Option<String>,
}

fn rows(app: &App) -> Result<HashMap<String, Row>> {
    app.store.read(|c| {
        let mut st = c.prepare("SELECT provider, secret, key_hint, command, model FROM image_providers")?;
        let out = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    Row { secret: r.get(1)?, key_hint: r.get(2)?, command: r.get(3)?, model: r.get(4)? },
                ))
            })?
            .collect::<rusqlite::Result<HashMap<_, _>>>()?;
        Ok(out)
    })
}

fn is_executable(p: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(p) else { return false };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    true
}

/// The folders a command is looked for in: the search path, then the usual user install folders
/// (a system service often runs with a short search path).
pub fn default_search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> =
        std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        dirs.push(home.join(".local/bin"));
        dirs.push(home.join(".npm-global/bin"));
        dirs.push(home.join(".cargo/bin"));
    }
    dirs.push("/opt/homebrew/bin".into());
    dirs.push("/usr/local/bin".into());
    dirs
}

fn info(app: &App, p: Provider, row: Option<&Row>, default: Option<Provider>) -> ProviderInfo {
    let mut out = ProviderInfo {
        provider: p,
        name: p.name().into(),
        kind: p.kind(),
        ready: false,
        default: false,
        key_hint: None,
        command: None,
        command_given: false,
        model: row.and_then(|r| r.model.clone()),
        typical: p.typical().into(),
        note: None,
        skills: vec![],
    };
    match p.kind() {
        ProviderKind::Key => {
            out.ready = row.is_some_and(|r| r.secret.is_some());
            out.key_hint = row.and_then(|r| r.key_hint.clone()).filter(|_| out.ready);
            if !out.ready {
                out.note = Some("No key saved".into());
            }
        }
        ProviderKind::Command => {
            let given = row.and_then(|r| r.command.clone());
            out.command_given = given.is_some();
            match given {
                Some(path) => {
                    out.ready = is_executable(Path::new(&path));
                    if !out.ready {
                        out.note = Some(format!("{path} is not an executable file"));
                    }
                    out.command = Some(path);
                }
                None => match app.images.find_command(p.program()) {
                    Some(found) => {
                        out.ready = true;
                        out.command = Some(found.display().to_string());
                    }
                    None => out.note = Some(format!("`{}` was not found on this machine", p.program())),
                },
            }
        }
    }
    if p == Provider::Codex && out.ready {
        out.skills = app.images.skills();
    }
    out.default = out.ready && default == Some(p);
    out
}

/// Every provider with its state.
pub fn list(app: &App) -> Result<Vec<ProviderInfo>> {
    let rows = rows(app)?;
    let mut all: Vec<ProviderInfo> =
        Provider::ALL.iter().map(|p| info(app, *p, rows.get(p.id()), None)).collect();
    let default = resolve_default(app, &all)?;
    for i in &mut all {
        i.default = default == Some(i.provider);
    }
    Ok(all)
}

/// The chosen default when it is ready, else the first ready provider (keys before commands).
fn resolve_default(app: &App, all: &[ProviderInfo]) -> Result<Option<Provider>> {
    let chosen = app.setting(DEFAULT_SETTING)?.and_then(|s| Provider::parse(&s));
    if let Some(c) = chosen
        && all.iter().any(|i| i.provider == c && i.ready)
    {
        return Ok(Some(c));
    }
    Ok(all.iter().find(|i| i.ready).map(|i| i.provider))
}

/// Set up a provider: a key, a command path, a model, or make it the default.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetProvider {
    /// openai, google, codex or agy.
    pub provider: String,
    /// The API key (openai and google). Stored encrypted; never shown again.
    #[serde(default)]
    pub api_key: Option<String>,
    /// Path of the CLI (codex and agy) when it is not found by itself; empty to look for it again.
    #[serde(default)]
    pub command: Option<String>,
    /// Model to use instead of the provider's default; empty for the default.
    #[serde(default)]
    pub model: Option<String>,
    /// true to use this provider when a generation names none. It must be ready.
    #[serde(default)]
    pub default: Option<bool>,
}

pub fn set(app: &App, i: &SetProvider) -> Result<Vec<ProviderInfo>> {
    let p = Provider::parse(&i.provider).ok_or_else(|| unknown_provider(&i.provider))?;
    let mut problems = vec![];
    let key = match (&i.api_key, p.kind()) {
        (Some(_), ProviderKind::Command) => {
            problems.push(
                Problem::new("bad_input", format!("{} uses its own sign-in and takes no key", p.name()))
                    .at("api_key")
                    .hint(format!("Sign in with `{} login` on the instance's machine.", p.program())),
            );
            None
        }
        (Some(k), ProviderKind::Key) if k.trim().is_empty() => {
            problems.push(Problem::new("missing_input", "The key is empty").at("api_key"));
            None
        }
        (Some(k), ProviderKind::Key) => Some(k.trim().to_string()),
        (None, _) => None,
    };
    let command = match (&i.command, p.kind()) {
        (Some(_), ProviderKind::Key) => {
            problems.push(
                Problem::new(
                    "bad_input",
                    format!("{} is called over the web and takes no command", p.name()),
                )
                .at("command"),
            );
            None
        }
        (Some(c), ProviderKind::Command) if c.trim().is_empty() => Some(None),
        (Some(c), ProviderKind::Command) => {
            let c = c.trim();
            if !Path::new(c).is_absolute() {
                problems.push(
                    Problem::new("bad_input", format!("'{c}' is not a full path"))
                        .at("command")
                        .hint(format!("Give the full path, for example /usr/local/bin/{}.", p.program())),
                );
            } else if Path::new(c).file_name().and_then(|n| n.to_str()) != Some(p.program()) {
                // Only that CLI may run: an API token must not be able to start any program.
                problems.push(
                    Problem::new("bad_input", format!("The file must be named `{}`", p.program()))
                        .at("command")
                        .hint(format!("Give the path of the `{}` program itself.", p.program())),
                );
            } else if !Path::new(c).exists() {
                problems.push(
                    Problem::new(
                        "command_not_found",
                        format!("{c} does not exist on the instance's machine"),
                    )
                    .at("command"),
                );
            } else if !is_executable(Path::new(c)) {
                problems
                    .push(Problem::new("command_not_found", format!("{c} is not executable")).at("command"));
            }
            Some(Some(c.to_string()))
        }
        (None, _) => None,
    };
    if !problems.is_empty() {
        return Err(Error::invalid(problems));
    }
    let model = i.model.as_ref().map(|m| Some(m.trim().to_string()).filter(|m| !m.is_empty()));
    let sealed = match &key {
        Some(k) => Some(app.vault.seal(k.as_bytes())?),
        None => None,
    };
    let hint = key
        .as_ref()
        .map(|k| k.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect::<String>());
    let now = app.now();
    if key.is_some() || command.is_some() || model.is_some() {
        // Setting up another provider never moves the default by itself: keep the one in use.
        if app.setting(DEFAULT_SETTING)?.is_none()
            && let Some(current) = list(app)?.into_iter().find(|x| x.default)
        {
            app.set_setting(DEFAULT_SETTING, current.provider.id())?;
        }
        app.store.write(|tx| {
            tx.execute(
                "INSERT INTO image_providers (provider, updated_at) VALUES (?1, ?2)
                 ON CONFLICT(provider) DO UPDATE SET updated_at = excluded.updated_at",
                params![p.id(), now],
            )?;
            if let Some(s) = &sealed {
                tx.execute(
                    "UPDATE image_providers SET secret = ?2, key_hint = ?3 WHERE provider = ?1",
                    params![p.id(), s, hint],
                )?;
            }
            if let Some(c) = &command {
                tx.execute(
                    "UPDATE image_providers SET command = ?2 WHERE provider = ?1",
                    params![p.id(), c],
                )?;
            }
            if let Some(m) = &model {
                tx.execute("UPDATE image_providers SET model = ?2 WHERE provider = ?1", params![p.id(), m])?;
            }
            Ok(())
        })?;
    }
    if i.default == Some(true) {
        let all = list(app)?;
        let me = all.iter().find(|x| x.provider == p).expect("every provider is listed");
        if !me.ready {
            return Err(Error::invalid(vec![
                Problem::new(
                    "provider_not_ready",
                    format!("{} is not ready: {}", p.name(), me.note.clone().unwrap_or_default()),
                )
                .at("default")
                .hint(match p.kind() {
                    ProviderKind::Key => "Save its key first.".to_string(),
                    ProviderKind::Command => {
                        format!("Install `{}` or give its path as `command`.", p.program())
                    }
                }),
            ]));
        }
        app.set_setting(DEFAULT_SETTING, p.id())?;
    }
    list(app)
}

/// Remove a provider's key, path and model. Its default choice goes too.
pub fn remove(app: &App, provider: &str) -> Result<Vec<ProviderInfo>> {
    let p = Provider::parse(provider).ok_or_else(|| unknown_provider(provider))?;
    app.store.write(|tx| {
        tx.execute("DELETE FROM image_providers WHERE provider = ?1", [p.id()])?;
        tx.execute("DELETE FROM settings WHERE key = ?1 AND value = ?2", [DEFAULT_SETTING, p.id()])?;
        Ok(())
    })?;
    list(app)
}

fn key_of(app: &App, p: Provider) -> Result<Option<String>> {
    let sealed: Option<Option<Vec<u8>>> = app.store.read(|c| {
        Ok(c.query_row("SELECT secret FROM image_providers WHERE provider = ?1", [p.id()], |r| r.get(0))
            .optional()?)
    })?;
    match sealed.flatten() {
        Some(s) => {
            Ok(Some(String::from_utf8(app.vault.open(&s)?).map_err(|e| Error::internal(e.to_string()))?))
        }
        None => Ok(None),
    }
}

// ---------------------------------------------------------------------------------------------
// Generation

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    #[default]
    Wide,
    Square,
    Tall,
}

impl Shape {
    fn openai_size(self) -> &'static str {
        match self {
            Shape::Wide => "1536x1024",
            Shape::Square => "1024x1024",
            Shape::Tall => "1024x1536",
        }
    }
    fn aspect(self) -> &'static str {
        match self {
            Shape::Wide => "16:9",
            Shape::Square => "1:1",
            Shape::Tall => "9:16",
        }
    }
    fn words(self) -> &'static str {
        match self {
            Shape::Wide => "a wide landscape image (16:9 or 3:2)",
            Shape::Square => "a square image (1:1)",
            Shape::Tall => "a tall portrait image (9:16 or 2:3)",
        }
    }
}

/// Generate an image from a prompt.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Generate {
    /// What the image shows. Only this and the shape are sent to the provider.
    pub prompt: String,
    /// wide (landscape, the default, for covers), square or tall (portrait).
    #[serde(default)]
    pub shape: Option<Shape>,
    /// openai, google, codex or agy; the default provider when left out.
    #[serde(default)]
    pub provider: Option<String>,
    /// Alternative text for the stored image.
    #[serde(default)]
    pub alt: Option<String>,
    /// Wait for the image (default true); false returns the running job at once, to ask for with `get-image-job`.
    #[serde(default)]
    pub wait: Option<bool>,
    /// codex only: a skill of codex to use, by name (see `list-image-providers`), such as imagegen.
    #[serde(default)]
    pub skill: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Running,
    Done,
    Failed,
}

/// A generation: running, done with its stored image, or failed with its problems.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct Job {
    pub id: String,
    pub state: JobState,
    pub provider: Provider,
    pub provider_name: String,
    pub shape: Shape,
    pub prompt: String,
    /// The codex skill it uses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    pub started_at: String,
    /// Seconds since it started, or how long it took.
    pub elapsed_secs: u64,
    /// How long the provider usually takes.
    pub typical: String,
    /// The stored image, when done. Use its id in a post's media.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media: Option<MediaRecord>,
    /// Why it failed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<Problem>,
}

struct JobEntry {
    job: Job,
    started: Instant,
    finished: Option<Instant>,
    done: Arc<tokio::sync::Notify>,
}

/// The image generation state of one instance: where commands are looked for, the jobs, the
/// one-at-a-time permit and the time limits.
pub struct Images {
    search_dirs: RwLock<Vec<PathBuf>>,
    skill_dirs: RwLock<Vec<PathBuf>>,
    jobs: Mutex<HashMap<String, JobEntry>>,
    permit: Arc<tokio::sync::Semaphore>,
    /// Time limits for key and command providers.
    limits: RwLock<(Duration, Duration)>,
}

impl Default for Images {
    fn default() -> Self {
        Images {
            search_dirs: RwLock::new(default_search_dirs()),
            skill_dirs: RwLock::new(default_skill_dirs()),
            jobs: Mutex::new(HashMap::new()),
            permit: Arc::new(tokio::sync::Semaphore::new(1)),
            limits: RwLock::new((Duration::from_secs(120), Duration::from_secs(300))),
        }
    }
}

impl Images {
    /// Look for commands only in these folders (tests and the test instance).
    pub fn set_search_dirs(&self, dirs: Vec<PathBuf>) {
        *self.search_dirs.write().unwrap_or_else(|e| e.into_inner()) = dirs;
    }
    /// Look for codex skills only in these folders (tests and the test instance).
    pub fn set_skill_dirs(&self, dirs: Vec<PathBuf>) {
        *self.skill_dirs.write().unwrap_or_else(|e| e.into_inner()) = dirs;
    }
    /// The codex skills on this machine, by name; the first folder wins a name found twice.
    pub fn skills(&self) -> Vec<Skill> {
        let dirs = self.skill_dirs.read().unwrap_or_else(|e| e.into_inner()).clone();
        let mut out: Vec<Skill> = vec![];
        for d in dirs {
            let Ok(entries) = std::fs::read_dir(&d) else { continue };
            for e in entries.flatten() {
                if let Some(s) = read_skill(&e.path().join("SKILL.md"))
                    && !out.iter().any(|x| x.name == s.name)
                {
                    out.push(s);
                }
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }
    /// Change the time limits (tests).
    pub fn set_limits(&self, key: Duration, command: Duration) {
        *self.limits.write().unwrap_or_else(|e| e.into_inner()) = (key, command);
    }
    fn limit(&self, p: Provider) -> Duration {
        let l = *self.limits.read().unwrap_or_else(|e| e.into_inner());
        match p.kind() {
            ProviderKind::Key => l.0,
            ProviderKind::Command => l.1,
        }
    }
    pub fn find_command(&self, program: &str) -> Option<PathBuf> {
        let dirs = self.search_dirs.read().unwrap_or_else(|e| e.into_inner());
        dirs.iter().map(|d| d.join(program)).find(|p| is_executable(p))
    }

    fn snapshot(e: &JobEntry) -> Job {
        let mut j = e.job.clone();
        j.elapsed_secs = e.finished.unwrap_or_else(Instant::now).duration_since(e.started).as_secs();
        j
    }

    fn prune(jobs: &mut HashMap<String, JobEntry>) {
        jobs.retain(|_, e| e.finished.is_none_or(|f| f.elapsed() < KEEP_FINISHED));
    }

    pub fn get(&self, id: &str) -> Result<Job> {
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        Self::prune(&mut jobs);
        jobs.get(id).map(Self::snapshot).ok_or_else(|| {
            Error::not_found("unknown_image_job", format!("There is no image job '{id}'")).with_hint(
                "Jobs are kept for an hour after they end and are lost when the instance restarts. Generate again.",
            )
        })
    }

    fn running(&self) -> Option<String> {
        let jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        jobs.values().find(|e| e.job.state == JobState::Running).map(|e| e.job.id.clone())
    }

    fn finish(&self, id: &str, outcome: Result<MediaRecord>) {
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = jobs.get_mut(id) {
            e.finished = Some(Instant::now());
            match outcome {
                Ok(m) => {
                    e.job.state = JobState::Done;
                    e.job.media = Some(m);
                }
                Err(err) => {
                    e.job.state = JobState::Failed;
                    e.job.errors = err.errors;
                }
            }
            e.done.notify_waiters();
        }
    }
}

/// Start a generation; with `wait` (the default) return once it ended.
pub async fn generate(app: Arc<App>, i: Generate) -> Result<Job> {
    let prompt = i.prompt.trim().to_string();
    if prompt.is_empty() {
        return Err(Error::invalid(vec![
            Problem::new("missing_input", "The prompt is empty")
                .at("prompt")
                .hint("Describe the image to make."),
        ]));
    }
    if prompt.chars().count() > MAX_PROMPT {
        return Err(Error::invalid(vec![
            Problem::new("prompt_too_long", format!("The prompt is longer than {MAX_PROMPT} characters"))
                .at("prompt"),
        ]));
    }
    let all = list(&app)?;
    let provider = match i.provider.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(s) => {
            let p = Provider::parse(s).ok_or_else(|| unknown_provider(s))?;
            let me = all.iter().find(|x| x.provider == p).expect("listed");
            if !me.ready {
                return Err(Error::invalid(vec![
                    Problem::new("provider_not_ready", format!("{} is not ready: {}", p.name(), me.note.clone().unwrap_or_default()))
                        .at("provider")
                        .hint("Set it up in Settings > Image generation, or with `sendcast set-image-provider`."),
                ]));
            }
            p
        }
        None => all.iter().find(|x| x.default).map(|x| x.provider).ok_or_else(|| {
            Error::invalid(vec![
                Problem::new("no_image_provider", "No image provider is set up")
                    .hint("Enter an OpenAI or Google key, or install codex or agy, in Settings > Image generation or with `sendcast set-image-provider`."),
            ])
        })?,
    };
    let skill = match i.skill.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        None => None,
        Some(name) => {
            let name = name.trim_start_matches('$');
            if provider != Provider::Codex {
                return Err(Error::invalid(vec![
                    Problem::new("bad_input", format!("{} does not use skills", provider.name()))
                        .at("skill")
                        .hint("Skills are for codex: name codex as the provider, or leave the skill out."),
                ]));
            }
            let known = all.iter().find(|x| x.provider == Provider::Codex).map(|x| &x.skills);
            if !known.is_some_and(|k| k.iter().any(|s| s.name == name)) {
                return Err(Error::invalid(vec![
                    Problem::new(
                        "unknown_skill",
                        format!("codex has no skill named '{name}' on this machine"),
                    )
                    .at("skill")
                    .hint("See the skills of codex with `sendcast list-image-providers`."),
                ]));
            }
            Some(name.to_string())
        }
    };
    let Ok(permit) = app.images.permit.clone().try_acquire_owned() else {
        let running = app.images.running().unwrap_or_default();
        return Err(Error::new(
            ErrorKind::Conflict,
            Problem::new("image_busy", format!("Another image is being generated ({running})")).hint(
                format!("Wait for it with `sendcast get-image-job --job-id {running}`, then try again."),
            ),
        ));
    };
    let shape = i.shape.unwrap_or_default();
    let id = crate::new_id("img");
    let done = Arc::new(tokio::sync::Notify::new());
    {
        let mut jobs = app.images.jobs.lock().unwrap_or_else(|e| e.into_inner());
        Images::prune(&mut jobs);
        jobs.insert(
            id.clone(),
            JobEntry {
                job: Job {
                    id: id.clone(),
                    state: JobState::Running,
                    provider,
                    provider_name: provider.name().into(),
                    shape,
                    prompt: prompt.clone(),
                    skill: skill.clone(),
                    started_at: to_rfc3339(app.now()),
                    elapsed_secs: 0,
                    typical: provider.typical().into(),
                    media: None,
                    errors: vec![],
                },
                started: Instant::now(),
                finished: None,
                done: done.clone(),
            },
        );
    }
    let notified = done.notified();
    let task_app = app.clone();
    let task_id = id.clone();
    let alt = i.alt.clone().map(|a| a.trim().to_string()).filter(|a| !a.is_empty());
    tokio::spawn(async move {
        let outcome = run(&task_app, provider, &prompt, shape, alt.as_deref(), skill.as_deref()).await;
        if let Err(e) = &outcome {
            tracing::warn!(job = %task_id, provider = provider.id(), "image generation failed: {}", e);
        }
        task_app.images.finish(&task_id, outcome);
        drop(permit);
    });
    if i.wait.unwrap_or(true) {
        notified.await;
    }
    app.images.get(&id)
}

async fn run(
    app: &App,
    p: Provider,
    prompt: &str,
    shape: Shape,
    alt: Option<&str>,
    skill: Option<&str>,
) -> Result<MediaRecord> {
    let limit = app.images.limit(p);
    let name = file_name(prompt);
    let rec = match p.kind() {
        ProviderKind::Key => {
            let key = key_of(app, p)?.ok_or_else(|| {
                Error::invalid(vec![Problem::new("provider_not_ready", format!("{} has no key", p.name()))])
            })?;
            let model = model_of(app, p)?;
            let call = async {
                match p {
                    Provider::Openai => openai(app, &key, &model, prompt, shape).await,
                    _ => google(app, &key, &model, prompt, shape).await,
                }
            };
            let bytes = match tokio::time::timeout(limit, call).await {
                Ok(r) => r.map_err(|e| scrub(e, &key))?,
                Err(_) => return Err(timeout_error(p, limit)),
            };
            let len = bytes.len() as u64;
            let body = futures_util::stream::iter([Ok::<Bytes, std::convert::Infallible>(bytes)]);
            app.media.ingest(&app.store, &name, Some(len), body).await?
        }
        ProviderKind::Command => {
            let cmd = list(app)?
                .into_iter()
                .find(|x| x.provider == p)
                .and_then(|x| x.command.filter(|_| x.ready))
                .ok_or_else(|| {
                    Error::invalid(vec![Problem::new(
                        "provider_not_ready",
                        format!("`{}` was not found", p.program()),
                    )])
                })?;
            let model = app.store.read(|c| {
                Ok(c.query_row("SELECT model FROM image_providers WHERE provider = ?1", [p.id()], |r| {
                    r.get::<_, Option<String>>(0)
                })
                .optional()?
                .flatten())
            })?;
            let work = app.config.data_dir.join("tmp").join(crate::new_id("imagegen"));
            tokio::fs::create_dir_all(&work).await?;
            let out = async {
                let file = run_command(
                    p,
                    Path::new(&cmd),
                    model.as_deref(),
                    &command_prompt(prompt, shape, skill),
                    &work,
                    limit,
                )
                .await?;
                let reader = crate::media::ChunkReader::open(&file, 1024 * 1024)
                    .await
                    .map_err(|e| Error::internal(format!("Cannot read the image {} made: {e}", p.name())))?;
                let len = reader.size;
                app.media.ingest(&app.store, &name, Some(len), Box::pin(reader.into_stream())).await
            }
            .await;
            let _ = tokio::fs::remove_dir_all(&work).await;
            out?
        }
    };
    match alt {
        Some(a) => app.media.set_alt(&app.store, &rec.id, Some(a)),
        None => Ok(rec),
    }
}

fn model_of(app: &App, p: Provider) -> Result<String> {
    let m: Option<String> = app.store.read(|c| {
        Ok(c.query_row("SELECT model FROM image_providers WHERE provider = ?1", [p.id()], |r| {
            r.get::<_, Option<String>>(0)
        })
        .optional()?
        .flatten())
    })?;
    Ok(m.unwrap_or_else(|| match p {
        Provider::Google => DEFAULT_GOOGLE_MODEL.into(),
        _ => DEFAULT_OPENAI_MODEL.into(),
    }))
}

/// A file name from the prompt's first words: `paper-planes-over-a-teal.png`.
pub fn file_name(prompt: &str) -> String {
    let words: Vec<String> = prompt
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(5)
        .map(|w| w.to_lowercase())
        .collect();
    let base = if words.is_empty() { "generated-image".to_string() } else { words.join("-") };
    format!("{base}.png")
}

fn timeout_error(p: Provider, limit: Duration) -> Error {
    Error::new(
        ErrorKind::Internal,
        Problem::new(
            "image_timeout",
            format!("{} gave no image within {} seconds", p.name(), limit.as_secs()),
        )
        .hint("Try again, or choose another provider."),
    )
}

/// Remove the key from every message, whatever the provider echoed.
fn scrub(mut e: Error, key: &str) -> Error {
    if key.len() >= 8 {
        for p in &mut e.errors {
            p.message = p.message.replace(key, "…");
        }
    }
    e
}

fn api_error(p: Provider, status: u16, body: &Value) -> Error {
    let msg = body
        .pointer("/error/message")
        .and_then(Value::as_str)
        .or_else(|| body.get("message").and_then(Value::as_str))
        .unwrap_or("")
        .chars()
        .take(400)
        .collect::<String>();
    let said = if msg.is_empty() { String::new() } else { format!(": {msg}") };
    let lower = msg.to_lowercase();
    let problem = match status {
        401 | 403 => Problem::new("image_key_refused", format!("{} refused the key{said}", p.name()))
            .hint(format!("Replace the {} key in Settings > Image generation, or with `sendcast set-image-provider --provider {} --api-key …`.", p.name(), p.id())),
        429 => Problem::new("image_rate_limited", format!("{} says the rate limit or quota is reached{said}", p.name()))
            .hint("Wait a little, check the account's billing, or choose another provider."),
        400 if ["safety", "policy", "moderation", "blocked"].iter().any(|w| lower.contains(w)) => {
            Problem::new("image_prompt_refused", format!("{} refused the prompt{said}", p.name()))
                .hint("Change the prompt and try again.")
        }
        _ => Problem::new("image_failed", format!("{} answered {status}{said}", p.name()))
            .hint("Try again; if it keeps failing, choose another provider."),
    };
    Error::new(ErrorKind::Internal, problem)
}

fn unreachable_error(p: Provider, e: reqwest::Error) -> Error {
    Error::new(
        ErrorKind::Internal,
        Problem::new("image_failed", format!("Cannot reach {}: {}", p.name(), e.without_url()))
            .hint("Check the instance's network connection."),
    )
}

async fn openai(app: &App, key: &str, model: &str, prompt: &str, shape: Shape) -> Result<Bytes> {
    let p = Provider::Openai;
    let resp = app
        .http
        .post(format!("{}/v1/images/generations", app.config.openai_url))
        .bearer_auth(key)
        .json(&json!({"model": model, "prompt": prompt, "size": shape.openai_size(), "n": 1}))
        .send()
        .await
        .map_err(|e| unreachable_error(p, e))?;
    let status = resp.status().as_u16();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        return Err(api_error(p, status, &body));
    }
    if let Some(b64) = body.pointer("/data/0/b64_json").and_then(Value::as_str) {
        return decode(p, b64);
    }
    if let Some(url) = body.pointer("/data/0/url").and_then(Value::as_str) {
        let r = app.http.get(url).send().await.map_err(|e| unreachable_error(p, e))?;
        return r.bytes().await.map_err(|e| unreachable_error(p, e));
    }
    Err(no_image_answer(p, &body))
}

async fn google(app: &App, key: &str, model: &str, prompt: &str, shape: Shape) -> Result<Bytes> {
    let p = Provider::Google;
    let resp = app
        .http
        .post(format!("{}/v1beta/models/{model}:generateContent", app.config.google_ai_url))
        .header("x-goog-api-key", key)
        .json(&json!({
            "contents": [{"parts": [{"text": prompt}]}],
            "generationConfig": {"responseModalities": ["IMAGE"], "imageConfig": {"aspectRatio": shape.aspect()}}
        }))
        .send()
        .await
        .map_err(|e| unreachable_error(p, e))?;
    let status = resp.status().as_u16();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        return Err(api_error(p, status, &body));
    }
    if let Some(reason) = body.pointer("/promptFeedback/blockReason").and_then(Value::as_str) {
        return Err(Error::new(
            ErrorKind::Internal,
            Problem::new("image_prompt_refused", format!("Google refused the prompt ({reason})"))
                .hint("Change the prompt and try again."),
        ));
    }
    let parts =
        body.pointer("/candidates/0/content/parts").and_then(Value::as_array).cloned().unwrap_or_default();
    for part in &parts {
        if let Some(data) = part
            .get("inlineData")
            .or_else(|| part.get("inline_data"))
            .and_then(|d| d.get("data"))
            .and_then(Value::as_str)
        {
            return decode(p, data);
        }
    }
    Err(no_image_answer(p, &body))
}

fn no_image_answer(p: Provider, body: &Value) -> Error {
    let text: String = body
        .pointer("/candidates/0/content/parts")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| x.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
        .chars()
        .take(400)
        .collect();
    let said = if text.is_empty() { String::new() } else { format!(": {text}") };
    Error::new(
        ErrorKind::Internal,
        Problem::new("no_image", format!("{} answered without an image{said}", p.name()))
            .hint("Change the prompt and try again."),
    )
}

fn decode(p: Provider, b64: &str) -> Result<Bytes> {
    base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .map(Bytes::from)
        .map_err(|_| Error::internal(format!("{} sent an image that cannot be decoded", p.name())))
}

// ---------------------------------------------------------------------------------------------
// Command providers

/// What the CLI is asked to do. The prompt goes in as one argument, never through a shell.
fn command_prompt(prompt: &str, shape: Shape, skill: Option<&str>) -> String {
    let with = match skill {
        Some(s) => format!("Use the ${s} skill to generate one image"),
        None => "Generate one image with your image generation tool".into(),
    };
    format!(
        "{with}: {}. The image: {prompt}\n\n\
         Save the image file in the current folder as image.png. Do not create or change any other file. \
         Reply with only the file name.",
        shape.words()
    )
}

/// The arguments of the CLI; `text` is the whole request, from `command_prompt`.
fn command_args(p: Provider, model: Option<&str>, text: &str, work: &Path, limit: Duration) -> Vec<String> {
    let text = text.to_string();
    let mut a: Vec<String> = vec![];
    match p {
        Provider::Codex => {
            a.extend(
                ["exec", "--skip-git-repo-check", "--sandbox", "workspace-write", "-C"].map(String::from),
            );
            a.push(work.display().to_string());
            if let Some(m) = model {
                a.extend(["-m".into(), m.into()]);
            }
            a.push(text);
        }
        _ => {
            a.extend(["--mode", "accept-edits", "--sandbox", "--print-timeout"].map(String::from));
            a.push(format!("{}s", limit.as_secs()));
            if let Some(m) = model {
                a.extend(["--model".into(), m.into()]);
            }
            // The prompt directly after -p: agy reads the next argument as the prompt.
            a.push("-p".into());
            a.push(text);
        }
    }
    a
}

async fn run_command(
    p: Provider,
    cmd: &Path,
    model: Option<&str>,
    text: &str,
    work: &Path,
    limit: Duration,
) -> Result<PathBuf> {
    let mut c = tokio::process::Command::new(cmd);
    c.args(command_args(p, model, text, work, limit))
        .current_dir(work)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    c.process_group(0);
    let child = c.spawn().map_err(|e| {
        Error::new(
            ErrorKind::Internal,
            Problem::new("image_failed", format!("Cannot start {}: {e}", cmd.display()))
                .hint(format!("Check that `{}` runs for the user that runs Sendcast.", p.program())),
        )
    })?;
    let pid = child.id();
    let output = match tokio::time::timeout(limit, child.wait_with_output()).await {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => return Err(Error::internal(format!("{} stopped unexpectedly: {e}", p.name()))),
        Err(_) => {
            // The child was dropped (and killed); stop what it started too.
            #[cfg(unix)]
            if let Some(pid) = pid {
                let _ = std::process::Command::new("kill").args(["-KILL", &format!("-{pid}")]).status();
            }
            return Err(timeout_error(p, limit));
        }
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if let Some(f) = newest_image(work, 2) {
        return Ok(f);
    }
    if p == Provider::Codex
        && let Some(f) = codex_session_image(&format!("{stdout}\n{stderr}"))
    {
        return Ok(f);
    }
    Err(command_failed(p, &stdout, &stderr))
}

fn is_image_name(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp"))
}

/// The newest image file in `dir`, looking `depth` folders down.
fn newest_image(dir: &Path, depth: usize) -> Option<PathBuf> {
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    let mut stack = vec![(dir.to_path_buf(), 0)];
    while let Some((d, level)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            let path = e.path();
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                if level < depth {
                    stack.push((path, level + 1));
                }
            } else if meta.is_file() && meta.len() > 0 && is_image_name(&path) {
                let t = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
                if best.as_ref().is_none_or(|(bt, _)| t > *bt) {
                    best = Some((t, path));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

/// Codex keeps each generated image under `$CODEX_HOME/generated_images/<session id>/`.
fn codex_session_image(output: &str) -> Option<PathBuf> {
    let session =
        output.lines().find_map(|l| l.trim().strip_prefix("session id:").map(|s| s.trim().to_string()))?;
    if session.is_empty() || session.contains('/') || session.contains("..") {
        return None;
    }
    let home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".codex")))?;
    newest_image(&home.join("generated_images").join(session), 0)
}

/// The last non-empty lines a command printed: its answer, else its log.
fn tail(stdout: &str, stderr: &str, n: usize) -> String {
    let pick = |s: &str| -> Vec<String> {
        let lines: Vec<String> =
            s.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
        lines[lines.len().saturating_sub(n)..].to_vec()
    };
    let out = pick(stdout);
    let lines = if out.is_empty() { pick(stderr) } else { out };
    lines.join("\n").chars().take(1200).collect()
}

fn command_failed(p: Provider, stdout: &str, stderr: &str) -> Error {
    let said = tail(stdout, stderr, 6);
    let lower = said.to_lowercase();
    if ["not logged in", "log in", "login", "sign in", "signed in", "authenticate", "unauthorized"]
        .iter()
        .any(|w| lower.contains(w))
    {
        return Error::new(
            ErrorKind::Internal,
            Problem::new("image_not_signed_in", format!("{} is not signed in: {said}", p.name())).hint(
                format!(
                    "Sign in with `{}` on the instance's machine, as the user that runs Sendcast.",
                    match p {
                        Provider::Codex => "codex login",
                        _ => "agy",
                    }
                ),
            ),
        );
    }
    let said = if said.is_empty() { "(it printed nothing)".to_string() } else { said };
    Error::new(
        ErrorKind::Internal,
        Problem::new("no_image", format!("{} ended without making an image. It said:\n{said}", p.name()))
            .hint("Try again, or choose another provider."),
    )
}

#[cfg(test)]
#[path = "images_tests.rs"]
mod tests;
