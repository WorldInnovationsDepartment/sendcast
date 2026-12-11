//! Instagram through a Facebook Page (design decisions 2, 4 and 6): a Facebook Login with the Meta
//! app's own keys (the `meta` family, shared with Facebook Page), one account per professional
//! Instagram account linked to a chosen Page, published with that Page's token. Video goes to
//! rupload.facebook.com; images are fetched by Meta through signed public links. The
//! publishing steps are shared with Instagram Login (`instagram.rs`).
//! Guide: `docs/connectors/instagram.md`.

use async_trait::async_trait;
use serde_json::{Value, json};

use super::instagram::{Core, Login, NAME, not_professional, shared_descriptor};
use super::meta::{self, GRAPH_VERSION};
use super::*;
use crate::error::Problem;

pub const WWW: &str = "https://www.facebook.com";
pub const GRAPH: &str = "https://graph.facebook.com";
pub const RUPLOAD: &str = "https://rupload.facebook.com";
/// The insights permission of Facebook Login, needed to collect numbers.
pub const INSIGHTS_SCOPE: &str = "instagram_manage_insights";
const SCOPES: &str = "instagram_basic,instagram_content_publish,instagram_manage_comments,instagram_manage_insights,pages_show_list,pages_read_engagement";

pub struct InstagramFacebook {
    www: String,
    core: Core,
}

impl Default for InstagramFacebook {
    fn default() -> Self {
        InstagramFacebook::new(WWW, GRAPH, RUPLOAD)
    }
}

impl InstagramFacebook {
    /// A connector talking to stand-ins instead of Meta (tests).
    pub fn new(www: &str, graph: &str, rupload: &str) -> InstagramFacebook {
        let t = |s: &str| s.trim_end_matches('/').to_string();
        InstagramFacebook {
            www: t(www),
            core: Core { login: Login::Facebook, graph: t(graph), rupload: t(rupload) },
        }
    }
}

#[async_trait]
impl Connector for InstagramFacebook {
    fn analytics(&self) -> Analytics {
        super::instagram::insights_analytics(INSIGHTS_SCOPE)
    }

    fn analytics_permitted(&self, secret: &Value) -> bool {
        super::instagram::granted(secret, INSIGHTS_SCOPE)
    }

    async fn discover_posts(
        &self,
        cx: &AnalyticsCx,
        at: &Discovery,
    ) -> Result<Page<FoundPost>, ConnectorError> {
        super::instagram::analytics::discover(&self.core, cx, at).await
    }

    async fn post_numbers(
        &self,
        cx: &AnalyticsCx,
        posts: &[TrackedRef],
    ) -> Result<Vec<PostNumbers>, ConnectorError> {
        super::instagram::analytics::numbers(&self.core, cx, posts).await
    }

    async fn account_numbers(
        &self,
        cx: &AnalyticsCx,
        from_day: &str,
        to_day: &str,
    ) -> Result<Vec<crate::analytics::AccountDay>, ConnectorError> {
        super::instagram::analytics::account_days(&self.core, cx, from_day, to_day).await
    }

    fn descriptor(&self) -> Descriptor {
        let mut d = shared_descriptor();
        d.id = "instagram_facebook".into();
        d.name = "Instagram (through a Facebook Page)".into();
        d.summary = "Posts images, carousels and reels to Instagram professional accounts linked to your Facebook Pages".into();
        d.oauth = Some(OauthInfo {
            scopes: SCOPES.split(',').map(String::from).collect(),
            developer_portal: "https://developers.facebook.com/apps".into(),
            client_id_label: "App ID".into(),
            client_secret_label: "App Secret".into(),
        });
        // Video goes through rupload, so only images are fetched from a public link.
        d.media.public_links = vec![MediaKind::Image];
        d.before_you_start = vec![
            "Only Instagram professional accounts (Business or Creator) linked to a Facebook Page you manage can be published to; personal accounts are refused.".into(),
            "You need your own Meta app. In development mode it publishes only for people with a role on the app; publishing for anyone else needs Meta's App Review. If you got your Page role through a Business portfolio, Meta also asks for ads_management and ads_read.".into(),
            "Meta fetches images from Sendcast's public address through signed links valid for 2 days, so to post images SENDCAST_PUBLIC_URL must be an https address Meta can reach. Video is uploaded directly.".into(),
            "Instagram allows 100 API-published posts per account in 24 hours (a carousel counts as one), images in JPEG only, and has no text-only posts.".into(),
        ];
        d.setup_steps = vec![
            "Create the Meta app and add Facebook Login for Business as described in the shared Meta setup (docs/connectors/meta.md); if you already set it up for Facebook Page, reuse it.".into(),
            "In Facebook Login for Business → Settings, add {redirect_uri} to Valid OAuth Redirect URIs.".into(),
            "Add the permissions instagram_basic, instagram_content_publish, instagram_manage_comments, instagram_manage_insights (for analytics), pages_show_list and pages_read_engagement.".into(),
            "Copy the App ID and App Secret (App settings → Basic) into Sendcast; Sendcast does not ask again if you entered them for Facebook Page.".into(),
            "Check that SENDCAST_PUBLIC_URL is this instance's https address, reachable from the internet, then connect and choose the Pages linked to your Instagram accounts.".into(),
        ];
        d.app_family = Some(meta::FAMILY.into());
        d.choose_accounts = true;
        d.references = vec![
            "Postiz libraries/nestjs-libraries/src/integrations/social/instagram.provider.ts (read at b4b7d80, 2026-12-06)".into(),
            "siar rust/src/providers/instagram.rs (read at b77f938, 2026-12-06)".into(),
            "siar rust/src/providers/facebook.rs (read at b77f938, 2026-12-06)".into(),
        ];
        d.hosts = vec!["www.facebook.com".into(), "graph.facebook.com".into(), "rupload.facebook.com".into()];
        d
    }

    fn authorize_url(
        &self,
        app: &AppKeys,
        redirect_uri: &str,
        state: &str,
        _challenge: &str,
    ) -> Result<String, ConnectorError> {
        meta::facebook_dialog(&self.www, app, redirect_uri, state, SCOPES)
    }

    fn login_error_hint(&self, error: &str, description: &str) -> Option<String> {
        meta::login_hint(error, description)
    }

    async fn complete_login(
        &self,
        http: &reqwest::Client,
        app: &AppKeys,
        redirect_uri: &str,
        code: &str,
        _verifier: &str,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let user = meta::facebook_user_token(NAME, http, &self.core.graph, app, redirect_uri, code).await?;
        // The permissions the person granted, kept so analytics can say what is missing. A failed
        // read leaves them unrecorded, which only holds analytics back until a reconnect.
        let granted: Option<String> = meta::send(
            NAME,
            http.get(format!("{}/{GRAPH_VERSION}/me/permissions", self.core.graph)).bearer_auth(&user),
        )
        .await
        .ok()
        .map(|v| {
            v["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| p["status"] == "granted")
                .filter_map(|p| p["permission"].as_str())
                .collect::<Vec<_>>()
                .join(",")
        });
        let pages = meta::all_pages(
            NAME,
            http,
            &format!("{}/{GRAPH_VERSION}/me/accounts", self.core.graph),
            &user,
            "id,name,access_token,instagram_business_account{id,username,name,profile_picture_url}",
        )
        .await?;
        let found: Vec<NewAccount> = pages
            .iter()
            .filter(|p| p["access_token"].is_string() && p["instagram_business_account"]["id"].is_string())
            .map(|p| {
                let ig = &p["instagram_business_account"];
                let id = ig["id"].as_str().unwrap_or_default().to_string();
                let name = ig["name"]
                    .as_str()
                    .filter(|n| !n.is_empty())
                    .or(ig["username"].as_str())
                    .unwrap_or("Instagram");
                NewAccount {
                    name: name.to_string(),
                    handle: ig["username"].as_str().map(String::from),
                    picture: ig["profile_picture_url"].as_str().map(String::from),
                    // A Page token obtained with a long-lived user token does not expire.
                    secret: {
                        let mut s = json!({"access_token": p["access_token"], "page_id": p["id"]});
                        if let Some(g) = &granted {
                            s["scope"] = json!(g);
                        }
                        s
                    },
                    external_id: id,
                    expires_in: None,
                    has_refresh: false,
                    settings: json!({}),
                }
            })
            .collect();
        if found.is_empty() {
            return Err(not_professional(true));
        }
        Ok(found)
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        let token = secret["access_token"].as_str().unwrap_or_default();
        meta::send(
            NAME,
            http.get(format!("{}/{GRAPH_VERSION}/{}", self.core.graph, account.external_id))
                .bearer_auth(token)
                .query(&[("fields", "id,username")]),
        )
        .await
        .map(|_| ())
    }

    fn image_fit(&self, options: &Value) -> Option<(crate::imagefit::Limits, crate::imagefit::Plan)> {
        super::instagram::image_fit(options)
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        self.core.validate(content)
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        self.core.publish(cx).await
    }

    async fn poll(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        self.core.publish(cx).await
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        Core::nothing_sent(progress)
    }

    fn published_partly(&self, progress: &Value) -> bool {
        Core::published_partly(progress)
    }
}

#[cfg(test)]
mod tests;
