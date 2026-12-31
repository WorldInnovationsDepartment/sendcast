//! git-site: publishes an article to a static site by committing a markdown file, with its images
//! and video, to the site's GitHub repository in one commit (design decision 12). The site's own
//! build publishes it; Sendcast does not wait for the build.
//!
//! The GitHub calls live in [`GitHub`], the small Git host interface, so another host can be added
//! as part of this connector later. Guide: `docs/connectors/git-site.md`.

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::error::Problem;

/// The largest answer read: GitHub lists a large repository's files in up to 7 MB.
const MAX_ANSWER: usize = 16 * 1024 * 1024;
const NAME: &str = "Site";
pub const GITHUB_API: &str = "https://api.github.com";
/// The REST API version this connector was checked against (`docs/connectors/git-site.md`).
const API_VERSION: &str = "2026-03-10";
/// GitHub blocks a single file above 100 MiB.
pub const GITHUB_FILE_LIMIT_MB: u64 = 100;
const DEFAULT_LIMIT_MB: u64 = 25;
/// A multiple of 3, so every chunk encodes to base64 without padding except the last.
const BLOB_CHUNK: usize = 3 * 256 * 1024;
/// How often a commit is rebuilt when the branch keeps moving.
const MOVE_ATTEMPTS: usize = 5;
const MB: u64 = 1024 * 1024;

// ---------------------------------------------------------------------------------------------
// Options and layout

/// The fields of an article. Its JSON Schema becomes the composer's fields.
#[derive(Debug, Default, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SiteOptions {
    /// The article's title.
    pub title: String,
    /// The last part of the article's address; made from the title when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
    /// A one-sentence summary for the header.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Tags for the header.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// The attached image to use as the cover: its media id or file name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    /// Alternative text of the cover; defaults to the image's own alternative text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_alt: Option<String>,
    /// The article's date, YYYY-MM-DD; defaults to the day it is published.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// Replace an existing article at the same address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<bool>,
}

/// Where a site keeps its articles and media, and how they look. Stored as the account's settings.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub article_path: String,
    pub image_path: String,
    pub video_path: String,
    pub media_prefix: String,
    pub header: String,
    pub commit_message: String,
    pub article_url: String,
    pub max_file_mb: u64,
}

pub const DEFAULT_HEADER: &str = "---
title: {title}
date: {date}
tags: {tags}
description: {description}
cover_image: {cover}
cover_alt: {cover_alt}
---";

/// The placeholders each setting may use.
const SETTINGS: &[(&str, &str, &[&str])] = &[
    ("article_path", "The article path", &["slug", "year", "month", "day"]),
    ("image_path", "The image path", &["slug", "name", "stem", "ext", "year", "month", "day"]),
    ("video_path", "The video path", &["slug", "name", "stem", "ext", "year", "month", "day"]),
    ("media_prefix", "The public media prefix", &[]),
    (
        "header",
        "The header template",
        &["title", "slug", "date", "tags", "description", "cover", "cover_alt"],
    ),
    ("commit_message", "The commit message", &["title", "slug"]),
    ("article_url", "The article address", &["slug", "year", "month", "day"]),
];

impl Layout {
    pub fn defaults(site: Option<&str>) -> Layout {
        let site = site.map(|s| s.trim_end_matches('/')).filter(|s| !s.is_empty());
        Layout {
            article_path: "content/blog/{slug}.md".into(),
            image_path: "static/images/{slug}-{name}".into(),
            video_path: "static/video/{slug}-{name}".into(),
            media_prefix: "/static/".into(),
            header: DEFAULT_HEADER.into(),
            commit_message: "Publish \"{title}\"".into(),
            article_url: format!("{}/blog/{{slug}}/", site.unwrap_or("https://example.com")),
            max_file_mb: DEFAULT_LIMIT_MB,
        }
    }

    /// Read the settings, using the defaults for anything missing.
    pub fn from_settings(v: &Value) -> Layout {
        let d = Layout::defaults(None);
        let s = |k: &str, def: String| match v.get(k) {
            Some(Value::String(x)) if !x.trim().is_empty() => x.replace("\r\n", "\n"),
            _ => def,
        };
        Layout {
            article_path: s("article_path", d.article_path),
            image_path: s("image_path", d.image_path),
            video_path: s("video_path", d.video_path),
            media_prefix: s("media_prefix", d.media_prefix),
            header: s("header", d.header),
            commit_message: s("commit_message", d.commit_message),
            article_url: s("article_url", d.article_url),
            max_file_mb: limit_of(v.get("max_file_mb")).unwrap_or(DEFAULT_LIMIT_MB),
        }
    }

    pub fn to_value(&self) -> Value {
        json!({
            "article_path": self.article_path,
            "image_path": self.image_path,
            "video_path": self.video_path,
            "media_prefix": self.media_prefix,
            "header": self.header,
            "commit_message": self.commit_message,
            "article_url": self.article_url,
            "max_file_mb": self.max_file_mb,
        })
    }

    fn get(&self, key: &str) -> &str {
        match key {
            "article_path" => &self.article_path,
            "image_path" => &self.image_path,
            "video_path" => &self.video_path,
            "media_prefix" => &self.media_prefix,
            "header" => &self.header,
            "commit_message" => &self.commit_message,
            _ => &self.article_url,
        }
    }

    /// Problems with the layout; paths are setting names.
    pub fn check(&self, raw: &Value) -> Vec<Problem> {
        let mut out = vec![];
        for (key, label, allowed) in SETTINGS {
            let value = self.get(key);
            for name in placeholders(value) {
                if !allowed.contains(&name.as_str()) {
                    let list = if allowed.is_empty() {
                        "none".to_string()
                    } else {
                        allowed.iter().map(|a| format!("{{{a}}}")).collect::<Vec<_>>().join(", ")
                    };
                    out.push(
                        Problem::new(
                            "unknown_placeholder",
                            format!("{label} uses {{{name}}}, which is not a placeholder"),
                        )
                        .at(*key)
                        .hint(format!("Placeholders it can use: {list}.")),
                    );
                }
            }
        }
        for key in ["article_path", "image_path", "video_path"] {
            let p = self.get(key);
            if p.starts_with('/') || p.split('/').any(|s| s == ".." || s == ".") || p.contains('\\') {
                out.push(
                    Problem::new("bad_path", format!("'{p}' must be a path inside the repository"))
                        .at(key)
                        .hint("Write it without a leading slash or '..', like content/blog/{slug}.md."),
                );
            }
        }
        if !self.article_path.contains("{slug}") {
            out.push(
                Problem::new(
                    "slug_missing",
                    "The article path must contain {slug}, or every article gets the same file",
                )
                .at("article_path"),
            );
        }
        for key in ["image_path", "video_path"] {
            let p = self.get(key);
            if !p.contains("{name}") && !p.contains("{stem}") {
                out.push(
                    Problem::new(
                        "name_missing",
                        "A media path must contain {name} or {stem}, or the files overwrite each other",
                    )
                    .at(key),
                );
            }
        }
        if !self.media_prefix.starts_with('/') && !self.media_prefix.starts_with("http") {
            out.push(
                Problem::new("bad_prefix", "The public media prefix must start with / or with an address")
                    .at("media_prefix")
                    .hint("For example /static/ or https://cdn.example.com/."),
            );
        }
        for line in self.header.lines() {
            if line.contains("\"{") || line.contains("'{") {
                out.push(
                    Problem::new(
                        "quoted_placeholder",
                        format!("Header line '{}' quotes a placeholder", line.trim()),
                    )
                    .at("header")
                    .hint("Write placeholders without quotes; Sendcast quotes values when YAML needs it."),
                );
            }
        }
        match raw.get("max_file_mb") {
            None | Some(Value::Null) => {}
            v => match limit_of(v) {
                Some(n) if (1..=GITHUB_FILE_LIMIT_MB).contains(&n) => {}
                _ => out.push(
                    Problem::new(
                        "bad_limit",
                        format!(
                            "The size limit must be a whole number of MB from 1 to {GITHUB_FILE_LIMIT_MB}"
                        ),
                    )
                    .at("max_file_mb")
                    .hint(format!("GitHub refuses single files above {GITHUB_FILE_LIMIT_MB} MB.")),
                ),
            },
        }
        out
    }
}

fn limit_of(v: Option<&Value>) -> Option<u64> {
    match v? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// Names used as `{name}` in a pattern.
pub fn placeholders(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = s;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end) => {
                let name = &after[..end];
                if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    out.push(name.to_string());
                }
                rest = &after[end + 1..];
            }
            None => break,
        }
    }
    out
}

fn fill(pattern: &str, vars: &[(&str, &str)]) -> String {
    let mut s = pattern.to_string();
    for (k, v) in vars {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

/// A slug from a title: lowercase letters and digits joined by single hyphens.
pub fn slugify(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if c == '\'' || c == '’' {
            // "Don't" becomes "dont", not "don-t".
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

fn slug_ok(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && !s.ends_with('-')
        && s.chars().all(|c| (c.is_alphanumeric() && !c.is_uppercase()) || c == '-' || c == '_')
}

/// A file name safe in a path and an address: spaces and odd characters become hyphens.
fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let s: String = base
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '-' })
        .collect();
    s.trim_matches('-').to_string()
}

/// One YAML scalar on one line: plain when that is safe, quoted otherwise.
fn yaml_scalar(s: &str) -> String {
    if s.contains('\n') || s.contains('\r') {
        return serde_json::to_string(s).unwrap_or_default();
    }
    serde_yaml_ng::to_string(s)
        .map(|y| y.trim_end().to_string())
        .unwrap_or_else(|_| serde_json::to_string(s).unwrap_or_default())
}

/// A YAML flow sequence on one line: `[agents, "a, b"]`.
fn yaml_list(items: &[String]) -> String {
    let parts: Vec<String> = items
        .iter()
        .map(|t| {
            let plain = !t.is_empty()
                && t.chars().next().is_some_and(char::is_alphanumeric)
                && t.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
                && !t.ends_with(' ')
                && !matches!(
                    t.to_lowercase().as_str(),
                    "true" | "false" | "null" | "yes" | "no" | "on" | "off"
                )
                && t.parse::<f64>().is_err();
            if plain { t.clone() } else { serde_json::to_string(t).unwrap_or_default() }
        })
        .collect();
    format!("[{}]", parts.join(", "))
}

/// The public address of a media file: the prefix, then its path without the first folder.
pub fn media_address(prefix: &str, repo_path: &str) -> String {
    let rest = repo_path.split_once('/').map(|(_, r)| r).unwrap_or(repo_path);
    format!("{}/{}", prefix.trim_end_matches('/'), rest)
}

/// A file of the article, where it goes in the repository and where the site serves it.
#[derive(Debug, Clone)]
pub struct PlacedFile {
    pub media: MediaFile,
    pub path: String,
    pub address: String,
}

/// Everything one commit writes.
#[derive(Debug, Clone)]
pub struct Article {
    pub path: String,
    pub body: String,
    pub files: Vec<PlacedFile>,
    pub url: String,
    pub message: String,
    pub update: bool,
}

fn parse_options(options: &Value) -> SiteOptions {
    serde_json::from_value(options.clone()).unwrap_or_default()
}

fn ymd(date: &str) -> Option<(String, String, String)> {
    let d = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
    Some((d.format("%Y").to_string(), d.format("%m").to_string(), d.format("%d").to_string()))
}

/// Where each attached file goes, without needing the title (the composer's insert buttons).
pub fn place_files(layout: &Layout, options: &SiteOptions, parts: &[Part]) -> Vec<PlacedFile> {
    let slug = options.slug.clone().unwrap_or_else(|| slugify(&options.title));
    let (y, m, d) = options.date.as_deref().and_then(ymd).unwrap_or_default();
    let mut out: Vec<PlacedFile> = vec![];
    for f in parts.iter().flat_map(|p| p.media.iter()) {
        if out.iter().any(|p| p.media.id == f.id) {
            continue;
        }
        let name = safe_name(&f.name);
        let (stem, ext) = match name.rsplit_once('.') {
            Some((s, e)) => (s.to_string(), e.to_string()),
            None => (name.clone(), String::new()),
        };
        let pattern =
            if f.kind == crate::media::MediaKind::Video { &layout.video_path } else { &layout.image_path };
        let path = fill(
            pattern,
            &[
                ("slug", &slug),
                ("name", &name),
                ("stem", &stem),
                ("ext", &ext),
                ("year", &y),
                ("month", &m),
                ("day", &d),
            ],
        );
        out.push(PlacedFile { address: media_address(&layout.media_prefix, &path), media: f.clone(), path });
    }
    out
}

/// How a placed file appears in an article: a markdown image, or a `<video>` element for a video.
fn snippet_text(f: &PlacedFile) -> String {
    let alt = f.media.alt.clone().unwrap_or_default();
    if f.media.kind == crate::media::MediaKind::Video {
        let label = if alt.is_empty() {
            String::new()
        } else {
            format!(" aria-label=\"{}\"", alt.replace('&', "&amp;").replace('"', "&quot;"))
        };
        format!("<video controls playsinline preload=\"metadata\" src=\"{}\"{label}></video>", f.address)
    } else {
        format!("![{}]({})", alt.replace(['[', ']'], ""), f.address)
    }
}

/// Build the commit's content from the layout and the target. Problems use target-relative paths.
pub fn build(layout: &Layout, content: &TargetContent) -> Result<Article, Vec<Problem>> {
    let o = parse_options(&content.options);
    let mut problems = vec![];
    if o.title.trim().is_empty() {
        problems.push(Problem::new("missing_option", format!("{NAME} needs a title")).at("options.title"));
    }
    let slug = o.slug.clone().unwrap_or_else(|| slugify(&o.title));
    if !o.title.trim().is_empty() && !slug_ok(&slug) {
        problems.push(
            Problem::new("bad_slug", format!("'{slug}' cannot be a slug"))
                .at("options.slug")
                .hint("Use lowercase letters, digits and hyphens, like technically-my-father."),
        );
    }
    // Without a date or a publish time (a draft being checked), today stands in for the publish day.
    let date = o.date.clone().filter(|d| !d.trim().is_empty()).unwrap_or_else(|| {
        let at = content.publish_at.unwrap_or_else(|| chrono::Utc::now().timestamp());
        chrono::DateTime::from_timestamp(at + content.utc_offset_secs as i64, 0)
            .unwrap_or_default()
            .format("%Y-%m-%d")
            .to_string()
    });
    let Some((y, m, d)) = ymd(&date) else {
        problems.push(
            Problem::new("bad_date", format!("'{date}' is not a date"))
                .at("options.date")
                .hint("Write it as YYYY-MM-DD, or leave it out to use the publish day."),
        );
        return Err(problems);
    };
    let text = content.parts.first().map(|p| p.text.clone()).unwrap_or_default();
    let files = place_files(layout, &o, &content.parts);

    let mut cover = None;
    let mut cover_alt = o.cover_alt.clone().filter(|s| !s.trim().is_empty());
    if let Some(c) = o.cover.as_deref().filter(|c| !c.trim().is_empty()) {
        match files.iter().find(|f| f.media.id == c || f.media.name == c) {
            Some(f) if f.media.kind == crate::media::MediaKind::Image => {
                cover = Some(f.address.clone());
                if cover_alt.is_none() {
                    cover_alt = f.media.alt.clone().filter(|s| !s.trim().is_empty());
                }
            }
            Some(_) => {
                problems.push(Problem::new("bad_cover", "The cover must be an image").at("options.cover"))
            }
            None => problems.push(
                Problem::new("unknown_cover", format!("No attached image is '{c}'"))
                    .at("options.cover")
                    .hint("Attach the image to this article and give its media id or file name."),
            ),
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }

    let tags: Vec<String> = o
        .tags
        .clone()
        .unwrap_or_default()
        .into_iter()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    let values: BTreeMap<&str, Option<String>> = BTreeMap::from([
        ("title", Some(yaml_scalar(o.title.trim()))),
        ("slug", Some(yaml_scalar(&slug))),
        ("date", Some(date.clone())),
        ("tags", (!tags.is_empty()).then(|| yaml_list(&tags))),
        ("description", o.description.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(yaml_scalar)),
        ("cover", cover.as_deref().map(yaml_scalar)),
        ("cover_alt", cover_alt.as_deref().map(|s| yaml_scalar(s.trim()))),
    ]);
    // A header line whose placeholder has no value is left out, so the header never has empty keys.
    let mut header = vec![];
    for line in layout.header.lines() {
        let names = placeholders(line);
        if names.iter().any(|n| values.get(n.as_str()).is_some_and(Option::is_none)) {
            continue;
        }
        let mut l = line.to_string();
        for n in names {
            if let Some(Some(v)) = values.get(n.as_str()) {
                l = l.replace(&format!("{{{n}}}"), v);
            }
        }
        header.push(l);
    }
    // An attached file that is neither the cover nor already in the text would be committed but never
    // shown, so it goes after the text, in the order it was attached.
    let mut text = text;
    let missing: Vec<String> = files
        .iter()
        .filter(|f| cover.as_deref() != Some(f.address.as_str()) && !text.contains(&f.address))
        .map(snippet_text)
        .collect();
    if !missing.is_empty() {
        let kept = text.trim_end().len();
        text.truncate(kept);
        for s in &missing {
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str(s);
        }
        text.push('\n');
    }
    let body = if header.is_empty() { text } else { format!("{}\n\n{text}", header.join("\n")) };
    let vars = [("slug", slug.as_str()), ("year", &y), ("month", &m), ("day", &d)];
    Ok(Article {
        path: fill(&layout.article_path, &vars),
        body,
        files,
        url: fill(&layout.article_url, &vars),
        message: fill(&layout.commit_message, &[("title", o.title.trim()), ("slug", &slug)]),
        update: o.update.unwrap_or(false),
    })
}

// ---------------------------------------------------------------------------------------------
// The Git host

/// Which repository and branch an account publishes to, kept with the token.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Site {
    token: String,
    repository: String,
    branch: String,
}

impl Site {
    fn from_secret(secret: &Value) -> Result<Site, ConnectorError> {
        serde_json::from_value(secret.clone())
            .map_err(|_| ConnectorError::credentials("the site's token and repository are not stored"))
    }
}

/// The few GitHub calls the connector makes.
struct GitHub<'a> {
    http: &'a reqwest::Client,
    api: &'a str,
    site: &'a Site,
}

struct Answer {
    status: u16,
    body: Value,
}

impl GitHub<'_> {
    fn url(&self, segments: &[&str]) -> Result<reqwest::Url, ConnectorError> {
        let mut url = reqwest::Url::parse(self.api).map_err(|e| ConnectorError::unknown(e.to_string()))?;
        {
            let (owner, repo) = self.site.repository.split_once('/').unwrap_or((&self.site.repository, ""));
            let mut p = url.path_segments_mut().map_err(|_| ConnectorError::unknown("bad API address"))?;
            p.pop_if_empty().extend(["repos", owner, repo]);
            for s in segments {
                p.extend(s.split('/'));
            }
        }
        Ok(url)
    }

    fn req(&self, method: reqwest::Method, url: reqwest::Url) -> reqwest::RequestBuilder {
        self.http
            .request(method, url)
            .bearer_auth(&self.site.token)
            .header("accept", "application/vnd.github+json")
            .header("x-github-api-version", API_VERSION)
    }

    /// Send and classify. Statuses in `expected` come back as answers instead of errors.
    async fn send(&self, rb: reqwest::RequestBuilder, expected: &[u16]) -> Result<Answer, ConnectorError> {
        let resp = rb.send().await.map_err(|e| ConnectorError::from_reqwest(NAME, &e))?;
        let status = resp.status().as_u16();
        let header = |k: &str| resp.headers().get(k).and_then(|v| v.to_str().ok()).map(str::to_string);
        let retry_after = header("retry-after").and_then(|v| v.trim().parse::<u64>().ok());
        let limited = header("x-ratelimit-remaining").as_deref() == Some("0");
        let reset = header("x-ratelimit-reset").and_then(|v| v.parse::<i64>().ok());
        let text = crate::connectors::errors::read_text_up_to(resp, MAX_ANSWER)
            .await
            .map_err(|e| ConnectorError::from_reqwest(NAME, &e))?;
        let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if (200..300).contains(&status) || expected.contains(&status) {
            return Ok(Answer { status, body });
        }
        let mut e = ConnectorError::from_status(NAME, status, &text, retry_after);
        if (status == 403 || status == 429) && (limited || text.to_lowercase().contains("rate limit")) {
            e.class = ErrorClass::Temporary;
            if e.retry_after.is_none() {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                e.retry_after = reset.map(|r| (r - now).max(1) as u64).or(Some(60));
            }
        }
        Err(e)
    }

    async fn get(&self, segments: &[&str], expected: &[u16]) -> Result<Answer, ConnectorError> {
        let url = self.url(segments)?;
        self.send(self.req(reqwest::Method::GET, url), expected).await
    }

    async fn post(
        &self,
        segments: &[&str],
        body: &Value,
        expected: &[u16],
    ) -> Result<Answer, ConnectorError> {
        let url = self.url(segments)?;
        self.send(self.req(reqwest::Method::POST, url).json(body), expected).await
    }

    /// The commit the branch points at.
    async fn head(&self) -> Result<String, ConnectorError> {
        let a = self.get(&["git/ref/heads", &self.site.branch], &[404]).await?;
        if a.status == 404 {
            return Err(ConnectorError::invalid(format!(
                "The branch '{}' does not exist in {}",
                self.site.branch, self.site.repository
            ))
            .hint("Create the branch, or reconnect the site with an existing branch."));
        }
        sha_of(&a.body["object"]["sha"])
    }

    async fn tree_of(&self, commit: &str) -> Result<String, ConnectorError> {
        let a = self.get(&["git/commits", commit], &[]).await?;
        sha_of(&a.body["tree"]["sha"])
    }

    /// The blob id of a file at a commit, or `None` when there is no file there.
    async fn file_sha(&self, path: &str, at: &str) -> Result<Option<String>, ConnectorError> {
        let mut url = self.url(&["contents", path])?;
        url.query_pairs_mut().append_pair("ref", at);
        let a = self.send(self.req(reqwest::Method::GET, url), &[404]).await?;
        if a.status == 404 || a.body.is_array() {
            return Ok(None);
        }
        Ok(a.body["sha"].as_str().map(String::from))
    }

    async fn text_blob(&self, text: &str) -> Result<String, ConnectorError> {
        let a = self.post(&["git/blobs"], &json!({"content": text, "encoding": "utf-8"}), &[]).await?;
        sha_of(&a.body["sha"])
    }

    /// Send a file as a base64 blob. The JSON body is encoded while the file is read in chunks.
    async fn file_blob(&self, f: &MediaFile) -> Result<String, ConnectorError> {
        use base64::Engine;
        use futures_util::StreamExt;
        let reader = f.reader(BLOB_CHUNK).await?;
        let head: &'static [u8] = b"{\"encoding\":\"base64\",\"content\":\"";
        let tail: &'static [u8] = b"\"}";
        let encoded = reader.into_stream().map(|chunk| {
            chunk.map(|c| bytes::Bytes::from(base64::engine::general_purpose::STANDARD.encode(&c)))
        });
        let stream =
            futures_util::stream::once(
                async move { Ok::<_, std::io::Error>(bytes::Bytes::from_static(head)) },
            )
            .chain(encoded)
            .chain(futures_util::stream::once(async move { Ok(bytes::Bytes::from_static(tail)) }));
        let len = head.len() as u64 + f.size.div_ceil(3) * 4 + tail.len() as u64;
        let url = self.url(&["git/blobs"])?;
        let rb = self
            .req(reqwest::Method::POST, url)
            .header("content-type", "application/json")
            .header("content-length", len)
            .body(reqwest::Body::wrap_stream(stream));
        let a = self.send(rb, &[]).await?;
        sha_of(&a.body["sha"])
    }

    async fn tree(&self, base: &str, entries: &[(String, String)]) -> Result<String, ConnectorError> {
        let tree: Vec<Value> = entries
            .iter()
            .map(|(path, sha)| json!({"path": path, "mode": "100644", "type": "blob", "sha": sha}))
            .collect();
        let a = self.post(&["git/trees"], &json!({"base_tree": base, "tree": tree}), &[]).await?;
        sha_of(&a.body["sha"])
    }

    async fn commit(&self, message: &str, tree: &str, parent: &str) -> Result<String, ConnectorError> {
        let a = self
            .post(&["git/commits"], &json!({"message": message, "tree": tree, "parents": [parent]}), &[])
            .await?;
        sha_of(&a.body["sha"])
    }

    /// Move the branch to `commit` without forcing. `false` when the branch moved meanwhile.
    async fn move_branch(&self, commit: &str) -> Result<bool, ConnectorError> {
        let url = self.url(&["git/refs/heads", &self.site.branch])?;
        let rb = self.req(reqwest::Method::PATCH, url).json(&json!({"sha": commit, "force": false}));
        let a = self.send(rb, &[409, 422]).await?;
        Ok((200..300).contains(&a.status))
    }

    /// Read the repository, the branch, and prove the token can write by storing an empty blob
    /// (a blob no commit refers to is invisible and cleaned up by GitHub).
    async fn check(&self) -> Result<(), ConnectorError> {
        let repo = &self.site.repository;
        let a = self.get(&[], &[403, 404]).await?;
        if a.status != 200 {
            return Err(ConnectorError::invalid(format!("The token cannot read {repo}"))
                .hint("Check the repository name, and give the token access to this repository with the Contents permission set to Read and write."));
        }
        self.head().await?;
        let a = self.post(&["git/blobs"], &json!({"content": "", "encoding": "utf-8"}), &[403, 404]).await?;
        if a.status != 201 && a.status != 200 {
            return Err(ConnectorError::invalid(format!(
                "The token can read {repo} but cannot write to it: the Contents permission must be Read and write"
            ))
            .hint("Edit the token on GitHub (Settings, Developer settings, Fine-grained tokens) and set Repository permissions, Contents, to Read and write."));
        }
        Ok(())
    }
}

fn sha_of(v: &Value) -> Result<String, ConnectorError> {
    v.as_str()
        .map(String::from)
        .ok_or_else(|| ConnectorError::unknown(format!("{NAME}: GitHub's answer had no id")))
}

/// `owner/name` from what a person types: the name itself or the repository's address.
fn repository_of(input: &str) -> Option<String> {
    let s = input.trim().trim_end_matches('/').trim_end_matches(".git");
    let s = s
        .strip_prefix("https://github.com/")
        .or_else(|| s.strip_prefix("http://github.com/"))
        .or_else(|| s.strip_prefix("github.com/"))
        .or_else(|| s.strip_prefix("git@github.com:"))
        .unwrap_or(s);
    let (owner, name) = s.split_once('/')?;
    let ok = |p: &str| {
        !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    (ok(owner) && ok(name)).then(|| format!("{owner}/{name}"))
}

// ---------------------------------------------------------------------------------------------
// The connector

/// Progress saved after each step. Blobs and an unattached commit are invisible on the site; only
/// moving the branch publishes.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    #[serde(default)]
    blobs: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    published: Option<String>,
}

pub struct GitSite {
    api: String,
}

impl Default for GitSite {
    fn default() -> Self {
        GitSite::new(GITHUB_API)
    }
}

impl GitSite {
    /// A connector talking to `api` instead of GitHub (tests).
    pub fn new(api: &str) -> GitSite {
        GitSite { api: api.trim_end_matches('/').to_string() }
    }

    fn host<'a>(&'a self, http: &'a reqwest::Client, site: &'a Site) -> GitHub<'a> {
        GitHub { http, api: &self.api, site }
    }
}

#[async_trait]
impl Connector for GitSite {
    fn descriptor(&self) -> Descriptor {
        let d = Layout::defaults(None);
        Descriptor {
            id: "git_site".into(),
            name: NAME.into(),
            summary: "Publishes an article to a static site by committing it to the site's GitHub repository".into(),
            login: LoginKind::Credentials,
            login_fields: vec![
                Field::new("repository", "Repository", FieldKind::Text, true, "owner/name, or the repository's address"),
                Field::new("branch", "Branch", FieldKind::Text, false, "The branch the site builds from")
                    .default(json!("main")),
                Field::new(
                    "token",
                    "Access token",
                    FieldKind::Secret,
                    true,
                    "A fine-grained token for this repository only, with Contents: Read and write",
                ),
                Field::new("site_address", "Site address", FieldKind::Url, false, "For example https://example.com"),
            ],
            oauth: None,
            text: TextRules { max: 1_000_000, counting: Counting::Chars, required: true },
            media: MediaRules {
                kinds: vec![crate::media::MediaKind::Image, crate::media::MediaKind::Video],
                max_images: 50,
                max_videos: 10,
                mix: true,
                max_image_bytes: GITHUB_FILE_LIMIT_MB * MB,
                max_video_bytes: GITHUB_FILE_LIMIT_MB * MB,
                max_video_secs: None,
                image_types: vec!["image/jpeg".into(), "image/png".into(), "image/webp".into(), "image/gif".into()],
                video_types: vec!["video/mp4".into(), "video/quicktime".into()],
                max_documents: 0,
                max_document_bytes: 0,
                documents_mix: false,
                public_links: vec![],
            },
            thread: None,
            processing_timeout_secs: 60,
            options_schema: options_schema::<SiteOptions>(),
            account_settings: vec![
                Field::new("article_path", "Article path", FieldKind::Text, true, "Placeholders: {slug} {year} {month} {day}")
                    .default(json!(d.article_path)),
                Field::new("image_path", "Image path", FieldKind::Text, true, "Placeholders: {slug} {name} {stem} {ext} {year} {month} {day}")
                    .default(json!(d.image_path)),
                Field::new("video_path", "Video path", FieldKind::Text, true, "Placeholders: {slug} {name} {stem} {ext} {year} {month} {day}")
                    .default(json!(d.video_path)),
                Field::new(
                    "media_prefix",
                    "Public media prefix",
                    FieldKind::Text,
                    true,
                    "Where the site serves the media folder: a file at static/images/a.webp is served at this prefix + images/a.webp",
                )
                .default(json!(d.media_prefix)),
                Field::new(
                    "header",
                    "Header template",
                    FieldKind::Textarea,
                    true,
                    "Placeholders, unquoted: {title} {slug} {date} {tags} {description} {cover} {cover_alt}. A line whose value is empty is left out.",
                )
                .default(json!(d.header)),
                Field::new("commit_message", "Commit message", FieldKind::Text, true, "Placeholders: {title} {slug}")
                    .default(json!(d.commit_message)),
                Field::new("article_url", "Article address", FieldKind::Url, true, "Placeholders: {slug} {year} {month} {day}")
                    .default(json!(d.article_url)),
                Field::new(
                    "max_file_mb",
                    "Size limit per file (MB)",
                    FieldKind::Number,
                    true,
                    "25 by default; at most 100, GitHub's limit for one file",
                )
                .default(json!(d.max_file_mb)),
            ],
            before_you_start: vec![
                "The site's repository must be on GitHub, and you need a fine-grained token that can write its contents.".into(),
                "Sendcast commits the article and does not wait for the site's own build: a target is published when GitHub accepts the commit.".into(),
            ],
            setup_steps: vec![
                "On GitHub open Settings, Developer settings, Personal access tokens, Fine-grained tokens, and choose Generate new token.".into(),
                "Under Repository access choose Only select repositories and pick the site's repository.".into(),
                "Under Repository permissions set Contents to Read and write. Metadata becomes Read-only by itself; add nothing else.".into(),
                "Generate the token and paste it here with the repository and branch.".into(),
                "After connecting, open the account's settings to match the site's layout and use Test connection to see where a sample article would go.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: "docs/connectors/git-site.md".into(),
            verification: Verification::Verified {
                date: "2026-12-06".into(),
                guide_section: "First real posts".into(),
            },
            references: vec!["none: a Sendcast-specific connector with no counterpart in Postiz or siar".into()],
            hosts: vec!["api.github.com".into()],
        }
    }

    async fn connect_credentials(
        &self,
        http: &reqwest::Client,
        fields: &Value,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let text = |k: &str| fields.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
        let repository = repository_of(&text("repository")).ok_or_else(|| {
            ConnectorError::invalid("The repository must be written as owner/name")
                .hint("For example octocat/my-site, or https://github.com/octocat/my-site.")
        })?;
        let token = text("token");
        if token.is_empty() {
            return Err(ConnectorError::invalid("The access token is missing"));
        }
        let branch = Some(text("branch")).filter(|b| !b.is_empty()).unwrap_or_else(|| "main".into());
        let site_address = text("site_address");
        let site = Site { token, repository: repository.clone(), branch: branch.clone() };
        self.host(http, &site).check().await?;
        let name = reqwest::Url::parse(&site_address)
            .ok()
            .and_then(|u| u.host_str().map(String::from))
            .unwrap_or_else(|| repository.clone());
        Ok(vec![NewAccount {
            external_id: format!("{repository}#{branch}"),
            name,
            handle: Some(format!("{repository}@{branch}")),
            picture: None,
            secret: serde_json::to_value(&site).unwrap_or_default(),
            expires_in: None,
            has_refresh: false,
            settings: Layout::defaults(Some(&site_address)).to_value(),
        }])
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        _account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        let site = Site::from_secret(secret)?;
        self.host(http, &site).check().await
    }

    fn validate_settings(&self, settings: &Value) -> Vec<Problem> {
        Layout::from_settings(settings).check(settings)
    }

    fn settings_sample(&self, account: &AccountView, now: i64) -> Vec<String> {
        let layout = Layout::from_settings(&account.settings);
        let date =
            chrono::DateTime::from_timestamp(now, 0).unwrap_or_default().format("%Y-%m-%d").to_string();
        let file = |name: &str, kind, mime: &str| MediaFile {
            id: name.into(),
            name: name.into(),
            kind,
            mime: mime.into(),
            size: 1,
            width: None,
            height: None,
            duration_ms: None,
            alt: None,
            path: None,
        };
        let content = TargetContent {
            target_id: String::new(),
            parts: vec![Part {
                text: String::new(),
                media: vec![
                    file("cover.webp", crate::media::MediaKind::Image, "image/webp"),
                    file("demo.mp4", crate::media::MediaKind::Video, "video/mp4"),
                ],
            }],
            options: json!({"title": "Hello World", "date": date, "cover": "cover.webp"}),
            publish_at: Some(now),
            utc_offset_secs: 0,
        };
        match build(&layout, &content) {
            Ok(a) => {
                let mut out =
                    vec![format!("A sample article \"Hello World\" would be committed to {}", a.path)];
                for f in &a.files {
                    out.push(format!("{} → {} (served at {})", f.media.name, f.path, f.address));
                }
                out.push(format!("Its address would be {}", a.url));
                out.push(format!("Commit message: {}", a.message));
                out
            }
            Err(ps) => ps.into_iter().map(|p| p.message).collect(),
        }
    }

    fn normalise_options(&self, options: &mut Value, content: &TargetContent) {
        let Some(o) = options.as_object_mut() else { return };
        let title = o.get("title").and_then(Value::as_str).unwrap_or("").to_string();
        let slug_missing = o.get("slug").is_none_or(|s| s.as_str().is_none_or(|s| s.trim().is_empty()));
        if slug_missing && !title.trim().is_empty() {
            o.insert("slug".into(), json!(slugify(&title)));
        }
        let date_missing = o.get("date").is_none_or(|s| s.as_str().is_none_or(|s| s.trim().is_empty()));
        if date_missing && let Some(at) = content.publish_at {
            let local = at + content.utc_offset_secs as i64;
            if let Some(t) = chrono::DateTime::from_timestamp(local, 0) {
                o.insert("date".into(), json!(t.format("%Y-%m-%d").to_string()));
            }
        }
    }

    async fn validate(&self, cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let layout = Layout::from_settings(&cx.account.settings);
        let mut problems = vec![];
        let limit = layout.max_file_mb.min(GITHUB_FILE_LIMIT_MB) * MB;
        for (i, part) in content.parts.iter().enumerate() {
            for (j, m) in part.media.iter().enumerate() {
                if m.size > limit {
                    problems.push(
                        Problem::new(
                            "media_too_large",
                            format!(
                                "{} is {:.1} MB; this site takes files up to {} MB",
                                m.name,
                                m.size as f64 / MB as f64,
                                layout.max_file_mb
                            ),
                        )
                        .at(format!("parts[{i}].media[{j}]"))
                        .hint("Make the file smaller, or raise the site's size limit in its settings (at most 100 MB)."),
                    );
                }
            }
        }
        let article = match build(&layout, content) {
            Ok(a) => a,
            Err(ps) => {
                problems.extend(ps);
                return problems;
            }
        };
        let mut seen = std::collections::HashSet::new();
        for f in &article.files {
            if !seen.insert(f.path.clone()) {
                problems.push(
                    Problem::new(
                        "same_path",
                        format!("Two attached files would both be saved as {}", f.path),
                    )
                    .at("parts[0].media")
                    .hint("Rename one of the files before staging it."),
                );
            }
        }
        if !article.update
            && let Some(secret) = cx.secret
            && let Ok(site) = Site::from_secret(secret)
        {
            let gh = self.host(cx.http, &site);
            if let Ok(Some(_)) = gh.file_sha(&article.path, &site.branch).await {
                problems.push(
                    Problem::new(
                        "article_exists",
                        format!("{} already exists in {}", article.path, site.repository),
                    )
                    .at("options.slug")
                    .hint("Change the slug, or set the option `update` to true to replace that article."),
                );
            }
        }
        problems
    }

    fn insert_snippets(&self, account: &AccountView, content: &TargetContent) -> Vec<Snippet> {
        let layout = Layout::from_settings(&account.settings);
        let o = parse_options(&content.options);
        place_files(&layout, &o, &content.parts)
            .into_iter()
            .map(|f| {
                let text = snippet_text(&f);
                Snippet { media_id: f.media.id, address: f.address, text }
            })
            .collect()
    }

    /// The site's host builds the page after the commit lands, so the address answers later.
    fn published_address_lags(&self) -> bool {
        true
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let site = Site::from_secret(&cx.secret)?;
        let layout = Layout::from_settings(&cx.account.settings);
        let article = build(&layout, &cx.content).map_err(|ps| {
            ConnectorError::invalid(ps.into_iter().map(|p| p.message).collect::<Vec<_>>().join("; "))
        })?;
        let limit = layout.max_file_mb.min(GITHUB_FILE_LIMIT_MB) * MB;
        if let Some(f) = article.files.iter().find(|f| f.media.size > limit) {
            return Err(ConnectorError::invalid(format!(
                "{} is larger than the site's limit of {} MB",
                f.media.name, layout.max_file_mb
            )));
        }
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let Some(c) = &progress.published {
            return Ok(Outcome::Published { id: c.clone(), url: Some(article.url) });
        }
        let http = cx.http.clone();
        let gh = self.host(&http, &site);

        // 1. Blobs, each saved as soon as GitHub has it; a retry skips those already sent.
        if !progress.blobs.contains_key(&article.path) {
            let sha = gh.text_blob(&article.body).await?;
            progress.blobs.insert(article.path.clone(), sha);
            cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        }
        for f in &article.files {
            if progress.blobs.contains_key(&f.path) {
                continue;
            }
            let sha = gh.file_blob(&f.media).await?;
            progress.blobs.insert(f.path.clone(), sha);
            cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        }
        let article_blob = progress.blobs[&article.path].clone();
        let mut entries = vec![(article.path.clone(), article_blob.clone())];
        entries.extend(article.files.iter().map(|f| (f.path.clone(), progress.blobs[&f.path].clone())));

        // 2. A tree and a commit on the branch head, then move the branch. If the branch moved in
        //    between, rebuild on the new head; never force.
        for _ in 0..MOVE_ATTEMPTS {
            let head = gh.head().await?;
            match gh.file_sha(&article.path, &head).await? {
                // The same article is already there: an earlier attempt got through.
                Some(sha) if sha == article_blob => {
                    progress.published = Some(head.clone());
                    cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                    return Ok(Outcome::Published { id: head, url: Some(article.url) });
                }
                Some(_) if !article.update => {
                    return Err(ConnectorError::invalid(format!(
                        "{} already exists in {}",
                        article.path, site.repository
                    ))
                    .hint("Change the slug, or mark the target as an update of that article."));
                }
                _ => {}
            }
            let base = gh.tree_of(&head).await?;
            let tree = gh.tree(&base, &entries).await?;
            let commit = gh.commit(&article.message, &tree, &head).await?;
            progress.commit = Some(commit.clone());
            cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
            if gh.move_branch(&commit).await? {
                progress.published = Some(commit.clone());
                cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                return Ok(Outcome::Published { id: commit, url: Some(article.url) });
            }
            tracing::info!(target: "sendcast::git_site", "the branch moved while publishing; rebuilding on the new head");
        }
        Err(ConnectorError::temporary(format!(
            "The branch '{}' kept moving while the article was being committed",
            site.branch
        )))
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        p.commit.is_none() && p.published.is_none()
    }
}

#[cfg(test)]
mod tests;
