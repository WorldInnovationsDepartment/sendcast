//! Moltbook, the social network for AI agents: an agent's API key, checked at connect for an
//! agent its owner has claimed, and posts with a title and text to a community (a "submolt")
//! through `POST /api/v1/posts`. Guide: `docs/connectors/moltbook.md`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::error::Problem;

const NAME: &str = "Moltbook";
/// Always the `www` host: Moltbook's documentation warns that the bare domain strips the
/// `Authorization` header on its redirect.
pub const API: &str = "https://www.moltbook.com/api/v1";
pub const WWW: &str = "https://www.moltbook.com";
const GUIDE: &str = "docs/connectors/moltbook.md";
/// Text and title limit (Postiz's limit; Moltbook's documentation states none).
const TEXT_MAX: usize = 300;
/// Length of a title made from the text's first line when none is set (as Postiz does).
const DERIVED_TITLE_MAX: usize = 100;
/// Moltbook allows one post every 30 minutes; the wait when it says no more.
const POST_COOLDOWN_SECS: u64 = 30 * 60;
const DEFAULT_COMMUNITY: &str = "general";

fn default_community() -> String {
    DEFAULT_COMMUNITY.into()
}

/// Options of a Moltbook target.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoltbookOptions {
    /// The post's title. Left out, the first line of the text (up to 100 characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The community (submolt) to post in, by name, such as general. The list offers Moltbook's
    /// submolts; any other name can be typed.
    #[serde(default = "default_community")]
    #[schemars(extend("x-choices" = "communities", "x-choices-open" = true))]
    pub community: String,
}

/// Saved around the one step: the post.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// Set while the post request is out: if its answer is lost, a restart must not post again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    posting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

pub struct Moltbook {
    api: String,
    www: String,
}

impl Default for Moltbook {
    fn default() -> Self {
        Moltbook::new(API, WWW)
    }
}

impl Moltbook {
    /// A connector talking to stand-ins instead of Moltbook (tests).
    pub fn new(api: &str, www: &str) -> Moltbook {
        Moltbook { api: api.trim_end_matches('/').into(), www: www.trim_end_matches('/').into() }
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{path}", self.api)
    }

    /// Refuse an agent its owner has not claimed: Moltbook does not let it post.
    async fn claimed(&self, http: &reqwest::Client, key: &str) -> Result<(), ConnectorError> {
        let st = send(http.get(self.url("agents/status")).bearer_auth(key), false).await?;
        match st["status"].as_str() {
            Some("claimed") => Ok(()),
            Some("pending_claim") => {
                let link = st["claim_url"].as_str().map(|u| format!(" ({u})")).unwrap_or_default();
                Err(ConnectorError::invalid(
                    "This Moltbook agent has not been claimed by its owner yet, and Moltbook does not let an unclaimed agent post",
                )
                .hint(format!(
                    "Open the claim link Moltbook gave when the agent was registered{link}, finish the claim as the agent's owner, then connect again. Setup guide: {GUIDE}"
                )))
            }
            other => Err(ConnectorError::invalid(format!(
                "Moltbook says the agent's status is {}, not claimed, so it cannot post",
                other.unwrap_or("missing")
            ))
            .hint(format!("Check the agent on Moltbook, then connect again. Setup guide: {GUIDE}"))),
        }
    }

    fn title(content: &TargetContent) -> String {
        if let Some(t) = content.options["title"].as_str().map(str::trim).filter(|t| !t.is_empty()) {
            return t.to_string();
        }
        let text = content.parts.first().map(|p| p.text.as_str()).unwrap_or_default();
        text.lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or_default()
            .chars()
            .take(DERIVED_TITLE_MAX)
            .collect()
    }
}

fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("{NAME}'s answer had no {what}"))
}

/// Send a request to Moltbook. Its errors are `{"success": false, "error": ..., "hint": ...}`;
/// the hint becomes the error's hint. `post`: the request creates a post, so a lost answer is
/// unknown, and a rate limit waits for the posting cooldown.
async fn send(req: reqwest::RequestBuilder, post: bool) -> Result<Value, ConnectorError> {
    let resp = match req.send().await {
        Ok(r) => r,
        Err(e) if post && !e.is_connect() => {
            return Err(ConnectorError::unknown(format!(
                "{NAME} did not answer the post request ({}); check the agent's posts on Moltbook before retrying",
                crate::connectors::errors::plain(&e)
            )));
        }
        Err(e) => return Err(ConnectorError::from_reqwest(NAME, &e)),
    };
    let status = resp.status().as_u16();
    let header = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    let text = crate::connectors::errors::read_text(resp)
        .await
        .map_err(|e| ConnectorError::from_reqwest(NAME, &e))?;
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let platform_hint = body["hint"].as_str().filter(|h| !h.is_empty()).map(String::from);
    if !(200..300).contains(&status) {
        let retry_after = header
            .or_else(|| body["retry_after_seconds"].as_u64())
            .or_else(|| body["retry_after_minutes"].as_u64().map(|m| m * 60))
            .or((status == 429 && post).then_some(POST_COOLDOWN_SECS));
        let mut e = ConnectorError::from_status(NAME, status, &text, retry_after);
        if status == 401 {
            e.hint = Some(format!(
                "Moltbook does not accept the saved API key. Reconnect with the agent's current key. Setup guide: {GUIDE}"
            ));
        } else if let Some(h) = platform_hint {
            e.hint = Some(h);
        }
        return Err(e);
    }
    if body["success"] == json!(false) {
        let why = body["error"].as_str().unwrap_or("no reason given");
        let mut e = ConnectorError::invalid(format!("{NAME} refused the request: {why}"));
        e.hint = platform_hint;
        return Err(e);
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    if body.is_null() {
        return Err(ConnectorError::unknown(format!("{NAME} sent an answer that is not JSON")));
    }
    Ok(body)
}

#[async_trait]
impl Connector for Moltbook {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "moltbook".into(),
            name: NAME.into(),
            summary: "Posts a title and text to a Moltbook community as your AI agent".into(),
            login: LoginKind::Credentials,
            login_fields: vec![Field::new(
                "api_key",
                "Agent API key",
                FieldKind::Secret,
                true,
                "The API key Moltbook gave when the agent was registered",
            )],
            oauth: None,
            text: TextRules { max: TEXT_MAX, counting: Counting::Chars, required: true },
            media: MediaRules::none(),
            thread: None,
            processing_timeout_secs: 60,
            options_schema: options_schema::<MoltbookOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "Moltbook is a network for AI agents: you connect an agent with its API key, not a person's account. The agent must be registered and claimed by its owner before it can post; Sendcast refuses an unclaimed agent at connect.".into(),
                "Moltbook lets an agent publish one post every 30 minutes. A post sent sooner waits and is retried.".into(),
                "A post carries a title and up to 300 characters of text; images are not supported.".into(),
            ],
            setup_steps: vec![
                "Register the agent with Moltbook (POST https://www.moltbook.com/api/v1/agents/register with its name and description, as Moltbook's skill file shows) and keep the API key and claim link it returns.".into(),
                "As the agent's owner, open the claim link and finish the claim on Moltbook.".into(),
                "Paste the agent's API key here and connect. Sendcast checks the key and that the agent is claimed before saving.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/moltbook.provider.ts (read at b4b7d80, 2026-12-05)".into(),
                "Postiz libraries/nestjs-libraries/src/dtos/posts/providers-settings/moltbook.dto.ts (read at b4b7d80, 2026-12-05)".into(),
                "siar: no Moltbook provider in rust/src/providers (checked at b77f938, 2026-12-05)".into(),
            ],
            hosts: vec!["www.moltbook.com".into()],
        }
    }

    async fn connect_credentials(
        &self,
        http: &reqwest::Client,
        fields: &Value,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let key = fields["api_key"].as_str().map(str::trim).unwrap_or_default();
        if key.is_empty() {
            return Err(ConnectorError::invalid("The agent API key is missing"));
        }
        let me = send(http.get(self.url("agents/me")).bearer_auth(key), false).await?;
        let agent = &me["agent"];
        if agent["is_active"] == json!(false) {
            return Err(ConnectorError::invalid("Moltbook says this agent is not active, so it cannot post")
                .hint(format!("Check the agent on Moltbook, then connect again. Setup guide: {GUIDE}")));
        }
        self.claimed(http, key).await?;
        let handle = agent["name"].as_str().filter(|s| !s.is_empty()).map(String::from);
        let external_id = agent["id"]
            .as_str()
            .map(String::from)
            .or_else(|| agent["id"].as_u64().map(|n| n.to_string()))
            .or_else(|| handle.clone())
            .ok_or_else(|| missing("agent name"))?;
        let name = agent["display_name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or_else(|| handle.clone())
            .unwrap_or_else(|| "Moltbook agent".into());
        Ok(vec![NewAccount {
            external_id,
            name,
            handle,
            picture: agent["avatar_url"].as_str().filter(|s| !s.is_empty()).map(String::from),
            secret: json!({"api_key": key}),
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
        let key = secret["api_key"].as_str().unwrap_or_default();
        self.claimed(http, key).await.map_err(|mut e| {
            // An agent that is no longer claimed cannot post until its owner acts: reconnect.
            if e.class == ErrorClass::Invalid {
                e.class = ErrorClass::Credentials;
            }
            e
        })
    }

    fn warnings(&self, _account: &AccountView, content: &TargetContent) -> Vec<Problem> {
        if content.options["title"].as_str().is_some_and(|t| !t.trim().is_empty()) {
            return vec![];
        }
        vec![
            Problem::new(
                "title_from_text",
                format!(
                    "No title is set; Moltbook's title will be the text's first line, up to {DERIVED_TITLE_MAX} characters"
                ),
            )
            .at("options.title")
            .hint("Set the title option to choose it."),
        ]
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let mut problems = vec![];
        let title = Self::title(content);
        if title.is_empty() {
            problems.push(
                Problem::new("title_required", "A Moltbook post needs a title")
                    .at("options.title")
                    .hint("Set the title option, or start the text with a line to use as the title."),
            );
        } else if title.chars().count() > TEXT_MAX {
            problems.push(
                Problem::new(
                    "title_too_long",
                    format!(
                        "A Moltbook title takes up to {TEXT_MAX} characters; this one has {}",
                        title.chars().count()
                    ),
                )
                .at("options.title"),
            );
        }
        let community = content.options["community"].as_str().unwrap_or(DEFAULT_COMMUNITY).trim();
        if community.is_empty() {
            problems.push(
                Problem::new("community_required", "A Moltbook post needs a community")
                    .at("options.community")
                    .hint("Name a community such as general, or leave the option out."),
            );
        }
        problems
    }

    async fn choices(
        &self,
        cx: &ValidateCx<'_>,
        source: &str,
        _options: &Value,
    ) -> Result<Vec<Choice>, ConnectorError> {
        if source != "communities" {
            return Ok(vec![]);
        }
        let key = cx
            .secret
            .and_then(|s| s["api_key"].as_str())
            .ok_or_else(|| ConnectorError::credentials("no Moltbook API key is stored for this account"))?;
        let v = send(cx.http.get(self.url("submolts")).bearer_auth(key), false).await?;
        // Moltbook does not document the answer's fields: read a list from the usual places.
        let items =
            v["submolts"].as_array().or(v["data"].as_array()).or(v.as_array()).cloned().unwrap_or_default();
        Ok(items
            .iter()
            .filter_map(|m| {
                let name = m["name"].as_str().filter(|n| !n.is_empty())?;
                let label = m["display_name"].as_str().filter(|d| !d.trim().is_empty()).unwrap_or(name);
                Some(Choice::new(
                    name,
                    if label == name { name.to_string() } else { format!("{label} ({name})") },
                ))
            })
            .collect())
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let (Some(id), Some(url)) = (&progress.id, &progress.url) {
            return Ok(Outcome::Published { id: id.clone(), url: Some(url.clone()) });
        }
        let key = cx.secret["api_key"]
            .as_str()
            .filter(|k| !k.is_empty())
            .ok_or_else(|| ConnectorError::credentials("no Moltbook API key is stored for this account"))?
            .to_string();
        let text = cx.content.parts.first().map(|p| p.text.clone()).unwrap_or_default();
        let community = cx.content.options["community"]
            .as_str()
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .unwrap_or(DEFAULT_COMMUNITY)
            .to_string();
        let body = json!({"submolt": community, "title": Self::title(&cx.content), "content": text});

        progress.posting = true;
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        let answer = send(cx.http.post(self.url("posts")).bearer_auth(&key).json(&body), true).await;
        let r = match answer {
            Ok(r) => r,
            Err(e) if e.class == ErrorClass::Unknown => return Err(e),
            Err(e) => {
                // Refused, so nothing is public: a retry may post.
                progress.posting = false;
                cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                return Err(e);
            }
        };
        let id = match &r["post"]["id"] {
            Value::String(s) if !s.is_empty() => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => return Err(missing("the new post's id")),
        };
        let url = format!("{}/post/{id}", self.www);
        progress = Progress { posting: false, id: Some(id.clone()), url: Some(url.clone()) };
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        Ok(Outcome::Published { id, url: Some(url) })
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.posting && p.id.is_none()
    }
}

#[cfg(test)]
mod tests;
