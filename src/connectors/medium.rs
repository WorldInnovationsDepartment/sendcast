//! Medium: an integration token the person already holds (Medium no longer issues new ones), and
//! stories through `POST /v1/users/{id}/posts` or `POST /v1/publications/{id}/posts` with tags, a
//! canonical address and a publish status. Guide: `docs/connectors/medium.md`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::error::Problem;

const NAME: &str = "Medium";
pub const API: &str = "https://api.medium.com";
const GUIDE: &str = "docs/connectors/medium.md";
/// Medium uses only the first three tags of a story (API documentation).
pub const MAX_TAGS: usize = 3;
/// Medium ignores tags longer than this.
pub const MAX_TAG_CHARS: usize = 25;
/// Medium ignores titles longer than this and makes one from the content.
pub const MAX_TITLE_CHARS: usize = 100;

/// Who can read the story once it is sent.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum MediumStatus {
    /// Published and listed.
    #[default]
    Public,
    /// Saved as a draft on Medium.
    Draft,
    /// Published, reachable only by its address.
    Unlisted,
}

impl MediumStatus {
    fn as_str(self) -> &'static str {
        match self {
            MediumStatus::Public => "public",
            MediumStatus::Draft => "draft",
            MediumStatus::Unlisted => "unlisted",
        }
    }
}

/// The options of a Medium story. The target's text is the markdown body.
#[derive(Debug, Default, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MediumOptions {
    /// The story's title (up to 100 characters).
    pub title: String,
    /// Tags; Medium uses at most 3, each up to 25 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// The address where the story first appeared, when it was published elsewhere first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canonical_url: Option<String>,
    /// public (default), draft or unlisted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<MediumStatus>,
    /// The id of a Medium publication to submit the story to, instead of your profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publication: Option<String>,
}

/// Saved around the one step that changes Medium.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// Set while the story is being sent: if the answer is lost, the story may exist.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    posting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

pub struct Medium {
    api: String,
}

impl Default for Medium {
    fn default() -> Self {
        Medium::new(API)
    }
}

impl Medium {
    /// A connector talking to a stand-in instead of Medium (tests).
    pub fn new(api: &str) -> Medium {
        Medium { api: api.trim_end_matches('/').into() }
    }

    fn url(&self, path: &str) -> String {
        format!("{}/v1/{path}", self.api)
    }

    async fn me(&self, http: &reqwest::Client, token: &str) -> Result<Value, ConnectorError> {
        send(http.get(self.url("me")).bearer_auth(token), false).await.map_err(token_hint)
    }
}

fn token(secret: &Value) -> Result<String, ConnectorError> {
    secret["access_token"]
        .as_str()
        .map(String::from)
        .ok_or_else(|| ConnectorError::credentials("no Medium token is stored for this account"))
}

/// Say what to do when Medium refuses the token: new tokens are not issued any more.
fn token_hint(e: ConnectorError) -> ConnectorError {
    if e.class != ErrorClass::Credentials {
        return e;
    }
    e.hint(format!(
        "Medium refused the integration token. Medium no longer issues new integration tokens, so only a token you already hold can be used; check it under Settings → Security and apps → Integration tokens. Guide: {}",
        guide_url(GUIDE)
    ))
}

/// Send a request to Medium. Errors keep Medium's own message (`{"errors":[{"message"}]}`).
/// `creates`: an answer lost after sending makes the outcome unknown.
async fn send(req: reqwest::RequestBuilder, creates: bool) -> Result<Value, ConnectorError> {
    let lost = |e: reqwest::Error| {
        if creates && !e.is_connect() && !e.is_builder() {
            ConnectorError::unknown(format!(
                "{NAME}: {}; the request may have arrived",
                crate::connectors::errors::plain(&e)
            ))
            .hint("Check your Medium stories and drafts before publishing again.")
        } else {
            ConnectorError::from_reqwest(NAME, &e)
        }
    };
    let resp = req.send().await.map_err(lost)?;
    let status = resp.status().as_u16();
    let retry_after = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    let text = crate::connectors::errors::read_text(resp).await.map_err(lost)?;
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        let messages: Vec<&str> = body["errors"]
            .as_array()
            .map(|a| a.iter().filter_map(|e| e["message"].as_str()).collect())
            .unwrap_or_default();
        let excerpt = if messages.is_empty() { text.clone() } else { messages.join("; ") };
        return Err(ConnectorError::from_status(NAME, status, &excerpt, retry_after));
    }
    if body.is_null() {
        return Err(ConnectorError::unknown(format!("{NAME} sent an answer that is not JSON")));
    }
    Ok(body["data"].clone())
}

fn options(v: &Value) -> Result<MediumOptions, ConnectorError> {
    serde_json::from_value(v.clone())
        .map_err(|e| ConnectorError::invalid(format!("the Medium options are not valid: {e}")))
}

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
impl Connector for Medium {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "medium".into(),
            name: NAME.into(),
            summary: "Publishes stories with tags to your Medium profile or a publication you write for".into(),
            login: LoginKind::Credentials,
            login_fields: vec![Field::new(
                "token",
                "Integration token",
                FieldKind::Secret,
                true,
                "An integration token you already hold, from Medium's Settings → Security and apps → Integration tokens",
            )],
            oauth: None,
            text: TextRules { max: 100_000, counting: Counting::Chars, required: true },
            media: MediaRules::none(),
            thread: None,
            processing_timeout_secs: 60,
            options_schema: options_schema::<MediumOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "Medium no longer issues integration tokens to new users and accepts no new API integrations. Only someone who already holds an integration token can connect.".into(),
                "Medium no longer supports its API: it may stop working without notice.".into(),
                "Attachments are not sent. Images inside the story must already be online, written as markdown images with their address.".into(),
                "In a publication where you are a writer, not an editor, Medium only accepts drafts, which wait for an editor.".into(),
            ],
            setup_steps: vec![
                "On Medium open Settings → Security and apps → Integration tokens and copy a token you already hold (or create one, if Medium still offers it to your account).".into(),
                "In Sendcast open Accounts → Connect → Medium and enter the token.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/medium.provider.ts (read at b4b7d80, 2026-12-05)".into(),
                "Postiz libraries/nestjs-libraries/src/dtos/posts/providers-settings/medium.settings.dto.ts (read at b4b7d80, 2026-12-05)".into(),
                "siar rust/src/providers/blogs.rs (read at b77f938, 2026-12-05)".into(),
            ],
            hosts: vec!["api.medium.com".into()],
        }
    }

    async fn connect_credentials(
        &self,
        http: &reqwest::Client,
        fields: &Value,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let token = fields["token"].as_str().unwrap_or_default().trim().to_string();
        if token.is_empty() {
            return Err(ConnectorError::invalid("enter the integration token"));
        }
        let me = self.me(http, &token).await?;
        let id = me["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ConnectorError::unknown(format!("{NAME}'s answer had no user id")))?;
        Ok(vec![NewAccount {
            external_id: id.to_string(),
            name: me["name"].as_str().unwrap_or("Medium").to_string(),
            handle: me["username"].as_str().map(String::from),
            picture: me["imageUrl"].as_str().filter(|s| !s.is_empty()).map(String::from),
            secret: json!({"access_token": token, "user_id": id}),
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
        self.me(http, &token(secret)?).await.map(|_| ())
    }

    async fn validate(&self, cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let o = &content.options;
        let mut problems: Vec<Problem> =
            article::title_problem(o, "title", NAME, MAX_TITLE_CHARS).into_iter().collect();
        if let Some(tags) = o.get("tags").and_then(Value::as_array) {
            if tags.len() > MAX_TAGS {
                problems.push(
                    Problem::new(
                        "too_many_tags",
                        format!("{NAME} uses at most {MAX_TAGS} tags; this story has {}", tags.len()),
                    )
                    .at("options.tags")
                    .hint("Medium ignores the tags after the third, so keep the three that matter most."),
                );
            }
            for (i, t) in tags.iter().enumerate() {
                let n = t.as_str().unwrap_or_default().trim().chars().count();
                if n == 0 || n > MAX_TAG_CHARS {
                    problems.push(
                        Problem::new(
                            "bad_tag",
                            format!("{NAME} takes tags of 1 to {MAX_TAG_CHARS} characters; this one has {n}"),
                        )
                        .at(format!("options.tags[{i}]")),
                    );
                }
            }
        }
        problems.extend(address_problem(o, "canonical_url"));
        // The schema's enum sits inside an `anyOf` (the option may be left out), so check it here.
        if let Some(v) = o.get("status").filter(|v| !v.is_null())
            && serde_json::from_value::<MediumStatus>(v.clone()).is_err()
        {
            problems.push(
                Problem::new(
                    "bad_option",
                    format!("'status' must be one of public, draft, unlisted, not {v}"),
                )
                .at("options.status"),
            );
        }
        // With the token at hand, check the person may post to the publication with this status.
        let publication =
            o.get("publication").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
        if let (Some(pid), Some(secret)) = (publication, cx.secret)
            && let (Ok(token), Some(user)) = (token(secret), secret["user_id"].as_str())
            && let Ok(list) = send(
                cx.http.get(self.url(&format!("publications/{pid}/contributors"))).bearer_auth(&token),
                false,
            )
            .await
        {
            let role = list
                .as_array()
                .and_then(|a| a.iter().find(|c| c["userId"].as_str() == Some(user)))
                .map(|c| c["role"].as_str().unwrap_or_default().to_string());
            let status = o.get("status").and_then(Value::as_str).unwrap_or("public");
            match role.as_deref() {
                None => problems.push(
                    Problem::new(
                        "not_a_contributor",
                        format!("You are not an editor or writer of the Medium publication {pid}"),
                    )
                    .at("options.publication"),
                ),
                Some("writer") if status != "draft" => problems.push(
                    Problem::new(
                        "writer_drafts_only",
                        "You are a writer in this publication, so Medium only accepts drafts there",
                    )
                    .at("options.status")
                    .hint("Set status to draft; an editor of the publication then publishes it."),
                ),
                _ => {}
            }
        }
        problems
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let (Some(id), Some(url)) = (&progress.id, &progress.url) {
            return Ok(Outcome::Published { id: id.clone(), url: Some(url.clone()) });
        }
        let o = options(&cx.content.options)?;
        let token = token(&cx.secret)?;
        let text = cx.content.parts.first().map(|p| p.text.clone()).unwrap_or_default();
        let title = o.title.trim().to_string();
        // Medium shows the content as written: the title becomes its first heading.
        let mut body = json!({
            "title": title,
            "contentFormat": "markdown",
            "content": format!("# {title}\n\n{text}"),
            "publishStatus": o.status.unwrap_or_default().as_str(),
        });
        let tags: Vec<String> = o
            .tags
            .unwrap_or_default()
            .iter()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        if !tags.is_empty() {
            body["tags"] = json!(tags);
        }
        if let Some(c) = o.canonical_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            body["canonicalUrl"] = json!(c);
        }
        let path = match o.publication.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(p) => format!("publications/{p}/posts"),
            None => {
                let user = cx.secret["user_id"].as_str().unwrap_or(&cx.account.external_id).to_string();
                format!("users/{user}/posts")
            }
        };
        progress.posting = true;
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        let answer = send(cx.http.post(self.url(&path)).bearer_auth(&token).json(&body), true).await;
        let post = match answer {
            Ok(p) => p,
            Err(e) => {
                if e.class != ErrorClass::Unknown {
                    progress.posting = false;
                    cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                }
                return Err(token_hint(e));
            }
        };
        let id = post["id"]
            .as_str()
            .ok_or_else(|| ConnectorError::unknown(format!("{NAME}'s answer had no story id")))?
            .to_string();
        let url = post["url"].as_str().unwrap_or_default().to_string();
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
