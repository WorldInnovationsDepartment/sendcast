//! Google Business Profile (task 8.4): a browser login through the person's own Google project
//! (app family `google`, shared with YouTube), a choice of the locations the person manages, then
//! one local post per target with text, an optional attached image (fetched by Google through a signed public link) and an optional call-to-action
//! button. Guide: `docs/connectors/google-business.md`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::google::{self, GoogleOauth};
use super::*;
use crate::error::Problem;

const NAME: &str = "Google Business Profile";
const GUIDE: &str = "docs/connectors/google-business.md";
pub const ACCOUNT_MANAGEMENT: &str = "https://mybusinessaccountmanagement.googleapis.com";
pub const BUSINESS_INFORMATION: &str = "https://mybusinessbusinessinformation.googleapis.com";
pub const MY_BUSINESS: &str = "https://mybusiness.googleapis.com";
const SCOPE: &str = "https://www.googleapis.com/auth/business.manage";
/// The longest local post text (from both references; Google's pages state no number).
pub const SUMMARY_MAX: usize = 1500;
const ACCESS_FORM: &str = "https://support.google.com/business/contact/api_default";
/// Most pages of accounts or locations read at a login.
const MAX_PAGES: usize = 20;

/// The button shown under a local post.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CallToAction {
    Book,
    Order,
    Shop,
    LearnMore,
    SignUp,
    /// Call the business at the phone number of its profile; takes no address.
    Call,
}

impl CallToAction {
    fn action_type(self) -> &'static str {
        match self {
            CallToAction::Book => "BOOK",
            CallToAction::Order => "ORDER",
            CallToAction::Shop => "SHOP",
            CallToAction::LearnMore => "LEARN_MORE",
            CallToAction::SignUp => "SIGN_UP",
            CallToAction::Call => "CALL",
        }
    }
}

/// Options of a Google Business Profile target. The target's text is the post.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GoogleBusinessOptions {
    /// A button under the post: book, order, shop, learn_more, sign_up or call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call_to_action: Option<CallToAction>,
    /// The address the button opens (https). Needed for every button except call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call_to_action_url: Option<String>,
    /// The language of the post, such as `en` or `uk` (default `en`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

/// Saved around the one request that changes the platform.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// Set just before the post is created: if the answer is lost, a restart must not post again.
    #[serde(default)]
    posting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    post: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

impl Progress {
    fn value(&self) -> Value {
        serde_json::to_value(self).unwrap_or_default()
    }
}

pub struct GoogleBusiness {
    oauth: GoogleOauth,
    accounts_api: String,
    info_api: String,
    posts_api: String,
}

impl Default for GoogleBusiness {
    fn default() -> Self {
        GoogleBusiness {
            oauth: GoogleOauth::default(),
            accounts_api: ACCOUNT_MANAGEMENT.into(),
            info_api: BUSINESS_INFORMATION.into(),
            posts_api: MY_BUSINESS.into(),
        }
    }
}

impl GoogleBusiness {
    /// A connector talking to one stand-in for every Google host (tests).
    pub fn new(base: &str) -> GoogleBusiness {
        let b = base.trim_end_matches('/').to_string();
        GoogleBusiness {
            oauth: GoogleOauth::new(&b, &b),
            accounts_api: b.clone(),
            info_api: b.clone(),
            posts_api: b,
        }
    }

    /// Every location of every business account the login manages, as `(account, location)`.
    async fn locations(
        &self,
        http: &reqwest::Client,
        access: &str,
    ) -> Result<Vec<(Value, Value)>, ConnectorError> {
        let mut accounts = vec![];
        let mut page: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let mut req = http.get(format!("{}/v1/accounts", self.accounts_api)).bearer_auth(access);
            if let Some(p) = &page {
                req = req.query(&[("pageToken", p)]);
            }
            let r = google::send(NAME, req).await.map_err(api_access)?;
            accounts.extend(r["accounts"].as_array().cloned().unwrap_or_default());
            page = r["nextPageToken"].as_str().map(String::from);
            if page.is_none() {
                break;
            }
        }
        let mut out = vec![];
        for a in accounts {
            let Some(account) = a["name"].as_str() else { continue };
            let mut page: Option<String> = None;
            for _ in 0..MAX_PAGES {
                let mut q = vec![
                    ("readMask", "name,title,storefrontAddress".to_string()),
                    ("pageSize", "100".into()),
                ];
                if let Some(p) = &page {
                    q.push(("pageToken", p.clone()));
                }
                let r = google::send(
                    NAME,
                    http.get(format!("{}/v1/{account}/locations", self.info_api))
                        .bearer_auth(access)
                        .query(&q),
                )
                .await
                .map_err(api_access)?;
                for l in r["locations"].as_array().into_iter().flatten() {
                    out.push((a.clone(), l.clone()));
                }
                page = r["nextPageToken"].as_str().map(String::from);
                if page.is_none() {
                    break;
                }
            }
        }
        Ok(out)
    }
}

/// A refusal while listing accounts or locations is almost always a project without Business
/// Profile API access: Google grants it on request, and until then the project's quota is 0.
fn api_access(e: ConnectorError) -> ConnectorError {
    let m = e.message.to_lowercase();
    let refused = matches!(e.class, ErrorClass::Invalid | ErrorClass::Temporary)
        && (m.contains("403")
            || m.contains("429")
            || m.contains("permission_denied")
            || m.contains("resource_exhausted")
            || m.contains("quota")
            || m.contains("has not been used")
            || m.contains("service_disabled"));
    if !refused {
        return e;
    }
    ConnectorError::invalid(format!(
        "Google refused access to the Business Profile APIs: {}. Request API access for your Google project ({ACCESS_FORM}, \"Application for Basic API Access\") and enable the My Business APIs once it is granted",
        e.message
    ))
    .hint(format!("See \"Before you start\" in {}", guide_url(GUIDE)))
}

fn address_line(l: &Value) -> Option<String> {
    let a = &l["storefrontAddress"];
    let mut parts: Vec<String> = a["addressLines"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(String::from))
        .collect();
    for k in ["locality", "postalCode"] {
        if let Some(v) = a[k].as_str() {
            parts.push(v.into());
        }
    }
    (!parts.is_empty()).then(|| parts.join(", "))
}

fn is_https(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| u.scheme() == "https" && u.host_str().is_some())
}

#[async_trait]
impl Connector for GoogleBusiness {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "google_business".into(),
            name: NAME.into(),
            summary: "Publishes local posts with an image and a button to the Google Business Profile locations you manage".into(),
            login: LoginKind::Oauth,
            login_fields: vec![],
            oauth: Some(OauthInfo {
                scopes: vec![SCOPE.into()],
                developer_portal: google::CONSOLE.into(),
                client_id_label: "Client ID".into(),
                client_secret_label: "Client secret".into(),
            }),
            text: TextRules { max: SUMMARY_MAX, counting: Counting::Chars, required: true },
            media: MediaRules {
                kinds: vec![MediaKind::Image],
                max_images: 1,
                // Google does not document a size limit for post images; 5 MB is the limit of its
                // profile photo guidelines.
                max_image_bytes: 5 * 1024 * 1024,
                image_types: vec!["image/jpeg".into(), "image/png".into()],
                // Google fetches the image itself and takes no uploaded file for posts.
                public_links: vec![MediaKind::Image],
                ..MediaRules::none()
            },
            thread: None,
            processing_timeout_secs: 60,
            options_schema: options_schema::<GoogleBusinessOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "Google grants Business Profile API access on request only: your Google project's quota is 0 until Google approves the \"Application for Basic API Access\" form. Google asks for a business profile verified and active for 60 days or more, with a website, and approval can take days or weeks.".into(),
                "Google Business Profile and YouTube share one Google Cloud project of your own. Its keys are entered once; the second Google connector only needs its redirect address added to the same project (see docs/connectors/google.md).".into(),
                "A project whose OAuth consent screen is left in testing mode loses access seven days after each login, and the account then shows \"reconnect\". Publish the app on the consent screen to avoid this.".into(),
                "Google fetches a post's image itself, from Sendcast's public address through signed links valid for 2 days, so to post images SENDCAST_PUBLIC_URL must be an https address Google can reach. Text-only posts need nothing more.".into(),
            ],
            setup_steps: vec![
                "Set up the shared Google project once, following docs/connectors/google.md: a project, its OAuth consent screen and an OAuth client of type Web application. Skip this if you did it for YouTube.".into(),
                "Request Business Profile API access at https://support.google.com/business/contact/api_default (choose \"Application for Basic API Access\", give the project number, and write from an email that owns or manages the profile). Wait for Google's approval email.".into(),
                "Once approved, in APIs & Services → Library enable My Business Account Management API, My Business Business Information API and Google My Business API.".into(),
                "Open the OAuth client (Google Auth Platform → Clients) and add {redirect_uri} under Authorized redirect URIs. On the consent screen's Data access page, add the scope business.manage.".into(),
                "Enter the client's Client ID and Client secret in Sendcast if you have not already for YouTube, connect Google Business Profile and choose the locations to save.".into(),
            ],
            app_family: Some(google::FAMILY.into()),
            choose_accounts: true,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/gmb.provider.ts (read at b4b7d80, 2026-12-06)".into(),
                "siar rust/src/providers/gbp.rs (read at b77f938, 2026-12-06)".into(),
            ],
            hosts: vec![
                "accounts.google.com".into(),
                "oauth2.googleapis.com".into(),
                "mybusinessaccountmanagement.googleapis.com".into(),
                "mybusinessbusinessinformation.googleapis.com".into(),
                "mybusiness.googleapis.com".into(),
            ],
        }
    }

    fn authorize_url(
        &self,
        app: &AppKeys,
        redirect_uri: &str,
        state: &str,
        challenge: &str,
    ) -> Result<String, ConnectorError> {
        self.oauth.authorize_url(app, redirect_uri, state, challenge, &[SCOPE])
    }

    fn login_error_hint(&self, error: &str, _description: &str) -> Option<String> {
        (error == "access_denied").then(|| {
            "If Google said the app has not completed verification, add your Google account under OAuth consent screen → Audience → Test users, or publish the app, then connect again.".into()
        })
    }

    async fn complete_login(
        &self,
        http: &reqwest::Client,
        app: &AppKeys,
        redirect_uri: &str,
        code: &str,
        verifier: &str,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let token = self.oauth.exchange(NAME, http, app, redirect_uri, code, verifier, &[SCOPE]).await?;
        let access = token["access_token"].as_str().unwrap_or_default();
        let found = self.locations(http, access).await?;
        if found.is_empty() {
            return Err(ConnectorError::invalid("This Google account manages no Business Profile location")
                .hint("Connect with the Google account that owns or manages the business profile."));
        }
        Ok(found
            .iter()
            .filter_map(|(a, l)| {
                let account = a["name"].as_str()?;
                let location = l["name"].as_str()?;
                // `locations/{id}` from the Business Information API; posts use the full path.
                let id = location.trim_start_matches("locations/");
                Some(NewAccount {
                    external_id: format!("{account}/locations/{id}"),
                    name: l["title"].as_str().unwrap_or("Business location").into(),
                    handle: address_line(l),
                    picture: None,
                    secret: google::secret_of(&token),
                    expires_in: token["expires_in"].as_i64(),
                    has_refresh: token["refresh_token"].is_string(),
                    settings: json!({}),
                })
            })
            .collect())
    }

    async fn refresh(
        &self,
        http: &reqwest::Client,
        app: Option<&AppKeys>,
        secret: &Value,
    ) -> Result<Option<Renewed>, ConnectorError> {
        self.oauth.refresh(NAME, http, app, secret).await
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        let access = secret["access_token"].as_str().unwrap_or_default();
        let location = account.external_id.split("/locations/").nth(1).unwrap_or_default();
        google::send(
            NAME,
            http.get(format!("{}/v1/locations/{location}", self.info_api))
                .bearer_auth(access)
                .query(&[("readMask", "name,title")]),
        )
        .await
        .map(|_| ())
        .map_err(api_access)
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let mut problems = vec![];
        let o = &content.options;
        let cta = o["call_to_action"].as_str();
        let url = o["call_to_action_url"].as_str().map(str::trim).filter(|u| !u.is_empty());
        match (cta, url) {
            (Some(c), None) if c != "call" => problems.push(
                Problem::new(
                    "missing_option",
                    format!("The {} button needs an address: set call_to_action_url", c.replace('_', " ")),
                )
                .at("options.call_to_action_url"),
            ),
            (_, Some(u)) if !is_https(u) => problems.push(
                Problem::new("bad_option", "call_to_action_url must be an https address")
                    .at("options.call_to_action_url"),
            ),
            (None, Some(_)) => problems.push(
                Problem::new("bad_option", "call_to_action_url is set without a call_to_action button")
                    .at("options.call_to_action_url"),
            ),
            _ => {}
        }
        problems
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let Some(id) = &progress.post {
            return Ok(Outcome::Published { id: id.clone(), url: progress.url.clone() });
        }
        let opts: GoogleBusinessOptions =
            serde_json::from_value(cx.content.options.clone()).map_err(|e| {
                ConnectorError::invalid(format!("the Google Business Profile options are not valid: {e}"))
            })?;
        let text = cx.content.parts.first().map(|p| p.text.clone()).unwrap_or_default();
        let mut body = json!({
            "languageCode": opts.language.clone().filter(|l| !l.trim().is_empty()).unwrap_or_else(|| "en".into()),
            "summary": text,
            "topicType": "STANDARD",
        });
        if let Some(cta) = opts.call_to_action {
            let mut c = json!({"actionType": cta.action_type()});
            if let Some(u) = opts.call_to_action_url.as_deref().map(str::trim).filter(|u| !u.is_empty())
                && cta != CallToAction::Call
            {
                c["url"] = json!(u);
            }
            body["callToAction"] = c;
        }
        if let Some(f) = cx.content.parts.first().and_then(|p| p.media.first()) {
            body["media"] = json!([{"mediaFormat": "PHOTO", "sourceUrl": cx.links.url(f)?}]);
        }
        progress.posting = true;
        cx.save_progress(progress.value())?;
        let location = &cx.account.external_id;
        let resp = cx
            .http
            .post(format!("{}/v4/{location}/localPosts", self.posts_api))
            .header("authorization", cx.bearer()?)
            .json(&body)
            .send()
            .await;
        let post = match resp {
            Err(e) => {
                // The request may have arrived: never post again on our own.
                return Err(ConnectorError::unknown(format!(
                    "{NAME}: no answer to the post ({}); check the location's posts on Google before retrying",
                    e.without_url()
                )));
            }
            Ok(resp) => match google::read(NAME, resp).await {
                Ok(v) => v,
                Err(e) if e.class == ErrorClass::Unknown => return Err(e),
                Err(e) => {
                    // Google refused the post, so nothing is public: a retry may post.
                    progress.posting = false;
                    cx.save_progress(progress.value())?;
                    return Err(e);
                }
            },
        };
        let name = post["name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ConnectorError::unknown(format!("{NAME}'s answer had no post id")))?
            .to_string();
        if post["state"].as_str() == Some("REJECTED") {
            // A rejected post is not shown, so a retry after an edit may post.
            progress.posting = false;
            cx.save_progress(progress.value())?;
            return Err(ConnectorError::invalid(
                "Google rejected this post for a content policy violation; review the text, image and button address",
            ));
        }
        let url = post["searchUrl"].as_str().map(String::from);
        progress.post = Some(name.clone());
        progress.url = url.clone();
        cx.save_progress(progress.value())?;
        Ok(Outcome::Published { id: name, url })
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.posting && p.post.is_none()
    }
}

#[cfg(test)]
mod tests;
