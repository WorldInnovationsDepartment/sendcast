//! Connecting accounts: the browser login shared by OAuth connectors (state stored with an expiry,
//! PKCE, a redirect address built from the public address) and the entered-credentials path.
//! Platform errors are mapped to the setup step that fixes them.

use base64::Engine;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::app::App;
use crate::connectors::{ConnectorError, ErrorClass, LoginKind};
use crate::core::accounts::{self, Account};
use crate::core::auth::random_token;
use crate::error::{Error, ErrorKind, Problem, Result};

/// How long a started login stays valid.
pub const STATE_TTL_SECS: i64 = 15 * 60;

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Started {
    /// Open `url` in a browser and approve; the platform sends the browser back to `redirect_uri`.
    Browser { url: String, redirect_uri: String },
    /// The entered credentials worked and these accounts were saved.
    Connected { accounts: Vec<Account> },
}

/// The steps to prepare a platform, with this instance's redirect address filled in.
pub fn setup_steps(app: &App, connector: &str) -> Result<Vec<String>> {
    let c = app.registry.get(connector).ok_or_else(|| unknown_connector(connector))?;
    let redirect = app.redirect_uri(connector);
    Ok(c.descriptor().setup_steps.iter().map(|s| s.replace("{redirect_uri}", &redirect)).collect())
}

pub fn unknown_connector(id: &str) -> Error {
    Error::not_found("unknown_connector", format!("There is no connector '{id}'"))
        .with_hint("List connectors with `sendcast list-connectors`.")
}

fn pkce_challenge(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Start connecting an account. OAuth connectors return the address to open; credential
/// connectors check `fields` against the platform and save the account.
pub async fn start(app: &App, connector_id: &str, fields: Option<&Value>) -> Result<Started> {
    let c = app.registry.get(connector_id).ok_or_else(|| unknown_connector(connector_id))?;
    let d = c.descriptor();
    match d.login {
        LoginKind::Credentials => {
            let fields = fields.cloned().unwrap_or(Value::Object(Default::default()));
            let mut missing = vec![];
            for f in d.login_fields.iter().filter(|f| f.required) {
                let empty = fields
                    .get(&f.name)
                    .is_none_or(|v| v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty()));
                if empty {
                    missing.push(
                        Problem::new("missing_input", format!("{} is needed", f.label))
                            .at(format!("fields.{}", f.name)),
                    );
                }
            }
            if !missing.is_empty() {
                return Err(Error::invalid(missing));
            }
            let found = c
                .connect_credentials(&app.http, &fields)
                .await
                .map_err(|e| login_error(app, connector_id, e))?;
            let saved = accounts::save_new(app, connector_id, found)?;
            Ok(Started::Connected { accounts: saved })
        }
        LoginKind::Oauth => {
            let Some(keys) = accounts::app_keys(app, connector_id)? else {
                let steps = setup_steps(app, connector_id)?;
                return Err(Error::new(
                    ErrorKind::Invalid,
                    Problem::new(
                        "app_keys_missing",
                        format!("Enter your {} app keys before connecting", d.name),
                    )
                    .at("connector")
                    .hint(format!("Steps: {}", steps.join(" "))),
                ));
            };
            let state = random_token(24);
            let verifier = random_token(48);
            let redirect = app.redirect_uri(connector_id);
            let url = c
                .authorize_url(&keys, &redirect, &state, &pkce_challenge(&verifier))
                .map_err(|e| login_error(app, connector_id, e))?;
            let now = app.now();
            app.store.write(|tx| {
                tx.execute("DELETE FROM oauth_states WHERE expires_at < ?1", [now])?;
                tx.execute(
                    "INSERT INTO oauth_states (state, connector, verifier, expires_at) VALUES (?1, ?2, ?3, ?4)",
                    params![state, connector_id, verifier, now + STATE_TTL_SECS],
                )?;
                Ok(())
            })?;
            Ok(Started::Browser { url, redirect_uri: redirect })
        }
    }
}

/// What the platform put in the redirect address.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Callback {
    pub code: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
    pub error_description: Option<String>,
}

/// Finish a browser login: check the state, exchange the code, save the accounts.
pub async fn complete(app: &App, connector_id: &str, cb: &Callback) -> Result<Vec<Account>> {
    let c = app.registry.get(connector_id).ok_or_else(|| unknown_connector(connector_id))?;
    let now = app.now();
    let state = cb.state.clone().unwrap_or_default();
    let verifier: Option<String> = app.store.write(|tx| {
        let v = tx
            .query_row(
                "SELECT verifier FROM oauth_states WHERE state = ?1 AND connector = ?2 AND expires_at >= ?3",
                params![state, connector_id, now],
                |r| r.get(0),
            )
            .optional()?;
        tx.execute("DELETE FROM oauth_states WHERE state = ?1", [&state])?;
        Ok(v)
    })?;
    if let Some(err) = &cb.error {
        let desc = cb.error_description.clone().unwrap_or_default();
        let mut e = ConnectorError::invalid(format!("{err}: {desc}"));
        e.hint = c.login_error_hint(err, &desc);
        return Err(login_error(app, connector_id, e));
    }
    let Some(verifier) = verifier else {
        return Err(Error::invalid(vec![
            Problem::new("login_expired", "This login was not started here or took longer than 15 minutes")
                .hint("Start the connection again."),
        ]));
    };
    let code = cb.code.clone().unwrap_or_default();
    let keys =
        accounts::app_keys(app, connector_id)?.ok_or_else(|| Error::internal("app keys disappeared"))?;
    let redirect = app.redirect_uri(connector_id);
    let found = c
        .complete_login(&app.http, &keys, &redirect, &code, &verifier)
        .await
        .map_err(|e| login_error(app, connector_id, e))?;
    if found.is_empty() {
        return Err(Error::invalid(vec![Problem::new("no_accounts", "The login gave access to no account")]));
    }
    accounts::save_new(app, connector_id, found)
}

/// Turn a platform's refusal into a problem with the step that fixes it.
pub fn login_error(app: &App, connector_id: &str, e: ConnectorError) -> Error {
    let d = app.registry.get(connector_id).map(|c| c.descriptor());
    let name = d.as_ref().map(|d| d.name.clone()).unwrap_or_else(|| connector_id.into());
    let portal =
        d.as_ref().and_then(|d| d.oauth.as_ref()).map(|o| o.developer_portal.clone()).unwrap_or_default();
    let lower = e.message.to_lowercase();
    let redirect = app.redirect_uri(connector_id);
    let (code, hint) = if let Some(h) = e.hint.clone().filter(|_| e.class != ErrorClass::Temporary) {
        // The connector knows what this refusal means (a product missing from the app).
        ("login_failed", h)
    } else if lower.contains("redirect") {
        (
            "redirect_mismatch",
            format!(
                "Register exactly {redirect} as a redirect address of your {name} app ({portal}), then connect again."
            ),
        )
    } else if lower.contains("client") && (lower.contains("invalid") || lower.contains("unauthorized")) {
        (
            "app_keys_rejected",
            format!("Check the client ID and secret of your {name} app ({portal}) and enter them again."),
        )
    } else if let Some(h) = &e.hint {
        ("login_failed", h.clone())
    } else if e.class == ErrorClass::Temporary {
        ("platform_unavailable", format!("{name} did not answer; try again in a minute."))
    } else {
        ("login_failed", format!("See the setup steps for {name} and try again."))
    };
    let code = if e.hint.is_some() && code == "login_failed" { "login_failed" } else { code };
    Error::new(
        if e.class == ErrorClass::Temporary { ErrorKind::Internal } else { ErrorKind::Invalid },
        Problem::new(code, format!("{name} refused the connection: {}", e.message)).hint(hint),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Reply, fake_platform, test_app_with};

    fn redirect_target(url: &str, client: &reqwest::Client) -> impl std::future::Future<Output = String> {
        let req = client.get(url).send();
        async move { req.await.unwrap().headers()["location"].to_str().unwrap().to_string() }
    }

    #[tokio::test]
    async fn login_against_the_stand_in() {
        let platform = fake_platform().await;
        let (app, _d) = test_app_with(&platform.base).await;
        let e = start(&app, "fake", None).await.unwrap_err();
        assert_eq!(e.errors[0].code, "app_keys_missing");
        assert!(e.errors[0].hint.as_ref().unwrap().contains(&app.redirect_uri("fake")));

        accounts::save_app_keys(&app, "fake", "client-1", "secret-1").unwrap();
        let Started::Browser { url, redirect_uri } = start(&app, "fake", None).await.unwrap() else {
            panic!()
        };
        assert_eq!(redirect_uri, format!("{}/connect/fake/callback", app.config.public_url));
        // The person approves on the platform; it sends the browser back with a code.
        let no_redirect =
            reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
        let back = redirect_target(&url, &no_redirect).await;
        assert!(back.starts_with(&redirect_uri));
        let q = crate::testing::parse_query(back.split('?').nth(1).unwrap());
        let cb =
            Callback { code: q.get("code").cloned(), state: q.get("state").cloned(), ..Default::default() };
        let saved = complete(&app, "fake", &cb).await.unwrap();
        assert_eq!(saved[0].name, "Fake Person");
        // PKCE: the verifier sent matches the challenge given at start.
        let token_req = &platform.calls("POST", "/oauth/token")[0];
        let auth_req = &platform.calls("GET", "/oauth/authorize")[0];
        assert_eq!(pkce_challenge(&token_req.form()["code_verifier"]), auth_req.query["code_challenge"]);
        // The state is used once.
        let again = complete(&app, "fake", &cb).await.unwrap_err();
        assert_eq!(again.errors[0].code, "login_expired");
    }

    #[tokio::test]
    async fn redirect_mismatch_names_the_address_to_register() {
        let platform = fake_platform().await;
        platform.on("POST", "/oauth/token", |_| {
            Reply::json(400, serde_json::json!({"error": "invalid_request", "error_description": "redirect_uri does not match"}))
        });
        let (app, _d) = test_app_with(&platform.base).await;
        accounts::save_app_keys(&app, "fake", "c", "s").unwrap();
        let Started::Browser { url, .. } = start(&app, "fake", None).await.unwrap() else { panic!() };
        let state = crate::testing::parse_query(url.split('?').nth(1).unwrap())["state"].clone();
        let e = complete(
            &app,
            "fake",
            &Callback { code: Some("c".into()), state: Some(state), ..Default::default() },
        )
        .await
        .unwrap_err();
        let p = &e.errors[0];
        assert_eq!(p.code, "redirect_mismatch");
        let hint = p.hint.as_ref().unwrap();
        assert!(hint.contains("/connect/fake/callback") && hint.contains("/developers"), "{hint}");
    }
}
