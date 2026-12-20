//! LinkedIn Company Pages: a browser login with the person's own app approved for the Community
//! Management API, a choice of the Pages they administer, then the same Posts API, uploads and
//! recovery as the profile connector, posting as the organization. Guide:
//! `docs/connectors/linkedin-page.md`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::errors::send_json;
use super::linkedin::{API, LinkedIn, WWW};
use super::*;
use crate::error::Problem;
use crate::media::MediaKind;

const NAME: &str = "LinkedIn Company Page";
/// Read the Pages a member administers and post as them; both come with the Community
/// Management API.
const SCOPES: &str = "rw_organization_admin w_organization_social";
const MB: u64 = 1024 * 1024;
const GUIDE: &str = "docs/connectors/linkedin-page.md";
/// Roles that may post as a Page.
/// The permission to comment as a Page.
const COMMENT_SCOPE: &str = "w_organization_social_feed";
const POSTING_ROLES: &[&str] = &["ADMINISTRATOR", "CONTENT_ADMINISTRATOR"];

/// Options of a LinkedIn Company Page target. Page posts are always public.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkedInPageOptions {
    /// A title for a video post.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_title: Option<String>,
    /// The title shown on a document carousel; the file name when not set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document_title: Option<String>,
}

pub struct LinkedInPage {
    li: LinkedIn,
}

impl Default for LinkedInPage {
    fn default() -> Self {
        LinkedInPage::new(WWW, API)
    }
}

impl LinkedInPage {
    /// A connector talking to stand-ins instead of LinkedIn (tests).
    pub fn new(www: &str, api: &str) -> LinkedInPage {
        LinkedInPage { li: LinkedIn::explained_by(www, api, explain) }
    }

    /// The same connector asking for the permission to comment or not (tests, the test instance).
    pub fn with_comments(mut self, on: bool) -> LinkedInPage {
        self.li = self.li.with_comments(on);
        self
    }

    fn rest(&self, http: &reqwest::Client, path: &str, access: &str) -> reqwest::RequestBuilder {
        self.li.rest(http, reqwest::Method::GET, path, &format!("Bearer {access}"))
    }

    /// The Pages the member may post to, as `(organization id, name, vanity name)`.
    async fn pages(
        &self,
        http: &reqwest::Client,
        access: &str,
    ) -> Result<Vec<(String, String, Option<String>)>, ConnectorError> {
        let acls = send_json(
            NAME,
            self.rest(http, "organizationAcls?q=roleAssignee&state=APPROVED&count=100", access),
        )
        .await
        .map_err(explain)?;
        let mut ids: Vec<String> = vec![];
        for el in acls["elements"].as_array().into_iter().flatten() {
            let role = el["role"].as_str().unwrap_or_default();
            if !POSTING_ROLES.contains(&role) {
                continue;
            }
            // LinkedIn names the field `organization` or `organizationTarget`.
            let urn = el["organization"].as_str().or_else(|| el["organizationTarget"].as_str()).unwrap_or("");
            let Some(id) = urn.strip_prefix("urn:li:organization:") else { continue };
            if !ids.iter().any(|i| i == id) {
                ids.push(id.to_string());
            }
        }
        let mut pages = vec![];
        for id in ids {
            // A Page whose details cannot be read still appears, named by its id.
            let org = send_json(NAME, self.rest(http, &format!("organizations/{id}"), access))
                .await
                .unwrap_or(Value::Null);
            let name = org["localizedName"]
                .as_str()
                .filter(|n| !n.is_empty())
                .map(String::from)
                .unwrap_or_else(|| format!("LinkedIn Page {id}"));
            pages.push((id, name, org["vanityName"].as_str().map(String::from)));
        }
        Ok(pages)
    }
}

fn organization_urn(id: &str) -> String {
    if id.starts_with("urn:") { id.to_string() } else { format!("urn:li:organization:{id}") }
}

/// What the person does about a refusal: the product their app needs, or the role they need.
fn product_hint() -> String {
    format!(
        "Your LinkedIn app needs the Community Management API approved (Products tab at https://www.linkedin.com/developers/apps), on an app with no other product. See {}#before-you-start, then connect again.",
        guide_url(GUIDE)
    )
}

fn explain(mut e: ConnectorError) -> ConnectorError {
    let m = e.message.to_lowercase();
    let scope = m.contains("organization_social") || m.contains("organization_admin");
    let denied = m.contains("access_denied") || m.contains("not enough permissions");
    if scope || (e.class == ErrorClass::Invalid && denied) {
        e.hint = Some(format!(
            "{} You must also be an administrator or content administrator of the Page.",
            product_hint()
        ));
    }
    e
}

fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("LinkedIn's answer had no {what}"))
}

#[async_trait]
impl Connector for LinkedInPage {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "linkedin_page".into(),
            name: NAME.into(),
            summary: "Posts text, images, video and document carousels to LinkedIn Company Pages you administer".into(),
            login: LoginKind::Oauth,
            login_fields: vec![],
            oauth: Some(OauthInfo {
                scopes: SCOPES.split(' ').map(String::from).collect(),
                developer_portal: "https://www.linkedin.com/developers/apps".into(),
                client_id_label: "Client ID".into(),
                client_secret_label: "Primary Client Secret".into(),
            }),
            text: TextRules { max: 3000, counting: Counting::Chars, required: false },
            media: MediaRules {
                kinds: vec![MediaKind::Image, MediaKind::Video, MediaKind::Document],
                max_images: 20,
                max_videos: 1,
                mix: false,
                max_image_bytes: 10 * MB,
                max_video_bytes: 500 * MB,
                max_video_secs: Some(30 * 60),
                image_types: vec!["image/jpeg".into(), "image/png".into(), "image/gif".into()],
                video_types: vec!["video/mp4".into()],
                max_documents: 1,
                max_document_bytes: 100 * MB,
                documents_mix: false,
                public_links: vec![],
            },
            thread: None,
            processing_timeout_secs: 30 * 60,
            options_schema: options_schema::<LinkedInPageOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "LinkedIn must approve your app for the Community Management API before it can post to Pages. LinkedIn grants it only to registered legal organisations for commercial use, checks a business email address, the organisation's website and its Page, and refuses individuals. A refused app cannot apply again; you create a new app.".into(),
                "The Community Management API must be the only product on its app, so this connector needs a new LinkedIn app, separate from the app the LinkedIn (profile) connector uses. Its keys are stored separately.".into(),
                "An approved app starts on the Development tier, which allows a small number of requests (500 per app and 100 per member). The Standard tier needs a second review with a screen recording.".into(),
                "You can only post to Pages where you are an administrator or content administrator.".into(),
            ],
            setup_steps: vec![
                "Open https://www.linkedin.com/developers/apps and choose Create app. Associate it with your organisation's LinkedIn Page; a super admin of that Page must verify the app (Settings tab). Add no other product to this app.".into(),
                "On the Products tab request \"Community Management API\" (Development tier) and fill in the access form with your business email address, your organisation's legal name, address, website and privacy policy. Wait for LinkedIn's approval email.".into(),
                "On the Auth tab add {redirect_uri} under Authorized redirect URLs.".into(),
                "Copy the Client ID and the Primary Client Secret from the Auth tab into Sendcast, connect, and choose the Pages to save.".into(),
            ],
            app_family: None,
            choose_accounts: true,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/linkedin.page.provider.ts (read at b4b7d80, 2026-12-06)".into(),
                "Postiz libraries/nestjs-libraries/src/integrations/social/linkedin.provider.ts (read at b4b7d80, 2026-12-06)".into(),
                "siar rust/src/providers/linkedin.rs (read at b77f938, 2026-12-06)".into(),
            ],
            hosts: vec!["www.linkedin.com".into(), "api.linkedin.com".into()],
        }
    }

    fn authorize_url(
        &self,
        app: &AppKeys,
        redirect_uri: &str,
        state: &str,
        _challenge: &str,
    ) -> Result<String, ConnectorError> {
        let url = reqwest::Url::parse_with_params(
            &format!("{}/oauth/v2/authorization", self.li.www),
            &[
                ("response_type", "code"),
                ("client_id", app.client_id.as_str()),
                ("redirect_uri", redirect_uri),
                ("state", state),
                ("scope", self.li.scopes(SCOPES, COMMENT_SCOPE).as_str()),
            ],
        )
        .map_err(|e| ConnectorError::unknown(e.to_string()))?;
        Ok(url.to_string())
    }

    fn login_error_hint(&self, error: &str, description: &str) -> Option<String> {
        let e = explain(ConnectorError::invalid(format!("{error}: {description}")));
        e.hint.or_else(|| (error == "unauthorized_scope_error").then(product_hint))
    }

    async fn complete_login(
        &self,
        http: &reqwest::Client,
        app: &AppKeys,
        redirect_uri: &str,
        code: &str,
        _verifier: &str,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let token = send_json(
            NAME,
            http.post(format!("{}/oauth/v2/accessToken", self.li.www)).form(&[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", redirect_uri),
                ("client_id", &app.client_id),
                ("client_secret", &app.client_secret),
            ]),
        )
        .await
        .map_err(explain)?;
        let requested = self.li.scopes(SCOPES, COMMENT_SCOPE);
        let granted = token["scope"].as_str().unwrap_or(&requested).to_string();
        if !granted.split([' ', ',']).any(|s| s == "w_organization_social") {
            return Err(ConnectorError::invalid(
                "LinkedIn did not grant permission to post as a Page (w_organization_social)",
            )
            .hint(product_hint()));
        }
        let access = token["access_token"].as_str().ok_or_else(|| missing("access token"))?.to_string();
        let pages = self.pages(http, &access).await?;
        if pages.is_empty() {
            return Err(ConnectorError::invalid(
                "LinkedIn found no Page where you are an administrator or content administrator",
            )
            .hint("Ask a super admin of the Page to give you one of these roles, then connect again."));
        }
        Ok(pages
            .into_iter()
            .map(|(id, name, vanity)| NewAccount {
                external_id: id,
                name,
                handle: vanity,
                picture: None,
                has_refresh: token["refresh_token"].is_string(),
                expires_in: token["expires_in"].as_i64(),
                secret: token.clone(),
                settings: json!({ "granted": granted }),
            })
            .collect())
    }

    async fn refresh(
        &self,
        http: &reqwest::Client,
        app: Option<&AppKeys>,
        secret: &Value,
    ) -> Result<Option<Renewed>, ConnectorError> {
        self.li.refresh(http, app, secret).await
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        let access = secret["access_token"].as_str().unwrap_or_default();
        let id = account.external_id.trim_start_matches("urn:li:organization:");
        send_json(NAME, self.rest(http, &format!("organizations/{id}"), access))
            .await
            .map_err(explain)
            .map(|_| ())
    }

    async fn validate(&self, cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        self.li.validate(cx, content).await
    }

    fn comments(&self) -> Option<CommentRules> {
        Some(CommentRules { max: super::linkedin::COMMENT_MAX, counting: Counting::Chars })
    }

    fn check_comment(
        &self,
        account: &AccountView,
        _: &TargetContent,
        _: &str,
    ) -> (Vec<Problem>, Vec<Problem>) {
        if super::linkedin::granted(account, COMMENT_SCOPE) {
            return (vec![], vec![]);
        }
        (vec![super::linkedin::comment_permission_problem(COMMENT_SCOPE, GUIDE)], vec![])
    }

    async fn comment(&self, cx: &mut CommentCx) -> Result<Outcome, ConnectorError> {
        let actor = organization_urn(&cx.account.external_id);
        self.li.comment_as(cx, &actor, NAME).await
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let owner = organization_urn(&cx.account.external_id);
        self.li.publish_as(cx, &owner, "PUBLIC").await
    }

    async fn poll(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let owner = organization_urn(&cx.account.external_id);
        self.li.poll_as(cx, &owner, "PUBLIC").await
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        self.li.nothing_sent(progress)
    }
}

#[cfg(test)]
mod tests;
