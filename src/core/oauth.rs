//! Connecting accounts: the browser login shared by OAuth connectors (state stored with an expiry,
//! PKCE, a redirect address built from the public address) and the entered-credentials path.
//! Platform errors are mapped to the setup step that fixes them.

use base64::Engine;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::app::App;
use crate::connectors::{ConnectorError, ErrorClass, LoginKind, NewAccount};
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

/// How a browser login ended.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Completed {
    /// The accounts were saved.
    Saved { accounts: Vec<Account> },
    /// The login found several accounts; the person chooses which to save within 15 minutes.
    Choose { pending: PendingLogin },
}

/// One account found by a login, as shown while the person chooses: never its credentials.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct FoundAccount {
    pub external_id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
}

/// A login waiting for the person to choose which found accounts to save.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct PendingLogin {
    /// Pass to `pick-accounts`.
    pub token: String,
    pub connector: String,
    pub connector_name: String,
    pub accounts: Vec<FoundAccount>,
    /// When the found accounts and their credentials are deleted (RFC 3339).
    pub expires_at: String,
}

/// What is sealed in `pending_logins.accounts`.
#[derive(Serialize, Deserialize)]
struct Sealed {
    external_id: String,
    name: String,
    handle: Option<String>,
    picture: Option<String>,
    secret: Value,
    expires_in: Option<i64>,
    has_refresh: bool,
    settings: Value,
}

impl From<NewAccount> for Sealed {
    fn from(a: NewAccount) -> Sealed {
        Sealed {
            external_id: a.external_id,
            name: a.name,
            handle: a.handle,
            picture: a.picture,
            secret: a.secret,
            expires_in: a.expires_in,
            has_refresh: a.has_refresh,
            settings: a.settings,
        }
    }
}

impl From<Sealed> for NewAccount {
    fn from(a: Sealed) -> NewAccount {
        NewAccount {
            external_id: a.external_id,
            name: a.name,
            handle: a.handle,
            picture: a.picture,
            secret: a.secret,
            expires_in: a.expires_in,
            has_refresh: a.has_refresh,
            settings: a.settings,
        }
    }
}

/// Delete pending choices that were not made in time, with their credentials.
pub fn purge_pending(app: &App, now: i64) -> Result<usize> {
    app.store.write(|tx| Ok(tx.execute("DELETE FROM pending_logins WHERE expires_at < ?1", [now])?))
}

/// Hold the found accounts, sealed, until the person chooses (`pick`) or 15 minutes pass. Called
/// by `finish` for a connector with `choose_accounts`; public for tests of the choice.
pub fn hold(app: &App, connector_id: &str, found: Vec<NewAccount>) -> Result<PendingLogin> {
    let now = app.now();
    purge_pending(app, now)?;
    let token = random_token(18);
    let shown: Vec<FoundAccount> = found
        .iter()
        .map(|a| FoundAccount {
            external_id: a.external_id.clone(),
            name: a.name.clone(),
            handle: a.handle.clone(),
            picture: a.picture.clone(),
        })
        .collect();
    let sealed: Vec<Sealed> = found.into_iter().map(Sealed::from).collect();
    let bytes = app.vault.seal(&serde_json::to_vec(&sealed).map_err(|e| Error::internal(e.to_string()))?)?;
    let expires = now + STATE_TTL_SECS;
    app.store.write(|tx| {
        tx.execute(
            "INSERT INTO pending_logins (token, connector, accounts, created_at, expires_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![token, connector_id, bytes, now, expires],
        )?;
        Ok(())
    })?;
    app.poke();
    Ok(PendingLogin {
        token,
        connector: connector_id.into(),
        connector_name: app.registry.get(connector_id).map(|c| c.descriptor().name).unwrap_or_default(),
        accounts: shown,
        expires_at: crate::core::time::to_rfc3339(expires),
    })
}

fn open_pending(app: &App, bytes: &[u8]) -> Result<Vec<Sealed>> {
    serde_json::from_slice(&app.vault.open(bytes)?).map_err(|e| Error::internal(e.to_string()))
}

/// Logins waiting for a choice, with the found accounts' names and ids but no credentials.
pub fn list_pending(app: &App) -> Result<Vec<PendingLogin>> {
    let now = app.now();
    purge_pending(app, now)?;
    let rows: Vec<(String, String, Vec<u8>, i64)> = app.store.read(|c| {
        let mut st = c.prepare(
            "SELECT token, connector, accounts, expires_at FROM pending_logins ORDER BY created_at",
        )?;
        Ok(st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    rows.into_iter()
        .map(|(token, connector, bytes, exp)| {
            let accounts = open_pending(app, &bytes)?
                .into_iter()
                .map(|a| FoundAccount {
                    external_id: a.external_id,
                    name: a.name,
                    handle: a.handle,
                    picture: a.picture,
                })
                .collect();
            Ok(PendingLogin {
                connector_name: app.registry.get(&connector).map(|c| c.descriptor().name).unwrap_or_default(),
                token,
                connector,
                accounts,
                expires_at: crate::core::time::to_rfc3339(exp),
            })
        })
        .collect()
}

/// One waiting choice, by token.
pub fn get_pending(app: &App, token: &str) -> Result<PendingLogin> {
    list_pending(app)?.into_iter().find(|p| p.token == token).ok_or_else(pending_gone)
}

fn pending_gone() -> Error {
    Error::invalid(vec![
        Problem::new(
            "login_choice_expired",
            "This account choice does not exist or was not made within 15 minutes",
        )
        .at("pending")
        .hint("The found accounts and their credentials were deleted. Log in again to choose."),
    ])
}

/// Save the chosen accounts of a waiting login, by their ids on the platform, and discard the
/// others with their credentials.
pub fn pick(app: &App, token: &str, chosen: &[String]) -> Result<Vec<Account>> {
    let now = app.now();
    purge_pending(app, now)?;
    let row: Option<(String, Vec<u8>)> = app.store.read(|c| {
        Ok(c.query_row(
            "SELECT connector, accounts FROM pending_logins WHERE token = ?1 AND expires_at >= ?2",
            params![token, now],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
    })?;
    let Some((connector, bytes)) = row else { return Err(pending_gone()) };
    let found = open_pending(app, &bytes)?;
    if chosen.is_empty() {
        return Err(Error::invalid(vec![
            Problem::new("nothing_chosen", "Choose at least one account to save").at("accounts"),
        ]));
    }
    let unknown: Vec<&String> =
        chosen.iter().filter(|c| !found.iter().any(|a| &a.external_id == *c)).collect();
    if !unknown.is_empty() {
        let ids =
            found.iter().map(|a| format!("{} ({})", a.external_id, a.name)).collect::<Vec<_>>().join(", ");
        return Err(Error::invalid(vec![
            Problem::new(
                "unknown_found_account",
                format!(
                    "{} {} not among the accounts this login found",
                    unknown.iter().map(|u| format!("'{u}'")).collect::<Vec<_>>().join(", "),
                    if unknown.len() == 1 { "is" } else { "are" }
                ),
            )
            .at("accounts")
            .hint(format!("Found: {ids}.")),
        ]));
    }
    let keep: Vec<NewAccount> =
        found.into_iter().filter(|a| chosen.contains(&a.external_id)).map(NewAccount::from).collect();
    app.store.write(|tx| Ok(tx.execute("DELETE FROM pending_logins WHERE token = ?1", [token])?))?;
    accounts::save_new(app, &connector, keep)
}

/// Finish a browser login: check the state, exchange the code, save the accounts.
pub async fn complete(app: &App, connector_id: &str, cb: &Callback) -> Result<Vec<Account>> {
    match finish(app, connector_id, cb).await? {
        Completed::Saved { accounts } => Ok(accounts),
        Completed::Choose { .. } => Err(Error::internal("this login waits for an account choice")),
    }
}

/// Finish a browser login: check the state and exchange the code. When the connector lets the
/// person choose and the login found more than one account, hold them for the choice; otherwise
/// save them.
pub async fn finish(app: &App, connector_id: &str, cb: &Callback) -> Result<Completed> {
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
    let Some(verifier) = verifier else {
        return Err(Error::invalid(vec![
            Problem::new("login_expired", "This login was not started here or took longer than 15 minutes")
                .hint("Start the connection again."),
        ]));
    };
    // Only an answer to a login started here is shown: anyone can open this address with any text.
    if let Some(err) = &cb.error {
        let desc = cb.error_description.clone().unwrap_or_default();
        let mut e = ConnectorError::invalid(format!("{err}: {desc}"));
        e.hint = c.login_error_hint(err, &desc);
        return Err(login_error(app, connector_id, e));
    }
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
    if c.descriptor().choose_accounts && found.len() > 1 {
        return Ok(Completed::Choose { pending: hold(app, connector_id, found)? });
    }
    Ok(Completed::Saved { accounts: accounts::save_new(app, connector_id, found)? })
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
    async fn logging_in_again_renews_the_account_in_place() {
        let platform = fake_platform().await;
        let (app, _d) = test_app_with(&platform.base).await;
        accounts::save_app_keys(&app, "fake", "client-1", "secret-1").unwrap();
        let login = || async {
            let Started::Browser { url, .. } = start(&app, "fake", None).await.unwrap() else { panic!() };
            let no_redirect =
                reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
            let back = redirect_target(&url, &no_redirect).await;
            let q = crate::testing::parse_query(back.split('?').nth(1).unwrap());
            let cb = Callback {
                code: q.get("code").cloned(),
                state: q.get("state").cloned(),
                ..Default::default()
            };
            complete(&app, "fake", &cb).await.unwrap()
        };
        let first = login().await.remove(0);
        crate::core::groups::create(&app, "Music", std::slice::from_ref(&first.id)).unwrap();
        let post = crate::testing::schedule_simple(&app, &[&first.id], "Later", app.now() + 86_400).await;
        accounts::update_settings(&app, &first.id, &serde_json::json!({"board": "b-1"})).ok();
        let before = accounts::get(&app, &first.id).unwrap();
        accounts::mark_reconnect_required(&app, &first.id, "access refused").unwrap();

        // Reconnect: the same login again, without disconnecting.
        let second = login().await.remove(0);
        assert_eq!(second.id, first.id, "the same account, not a new one");
        let after = accounts::get(&app, &first.id).unwrap();
        assert_eq!(after.state, accounts::Health::Ok);
        assert_eq!(after.groups, vec!["Music".to_string()]);
        assert_eq!(after.settings, before.settings, "settings kept");
        assert_eq!(accounts::list(&app).unwrap().len(), 1);
        let p = crate::core::posts::get(&app, &post).unwrap();
        assert!(
            p.targets
                .iter()
                .all(|t| t.state == crate::core::posts::State::Scheduled && t.account_id == first.id),
            "the scheduled post still targets the account"
        );
    }

    /// Log in to `pages` with `n` Pages found; returns the app and how the login ended.
    async fn pages_login(n: usize) -> (std::sync::Arc<App>, tempfile::TempDir, Completed) {
        let platform = fake_platform().await;
        let (app, d) = crate::testing::test_app_using(vec![std::sync::Arc::new(crate::testing::Pages::new(
            n,
            &platform.base,
        ))])
        .await;
        accounts::save_app_keys(&app, "pages", "c", "s").unwrap();
        let Started::Browser { url, .. } = start(&app, "pages", None).await.unwrap() else { panic!() };
        let state = crate::testing::parse_query(url.split('?').nth(1).unwrap())["state"].clone();
        let done = finish(
            &app,
            "pages",
            &Callback { code: Some("c".into()), state: Some(state), ..Default::default() },
        )
        .await
        .unwrap();
        (app, d, done)
    }

    fn pending_rows(app: &App) -> i64 {
        app.store.read(|c| Ok(c.query_row("SELECT COUNT(*) FROM pending_logins", [], |r| r.get(0))?)).unwrap()
    }

    #[tokio::test]
    async fn choose_two_of_five_pages() {
        let (app, _d, done) = pages_login(5).await;
        let Completed::Choose { pending } = done else { panic!("expected a choice") };
        assert_eq!(pending.accounts.len(), 5);
        assert!(accounts::list(&app).unwrap().is_empty(), "nothing is saved before the choice");
        // The found accounts are held sealed: no token in the database file.
        drop(app.store.write(|tx| Ok(tx.execute_batch("PRAGMA wal_checkpoint(FULL)")?)));
        let raw = std::fs::read(app.config.db_path()).unwrap();
        assert!(!raw.windows(10).any(|w| w == b"PAGE-TOKEN"));

        let saved = pick(&app, &pending.token, &["page-2".into(), "page-4".into()]).unwrap();
        assert_eq!(saved.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), vec!["Page 2", "Page 4"]);
        assert_eq!(accounts::list(&app).unwrap().len(), 2);
        assert_eq!(accounts::secret(&app, &saved[0].id).unwrap()["access_token"], "PAGE-TOKEN-2");
        // The other three are gone with their credentials.
        assert_eq!(pending_rows(&app), 0);
        assert_eq!(
            pick(&app, &pending.token, &["page-1".into()]).unwrap_err().errors[0].code,
            "login_choice_expired"
        );
    }

    #[tokio::test]
    async fn a_choice_not_made_in_15_minutes_is_deleted() {
        let (app, _d, done) = pages_login(3).await;
        let Completed::Choose { pending } = done else { panic!() };
        crate::testing::manual_clock(&app).advance(STATE_TTL_SECS + 1);
        // The scheduler wakes for the expiry and deletes the found accounts.
        assert!(crate::scheduler::next_wake(&app).unwrap().is_some());
        let sched = crate::scheduler::Scheduler::new(app.clone());
        sched.step().await;
        assert_eq!(pending_rows(&app), 0);
        let e = pick(&app, &pending.token, &["page-1".into()]).unwrap_err();
        assert_eq!(e.errors[0].code, "login_choice_expired");
        assert!(e.errors[0].hint.as_deref().unwrap().contains("Log in again"));
        assert!(accounts::list(&app).unwrap().is_empty());
    }

    #[tokio::test]
    async fn one_account_found_is_saved_without_a_choice() {
        let (app, _d, done) = pages_login(1).await;
        let Completed::Saved { accounts: saved } = done else { panic!("expected the account to be saved") };
        assert_eq!(saved[0].name, "Page 1");
        assert_eq!(pending_rows(&app), 0);
    }

    #[tokio::test]
    async fn an_agent_lists_waiting_choices_and_picks_one() {
        let (app, _d, done) = pages_login(5).await;
        let Completed::Choose { pending } = done else { panic!() };
        let listed =
            crate::ops::call(app.clone(), "list-pending-logins", serde_json::json!({})).await.unwrap();
        let text = listed.to_string();
        assert!(text.contains("Page 3") && text.contains("page-3"));
        assert!(!text.contains("PAGE-TOKEN") && !text.contains("access_token"), "{text}");
        let saved = crate::ops::call(
            app.clone(),
            "pick-accounts",
            serde_json::json!({"pending": pending.token, "accounts": ["page-3"]}),
        )
        .await
        .unwrap();
        assert_eq!(saved[0]["name"], "Page 3");
        let listed =
            crate::ops::call(app.clone(), "list-pending-logins", serde_json::json!({})).await.unwrap();
        assert_eq!(listed, serde_json::json!([]));
        // Picking an id the login did not find names what it found.
        let (app, _d, done) = pages_login(2).await;
        let Completed::Choose { pending } = done else { panic!() };
        let e = pick(&app, &pending.token, &["page-9".into()]).unwrap_err();
        assert_eq!(e.errors[0].code, "unknown_found_account");
        assert!(e.errors[0].hint.as_deref().unwrap().contains("page-1 (Page 1)"));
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
