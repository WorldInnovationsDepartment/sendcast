//! WordPress (design decision 6): a credentials login with the site's address, a username and an
//! application password, sent as Basic auth to the site's REST API. A target is a post: its text
//! is a markdown body converted to HTML, its title and other fields are options, and one attached
//! image becomes the featured image. Guide: `docs/connectors/wordpress.md`.

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::error::Problem;
use crate::media::MediaKind;

const NAME: &str = "WordPress";
const GUIDE: &str = "docs/connectors/wordpress.md";
const MB: u64 = 1024 * 1024;
const READ_CHUNK: usize = 256 * 1024;
/// What the person can do when the site refuses the application password.
const PASSWORD_HINT: &str = "Create an application password in your site's admin under Users → Profile → Application Passwords (WordPress 5.6 or later, site served over HTTPS) and enter it here instead of your login password. Some security plugins and hosts disable application passwords or the REST API, or remove the Authorization header; if the password is right, check those. Guide: docs/connectors/wordpress.md";
/// The fields read from the REST API index (the full index lists every route and is large).
const INDEX_FIELDS: &str = "name,url,home,namespaces,authentication";

// ---------------------------------------------------------------------------------------------
// Options and progress

/// The status a post is created with.
#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    // Public at once.
    #[default]
    Publish,
    // Saved as a draft.
    Draft,
    // Waiting for an editor's review.
    Pending,
    // Visible only to signed-in editors and administrators.
    Private,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Status::Publish => "publish",
            Status::Draft => "draft",
            Status::Pending => "pending",
            Status::Private => "private",
        }
    }
}

/// The fields of a WordPress post. The target's text is its markdown body.
#[derive(Debug, Default, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WordPressOptions {
    /// The post's title.
    pub title: String,
    /// publish (the default), draft, pending (waiting for review) or private.
    #[serde(default)]
    pub status: Status,
    /// Categories, each by name or by id (digits). Each must already exist on the site.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
    /// Tags, each by name or by id (digits). Tags the site does not have yet are created.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// A short summary for lists and feeds; WordPress makes one from the text when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excerpt: Option<String>,
}

/// Saved after each step that changes the site.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// The featured image in the site's media library.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    media: Option<Uploaded>,
    /// Term ids found or created, keyed `category:<name>` or `tag:<name>`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    terms: BTreeMap<String, u64>,
    /// Set while the post is being created: if the answer is lost, the post may exist.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    posting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    post: Option<Created>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Uploaded {
    id: u64,
    #[serde(default)]
    alt_done: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Created {
    id: String,
    #[serde(default)]
    link: Option<String>,
}

fn parse_options(options: &Value) -> WordPressOptions {
    let mut o: WordPressOptions = serde_json::from_value(options.clone()).unwrap_or_default();
    if o.title.trim().is_empty() {
        o.title = article::title(options, "title").unwrap_or_default();
    }
    o
}

// ---------------------------------------------------------------------------------------------
// The site

/// What the account's sealed secret holds.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Site {
    /// The site's address, normalised: `https://example.com` or `https://example.com/blog`.
    site: String,
    username: String,
    app_password: String,
    /// The site has no pretty permalinks: routes go in the `rest_route` parameter.
    #[serde(default)]
    rest_route: bool,
}

impl Site {
    fn from_secret(secret: &Value) -> Result<Site, ConnectorError> {
        serde_json::from_value(secret.clone())
            .map_err(|_| ConnectorError::credentials("the WordPress site's credentials are not stored"))
    }

    /// The address of a REST route such as `wp/v2/posts` (empty for the index).
    fn url(&self, route: &str) -> String {
        if self.rest_route {
            format!("{}/?rest_route=/{route}", self.site)
        } else {
            format!("{}/wp-json/{route}", self.site)
        }
    }

    fn get(&self, http: &reqwest::Client, route: &str) -> reqwest::RequestBuilder {
        http.get(self.url(route)).basic_auth(&self.username, Some(&self.app_password))
    }

    fn post(&self, http: &reqwest::Client, route: &str) -> reqwest::RequestBuilder {
        http.post(self.url(route)).basic_auth(&self.username, Some(&self.app_password))
    }

    fn host(&self) -> String {
        reqwest::Url::parse(&self.site)
            .ok()
            .and_then(|u| u.host_str().map(String::from))
            .unwrap_or_else(|| self.site.clone())
    }

    /// The account's id: the site's host, port and path, and the user's id. Two sites may share a
    /// host.
    fn external_id(&self, user: &str) -> String {
        let site = reqwest::Url::parse(&self.site).ok().map(|u| {
            let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
            format!("{}{port}{}", self.host(), u.path().trim_end_matches('/'))
        });
        format!("{}:{user}", site.unwrap_or_else(|| self.host()))
    }
}

/// The site's address with surrounding spaces and trailing slashes removed, `https://` added to a
/// bare host, and anything other than https refused. Plain http is accepted only on this machine
/// (`localhost`, `127.0.0.1`, `::1`): the application password goes with every request, and over
/// http anyone on the way could read it.
pub fn normalise_address(input: &str) -> Result<String, ConnectorError> {
    let s = input.trim().trim_end_matches('/');
    if s.is_empty() {
        return Err(ConnectorError::invalid("The site address is missing")
            .hint("Enter the address of the site's home page, like https://example.com."));
    }
    let with_scheme = if s.contains("://") { s.to_string() } else { format!("https://{s}") };
    let url = reqwest::Url::parse(&with_scheme)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some_and(|h| !h.is_empty()));
    match url {
        Some(u) if u.scheme() == "http" && !is_loopback(&u) => Err(ConnectorError::invalid(format!(
            "'{}' is not an https address",
            input.trim()
        ))
        .hint("The application password is sent with every request, so the site must use https. Enter its address as https://… (WordPress offers application passwords only over https too).")),
        Some(u) if u.query().is_none() && u.fragment().is_none() => Ok(with_scheme),
        _ => Err(ConnectorError::invalid(format!("'{}' is not an http or https address", input.trim()))
            .hint("Enter the address of the site's home page, like https://example.com.")),
    }
}

/// Send a request to the site. Refusals carry WordPress's own message and code. When `unsure`
/// (the request creates something) and the answer is lost after sending, the outcome is unknown.
async fn send(req: reqwest::RequestBuilder, unsure: bool) -> Result<Value, ConnectorError> {
    let lost = |e: &reqwest::Error| {
        if unsure && !e.is_connect() {
            ConnectorError::unknown(format!(
                "{NAME}: {}; the site may have received the request before the answer was lost",
                crate::connectors::errors::plain(e)
            ))
            .hint("Check the site before retrying, so nothing is created twice.")
        } else {
            ConnectorError::from_reqwest(NAME, e)
        }
    };
    let resp = req.send().await.map_err(|e| lost(&e))?;
    let status = resp.status().as_u16();
    let retry_after = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    let text = crate::connectors::errors::read_text(resp).await.map_err(|e| lost(&e))?;
    if !(200..300).contains(&status) {
        return Err(refusal(status, &text, retry_after));
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).map_err(|_| {
        ConnectorError::unknown(format!("{NAME} sent an answer that is not JSON")).hint(
            "A security plugin, a cache or a maintenance page may be answering instead of the REST API.",
        )
    })
}

/// A classified error with WordPress's message (`{"code", "message", "data": {"status"}}`).
fn refusal(status: u16, text: &str, retry_after: Option<u64>) -> ConnectorError {
    let mut e = ConnectorError::from_status(NAME, status, &errors::said(None), retry_after);
    if let Ok(v) = serde_json::from_str::<Value>(text)
        && let Some(m) = v["message"].as_str()
    {
        let m = errors::said(Some(m));
        let code: String = v["code"].as_str().unwrap_or("").chars().take(100).collect();
        e.message = if code.is_empty() {
            format!("{NAME} answered {status}: {m}")
        } else {
            format!("{NAME} answered {status}: {m} ({code})")
        };
        if code == "rest_cannot_publish" {
            e.hint = Some(
                "This user may not publish posts. Choose the status pending, or give the user the Author role or higher.".into(),
            );
        }
    }
    e
}

/// The few HTML entities WordPress writes into term names.
fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&#038;", "&")
        .replace("&#039;", "'")
        .replace("&#8217;", "’")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn as_id(value: &str) -> Option<u64> {
    let v = value.trim();
    (!v.is_empty() && v.bytes().all(|b| b.is_ascii_digit())).then(|| v.parse().ok()).flatten()
}

fn id_of(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str().and_then(as_id))
}

/// A file name WordPress accepts: plain characters and an extension that matches the type.
fn upload_name(f: &MediaFile) -> String {
    let mut name: String = f
        .name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '-' })
        .collect();
    let ext = match f.mime.as_str() {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => "",
    };
    let has_ext = name.rsplit_once('.').is_some_and(|(stem, e)| !stem.is_empty() && !e.is_empty());
    if !has_ext && !ext.is_empty() {
        if name.is_empty() {
            name = "image".into();
        }
        name = format!("{name}.{ext}");
    }
    name
}

// ---------------------------------------------------------------------------------------------
// The connector

pub struct WordPress;

impl Default for WordPress {
    fn default() -> Self {
        WordPress
    }
}

impl WordPress {
    /// Find the REST API: `/wp-json/` first, then `?rest_route=/` for sites without pretty
    /// permalinks. Returns the index and whether `rest_route` is needed.
    async fn discover(&self, http: &reqwest::Client, site: &str) -> Result<(Value, bool), ConnectorError> {
        let mut last = String::new();
        for rest_route in [false, true] {
            let probe =
                Site { site: site.into(), username: String::new(), app_password: String::new(), rest_route };
            let resp =
                http.get(probe.url("")).query(&[("_fields", INDEX_FIELDS)]).send().await.map_err(|e| {
                    // No answer at all: the address is wrong or the site is down.
                    ConnectorError::from_reqwest(NAME, &e)
                        .hint("Check the site address and that the site is reachable from this server.")
                })?;
            let status = resp.status().as_u16();
            let text = crate::connectors::errors::read_text(resp).await.unwrap_or_default();
            let index: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            if (200..300).contains(&status)
                && (index.get("namespaces").is_some() || index.get("authentication").is_some())
            {
                return Ok((index, rest_route));
            }
            if status >= 500 {
                return Err(refusal(status, &text, None));
            }
            last = format!(" (it answered {status})");
        }
        Err(ConnectorError::invalid(format!("No WordPress REST API answered at {site}{last}"))
            .hint("Enter the address of the site's home page, like https://example.com, and check that no plugin blocks the REST API."))
    }

    /// The signed-in user, `context=edit` so the user's capabilities are included.
    async fn me(&self, http: &reqwest::Client, site: &Site) -> Result<Value, ConnectorError> {
        send(site.get(http, "wp/v2/users/me").query(&[("context", "edit")]), false).await
    }

    /// Find a term by name on the site (`categories` or `tags`).
    async fn find_term(
        &self,
        http: &reqwest::Client,
        site: &Site,
        taxonomy: &str,
        name: &str,
    ) -> Result<Option<u64>, ConnectorError> {
        let found = send(
            site.get(http, &format!("wp/v2/{taxonomy}")).query(&[
                ("search", name),
                ("per_page", "100"),
                ("_fields", "id,name,slug"),
            ]),
            false,
        )
        .await?;
        let wanted = name.trim().to_lowercase();
        Ok(found.as_array().into_iter().flatten().find_map(|t| {
            let n = decode_entities(t["name"].as_str().unwrap_or("")).to_lowercase();
            let slug = t["slug"].as_str().unwrap_or("");
            (n == wanted || slug == wanted).then(|| id_of(&t["id"])).flatten()
        }))
    }

    /// Upload the featured image, streamed from disk, then set its alternative text.
    async fn upload(
        &self,
        cx: &mut PublishCx,
        site: &Site,
        progress: &mut Progress,
        f: &MediaFile,
    ) -> Result<u64, ConnectorError> {
        if progress.media.is_none() {
            let reader = f.reader(READ_CHUNK).await?;
            let answer = send(
                site.post(&cx.http, "wp/v2/media")
                    .header("content-type", &f.mime)
                    .header("content-disposition", format!("attachment; filename=\"{}\"", upload_name(f)))
                    .header("content-length", f.size)
                    .body(reqwest::Body::wrap_stream(reader.into_stream())),
                true,
            )
            .await?;
            let id = id_of(&answer["id"]).ok_or_else(|| missing("the uploaded image's id"))?;
            progress.media = Some(Uploaded { id, alt_done: false });
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        }
        let up = progress.media.clone().unwrap_or_default();
        if let Some(alt) = f.alt.as_deref().map(str::trim).filter(|a| !a.is_empty())
            && !up.alt_done
        {
            send(
                site.post(&cx.http, &format!("wp/v2/media/{}", up.id)).json(&json!({"alt_text": alt})),
                true,
            )
            .await?;
            if let Some(m) = progress.media.as_mut() {
                m.alt_done = true;
            }
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        }
        Ok(up.id)
    }

    /// The ids of the categories (which must exist) and tags (created when missing).
    async fn terms(
        &self,
        cx: &mut PublishCx,
        site: &Site,
        progress: &mut Progress,
        o: &WordPressOptions,
    ) -> Result<(Vec<u64>, Vec<u64>), ConnectorError> {
        let http = cx.http.clone();
        let mut categories = vec![];
        for c in o.categories.iter().map(|c| c.trim()).filter(|c| !c.is_empty()) {
            let key = format!("category:{c}");
            let id = match as_id(c).or_else(|| progress.terms.get(&key).copied()) {
                Some(id) => id,
                None => {
                    let id = self.find_term(&http, site, "categories", c).await?.ok_or_else(|| {
                        ConnectorError::invalid(format!("{} has no category named '{c}'", site.host())).hint(
                            "Create the category in WordPress (Posts → Categories) first, or use its id.",
                        )
                    })?;
                    progress.terms.insert(key, id);
                    id
                }
            };
            categories.push(id);
        }
        let mut tags = vec![];
        for t in o.tags.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
            let key = format!("tag:{t}");
            let id = match as_id(t).or_else(|| progress.terms.get(&key).copied()) {
                Some(id) => id,
                None => {
                    let id = match self.find_term(&http, site, "tags", t).await? {
                        Some(id) => id,
                        None => self.create_tag(&http, site, t).await?,
                    };
                    progress.terms.insert(key, id);
                    cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
                    id
                }
            };
            tags.push(id);
        }
        Ok((categories, tags))
    }

    async fn create_tag(
        &self,
        http: &reqwest::Client,
        site: &Site,
        name: &str,
    ) -> Result<u64, ConnectorError> {
        match send(site.post(http, "wp/v2/tags").json(&json!({"name": name})), true).await {
            Ok(v) => id_of(&v["id"]).ok_or_else(|| missing("the new tag's id")),
            Err(e) => {
                // Created in the meantime (or the search missed it): use the existing tag.
                if e.message.contains("term_exists")
                    && let Some(id) = self.find_term(http, site, "tags", name).await?
                {
                    return Ok(id);
                }
                Err(e)
            }
        }
    }
}

fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("{NAME}'s answer had no {what}"))
}

#[async_trait]
impl Connector for WordPress {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "wordpress".into(),
            name: NAME.into(),
            summary: "Publishes posts with a title, categories, tags, an excerpt and a featured image to your WordPress site".into(),
            login: LoginKind::Credentials,
            login_fields: vec![
                Field::new("site", "Site address", FieldKind::Url, true, "The address of the site's home page, for example https://example.com"),
                Field::new("username", "Username", FieldKind::Text, true, "The WordPress user the posts are published as"),
                Field::new(
                    "app_password",
                    "Application password",
                    FieldKind::Secret,
                    true,
                    "Created under Users → Profile → Application Passwords; not your login password",
                ),
            ],
            oauth: None,
            text: TextRules { max: 1_000_000, counting: Counting::Chars, required: true },
            media: MediaRules {
                kinds: vec![MediaKind::Image],
                max_images: 1,
                max_videos: 0,
                mix: false,
                max_image_bytes: 50 * MB,
                max_video_bytes: 0,
                max_video_secs: None,
                image_types: vec!["image/jpeg".into(), "image/png".into(), "image/gif".into(), "image/webp".into()],
                video_types: vec![],
                max_documents: 0,
                max_document_bytes: 0,
                documents_mix: false,
                public_links: vec![],
            },
            thread: None,
            processing_timeout_secs: 60,
            options_schema: options_schema::<WordPressOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "The site needs WordPress 5.6 or later with the REST API reachable and application passwords available. WordPress offers application passwords only on sites served over HTTPS, and some security plugins and hosts turn them or the REST API off.".into(),
                "Posts are published as the user you connect with, so that user's role decides what Sendcast can do: a Contributor can only submit posts for review (status pending), and categories must already exist on the site (missing tags are created).".into(),
                "This connector is for sites running WordPress itself. Sites hosted on WordPress.com were not checked.".into(),
            ],
            setup_steps: vec![
                "Sign in to your site's admin and open Users → Profile (or Users → Edit User for the user who will publish).".into(),
                "Under Application Passwords, enter a name such as \"Sendcast\" and choose Add New Application Password.".into(),
                "Copy the password WordPress shows (it is shown once) and enter it here with the site address and the username.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/wordpress.provider.ts and libraries/nestjs-libraries/src/dtos/posts/providers-settings/wordpress.dto.ts (read at b4b7d80, 2026-12-05)".into(),
                "siar rust/src/providers/blogs.rs and rust/src/meta/platforms.json (read at b77f938, 2026-12-05)".into(),
            ],
            hosts: vec![ENTERED_ADDRESS.into()],
        }
    }

    async fn connect_credentials(
        &self,
        http: &reqwest::Client,
        fields: &Value,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let text = |k: &str| fields.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
        let address = normalise_address(&text("site"))?;
        let username = text("username");
        let app_password = text("app_password");
        if username.is_empty() || app_password.is_empty() {
            return Err(ConnectorError::invalid("The username and the application password are both needed")
                .hint(PASSWORD_HINT));
        }
        let (index, rest_route) = self.discover(http, &address).await?;
        if let Some(auth) = index.get("authentication").and_then(Value::as_object)
            && !auth.contains_key("application-passwords")
        {
            return Err(ConnectorError::invalid(format!(
                "{address} does not offer application passwords: they are turned off, or the site is not served over HTTPS"
            ))
            .hint(PASSWORD_HINT));
        }
        let site = Site { site: address, username, app_password, rest_route };
        let me = self.me(http, &site).await.map_err(|mut e| {
            match e.class {
                ErrorClass::Credentials => e.hint = Some(PASSWORD_HINT.into()),
                ErrorClass::Invalid | ErrorClass::Unknown => {
                    // 403 from a plugin, or a page that is not the REST API.
                    e.class = ErrorClass::Invalid;
                    e.hint = Some(PASSWORD_HINT.into());
                }
                ErrorClass::Temporary => {}
            }
            e
        })?;
        let id = id_of(&me["id"]).ok_or_else(|| {
            ConnectorError::invalid(format!("{} did not say who the user is", site.host()))
                .hint(PASSWORD_HINT)
        })?;
        if let Some(caps) = me.get("capabilities").and_then(Value::as_object)
            && caps.get("edit_posts").and_then(Value::as_bool) != Some(true)
        {
            return Err(ConnectorError::invalid(format!(
                "The user {} cannot write posts on {}",
                site.username,
                site.host()
            ))
            .hint("Connect a user with the Contributor role or higher (Author or higher to publish)."));
        }
        let host = site.host();
        let site_name = index["name"].as_str().map(decode_entities).filter(|n| !n.trim().is_empty());
        let picture = me["avatar_urls"].as_object().and_then(|urls| {
            urls.iter()
                .max_by_key(|(size, _)| size.parse::<u32>().unwrap_or(0))
                .and_then(|(_, u)| u.as_str().map(String::from))
        });
        Ok(vec![NewAccount {
            external_id: site.external_id(&id.to_string()),
            name: site_name.unwrap_or_else(|| host.clone()),
            handle: Some(format!("{}@{host}", me["slug"].as_str().unwrap_or(&site.username))),
            picture,
            secret: serde_json::to_value(&site).unwrap_or_default(),
            expires_in: None,
            has_refresh: false,
            settings: json!({}),
        }])
    }

    /// Accounts saved before the id had the port and path have only the host in it.
    fn current_external_id(&self, stored: &str, secret: &Value) -> String {
        match (Site::from_secret(secret), stored.rsplit_once(':')) {
            (Ok(site), Some((_, user))) => site.external_id(user),
            _ => stored.to_string(),
        }
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        _account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        let site = Site::from_secret(secret)?;
        self.me(http, &site).await.map(|_| ()).map_err(|mut e| {
            if e.class == ErrorClass::Credentials {
                e.hint = Some(PASSWORD_HINT.into());
            }
            e
        })
    }

    async fn validate(&self, cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let mut problems = vec![];
        if let Some(p) = article::title_problem(&content.options, "title", NAME, 0) {
            problems.push(p);
        }
        let o = parse_options(&content.options);
        for (field, values) in [("categories", &o.categories), ("tags", &o.tags)] {
            if values.iter().any(|v| v.trim().is_empty()) {
                problems.push(
                    Problem::new("empty_term", format!("A {NAME} post's {field} cannot be empty"))
                        .at(format!("options.{field}")),
                );
            }
        }
        // Categories are not created: check that each named one exists, when the site can be asked.
        if let Some(secret) = cx.secret
            && let Ok(site) = Site::from_secret(secret)
        {
            for c in o.categories.iter().map(|c| c.trim()).filter(|c| !c.is_empty() && as_id(c).is_none()) {
                if let Ok(None) = self.find_term(cx.http, &site, "categories", c).await {
                    problems.push(
                        Problem::new(
                            "unknown_category",
                            format!("{} has no category named '{c}'", site.host()),
                        )
                        .at("options.categories")
                        .hint("Create the category in WordPress (Posts → Categories) first, or use its id."),
                    );
                }
            }
        }
        problems
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let Some(p) = &progress.post {
            return Ok(Outcome::Published { id: p.id.clone(), url: p.link.clone() });
        }
        let site = Site::from_secret(&cx.secret)?;
        let o = parse_options(&cx.content.options);
        if o.title.trim().is_empty() {
            return Err(ConnectorError::invalid("A WordPress post needs a title"));
        }
        let part = cx
            .content
            .parts
            .first()
            .cloned()
            .ok_or_else(|| ConnectorError::invalid("the target has no text"))?;

        // 1. The featured image, then its alternative text.
        let mut featured = None;
        if let Some(f) = part.media.iter().find(|m| m.kind == MediaKind::Image) {
            featured = Some(self.upload(cx, &site, &mut progress, f).await?);
        }

        // 2. Categories and tags by id; missing tags are created.
        let (categories, tags) = self.terms(cx, &site, &mut progress, &o).await?;

        // 3. The post.
        let mut body = json!({
            "title": o.title.trim(),
            "content": article::to_html(&part.text),
            "status": o.status.as_str(),
        });
        if !categories.is_empty() {
            body["categories"] = json!(categories);
        }
        if !tags.is_empty() {
            body["tags"] = json!(tags);
        }
        if let Some(e) = o.excerpt.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
            body["excerpt"] = json!(e);
        }
        if let Some(id) = featured {
            body["featured_media"] = json!(id);
        }
        progress.posting = true;
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        match send(site.post(&cx.http, "wp/v2/posts").json(&body), true).await {
            Ok(post) => {
                let id = post["id"]
                    .as_u64()
                    .map(|n| n.to_string())
                    .or_else(|| post["id"].as_str().map(String::from))
                    .ok_or_else(|| missing("the new post's id"))?;
                let link = post["link"].as_str().map(String::from);
                progress.post = Some(Created { id: id.clone(), link: link.clone() });
                progress.posting = false;
                cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                Ok(Outcome::Published { id, url: link })
            }
            Err(e) if e.class == ErrorClass::Unknown => Err(e),
            Err(e) => {
                // The site refused, so no post exists: a retry may create it.
                progress.posting = false;
                cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                Err(e)
            }
        }
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.posting && p.post.is_none()
    }
}

#[cfg(test)]
mod tests;
