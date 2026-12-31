//! Hashnode: a personal access token and one of the person's publications, articles through the
//! GraphQL mutation `publishPost`, and an attached image uploaded as the cover through
//! `createImageUploadURL` and `confirmImageUpload`. GraphQL errors arrive with status 200 and are
//! classified here from their `extensions.code`. Guide: `docs/connectors/hashnode.md`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::error::Problem;
use crate::media::MediaKind;

const NAME: &str = "Hashnode";
/// Hashnode's GraphQL endpoint, as Hashnode's own API reference names it.
pub const API: &str = "https://gql-beta.hashnode.com";
const GUIDE: &str = "docs/connectors/hashnode.md";
const MB: u64 = 1024 * 1024;
const READ_CHUNK: usize = 1024 * 1024;
/// Tags per post (Hashnode's limits page).
pub const MAX_TAGS: usize = 15;
/// Hashnode refuses request bodies above 100 KB; the article body must leave room for the rest.
pub const MAX_MARKDOWN_BYTES: usize = 96 * 1024;
/// Publications read at login to find the one the person named.
const PUBLICATIONS_READ: usize = 50;

const ME: &str = "query { me { id username name } }";
const MY_PUBLICATIONS: &str = "query($first: Int!) { me { id username name publications(first: $first) { edges { node { id title url } } } } }";
const PUBLICATION: &str = "query($id: ObjectId!) { publication(id: $id) { id title url } }";
const PUBLISH: &str =
    "mutation($input: PublishPostInput!) { publishPost(input: $input) { post { id slug url } } }";
const UPLOAD_URL: &str = "mutation($input: CreateImageUploadInput!) { createImageUploadURL(input: $input) { presignedPut { url cdnUrl key } } }";
const CONFIRM_UPLOAD: &str =
    "mutation($input: ConfirmImageUploadInput!) { confirmImageUpload(input: $input) { ok cdnUrl } }";

/// The options of a Hashnode article. The target's text is the markdown body.
#[derive(Debug, Default, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HashnodeOptions {
    /// The article's title.
    pub title: String,
    /// A subtitle shown under the title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    /// Tags, by name or slug (`rust`, `Web Development`); at most 15. The list offers the tags of
    /// your recent articles; any other tag can be typed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("items" = {"type": "string", "x-choices": "tags", "x-choices-open": true}))]
    pub tags: Option<Vec<String>>,
    /// The address where the article first appeared, when it was published elsewhere first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canonical_url: Option<String>,
}

/// Saved after each step: the cover upload, then the article.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cover: Option<Cover>,
    /// Set while `publishPost` is in flight: if its answer is lost, the article may exist.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    posting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    post: Option<Done>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Cover {
    key: String,
    cdn_url: String,
    #[serde(default)]
    confirmed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Done {
    id: String,
    url: String,
}

pub struct Hashnode {
    api: String,
}

impl Default for Hashnode {
    fn default() -> Self {
        Hashnode::new(API)
    }
}

impl Hashnode {
    /// A connector talking to a stand-in instead of Hashnode (tests).
    pub fn new(api: &str) -> Hashnode {
        Hashnode { api: api.trim_end_matches('/').into() }
    }

    /// Send one GraphQL request. `creates`: the request creates something, so an answer lost after
    /// sending makes the outcome unknown.
    async fn gql(
        &self,
        http: &reqwest::Client,
        token: &str,
        query: &str,
        variables: Value,
        creates: bool,
    ) -> Result<Value, ConnectorError> {
        let resp = http
            .post(format!("{}/", self.api))
            .header("authorization", format!("Bearer {token}"))
            .json(&json!({"query": query, "variables": variables}))
            .send()
            .await
            .map_err(|e| lost(&e, creates))?;
        let status = resp.status().as_u16();
        let retry_after = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok());
        let text = crate::connectors::errors::read_text(resp).await.map_err(|e| lost(&e, creates))?;
        if status == 429 || status >= 500 {
            return Err(ConnectorError::from_status(NAME, status, &text, retry_after));
        }
        let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if let Some(errs) = body["errors"].as_array().filter(|a| !a.is_empty()) {
            return Err(graphql_error(errs, retry_after));
        }
        if !(200..300).contains(&status) {
            return Err(ConnectorError::from_status(NAME, status, &text, retry_after));
        }
        if body.is_null() {
            return Err(ConnectorError::unknown(format!("{NAME} sent an answer that is not JSON")));
        }
        Ok(body["data"].clone())
    }

    /// Upload the cover image, skipping the steps progress says are done. Returns its address.
    async fn cover(
        &self,
        cx: &mut PublishCx,
        progress: &mut Progress,
        f: &MediaFile,
    ) -> Result<String, ConnectorError> {
        let token = token(&cx.secret)?;
        if let Some(c) = progress.cover.as_ref().filter(|c| c.confirmed) {
            return Ok(c.cdn_url.clone());
        }
        if progress.cover.is_none() {
            let d = self
                .gql(&cx.http, &token, UPLOAD_URL, json!({"input": {"contentType": f.mime}}), false)
                .await?;
            let put = &d["createImageUploadURL"]["presignedPut"];
            let (Some(url), Some(cdn), Some(key)) =
                (put["url"].as_str(), put["cdnUrl"].as_str(), put["key"].as_str())
            else {
                return Err(missing("an image upload address"));
            };
            let reader = f.reader(READ_CHUNK).await?;
            errors::send_json(
                NAME,
                cx.http
                    .put(url)
                    .header("content-type", &f.mime)
                    .header("content-length", f.size)
                    .body(reqwest::Body::wrap_stream(reader.into_stream())),
            )
            .await
            .map_err(|mut e| {
                e.message = format!("uploading the cover {}: {}", f.name, e.message);
                e
            })?;
            progress.cover = Some(Cover { key: key.into(), cdn_url: cdn.into(), confirmed: false });
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        }
        let Some(cover) = progress.cover.clone() else { return Err(missing("an uploaded cover")) };
        let d =
            self.gql(&cx.http, &token, CONFIRM_UPLOAD, json!({"input": {"key": cover.key}}), false).await?;
        let confirm = &d["confirmImageUpload"];
        if confirm["ok"].as_bool() != Some(true) {
            // Hashnode deletes a refused upload; a later attempt starts over.
            progress.cover = None;
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
            return Err(ConnectorError::invalid(format!(
                "{NAME} refused the cover {}: it takes images other than SVG, up to 8 MB",
                f.name
            )));
        }
        let cdn = confirm["cdnUrl"].as_str().map(String::from).unwrap_or(cover.cdn_url);
        progress.cover = Some(Cover { key: cover.key, cdn_url: cdn.clone(), confirmed: true });
        cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        Ok(cdn)
    }
}

fn token(secret: &Value) -> Result<String, ConnectorError> {
    secret["access_token"]
        .as_str()
        .map(String::from)
        .ok_or_else(|| ConnectorError::credentials("no Hashnode token is stored for this account"))
}

fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("{NAME}'s answer had no {what}"))
}

/// A request that failed without an answer. When it could have created something and was sent,
/// its outcome is unknown.
fn lost(e: &reqwest::Error, creates: bool) -> ConnectorError {
    if creates && !e.is_connect() && !e.is_builder() {
        ConnectorError::unknown(format!(
            "{NAME}: {}; the request may have arrived",
            crate::connectors::errors::plain(e)
        ))
        .hint("Check your Hashnode blog for the article before publishing again.")
    } else {
        ConnectorError::from_reqwest(NAME, e)
    }
}

/// Classify GraphQL errors by the first error's `extensions.code`, keeping Hashnode's messages.
fn graphql_error(errs: &[Value], retry_after: Option<u64>) -> ConnectorError {
    let messages: Vec<&str> = errs.iter().filter_map(|e| e["message"].as_str()).collect();
    let message = format!(
        "{NAME}: {}",
        if messages.is_empty() { "an error without a message".into() } else { messages.join("; ") }
    );
    let code = errs[0]["extensions"]["code"].as_str().unwrap_or("");
    let mut e = match code {
        "UNAUTHENTICATED" => ConnectorError::credentials(message).hint(format!(
            "Hashnode refused the token. Create a new personal access token under Account settings → Developer and connect again. Guide: {}",
            guide_url(GUIDE)
        )),
        "FORBIDDEN" => {
            let pro = messages.iter().any(|m| m.contains("Pro"));
            let e = ConnectorError::invalid(message);
            if pro {
                e.hint(format!(
                    "Hashnode's API needs a Pro plan on the publication: open the blog dashboard → Billing → Upgrade to Pro. Guide: {}",
                    guide_url(GUIDE)
                ))
            } else {
                e.hint("The token's user may not be allowed to publish to this publication.")
            }
        }
        "NOT_FOUND" | "BAD_USER_INPUT" | "GRAPHQL_VALIDATION_FAILED" | "GRAPHQL_PARSE_FAILED" => {
            ConnectorError::invalid(message)
        }
        "INTERNAL_SERVER_ERROR" | "TOO_MANY_REQUESTS" => ConnectorError::temporary(message),
        _ => ConnectorError::unknown(message),
    };
    e.retry_after = retry_after;
    e
}

/// A tag's slug as Hashnode writes them: lowercase letters and digits joined by hyphens.
pub fn tag_slug(tag: &str) -> String {
    let mut out = String::new();
    for c in tag.trim().to_lowercase().chars() {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// The host of a publication address or of what the person entered (`blog.example.com`,
/// `https://blog.example.com/`).
fn host_of(s: &str) -> String {
    let s = s.trim().to_lowercase();
    let s = s.split("://").nth(1).unwrap_or(&s).to_string();
    s.split(['/', '?', '#']).next().unwrap_or("").trim_start_matches("www.").to_string()
}

fn is_object_id(s: &str) -> bool {
    s.len() == 24 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn options(v: &Value) -> Result<HashnodeOptions, ConnectorError> {
    serde_json::from_value(v.clone())
        .map_err(|e| ConnectorError::invalid(format!("the Hashnode options are not valid: {e}")))
}

/// A problem when an address option is not an http(s) address.
fn address_problem(options: &Value, field: &str) -> Option<Problem> {
    let v = options.get(field)?.as_str()?.trim();
    if v.is_empty() {
        return None;
    }
    let ok =
        reqwest::Url::parse(v).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some());
    (!ok).then(|| {
        Problem::new("bad_address", format!("'{v}' is not a web address"))
            .at(format!("options.{field}"))
            .hint("Write the full address, starting with https://.")
    })
}

#[async_trait]
impl Connector for Hashnode {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "hashnode".into(),
            name: NAME.into(),
            summary: "Publishes articles with tags, a subtitle and a cover image to your Hashnode blog".into(),
            login: LoginKind::Credentials,
            login_fields: vec![
                Field::new(
                    "token",
                    "Personal access token",
                    FieldKind::Secret,
                    true,
                    "Create one on Hashnode under Account settings → Developer → Generate new token",
                ),
                Field::new(
                    "publication",
                    "Blog address or publication id",
                    FieldKind::Text,
                    true,
                    "The blog's address, like yourblog.hashnode.dev or your own domain, or its publication id (in the address of the blog's dashboard)",
                ),
            ],
            oauth: None,
            text: TextRules { max: 100_000, counting: Counting::Chars, required: true },
            media: MediaRules {
                kinds: vec![MediaKind::Image],
                max_images: 1,
                max_videos: 0,
                mix: false,
                max_image_bytes: 8 * MB,
                max_video_bytes: 0,
                max_video_secs: None,
                image_types: vec![
                    "image/jpeg".into(),
                    "image/png".into(),
                    "image/gif".into(),
                    "image/webp".into(),
                ],
                video_types: vec![],
                max_documents: 0,
                max_document_bytes: 0,
                documents_mix: false,
                public_links: vec![],
            },
            thread: None,
            processing_timeout_secs: 60,
            options_schema: options_schema::<HashnodeOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "Hashnode's API needs a Pro plan on the publication (since 2026-05-13): without it every request is refused, so Sendcast cannot connect or publish.".into(),
                "An attached image becomes the article's cover; images inside the article must already be online, written as markdown images with their address.".into(),
            ],
            setup_steps: vec![
                "On Hashnode open Account settings → Developer and choose Generate new token. Copy the token.".into(),
                "Note your blog's address (like yourblog.hashnode.dev or your own domain), or its publication id from the address of the blog's dashboard (hashnode.com/<publication id>/dashboard).".into(),
                "In Sendcast open Accounts → Connect → Hashnode and enter the token and the blog's address or id.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/hashnode.provider.ts (read at b4b7d80, 2026-12-05)".into(),
                "Postiz libraries/nestjs-libraries/src/integrations/social/hashnode.tags.ts (read at b4b7d80, 2026-12-05)".into(),
                "Postiz libraries/nestjs-libraries/src/dtos/posts/providers-settings/hashnode.settings.dto.ts (read at b4b7d80, 2026-12-05)".into(),
                "siar rust/src/providers/blogs.rs (read at b77f938, 2026-12-05)".into(),
            ],
            hosts: vec!["gql-beta.hashnode.com".into(), "the image upload address Hashnode returns for each cover".into()],
        }
    }

    async fn connect_credentials(
        &self,
        http: &reqwest::Client,
        fields: &Value,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let token = fields["token"].as_str().unwrap_or_default().trim().to_string();
        let wanted = fields["publication"].as_str().unwrap_or_default().trim().to_string();
        if token.is_empty() || wanted.is_empty() {
            return Err(ConnectorError::invalid("enter the token and the blog's address or publication id"));
        }
        let d = self.gql(http, &token, MY_PUBLICATIONS, json!({"first": PUBLICATIONS_READ}), false).await?;
        let me = &d["me"];
        if me["id"].as_str().is_none() {
            return Err(ConnectorError::credentials("Hashnode did not recognise the token"));
        }
        let username = me["username"].as_str().unwrap_or_default().to_string();
        let nodes: Vec<&Value> = me["publications"]["edges"]
            .as_array()
            .map(|a| a.iter().map(|e| &e["node"]).collect())
            .unwrap_or_default();
        let found = nodes.iter().find(|n| {
            let id = n["id"].as_str().unwrap_or_default();
            if is_object_id(&wanted) {
                id.eq_ignore_ascii_case(&wanted)
            } else {
                !host_of(&wanted).is_empty()
                    && host_of(n["url"].as_str().unwrap_or_default()) == host_of(&wanted)
            }
        });
        let Some(publication) = found else {
            let list: Vec<String> = nodes
                .iter()
                .map(|n| {
                    format!(
                        "{} ({}, id {})",
                        n["title"].as_str().unwrap_or("untitled"),
                        host_of(n["url"].as_str().unwrap_or_default()),
                        n["id"].as_str().unwrap_or_default()
                    )
                })
                .collect();
            let have = if list.is_empty() { "none".to_string() } else { list.join(", ") };
            return Err(ConnectorError::invalid(format!(
                "The publication '{wanted}' is not one of the Hashnode user @{username}'s publications (found: {have})"
            ))
            .hint(format!(
                "Enter the blog's address (like yourblog.hashnode.dev) or its publication id. The id is the part after hashnode.com/ in the address of the blog's dashboard. Guide: {}",
                guide_url(GUIDE)
            )));
        };
        let id = publication["id"].as_str().unwrap_or_default().to_string();
        // The publication query is limited to Pro publications, so this also checks the plan.
        self.gql(http, &token, PUBLICATION, json!({"id": id}), false).await?;
        Ok(vec![NewAccount {
            external_id: id.clone(),
            name: publication["title"].as_str().unwrap_or("Hashnode blog").to_string(),
            handle: (!username.is_empty()).then_some(username),
            picture: None,
            secret: json!({"access_token": token, "publication_id": id}),
            expires_in: None,
            has_refresh: false,
            settings: json!({}),
        }])
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        let token = token(secret)?;
        let d = self.gql(http, &token, ME, json!({}), false).await?;
        if d["me"]["id"].as_str().is_none() {
            return Err(ConnectorError::credentials("Hashnode did not recognise the token"));
        }
        let id = secret["publication_id"].as_str().unwrap_or(&account.external_id);
        self.gql(http, &token, PUBLICATION, json!({"id": id}), false).await.map(|_| ())
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let o = &content.options;
        let mut problems: Vec<Problem> = article::title_problem(o, "title", NAME, 0).into_iter().collect();
        if let Some(tags) = o.get("tags").and_then(Value::as_array) {
            if tags.len() > MAX_TAGS {
                problems.push(
                    Problem::new(
                        "too_many_tags",
                        format!("{NAME} takes at most {MAX_TAGS} tags; this article has {}", tags.len()),
                    )
                    .at("options.tags"),
                );
            }
            for (i, t) in tags.iter().enumerate() {
                if tag_slug(t.as_str().unwrap_or_default()).is_empty() {
                    problems.push(
                        Problem::new("bad_tag", "A tag needs at least one letter or digit")
                            .at(format!("options.tags[{i}]")),
                    );
                }
            }
        }
        problems.extend(address_problem(o, "canonical_url"));
        if let Some(part) = content.parts.first()
            && part.text.len() > MAX_MARKDOWN_BYTES
        {
            problems.push(
                Problem::new(
                    "article_too_large",
                    format!(
                        "{NAME} takes requests up to 100 KB, so an article body up to {} KB; this one is {} KB",
                        MAX_MARKDOWN_BYTES / 1024,
                        part.text.len().div_ceil(1024)
                    ),
                )
                .at("parts[0].text"),
            );
        }
        problems
    }

    /// The tags of the publication's 20 most recent articles, most used first. Hashnode's API has
    /// no list of all tags, so these are suggestions and any other tag can be typed.
    async fn choices(
        &self,
        cx: &ValidateCx<'_>,
        source: &str,
        _options: &Value,
    ) -> Result<Vec<Choice>, ConnectorError> {
        if source != "tags" {
            return Ok(vec![]);
        }
        let secret = cx.secret.unwrap_or(&Value::Null);
        let tok = token(secret)?;
        let id = secret["publication_id"].as_str().unwrap_or(&cx.account.external_id);
        let q = "query Tags($id: ObjectId!) { publication(id: $id) { posts(first: 20) { edges { node { tags { name slug } } } } } }";
        let data = self.gql(cx.http, &tok, q, json!({"id": id}), false).await?;
        let mut counted: Vec<(String, String, usize)> = vec![];
        for edge in data["publication"]["posts"]["edges"].as_array().into_iter().flatten() {
            for t in edge["node"]["tags"].as_array().into_iter().flatten() {
                let Some(slug) = t["slug"].as_str().filter(|s| !s.is_empty()) else { continue };
                match counted.iter_mut().find(|(s, _, _)| s == slug) {
                    Some(c) => c.2 += 1,
                    None => counted.push((slug.into(), t["name"].as_str().unwrap_or(slug).into(), 1)),
                }
            }
        }
        counted.sort_by_key(|c| std::cmp::Reverse(c.2));
        Ok(counted.into_iter().map(|(slug, name, _)| Choice::new(slug, name)).collect())
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let Some(done) = &progress.post {
            return Ok(Outcome::Published { id: done.id.clone(), url: Some(done.url.clone()) });
        }
        let o = options(&cx.content.options)?;
        let token = token(&cx.secret)?;
        let publication = cx.secret["publication_id"]
            .as_str()
            .map(String::from)
            .unwrap_or_else(|| cx.account.external_id.clone());
        let part = cx
            .content
            .parts
            .first()
            .cloned()
            .ok_or_else(|| ConnectorError::invalid("the target has no text"))?;
        let image = part.media.iter().find(|m| m.kind == MediaKind::Image).cloned();
        let cover = match &image {
            Some(f) => Some(self.cover(cx, &mut progress, f).await?),
            None => None,
        };
        let mut input = json!({
            "publicationId": publication,
            "title": o.title.trim(),
            "contentMarkdown": part.text,
        });
        if let Some(s) = o.subtitle.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            input["subtitle"] = json!(s);
        }
        let tags: Vec<Value> = o
            .tags
            .unwrap_or_default()
            .iter()
            .filter(|t| !tag_slug(t).is_empty())
            .map(|t| json!({"slug": tag_slug(t), "name": t.trim()}))
            .collect();
        if !tags.is_empty() {
            input["tags"] = json!(tags);
        }
        if let Some(c) = o.canonical_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            input["originalArticleURL"] = json!(c);
        }
        if let Some(c) = cover {
            input["coverImage"] = json!(c);
        }
        progress.posting = true;
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        let d = match self.gql(&cx.http, &token, PUBLISH, json!({"input": input}), true).await {
            Ok(d) => d,
            Err(e) => {
                if e.class != ErrorClass::Unknown {
                    // Refused, so no article exists: a retry may publish it.
                    progress.posting = false;
                    cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                }
                return Err(e);
            }
        };
        let post = &d["publishPost"]["post"];
        let id = post["id"].as_str().ok_or_else(|| missing("the new article's id"))?.to_string();
        let url = post["url"].as_str().unwrap_or_default().to_string();
        progress.post = Some(Done { id: id.clone(), url: url.clone() });
        progress.posting = false;
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        Ok(Outcome::Published { id, url: Some(url) })
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.posting && p.post.is_none()
    }
}

#[cfg(test)]
mod tests;
