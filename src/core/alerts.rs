//! Alerts: one message to an address the owner chose when something needs them — a post that
//! failed, an account that must be reconnected, or a post due within a day that cannot go out.
//! Off until an address is set. Each problem is sent once; if it goes away and comes back, again.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::app::App;
use crate::connectors::errors::one_line;
use crate::core::accounts::Health;
use crate::core::checkup;
use crate::core::posts;
use crate::core::queue::short;
use crate::error::{Error, Problem, Result};

const SETTING: &str = "alerts";
/// Wait after a message could not be delivered: this long, then twice as long each time.
const RETRY: Duration = Duration::from_secs(300);
const LONGEST_RETRY: Duration = Duration::from_secs(6 * 3600);
const TIMEOUT: Duration = Duration::from_secs(20);
/// Most problems spelled out in one message.
const MAX_LINES: usize = 10;

/// How the message is written, by what receives it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    /// Slack and Discord by their webhook addresses, ntfy when the host is named so, else JSON.
    #[default]
    Auto,
    Ntfy,
    Slack,
    Discord,
    /// `{"title", "text", "problems": [{"key", "text"}]}`, for a script or n8n.
    Json,
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetAlerts {
    /// The address messages are posted to. Empty to turn alerts off.
    pub url: String,
    #[serde(default)]
    pub format: Format,
}

/// Where alerts go. The full address is not shown: for ntfy, Slack and Discord it is the secret.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct AlertsView {
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<Format>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Event {
    key: String,
    text: String,
}

fn load(app: &App) -> Result<Option<SetAlerts>> {
    let Some(sealed) = app.setting(SETTING)?.filter(|s| !s.is_empty()) else { return Ok(None) };
    let bytes = hex::decode(sealed).map_err(|e| Error::internal(format!("alerts setting: {e}")))?;
    Ok(Some(serde_json::from_value(app.vault.open_json(&bytes)?)?))
}

/// Plain http is accepted only for this machine and private networks, where a home ntfy lives.
fn check_url(url: &str) -> std::result::Result<reqwest::Url, Problem> {
    let bad = |m: &str| Problem::new("bad_address", m).at("url");
    let u = reqwest::Url::parse(url).map_err(|_| {
        bad("This is not a web address").hint("For example https://ntfy.sh/<a long random topic>.")
    })?;
    match u.scheme() {
        "https" => Ok(u),
        "http" if crate::connectors::is_private(&u) => Ok(u),
        _ => Err(bad("Use an https address; plain http is accepted only on your own network")),
    }
}

fn resolve(format: Format, url: &reqwest::Url) -> Format {
    let host = url.host_str().unwrap_or_default();
    match format {
        Format::Auto if host == "hooks.slack.com" => Format::Slack,
        Format::Auto
            if matches!(host, "discord.com" | "discordapp.com")
                && url.path().starts_with("/api/webhooks/") =>
        {
            Format::Discord
        }
        Format::Auto if host.split('.').any(|l| l == "ntfy") => Format::Ntfy,
        Format::Auto => Format::Json,
        f => f,
    }
}

pub fn view(app: &App) -> Result<AlertsView> {
    Ok(match load(app)? {
        None => AlertsView { enabled: false, host: None, format: None },
        Some(s) => {
            let url = reqwest::Url::parse(&s.url).ok();
            AlertsView {
                enabled: true,
                host: url.as_ref().and_then(|u| u.host_str()).map(String::from),
                format: url.as_ref().map(|u| resolve(s.format, u)),
            }
        }
    })
}

pub fn set(app: &App, s: &SetAlerts) -> Result<AlertsView> {
    let url = s.url.trim();
    if url.is_empty() {
        app.set_setting(SETTING, "")?;
    } else {
        check_url(url).map_err(|p| Error::invalid(vec![p]))?;
        let sealed = app.vault.seal_json(&json!({"url": url, "format": s.format}))?;
        app.set_setting(SETTING, &hex::encode(sealed))?;
    }
    // A new address hears about everything that is wrong now.
    app.store.write(|tx| Ok(tx.execute("DELETE FROM alerts_sent", [])?))?;
    app.poke();
    view(app)
}

/// Everything that needs the owner now.
fn events(app: &App) -> Result<Vec<Event>> {
    let mut out = vec![];
    let att = posts::attention(app)?;
    for a in att.accounts {
        let what =
            if a.state == Health::ReconnectSoon { "needs reconnecting soon" } else { "must be reconnected" };
        let platform = crate::web::platform_name(app, &a.connector);
        out.push(Event {
            key: format!(
                "account:{}:{}",
                a.id,
                if a.state == Health::ReconnectSoon { "soon" } else { "now" }
            ),
            text: format!("{} on {platform} {what}. {}", a.name, a.note.unwrap_or_default()),
        });
    }
    for t in att.targets {
        let state = t.state.as_str().replace('_', " ");
        let platform = crate::web::platform_name(app, &t.connector);
        out.push(Event {
            key: format!("target:{}", t.target_id),
            text: format!(
                "{} on {platform}: \"{}\" {}. {}",
                t.account_name,
                short(t.text.lines().next().unwrap_or_default(), 60),
                if state == "failed" { "failed".into() } else { format!("is {state}") },
                t.reason.unwrap_or_default()
            ),
        });
    }
    type Row = (String, String, Option<String>);
    let comments: Vec<Row> = app.store.read(|c| {
        let mut st = c.prepare(
            "SELECT c.target_id, t.account_id, c.reason FROM comments c JOIN targets t ON t.id = c.target_id
             WHERE c.state IN ('failed', 'needs_attention') AND c.updated_at >= ?1 ORDER BY c.updated_at",
        )?;
        Ok(st
            .query_map([app.now() - 7 * 86_400], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?)
    })?;
    for (target, account, reason) in comments {
        let name = crate::core::accounts::name_of(app, &account)?.map(|n| n.0).unwrap_or(account);
        out.push(Event {
            key: format!("comment:{target}"),
            text: format!("{name}: the comment under a post was not posted. {}", reason.unwrap_or_default()),
        });
    }
    // Accounts that are signed out are already listed above.
    for f in checkup::failing(app, 1)? {
        if f.code != "reconnect_required" {
            for p in &f.posts {
                out.push(Event {
                    key: format!("ahead:{}:{}", f.code, p.post_id),
                    text: format!("\"{}\" ({}) will not go out: {}", short(&p.title, 60), p.at, f.message),
                });
            }
        }
    }
    // A platform's own words end up in reasons; keep secrets out as the log does, and keep each
    // problem on one line, so they cannot add lines that look like Sendcast's.
    for e in &mut out {
        e.text = one_line(&crate::logging::redact(e.text.trim()), 2000);
    }
    Ok(out)
}

/// The text with Discord's Markdown switched off, so another server's words cannot make a link or a
/// heading. The instance's own address, on a line of its own, stays a link.
fn escape_markdown(text: &str, own: &str) -> String {
    let line = |l: &str| -> String {
        if l == own {
            return l.into();
        }
        // The "- " that starts each problem is ours.
        let (start, rest) = l.strip_prefix("- ").map_or(("", l), |r| ("- ", r));
        let mut out = start.to_string();
        for c in rest.chars() {
            if matches!(c, '\\' | '[' | ']' | '(' | ')' | '*' | '_' | '`' | '~' | '|' | '<' | '>' | '#') {
                out.push('\\');
            }
            out.push(c);
        }
        out
    };
    text.lines().map(line).collect::<Vec<_>>().join("\n")
}

async fn send(app: &App, to: &SetAlerts, title: &str, text: &str, events: &[Event]) -> Result<()> {
    let url = check_url(&to.url).map_err(|p| Error::invalid(vec![p]))?;
    let host = url.host_str().unwrap_or_default().to_string();
    let format = resolve(to.format, &url);
    let req = app.http.post(url).timeout(TIMEOUT);
    let req = match format {
        Format::Ntfy => req.header("title", title).header("tags", "warning").body(text.to_string()),
        Format::Slack => {
            let safe = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
            req.json(&json!({"text": format!("*{title}*\n{safe}")}))
        }
        Format::Discord => req.json(&json!({
            "content": short(&format!("**{title}**\n{}", escape_markdown(text, &app.config.public_url)), 1900),
            "allowed_mentions": {"parse": []},
        })),
        Format::Json | Format::Auto => req.json(&json!({"title": title, "text": text, "problems": events})),
    };
    // Errors name the host only: the rest of the address may be a secret.
    let failed = |m: String| {
        Error::invalid(vec![
            Problem::new("alert_not_delivered", format!("{host} did not take the message: {m}"))
                .hint("Check the address with `sendcast set-alerts`."),
        ])
    };
    let resp = match req.send().await {
        Ok(r) => r,
        // It has the message and is slow to answer; sending again would repeat it.
        Err(e) if e.is_timeout() && !e.is_connect() => {
            tracing::warn!("alerts: {host} took the message but did not answer in time");
            return Ok(());
        }
        Err(e) => return Err(failed(e.without_url().to_string())),
    };
    if !resp.status().is_success() {
        return Err(failed(format!("it answered {}", resp.status())));
    }
    Ok(())
}

pub async fn test(app: &App) -> Result<AlertsView> {
    let Some(to) = load(app)? else {
        return Err(Error::conflict(Problem::new("alerts_off", "Alerts are off").hint(
            "Set an address with `sendcast set-alerts --url @<file>`, where the file holds the address.",
        )));
    };
    send(
        app,
        &to,
        "Sendcast: test",
        "Alerts work. You will hear from Sendcast when a post or an account needs you.",
        &[],
    )
    .await?;
    view(app)
}

/// Send what is new since the last message. Returns how many problems were sent.
pub async fn run(app: &App) -> Result<usize> {
    let Some(to) = load(app)? else { return Ok(0) };
    let now = events(app)?;
    let current: HashSet<&str> = now.iter().map(|e| e.key.as_str()).collect();
    let sent: HashSet<String> = app.store.read(|c| {
        let mut st = c.prepare("SELECT key FROM alerts_sent")?;
        Ok(st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    })?;
    let gone: Vec<&String> = sent.iter().filter(|k| !current.contains(k.as_str())).collect();
    if !gone.is_empty() {
        app.store.write(|tx| {
            for k in &gone {
                tx.execute("DELETE FROM alerts_sent WHERE key = ?1", [k])?;
            }
            Ok(())
        })?;
    }
    let fresh: Vec<Event> = now.into_iter().filter(|e| !sent.contains(&e.key)).collect();
    if fresh.is_empty() {
        return Ok(0);
    }
    let title = match fresh.len() {
        1 => "Sendcast needs you".to_string(),
        n => format!("Sendcast: {n} problems"),
    };
    let mut lines: Vec<String> =
        fresh.iter().take(MAX_LINES).map(|e| format!("- {}", short(&e.text, 300))).collect();
    if fresh.len() > MAX_LINES {
        lines.push(format!("- and {} more", fresh.len() - MAX_LINES));
    }
    lines.push(app.config.public_url.clone());
    send(app, &to, &title, &lines.join("\n"), &fresh).await?;
    let at = app.now();
    app.store.write(|tx| {
        for e in &fresh {
            tx.execute(
                "INSERT OR REPLACE INTO alerts_sent (key, sent_at) VALUES (?1, ?2)",
                params![e.key, at],
            )?;
        }
        Ok(())
    })?;
    Ok(fresh.len())
}

fn longer(wait: Duration) -> Duration {
    (wait * 2).min(LONGEST_RETRY)
}

/// Send alerts whenever the scheduler has looked at the queue, which is at least once an hour.
pub async fn watch(app: Arc<App>, looked: Arc<tokio::sync::Notify>) {
    let mut wait = RETRY;
    loop {
        looked.notified().await;
        match run(&app).await {
            Ok(_) => wait = RETRY,
            Err(e) => {
                tracing::warn!("alerts: {e}");
                // A new address does not wait for the old one's turn.
                let address = app.setting(SETTING).ok().flatten();
                let until = tokio::time::Instant::now() + wait;
                while tokio::time::Instant::now() < until && app.setting(SETTING).ok().flatten() == address {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                }
                wait = longer(wait);
                // Try again even if nothing else happens meanwhile.
                looked.notify_one();
            }
        }
    }
}

#[cfg(test)]
#[path = "alerts_tests.rs"]
mod tests;
