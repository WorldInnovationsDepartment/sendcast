//! DEV and other Forem sites (design decision 6): a credentials login with an API key and the
//! Forem site's address (`https://dev.to` by default). A target is an article: its text is the
//! markdown body, sent as it is; the title, tags, canonical address, series and draft are options.
//! Guide: `docs/connectors/dev.md`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::error::Problem;

const NAME: &str = "DEV";
const GUIDE: &str = "docs/connectors/dev.md";
/// The Forem site used when the person leaves the address empty.
pub const DEFAULT_ADDRESS: &str = "https://dev.to";
/// The Forem API version this connector was checked against.
const ACCEPT: &str = "application/vnd.forem.api-v1+json";
/// Most tags an article may carry.
pub const MAX_TAGS: usize = 4;
const KEY_HINT: &str = "Create an API key on DEV under Settings → Extensions → DEV Community API Keys (on another Forem site, under its own settings) and enter it here, with the site's address if it is not https://dev.to. Guide: docs/connectors/dev.md";

/// The fields of a DEV article. The target's text is its markdown body.
#[derive(Debug, Default, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DevOptions {
    /// The article's title.
    pub title: String,
    /// Up to 4 tags, without the '#'.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// The address where the article was first published, for search engines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canonical_url: Option<String>,
    /// The name of a series; articles with the same series name are linked together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    /// Save the article as a draft on DEV instead of publishing it.
    #[serde(default)]
    pub draft: bool,
    /// A one-line description for previews and lists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The address of a cover image that is already online (DEV's API cannot upload images).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_image: Option<String>,
}

/// Saved around the one step that changes the platform.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// Set while the article is being created: if the answer is lost, it may exist.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    posting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    article: Option<Created>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Created {
    id: String,
    #[serde(default)]
    url: Option<String>,
}

/// What the account's sealed secret holds.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Forem {
    base_url: String,
    api_key: String,
}

impl Forem {
    fn from_secret(secret: &Value) -> Result<Forem, ConnectorError> {
        let forem: Forem = serde_json::from_value(secret.clone())
            .map_err(|_| ConnectorError::credentials("the DEV API key is not stored"))?;
        // Accounts connected before plain http was refused may still hold an http address.
        if !safe_to_send_key(&forem.base_url) {
            return Err(ConnectorError::credentials(format!(
                "{NAME}: '{}' is not an https address, so the API key is not sent to it",
                forem.base_url
            ))
            .hint("Reconnect the account with the site's https:// address."));
        }
        Ok(forem)
    }

    fn req(&self, method: reqwest::Method, http: &reqwest::Client, path: &str) -> reqwest::RequestBuilder {
        http.request(method, format!("{}/api/{path}", self.base_url))
            .header("api-key", &self.api_key)
            .header("accept", ACCEPT)
    }
}

/// The Forem site's address: `https://dev.to` when empty, `https://` added to a bare host,
/// trailing slashes removed, anything other than https refused. Plain http is accepted only on
/// this machine (`localhost`, `127.0.0.1`, `::1`): the API key goes with every request, and over
/// http anyone on the way could read it.
pub fn forem_address(input: &str) -> Result<String, ConnectorError> {
    let s = input.trim().trim_end_matches('/');
    if s.is_empty() {
        return Ok(DEFAULT_ADDRESS.into());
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
        .hint("The API key is sent with every request, so the site must use https. Enter its address as https://…")),
        Some(u) if u.query().is_none() && u.fragment().is_none() => Ok(with_scheme),
        _ => Err(ConnectorError::invalid(format!("'{}' is not an http or https address", input.trim()))
            .hint("Leave it empty for DEV, or enter the Forem site's address, like https://dev.to.")),
    }
}

/// Whether the API key may be sent to this address: https, or plain http on this machine.
fn safe_to_send_key(base_url: &str) -> bool {
    reqwest::Url::parse(base_url)
        .is_ok_and(|u| u.scheme() == "https" || (u.scheme() == "http" && is_loopback(&u)))
}

/// Tags as DEV takes them: trimmed, without a leading '#', empty ones dropped.
pub fn clean_tags(tags: &[String]) -> Vec<String> {
    tags.iter()
        .map(|t| t.trim().trim_start_matches('#').trim().to_string())
        .filter(|t| !t.is_empty())
        .collect()
}

fn is_web_address(s: &str) -> bool {
    reqwest::Url::parse(s.trim())
        .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
}

/// Send a request to the Forem API. Refusals carry the platform's `error` message. When `unsure`
/// (the request creates something) and the answer is lost after sending, the outcome is unknown.
async fn send(req: reqwest::RequestBuilder, unsure: bool) -> Result<Value, ConnectorError> {
    let lost = |e: &reqwest::Error| {
        if unsure && !e.is_connect() {
            ConnectorError::unknown(format!(
                "{NAME}: {}; the article may have been created before the answer was lost",
                crate::connectors::errors::plain(e)
            ))
            .hint("Check your DEV dashboard before retrying, so the article is not created twice.")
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
        let mut e = ConnectorError::from_status(NAME, status, &errors::said(None), retry_after);
        if let Ok(v) = serde_json::from_str::<Value>(&text)
            && let Some(m) = v["error"].as_str()
        {
            e.message = format!("{NAME} answered {status}: {}", errors::said(Some(m)));
            if m.contains("Canonical url has already been taken") {
                e.hint = Some("Another article on this site already uses this canonical address.".into());
            }
        }
        return Err(e);
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text)
        .map_err(|_| ConnectorError::unknown(format!("{NAME} sent an answer that is not JSON")))
}

fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("{NAME}'s answer had no {what}"))
}

fn id_string(v: &Value) -> Option<String> {
    v.as_u64().map(|n| n.to_string()).or_else(|| v.as_str().filter(|s| !s.is_empty()).map(String::from))
}

#[derive(Default)]
pub struct Dev;

impl Dev {
    async fn me(&self, http: &reqwest::Client, forem: &Forem) -> Result<Value, ConnectorError> {
        send(forem.req(reqwest::Method::GET, http, "users/me"), false).await
    }
}

#[async_trait]
impl Connector for Dev {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "dev".into(),
            name: NAME.into(),
            summary: "Publishes markdown articles with tags, a canonical address and a series to DEV or another Forem site".into(),
            login: LoginKind::Credentials,
            login_fields: vec![
                Field::new("api_key", "API key", FieldKind::Secret, true, "Created under Settings → Extensions → DEV Community API Keys"),
                Field::new(
                    "base_url",
                    "Forem site address",
                    FieldKind::Url,
                    false,
                    "Leave as https://dev.to unless you publish to another Forem site",
                )
                .default(json!(DEFAULT_ADDRESS)),
            ],
            oauth: None,
            text: TextRules { max: 1_000_000, counting: Counting::Chars, required: true },
            media: MediaRules::none(),
            thread: None,
            processing_timeout_secs: 60,
            options_schema: options_schema::<DevOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "DEV's API cannot upload images. A cover image must already be online (the main_image option takes its address), and images in the body are markdown links to addresses that are already online.".into(),
                "DEV allows at most 10 new articles in 30 seconds per key, and an article carries at most 4 tags.".into(),
            ],
            setup_steps: vec![
                "On DEV open Settings → Extensions, find DEV Community API Keys, enter a description such as \"Sendcast\" and choose Generate API Key. On another Forem site the same page is under its own settings.".into(),
                "Copy the key and enter it here. Leave the Forem site address as https://dev.to unless you publish to another Forem site.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/dev.to.provider.ts and libraries/nestjs-libraries/src/dtos/posts/providers-settings/dev.to.settings.dto.ts (read at b4b7d80, 2026-12-05)".into(),
                "siar rust/src/providers/blogs.rs and rust/src/meta/platforms.json (read at b77f938, 2026-12-05)".into(),
            ],
            hosts: vec!["dev.to".into(), ENTERED_ADDRESS.into()],
        }
    }

    async fn connect_credentials(
        &self,
        http: &reqwest::Client,
        fields: &Value,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let text = |k: &str| fields.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
        let base_url = forem_address(&text("base_url"))?;
        let api_key = text("api_key");
        if api_key.is_empty() {
            return Err(ConnectorError::invalid("The API key is missing").hint(KEY_HINT));
        }
        let forem = Forem { base_url, api_key };
        let me = self.me(http, &forem).await.map_err(|mut e| {
            match e.class {
                ErrorClass::Credentials => e.hint = Some(KEY_HINT.into()),
                ErrorClass::Invalid | ErrorClass::Unknown => {
                    e.class = ErrorClass::Invalid;
                    e.hint = Some(format!(
                        "No Forem API answered at {}. Check the site address, or leave it empty for DEV.",
                        forem.base_url
                    ));
                }
                ErrorClass::Temporary => {}
            }
            e
        })?;
        let id = id_string(&me["id"]).ok_or_else(|| {
            ConnectorError::invalid(format!("{} did not say who the key belongs to", forem.base_url))
                .hint("Check the site address, or leave it empty for DEV.")
        })?;
        let host = reqwest::Url::parse(&forem.base_url)
            .ok()
            .and_then(|u| u.host_str().map(String::from))
            .unwrap_or_else(|| forem.base_url.clone());
        let username = me["username"].as_str().map(String::from);
        Ok(vec![NewAccount {
            external_id: format!("{host}:{id}"),
            name: me["name"]
                .as_str()
                .filter(|n| !n.trim().is_empty())
                .map(String::from)
                .or_else(|| username.clone())
                .unwrap_or_else(|| host.clone()),
            handle: username,
            picture: me["profile_image"].as_str().map(String::from),
            secret: serde_json::to_value(&forem).unwrap_or_default(),
            expires_in: None,
            has_refresh: false,
            settings: json!({}),
        }])
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        _account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        let forem = Forem::from_secret(secret)?;
        self.me(http, &forem).await.map(|_| ()).map_err(|mut e| {
            if e.class == ErrorClass::Credentials {
                e.hint = Some(KEY_HINT.into());
            }
            e
        })
    }

    fn normalise_options(&self, options: &mut Value, _content: &TargetContent) {
        let Some(o) = options.as_object_mut() else { return };
        if let Some(tags) = o.get("tags").and_then(Value::as_array)
            && tags.iter().all(Value::is_string)
        {
            let raw: Vec<String> = tags.iter().filter_map(Value::as_str).map(String::from).collect();
            o.insert("tags".into(), json!(clean_tags(&raw)));
        }
    }

    fn warnings(&self, _account: &AccountView, content: &TargetContent) -> Vec<Problem> {
        let starts_with_front_matter = content
            .parts
            .first()
            .is_some_and(|p| p.text.trim_start().lines().next().map(str::trim_end) == Some("---"));
        if starts_with_front_matter {
            vec![Problem::new(
                "dev_front_matter",
                "The text starts with a front matter block (---). DEV reads it, and its title, tags and other fields replace this target's options",
            )
            .at("parts[0].text")
            .hint("Remove the block to use the options, or keep it on purpose.")]
        } else {
            vec![]
        }
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let mut problems = vec![];
        if let Some(p) = article::title_problem(&content.options, "title", NAME, 0) {
            problems.push(p);
        }
        let o: DevOptions = serde_json::from_value(content.options.clone()).unwrap_or_default();
        let tags = clean_tags(&o.tags);
        if tags.len() > MAX_TAGS {
            problems.push(
                Problem::new(
                    "too_many_tags",
                    format!("A {NAME} article takes at most {MAX_TAGS} tags; this one has {}", tags.len()),
                )
                .at("options.tags")
                .hint("Keep the four that matter most."),
            );
        }
        for field in ["canonical_url", "main_image"] {
            if let Some(v) =
                content.options.get(field).and_then(Value::as_str).filter(|v| !v.trim().is_empty())
                && !is_web_address(v)
            {
                problems.push(
                    Problem::new("bad_address", format!("'{v}' is not an http or https address"))
                        .at(format!("options.{field}")),
                );
            }
        }
        problems
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let Some(a) = &progress.article {
            return Ok(Outcome::Published { id: a.id.clone(), url: a.url.clone() });
        }
        let forem = Forem::from_secret(&cx.secret)?;
        let options = cx.content.options.clone();
        let o: DevOptions = serde_json::from_value(options.clone()).unwrap_or_default();
        let title = article::title(&options, "title")
            .ok_or_else(|| ConnectorError::invalid("A DEV article needs a title"))?;
        let tags = clean_tags(&o.tags);
        if tags.len() > MAX_TAGS {
            return Err(ConnectorError::invalid(format!("A DEV article takes at most {MAX_TAGS} tags")));
        }
        let text = cx.content.parts.first().map(|p| p.text.clone()).unwrap_or_default();
        let mut article = json!({
            "title": title,
            "body_markdown": text,
            "published": !o.draft,
        });
        if !tags.is_empty() {
            // API v1 documents tags as a comma-separated string.
            article["tags"] = json!(tags.join(","));
        }
        let fields = [
            ("canonical_url", &o.canonical_url),
            ("series", &o.series),
            ("description", &o.description),
            ("main_image", &o.main_image),
        ];
        for (k, v) in fields {
            if let Some(v) = v.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
                article[k] = json!(v);
            }
        }
        progress.posting = true;
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        let answer = send(
            forem.req(reqwest::Method::POST, &cx.http, "articles").json(&json!({"article": article})),
            true,
        )
        .await;
        match answer {
            Ok(a) => {
                let id = id_string(&a["id"]).ok_or_else(|| missing("the new article's id"))?;
                let url = a["url"].as_str().map(String::from);
                progress.article = Some(Created { id: id.clone(), url: url.clone() });
                progress.posting = false;
                cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                Ok(Outcome::Published { id, url })
            }
            Err(e) if e.class == ErrorClass::Unknown => Err(e),
            Err(e) => {
                // Refused, so no article exists: a retry may create it.
                progress.posting = false;
                cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                Err(e)
            }
        }
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.posting && p.article.is_none()
    }
}

#[cfg(test)]
mod tests;
