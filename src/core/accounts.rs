//! Connected accounts and platform app keys. Secrets are sealed by the vault before they are
//! stored and never leave this module except to a connector.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::app::App;
use crate::connectors::{AccountView, AppKeys, NewAccount, Renewed};
use crate::core::time::to_rfc3339;
use crate::error::{Error, ErrorKind, Problem, Result};

/// Days before expiry when an account without a refresh token is flagged.
pub const RECONNECT_WARNING_DAYS: i64 = 7;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    Ok,
    ReconnectSoon,
    ReconnectRequired,
}

/// An account as every interface shows it. Never carries a token.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Account {
    pub id: String,
    pub connector: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    pub state: Health,
    /// Why the account needs attention.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// When access expires, if the platform said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    pub renews_itself: bool,
    /// Non-secret settings (a site's layout).
    pub settings: Value,
    pub groups: Vec<String>,
    /// The connector's verification label (`verified` or `unverified`), and its guide, so the
    /// person knows whether the connector was confirmed with real posts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connector_verification: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connector_guide: Option<String>,
}

/// Fill in what the account's connector declares (its label and guide).
fn with_connector(app: &App, mut a: Account) -> Account {
    if let Some(c) = app.registry.get(&a.connector) {
        let d = c.descriptor();
        a.connector_verification = Some(d.verification.label().to_string());
        a.connector_guide = Some(crate::connectors::guide_url(&d.guide));
    }
    a
}

pub fn health(state: &str, expires_at: Option<i64>, has_refresh: bool, now: i64) -> Health {
    match state {
        "reconnect_required" => Health::ReconnectRequired,
        _ => match expires_at {
            Some(exp) if !has_refresh && exp <= now => Health::ReconnectRequired,
            Some(exp) if !has_refresh && exp - now < RECONNECT_WARNING_DAYS * 86_400 => Health::ReconnectSoon,
            _ => Health::Ok,
        },
    }
}

const SELECT: &str = "SELECT id, connector, name, handle, picture, state, state_note, expires_at, has_refresh, settings,
    (SELECT group_concat(g.name, char(31)) FROM group_accounts ga JOIN groups g ON g.id = ga.group_id WHERE ga.account_id = accounts.id)
    FROM accounts";

fn row(r: &rusqlite::Row, now: i64) -> rusqlite::Result<Account> {
    let state: String = r.get(5)?;
    let expires_at: Option<i64> = r.get(7)?;
    let has_refresh: bool = r.get::<_, i64>(8)? != 0;
    let settings: String = r.get(9)?;
    let groups: Option<String> = r.get(10)?;
    let h = health(&state, expires_at, has_refresh, now);
    let note: Option<String> = r.get(6)?;
    let note = match h {
        Health::ReconnectSoon => Some(format!(
            "Access ends {}; this platform gives no way to renew it, so reconnect before then",
            expires_at.map(to_rfc3339).unwrap_or_default()
        )),
        Health::ReconnectRequired if note.is_none() => Some("Access has ended; reconnect the account".into()),
        Health::Ok => None,
        _ => note,
    };
    let mut groups: Vec<String> =
        groups.map(|g| g.split('\u{1f}').map(String::from).collect()).unwrap_or_default();
    groups.sort();
    Ok(Account {
        id: r.get(0)?,
        connector: r.get(1)?,
        name: r.get(2)?,
        handle: r.get(3)?,
        picture: r.get(4)?,
        state: h,
        note,
        expires_at: expires_at.map(to_rfc3339),
        renews_itself: has_refresh,
        settings: serde_json::from_str(&settings).unwrap_or(json!({})),
        groups,
        connector_verification: None,
        connector_guide: None,
    })
}

pub fn list(app: &App) -> Result<Vec<Account>> {
    let now = app.now();
    app.store
        .read(|c| {
            let mut st =
                c.prepare(&format!("{SELECT} WHERE state != 'disconnected' ORDER BY connector, name"))?;
            let rows = st.query_map([], |r| row(r, now))?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
        .map(|rows| rows.into_iter().map(|a| with_connector(app, a)).collect())
}

pub fn unknown_account(id: &str) -> Error {
    Error::not_found("unknown_account", format!("No connected account has the id '{id}'"))
        .with_hint("List accounts with `sendcast list-accounts`.")
}

pub fn get(app: &App, id: &str) -> Result<Account> {
    let now = app.now();
    app.store
        .read(|c| {
            Ok(c.query_row(&format!("{SELECT} WHERE id = ?1 AND state != 'disconnected'"), [id], |r| {
                row(r, now)
            })
            .optional()?)
        })?
        .map(|a| with_connector(app, a))
        .ok_or_else(|| unknown_account(id))
}

/// The account's name even after it was disconnected (for history).
pub fn name_of(app: &App, id: &str) -> Result<Option<(String, String)>> {
    app.store.read(|c| {
        Ok(c.query_row("SELECT name, connector FROM accounts WHERE id = ?1", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?)
    })
}

pub fn view(app: &App, id: &str) -> Result<AccountView> {
    let a = get(app, id)?;
    let external_id: String = app
        .store
        .read(|c| Ok(c.query_row("SELECT external_id FROM accounts WHERE id = ?1", [id], |r| r.get(0))?))?;
    Ok(AccountView { id: a.id, external_id, name: a.name, handle: a.handle, settings: a.settings })
}

/// The unsealed credentials of an account, for its connector only.
pub fn secret(app: &App, id: &str) -> Result<Value> {
    let sealed: Option<Vec<u8>> = app.store.read(|c| {
        Ok(c.query_row("SELECT secret FROM accounts WHERE id = ?1 AND state != 'disconnected'", [id], |r| {
            r.get(0)
        })
        .optional()?)
    })?;
    let sealed = sealed.ok_or_else(|| unknown_account(id))?;
    app.vault.open_json(&sealed)
}

/// Store the accounts a login returned. One login may cover several accounts; reconnecting an
/// account updates it in place.
pub fn save_new(app: &App, connector: &str, accounts: Vec<NewAccount>) -> Result<Vec<Account>> {
    let now = app.now();
    let mut ids = vec![];
    for a in accounts {
        let sealed = app.vault.seal_json(&a.secret)?;
        let id = app.store.write(|tx| {
            let existing: Option<String> = tx
                .query_row(
                    "SELECT id FROM accounts WHERE connector = ?1 AND external_id = ?2",
                    params![connector, a.external_id],
                    |r| r.get(0),
                )
                .optional()?;
            let id = existing.unwrap_or_else(|| crate::new_id("acc"));
            tx.execute(
                "INSERT INTO accounts (id, connector, external_id, name, handle, picture, secret, settings, expires_at,
                     has_refresh, state, state_note, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'ok', NULL, ?11, ?11)
                 ON CONFLICT(id) DO UPDATE SET name = excluded.name, handle = excluded.handle,
                     picture = excluded.picture, secret = excluded.secret, expires_at = excluded.expires_at,
                     has_refresh = excluded.has_refresh, state = 'ok', state_note = NULL,
                     settings = CASE WHEN accounts.state = 'disconnected' THEN excluded.settings
                                     ELSE json_patch(excluded.settings, accounts.settings) END,
                     updated_at = excluded.updated_at",
                params![
                    id,
                    connector,
                    a.external_id,
                    a.name,
                    a.handle,
                    a.picture,
                    sealed,
                    a.settings.to_string(),
                    a.expires_in.map(|s| now + s),
                    a.has_refresh as i64,
                    now
                ],
            )?;
            Ok(id)
        })?;
        ids.push(id);
    }
    ids.iter().map(|id| get(app, id)).collect()
}

/// Save renewed credentials. The refresh token and access token are written in one transaction.
pub fn save_renewed(app: &App, id: &str, r: &Renewed) -> Result<()> {
    let sealed = app.vault.seal_json(&r.secret)?;
    let now = app.now();
    app.store.write(|tx| {
        tx.execute(
            "UPDATE accounts SET secret = ?2, expires_at = ?3, has_refresh = ?4, state = 'ok', state_note = NULL,
                 updated_at = ?5 WHERE id = ?1",
            params![id, sealed, r.expires_in.map(|s| now + s), r.has_refresh as i64, now],
        )?;
        Ok(())
    })
}

pub fn mark_reconnect_required(app: &App, id: &str, note: &str) -> Result<()> {
    let now = app.now();
    app.store.write(|tx| {
        tx.execute(
            "UPDATE accounts SET state = 'reconnect_required', state_note = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, note, now],
        )?;
        Ok(())
    })
}

pub fn mark_ok(app: &App, id: &str) -> Result<()> {
    app.store.write(|tx| {
        tx.execute(
            "UPDATE accounts SET state = 'ok', state_note = NULL WHERE id = ?1 AND state = 'reconnect_required'",
            [id],
        )?;
        Ok(())
    })
}

/// Change some of an account's settings: the given ones replace the stored ones, the rest stay.
pub fn update_settings(app: &App, id: &str, given: &Value) -> Result<Account> {
    let a = get(app, id)?;
    let connector = app.registry.get(&a.connector).ok_or_else(|| Error::internal("connector missing"))?;
    let Some(given) = given.as_object() else {
        return Err(Error::invalid(vec![
            Problem::new("bad_input", "Settings must be an object").at("settings"),
        ]));
    };
    let mut merged = a.settings.as_object().cloned().unwrap_or_default();
    for (k, v) in given {
        merged.insert(k.clone(), v.clone());
    }
    let settings = &Value::Object(merged);
    let problems = connector.validate_settings(settings);
    if !problems.is_empty() {
        return Err(Error::invalid(problems.into_iter().map(|p| p.under("settings")).collect()));
    }
    app.store.write(|tx| {
        tx.execute("UPDATE accounts SET settings = ?2 WHERE id = ?1", params![id, settings.to_string()])?;
        Ok(())
    })?;
    get(app, id)
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CheckResult {
    pub account: Account,
    /// Whether the platform accepted the credentials.
    pub works: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Where a sample post would go with the account's settings (a site's paths).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sample: Vec<String>,
}

/// Call the platform to see whether the account's credentials still work. Renews access first
/// when the platform refuses them and a refresh is possible.
pub async fn check(app: &App, id: &str) -> Result<CheckResult> {
    let a = get(app, id)?;
    let connector = app.registry.get(&a.connector).ok_or_else(|| Error::internal("connector missing"))?;
    let v = view(app, id)?;
    let mut result = connector.check(&app.http, &v, &secret(app, id)?).await;
    if matches!(&result, Err(e) if e.class == crate::connectors::ErrorClass::Credentials)
        && crate::scheduler::refresh_account(app, id).await.unwrap_or(false)
    {
        result = connector.check(&app.http, &v, &secret(app, id)?).await;
    }
    let problem = match result {
        Ok(()) => {
            mark_ok(app, id)?;
            None
        }
        Err(e) if e.class == crate::connectors::ErrorClass::Credentials => {
            mark_reconnect_required(
                app,
                id,
                &format!("The platform refused the credentials: {}", e.message),
            )?;
            Some(e.to_string())
        }
        Err(e) => Some(e.to_string()),
    };
    let sample = connector.settings_sample(&view(app, id)?, app.now());
    Ok(CheckResult { account: get(app, id)?, works: problem.is_none(), problem, sample })
}

/// Targets that disconnecting would cancel.
pub fn unstarted_targets(app: &App, id: &str) -> Result<i64> {
    app.store.read(|c| {
        Ok(c.query_row(
            "SELECT COUNT(*) FROM targets WHERE account_id = ?1
             AND state IN ('draft', 'scheduled', 'failed', 'needs_attention')",
            [id],
            |r| r.get(0),
        )?)
    })
}

/// Delete an account's credentials and cancel its unstarted targets. Published history stays.
/// `confirm` must equal the number of targets that will be cancelled.
pub fn disconnect(app: &App, id: &str, confirm: Option<i64>) -> Result<i64> {
    get(app, id)?;
    let n = unstarted_targets(app, id)?;
    if confirm != Some(n) {
        return Err(Error::new(
            ErrorKind::Conflict,
            Problem::new(
                "confirm_disconnect",
                format!("Disconnecting cancels {n} target(s) that are not published yet"),
            )
            .at("confirm")
            .hint(format!("Repeat the request with confirm = {n} to go ahead.")),
        ));
    }
    let now = app.now();
    let empty = app.vault.seal_json(&json!({}))?;
    app.store.write(|tx| {
        tx.execute(
            "UPDATE targets SET state = 'cancelled', due_at = NULL, reason = 'account disconnected', updated_at = ?2
             WHERE account_id = ?1 AND state IN ('draft', 'scheduled', 'failed', 'needs_attention')",
            params![id, now],
        )?;
        tx.execute("DELETE FROM group_accounts WHERE account_id = ?1", [id])?;
        tx.execute(
            "UPDATE accounts SET state = 'disconnected', secret = ?2, has_refresh = 0, expires_at = NULL,
                 updated_at = ?3 WHERE id = ?1",
            params![id, empty, now],
        )?;
        Ok(())
    })?;
    app.poke();
    Ok(n)
}

// ---------------------------------------------------------------------------------------------
// Platform app keys

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PlatformApp {
    pub connector: String,
    pub client_id: String,
    /// The secret is stored; it is never shown again.
    pub has_secret: bool,
    pub updated_at: String,
}

pub fn save_app_keys(
    app: &App,
    connector: &str,
    client_id: &str,
    client_secret: &str,
) -> Result<PlatformApp> {
    let mut problems = vec![];
    if client_id.trim().is_empty() {
        problems.push(Problem::new("missing_input", "The client ID is empty").at("client_id"));
    }
    if client_secret.trim().is_empty() {
        problems.push(Problem::new("missing_input", "The client secret is empty").at("client_secret"));
    }
    if !problems.is_empty() {
        return Err(Error::invalid(problems));
    }
    let sealed = app.vault.seal(client_secret.trim().as_bytes())?;
    let now = app.now();
    app.store.write(|tx| {
        tx.execute(
            "INSERT INTO platform_apps (connector, client_id, secret, updated_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(connector) DO UPDATE SET client_id = excluded.client_id, secret = excluded.secret,
                 updated_at = excluded.updated_at",
            params![connector, client_id.trim(), sealed, now],
        )?;
        Ok(())
    })?;
    Ok(PlatformApp {
        connector: connector.into(),
        client_id: client_id.trim().into(),
        has_secret: true,
        updated_at: to_rfc3339(now),
    })
}

pub fn list_apps(app: &App) -> Result<Vec<PlatformApp>> {
    app.store.read(|c| {
        let mut st =
            c.prepare("SELECT connector, client_id, updated_at FROM platform_apps ORDER BY connector")?;
        let rows = st
            .query_map([], |r| {
                Ok(PlatformApp {
                    connector: r.get(0)?,
                    client_id: r.get(1)?,
                    has_secret: true,
                    updated_at: to_rfc3339(r.get(2)?),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })
}

pub fn app_keys(app: &App, connector: &str) -> Result<Option<AppKeys>> {
    let row: Option<(String, Vec<u8>)> = app.store.read(|c| {
        Ok(c.query_row(
            "SELECT client_id, secret FROM platform_apps WHERE connector = ?1",
            [connector],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
    })?;
    match row {
        None => Ok(None),
        Some((client_id, sealed)) => {
            let secret =
                String::from_utf8(app.vault.open(&sealed)?).map_err(|e| Error::internal(e.to_string()))?;
            Ok(Some(AppKeys { client_id, client_secret: secret }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::test_app;

    fn new_account(ext: &str, token: &str) -> NewAccount {
        NewAccount {
            external_id: ext.into(),
            name: format!("Person {ext}"),
            handle: Some(format!("@{ext}")),
            picture: None,
            secret: json!({"access_token": token, "refresh_token": format!("r-{token}")}),
            expires_in: None,
            has_refresh: true,
            settings: json!({}),
        }
    }

    #[tokio::test]
    async fn tokens_are_sealed_and_never_listed() {
        let (app, _dir) = test_app().await;
        let saved = save_new(&app, "fake", vec![new_account("u1", "TOKEN-AAA")]).unwrap();
        assert_eq!(saved.len(), 1);
        // The database file holds no token in clear text.
        drop(app.store.write(|tx| Ok(tx.execute_batch("PRAGMA wal_checkpoint(FULL)")?)));
        let raw = std::fs::read(app.config.db_path()).unwrap();
        assert!(!raw.windows(9).any(|w| w == b"TOKEN-AAA"));
        // Listing shows name and state, no token.
        let listed = serde_json::to_string(&list(&app).unwrap()).unwrap();
        assert!(listed.contains("Person u1"));
        assert!(!listed.contains("TOKEN") && !listed.contains("r-TOKEN"));
        // The connector can still read it.
        assert_eq!(secret(&app, &saved[0].id).unwrap()["access_token"], "TOKEN-AAA");
        // App secrets too.
        save_app_keys(&app, "x", "client-1", "APPSECRET-1").unwrap();
        assert!(!serde_json::to_string(&list_apps(&app).unwrap()).unwrap().contains("APPSECRET"));
        assert_eq!(app_keys(&app, "x").unwrap().unwrap().client_secret, "APPSECRET-1");
    }

    #[tokio::test]
    async fn check_calls_the_platform() {
        let platform = crate::testing::fake_platform().await;
        let (app, _d) = crate::testing::test_app_with(&platform.base).await;
        let id = crate::testing::connect_fake(&app, "a").await;
        let r = check(&app, &id).await.unwrap();
        assert!(r.works);
        assert_eq!(platform.calls("GET", "/me").len(), 1);
        platform.on("GET", "/me", |_| crate::testing::Reply::json(401, json!({})));
        platform.on("POST", "/oauth/token", |_| crate::testing::Reply::json(400, json!({})));
        save_app_keys(&app, "fake", "c", "s").unwrap();
        let r = check(&app, &id).await.unwrap();
        assert!(!r.works);
        assert_eq!(r.account.state, Health::ReconnectRequired);
    }

    #[test]
    fn health_states() {
        let now = 1_000_000;
        assert_eq!(health("ok", None, false, now), Health::Ok);
        assert_eq!(health("ok", Some(now + 5 * 86_400), false, now), Health::ReconnectSoon);
        assert_eq!(health("ok", Some(now + 5 * 86_400), true, now), Health::Ok);
        assert_eq!(health("ok", Some(now - 1), false, now), Health::ReconnectRequired);
        assert_eq!(health("reconnect_required", None, true, now), Health::ReconnectRequired);
    }

    #[tokio::test]
    async fn reconnect_soon_shows_the_expiry_date() {
        let (app, _dir) = test_app().await;
        let mut a = new_account("li", "t");
        a.has_refresh = false;
        a.expires_in = Some(5 * 86_400);
        let acc = &save_new(&app, "fake", vec![a]).unwrap()[0];
        assert_eq!(acc.state, Health::ReconnectSoon);
        assert!(acc.note.as_ref().unwrap().contains(acc.expires_at.as_ref().unwrap()));
    }

    #[tokio::test]
    async fn disconnect_needs_the_count_and_keeps_history() {
        let (app, _dir) = test_app().await;
        let acc = save_new(&app, "fake", vec![new_account("u1", "t")]).unwrap().remove(0);
        let post = crate::testing::schedule_simple(&app, &[&acc.id], "hello", app.now() + 3600).await;
        let published = crate::testing::schedule_simple(&app, &[&acc.id], "old", app.now() + 7200).await;
        app.store
            .write(|tx| {
                tx.execute("UPDATE targets SET state = 'published' WHERE post_id = ?1", [&published])?;
                Ok(())
            })
            .unwrap();
        let e = disconnect(&app, &acc.id, None).unwrap_err();
        assert_eq!(e.errors[0].code, "confirm_disconnect");
        assert!(e.errors[0].message.contains("cancels 1 target"));
        assert!(get(&app, &acc.id).is_ok(), "nothing removed before confirming");

        assert_eq!(disconnect(&app, &acc.id, Some(1)).unwrap(), 1);
        assert!(get(&app, &acc.id).is_err());
        assert!(secret(&app, &acc.id).is_err());
        let states: Vec<String> = app
            .store
            .read(|c| {
                let mut st =
                    c.prepare("SELECT state FROM targets WHERE post_id IN (?1, ?2) ORDER BY post_id = ?2")?;
                Ok(st.query_map([&post, &published], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?)
            })
            .unwrap();
        assert_eq!(states, vec!["cancelled", "published"]);
        assert_eq!(name_of(&app, &acc.id).unwrap().unwrap().0, "Person u1");
    }
}
