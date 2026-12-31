//! Listmonk: a self-hosted newsletter manager. The person enters their instance's address, an API
//! user and its token; each target becomes a campaign (`POST /api/campaigns`) to the chosen lists,
//! started at once (`PUT /api/campaigns/{id}/status`) or left as a draft. Guide:
//! `docs/connectors/listmonk.md`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::error::Problem;

const NAME: &str = "Listmonk";
const GUIDE: &str = "docs/connectors/listmonk.md";

/// What happens to the campaign once it is created.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ListmonkStatus {
    /// Start sending at once.
    #[default]
    Send,
    /// Leave the campaign as a draft in Listmonk.
    Draft,
}

/// The options of a Listmonk campaign. The target's text is the markdown body.
#[derive(Debug, Default, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListmonkOptions {
    /// The email's subject.
    pub subject: String,
    /// The lists to send to, chosen from the instance's lists (their ids).
    #[serde(default, deserialize_with = "list_ids_in")]
    #[schemars(extend("items" = {"type": ["integer", "string"], "x-choices": "lists"}))]
    pub lists: Vec<u64>,
    /// send (default) starts the campaign at once; draft leaves it in Listmonk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<ListmonkStatus>,
    /// The campaign's name in Listmonk; the subject when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Saved after each step: the campaign, then its start.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// Set while the campaign is being created: if the answer is lost, it may exist.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    creating: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    campaign: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    uuid: Option<String>,
    /// Set while the start is being sent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    starting: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    started: bool,
}

#[derive(Default)]
pub struct Listmonk;

struct Login {
    base: String,
    auth: String,
}

fn login(secret: &Value) -> Result<Login, ConnectorError> {
    let base = secret["base_url"].as_str().unwrap_or_default();
    let user = secret["api_user"].as_str().unwrap_or_default();
    let token = secret["token"].as_str().unwrap_or_default();
    if base.is_empty() || user.is_empty() || token.is_empty() {
        return Err(ConnectorError::credentials(
            "no Listmonk API user and token are stored for this account",
        ));
    }
    crate::connectors::check_stored_server(NAME, base, PlainHttp::PrivateNetwork)?;
    Ok(Login { base: base.into(), auth: format!("token {user}:{token}") })
}

/// The instance address as entered, without a trailing slash or a pasted `/admin` part.
fn base_url(entered: &str) -> Result<String, ConnectorError> {
    let mut b = entered.trim().trim_end_matches('/').to_string();
    for suffix in ["/admin", "/api"] {
        if let Some(s) = b.strip_suffix(suffix) {
            b = s.to_string();
        }
    }
    // A query or a fragment would swallow the API path added to the address.
    let url = reqwest::Url::parse(&b).ok().filter(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.host().is_some()
            && u.query().is_none()
            && u.fragment().is_none()
            && u.username().is_empty()
            && u.password().is_none()
    });
    let Some(url) = url else {
        return Err(ConnectorError::invalid(format!("'{}' is not a web address", entered.trim()))
            .hint("Enter the address you open Listmonk at, like https://newsletter.example.com."));
    };
    crate::connectors::check_server(&url, PlainHttp::PrivateNetwork)?;
    Ok(b)
}

fn host(base: &str) -> String {
    reqwest::Url::parse(base).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_else(|| base.into())
}

/// Send a request to the instance. Errors keep Listmonk's `message`. A 403 is how Listmonk refuses
/// a token or a permission, so it is a credentials error. `creates`: an answer lost after sending
/// makes the outcome unknown.
async fn send(req: reqwest::RequestBuilder, creates: bool) -> Result<Value, ConnectorError> {
    let lost = |e: reqwest::Error| {
        if creates && !e.is_connect() && !e.is_builder() {
            ConnectorError::unknown(format!(
                "{NAME}: {}; the request may have arrived",
                crate::connectors::errors::plain(&e)
            ))
            .hint("Check the campaigns in Listmonk before publishing again.")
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
        let excerpt = errors::said(body["message"].as_str());
        let mut e = ConnectorError::from_status(NAME, status, &excerpt, retry_after);
        if status == 401 || status == 403 {
            e.class = ErrorClass::Credentials;
            e.hint = Some(format!(
                "Check the API user and token under Admin → Users in Listmonk; the user's role needs permission to read lists and manage campaigns. Guide: {}",
                guide_url(GUIDE)
            ));
        }
        return Err(e);
    }
    if body.is_null() {
        return Err(ConnectorError::unknown(format!("{NAME} sent an answer that is not JSON")));
    }
    Ok(body["data"].clone())
}

/// The instance's lists, from either answer shape (`data.results` or `data`).
fn list_items(data: &Value) -> Vec<Value> {
    data["results"].as_array().or(data.as_array()).cloned().unwrap_or_default()
}

/// A list id given as a number or as its digits (the composer sends the chosen values as text).
fn list_id(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

fn list_ids_in<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<u64>, D::Error> {
    let raw: Vec<Value> = Deserialize::deserialize(d)?;
    raw.iter()
        .map(|v| list_id(v).ok_or_else(|| serde::de::Error::custom(format!("{v} is not a list id"))))
        .collect()
}

fn options(v: &Value) -> Result<ListmonkOptions, ConnectorError> {
    serde_json::from_value(v.clone())
        .map_err(|e| ConnectorError::invalid(format!("the Listmonk options are not valid: {e}")))
}

#[async_trait]
impl Connector for Listmonk {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "listmonk".into(),
            name: NAME.into(),
            summary: "Sends a post as an email campaign to your Listmonk lists, or leaves it as a draft".into(),
            login: LoginKind::Credentials,
            login_fields: vec![
                Field::new(
                    "base_url",
                    "Listmonk address",
                    FieldKind::Url,
                    true,
                    "The address you open Listmonk at, like https://newsletter.example.com",
                ),
                Field::new(
                    "api_user",
                    "API user",
                    FieldKind::Text,
                    true,
                    "The name of an API user created under Admin → Users",
                ),
                Field::new("token", "API token", FieldKind::Secret, true, "The token Listmonk showed when the API user was created"),
            ],
            oauth: None,
            text: TextRules { max: 1_000_000, counting: Counting::Chars, required: true },
            media: MediaRules::none(),
            thread: None,
            processing_timeout_secs: 60,
            options_schema: options_schema::<ListmonkOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "You need your own Listmonk instance with API users (Admin → Users), and an API user whose role may read lists and manage campaigns.".into(),
                "With status send, the campaign goes out to every subscriber of the chosen lists as soon as it is published; use draft to check it in Listmonk first.".into(),
                "Attachments are not sent. Images in the email must already be online, written as markdown images with their address.".into(),
            ],
            setup_steps: vec![
                "In Listmonk open Admin → Users → New, choose the type API, and give it a role that may read lists (lists:get_all) and manage campaigns (campaigns:manage, campaigns:send). Copy the token it shows.".into(),
                "In Sendcast open Accounts → Connect → Listmonk and enter the Listmonk address, the API user's name and the token.".into(),
                "Each target chooses its lists in the composer from your instance's lists (agents: sendcast list-option-values --option lists).".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/listmonk.provider.ts (read at b4b7d80, 2026-12-05)".into(),
                "Postiz libraries/nestjs-libraries/src/dtos/posts/providers-settings/listmonk.dto.ts (read at b4b7d80, 2026-12-05)".into(),
                "siar: no Listmonk provider (searched rust/src at b77f938, 2026-12-05)".into(),
            ],
            hosts: vec![ENTERED_ADDRESS.into()],
        }
    }

    async fn connect_credentials(
        &self,
        http: &reqwest::Client,
        fields: &Value,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let base = base_url(fields["base_url"].as_str().unwrap_or_default())?;
        let user = fields["api_user"].as_str().unwrap_or_default().trim().to_string();
        let token = fields["token"].as_str().unwrap_or_default().trim().to_string();
        if user.is_empty() || token.is_empty() {
            return Err(ConnectorError::invalid("enter the API user and its token"));
        }
        let secret = json!({"base_url": base, "api_user": user, "token": token});
        let l = login(&secret)?;
        send(
            http.get(format!("{}/api/lists", l.base))
                .query(&[("per_page", "1")])
                .header("authorization", &l.auth),
            false,
        )
        .await?;
        let h = host(&base);
        Ok(vec![NewAccount {
            external_id: format!("{h}:{user}"),
            name: format!("Listmonk ({h})"),
            handle: Some(user),
            picture: None,
            secret,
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
        let l = login(secret)?;
        send(
            http.get(format!("{}/api/lists", l.base))
                .query(&[("per_page", "1")])
                .header("authorization", &l.auth),
            false,
        )
        .await
        .map(|_| ())
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let o = &content.options;
        let mut problems: Vec<Problem> = vec![];
        if article::title(o, "subject").is_none() {
            problems.push(
                Problem::new("subject_required", "A Listmonk campaign needs a subject")
                    .at("options.subject")
                    .hint("Set the subject option for this target."),
            );
        }
        // The schema's enum sits inside an `anyOf` (the option may be left out), so check it here.
        if let Some(v) = o.get("status").filter(|v| !v.is_null())
            && serde_json::from_value::<ListmonkStatus>(v.clone()).is_err()
        {
            problems.push(
                Problem::new("bad_option", format!("'status' must be send or draft, not {v}"))
                    .at("options.status"),
            );
        }
        let lists: Vec<u64> = o
            .get("lists")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(list_id).collect())
            .unwrap_or_default();
        if lists.is_empty() {
            problems.push(
                Problem::new("lists_required", "A Listmonk campaign needs at least one list")
                    .at("options.lists")
                    .hint("Set the lists option to the ids of the lists to send to, as shown on Listmonk's Lists page."),
            );
        }
        // Ids the instance does not have are refused by the shared check against the listed values.
        problems
    }

    async fn choices(
        &self,
        cx: &ValidateCx<'_>,
        source: &str,
        _options: &Value,
    ) -> Result<Vec<Choice>, ConnectorError> {
        if source != "lists" {
            return Ok(vec![]);
        }
        let l = login(cx.secret.unwrap_or(&Value::Null))?;
        let data = send(
            cx.http
                .get(format!("{}/api/lists", l.base))
                .query(&[("per_page", "all"), ("minimal", "true")])
                .header("authorization", &l.auth),
            false,
        )
        .await?;
        Ok(list_items(&data)
            .iter()
            .filter_map(|l| {
                let id = l["id"].as_u64()?;
                let name = l["name"].as_str().unwrap_or_default();
                let count =
                    l["subscriber_count"].as_u64().map(|n| format!(", {n} subscribers")).unwrap_or_default();
                Some(Choice::new(id.to_string(), format!("{name} ({id}{count})")))
            })
            .collect())
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        let o = options(&cx.content.options)?;
        let l = login(&cx.secret)?;
        let send_now = o.status.unwrap_or_default() == ListmonkStatus::Send;
        if progress.campaign.is_none() {
            let subject = o.subject.trim().to_string();
            let name =
                o.name.as_deref().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(&subject).to_string();
            let body = json!({
                "name": name,
                "subject": subject,
                "lists": o.lists,
                "type": "regular",
                "content_type": "markdown",
                "body": cx.content.parts.first().map(|p| p.text.clone()).unwrap_or_default(),
            });
            progress.creating = true;
            cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
            let answer = send(
                cx.http
                    .post(format!("{}/api/campaigns", l.base))
                    .header("authorization", &l.auth)
                    .json(&body),
                true,
            )
            .await;
            let c = match answer {
                Ok(c) => c,
                Err(e) => {
                    if e.class != ErrorClass::Unknown {
                        progress.creating = false;
                        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                    }
                    return Err(e);
                }
            };
            let id = c["id"]
                .as_u64()
                .ok_or_else(|| ConnectorError::unknown(format!("{NAME}'s answer had no campaign id")))?;
            progress.campaign = Some(id);
            progress.uuid = c["uuid"].as_str().map(String::from);
            progress.creating = false;
            cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        }
        let id = progress.campaign.unwrap_or_default();
        if send_now && !progress.started {
            progress.starting = true;
            cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
            let answer = send(
                cx.http
                    .put(format!("{}/api/campaigns/{id}/status", l.base))
                    .header("authorization", &l.auth)
                    .json(&json!({"status": "running"})),
                true,
            )
            .await;
            if let Err(mut e) = answer {
                if e.class != ErrorClass::Unknown {
                    progress.starting = false;
                    cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                }
                e.message =
                    format!("campaign {id} was created as a draft, but starting it failed: {}", e.message);
                return Err(e);
            }
            progress.starting = false;
            progress.started = true;
            cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        }
        Ok(Outcome::Published { id: id.to_string(), url: Some(format!("{}/admin/campaigns/{id}", l.base)) })
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.creating && p.campaign.is_none()
    }
}

#[cfg(test)]
mod tests;
