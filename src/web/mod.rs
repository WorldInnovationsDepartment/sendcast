//! The web screens (design decision 7): HTML rendered on the server from templates compiled into
//! the binary, plus small hand-written scripts that call the same operations as the API and CLI.
//! Every script and style is served by the instance itself.

use std::sync::Arc;

use askama::Template;
use axum::Router;
use axum::extract::{Form, Path, Query, Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use chrono::{Datelike, NaiveDate, TimeZone};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{SESSION_COOKIE, cookie_value, same_origin};
use crate::app::App;
use crate::core::accounts::{self, Health};
use crate::core::posts::{self, ListFilter, State as TState};
use crate::core::time::{to_local_display, to_local_input};
use crate::core::{auth, groups, oauth};

pub const APP_CSS: &str = include_str!("../../static/app.css");
pub const APP_JS: &str = include_str!("../../static/app.js");
pub const COMPOSER_JS: &str = include_str!("../../static/composer.js");

/// Every action the screens offer and the operation it calls (`None`: a web-only action that is
/// deliberately not an operation, with the reason). The coverage test checks this list against
/// the scripts and the registry.
pub const ACTIONS: &[(&str, Option<&str>)] = &[
    ("home: retry a target", Some("retry-target")),
    ("compose: check while writing", Some("validate-post")),
    ("compose: schedule", Some("schedule-post")),
    ("compose: publish now", Some("publish-now")),
    ("compose: save draft", Some("save-draft")),
    ("compose: upload media", Some("stage-media")),
    ("compose: alternative text", Some("set-media-alt")),
    ("compose: open a post", Some("get-post")),
    ("compose: cancel a post", Some("cancel-post")),
    ("compose: cancel one target", Some("cancel-target")),
    ("calendar: list posts", Some("list-posts")),
    ("calendar: retry a target", Some("retry-target")),
    ("home: list attention", Some("list-attention")),
    ("accounts: list", Some("list-accounts")),
    ("accounts: check", Some("check-account")),
    ("accounts: disconnect", Some("disconnect-account")),
    ("accounts: settings", Some("update-account-settings")),
    ("accounts: save app keys", Some("set-platform-app")),
    ("accounts: connect", Some("connect-account")),
    ("accounts: choose found accounts", Some("pick-accounts")),
    ("accounts: waiting choices", Some("list-pending-logins")),
    ("compose: option values from the platform", Some("list-option-values")),
    ("accounts: connectors", Some("list-connectors")),
    ("accounts: setup steps", Some("get-connector")),
    ("groups: list", Some("list-groups")),
    ("groups: create", Some("create-group")),
    ("groups: rename", Some("rename-group")),
    ("groups: membership", Some("update-group")),
    ("groups: delete", Some("delete-group")),
    ("settings: time zone", Some("set-time-zone")),
    ("settings: status", Some("status")),
    ("settings: create API token", None), // a token is shown once, to the person; never returned by an operation
    ("settings: revoke API token", None), // part of the token screen; `sendcast token revoke` locally
    ("settings: change password", None),  // the owner's password never goes through the agent interface
    ("sign in / sign out / setup", None), // sessions are for the browser only
];

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/", get(home))
        .route("/signin", get(signin_page).post(signin))
        .route("/signout", post(signout))
        .route("/setup", get(setup_page).post(setup))
        .route("/compose", get(compose))
        .route("/compose/{id}", get(compose))
        .route("/calendar", get(calendar))
        .route("/accounts", get(accounts_page))
        .route("/accounts/connect/{connector}", get(connect_page))
        .route("/accounts/{id}/settings", get(account_settings))
        .route("/connect/{connector}/callback", get(callback))
        .route("/accounts/choose/{token}", get(choose_page))
        .route("/groups", get(groups_page))
        .route("/settings", get(settings_page))
        .route("/settings/tokens", post(create_token))
        .route("/settings/tokens/{id}/revoke", post(revoke_token))
        .route("/settings/password", post(change_password))
        .route(
            "/static/app.css",
            get(|| async { ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], APP_CSS) }),
        )
        .route(
            "/static/app.js",
            get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], APP_JS) }),
        )
        .route(
            "/static/composer.js",
            get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], COMPOSER_JS) }),
        )
        .with_state(app)
}

// ---------------------------------------------------------------------------------------------
// Helpers

fn render(t: impl Template) -> Response {
    match t.render() {
        Ok(html) => Html(html).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("template error: {e}")).into_response(),
    }
}

#[derive(Template)]
#[template(path = "message.html")]
struct Message {
    signed_in: bool,
    heading: String,
    message: String,
    hint: Option<String>,
    link: Option<(String, String)>,
}

fn message(
    status: StatusCode,
    signed_in: bool,
    heading: &str,
    message: &str,
    hint: Option<String>,
    link: Option<(&str, &str)>,
) -> Response {
    let mut r = render(Message {
        signed_in,
        heading: heading.into(),
        message: message.into(),
        hint,
        link: link.map(|(a, b)| (a.to_string(), b.to_string())),
    });
    *r.status_mut() = status;
    r
}

fn session_cookie(app: &App, token: &str, max_age: i64) -> String {
    let secure = if app.config.public_https() { "; Secure" } else { "" };
    format!("{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}")
}

/// The page guard: setup first, then a session.
fn guard(app: &App, headers: &HeaderMap) -> Result<String, Response> {
    if !auth::setup_done(app).unwrap_or(false) {
        return Err(message(
            StatusCode::OK,
            false,
            "Finish setup first",
            "This instance has no password yet. Open the one-time setup link that Sendcast printed when it started.",
            Some("Restart Sendcast to print a new link.".into()),
            None,
        ));
    }
    match cookie_value(headers, SESSION_COOKIE) {
        Some(s) if auth::session_valid(app, &s).unwrap_or(false) => Ok(s),
        _ => Err(Redirect::to("/signin").into_response()),
    }
}

/// A form post must come from our own pages.
fn check_form_origin(app: &App, headers: &HeaderMap) -> Result<(), Response> {
    if same_origin(app, headers) {
        Ok(())
    } else {
        Err(message(
            StatusCode::FORBIDDEN,
            false,
            "Refused",
            "This form was not sent from Sendcast's own pages.",
            None,
            None,
        ))
    }
}

fn state_label(s: &str) -> String {
    s.replace('_', " ")
}

/// JSON for a `<script type="application/json">` block.
fn boot_json(v: &Value) -> String {
    v.to_string().replace("</", "<\\/").replace("<!--", "<\\!--")
}

// ---------------------------------------------------------------------------------------------
// Sign-in and setup

#[derive(Template)]
#[template(path = "signin.html")]
struct SignIn {
    signed_in: bool,
    error: Option<String>,
}

async fn signin_page(State(app): State<Arc<App>>) -> Response {
    if !auth::setup_done(&app).unwrap_or(false) {
        return guard(&app, &HeaderMap::new()).err().unwrap_or_else(|| Redirect::to("/").into_response());
    }
    render(SignIn { signed_in: false, error: None })
}

#[derive(Deserialize)]
struct PasswordForm {
    password: String,
}

async fn signin(State(app): State<Arc<App>>, headers: HeaderMap, Form(f): Form<PasswordForm>) -> Response {
    if let Err(r) = check_form_origin(&app, &headers) {
        return r;
    }
    match auth::sign_in(&app, &f.password) {
        Ok(token) => {
            let mut r = Redirect::to("/").into_response();
            r.headers_mut().insert(
                header::SET_COOKIE,
                session_cookie(&app, &token, auth::SESSION_DAYS * 86_400).parse().unwrap(),
            );
            r
        }
        Err(e) => {
            let mut r = render(SignIn { signed_in: false, error: Some(e.errors[0].message.clone()) });
            *r.status_mut() = StatusCode::from_u16(e.kind.http_status()).unwrap_or(StatusCode::UNAUTHORIZED);
            r
        }
    }
}

async fn signout(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if let Err(r) = check_form_origin(&app, &headers) {
        return r;
    }
    if let Some(s) = cookie_value(&headers, SESSION_COOKIE) {
        let _ = auth::sign_out(&app, &s);
    }
    let mut r = Redirect::to("/signin").into_response();
    r.headers_mut().insert(header::SET_COOKIE, session_cookie(&app, "", 0).parse().unwrap());
    r
}

#[derive(Template)]
#[template(path = "setup.html")]
struct Setup {
    signed_in: bool,
    token: String,
    time_zone: String,
    zones: Vec<&'static str>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct SetupQuery {
    token: Option<String>,
}

fn setup_refused() -> Response {
    message(
        StatusCode::FORBIDDEN,
        false,
        "Setup link needed",
        "Setup opens only through the one-time link Sendcast printed when it started.",
        Some("If setup is finished, sign in instead. If not, restart Sendcast to print a new link.".into()),
        Some(("/signin", "Sign in")),
    )
}

async fn setup_page(State(app): State<Arc<App>>, Query(q): Query<SetupQuery>) -> Response {
    let token = q.token.unwrap_or_default();
    if !auth::setup_token_valid(&app, &token).unwrap_or(false) {
        return setup_refused();
    }
    render(Setup {
        signed_in: false,
        token,
        time_zone: app.config.time_zone.name().into(),
        zones: chrono_tz::TZ_VARIANTS.iter().map(|z| z.name()).collect(),
        error: None,
    })
}

#[derive(Deserialize)]
struct SetupForm {
    token: String,
    password: String,
    time_zone: String,
}

async fn setup(State(app): State<Arc<App>>, headers: HeaderMap, Form(f): Form<SetupForm>) -> Response {
    if let Err(r) = check_form_origin(&app, &headers) {
        return r;
    }
    if !auth::setup_token_valid(&app, &f.token).unwrap_or(false) {
        return setup_refused();
    }
    match auth::complete_setup(&app, &f.token, &f.password, &f.time_zone) {
        Ok(session) => {
            let mut r = Redirect::to("/accounts").into_response();
            r.headers_mut().insert(
                header::SET_COOKIE,
                session_cookie(&app, &session, auth::SESSION_DAYS * 86_400).parse().unwrap(),
            );
            r
        }
        Err(e) => render(Setup {
            signed_in: false,
            token: f.token,
            time_zone: f.time_zone,
            zones: chrono_tz::TZ_VARIANTS.iter().map(|z| z.name()).collect(),
            error: Some(e.errors.iter().map(|p| p.message.clone()).collect::<Vec<_>>().join(" ")),
        }),
    }
}

// ---------------------------------------------------------------------------------------------
// Home

struct AccountRow {
    id: String,
    name: String,
    connector: String,
    connector_name: String,
    state: String,
    state_label: String,
    note: String,
    groups: String,
    has_settings: bool,
    verified: bool,
    badge: String,
    guide: String,
}

struct AttentionRow {
    post_id: String,
    target_id: String,
    account_name: String,
    state: String,
    state_label: String,
    reason: String,
    text: String,
}

struct Upcoming {
    id: String,
    when: String,
    text: String,
    targets: String,
}

#[derive(Template)]
#[template(path = "home.html")]
struct Home {
    signed_in: bool,
    targets: Vec<AttentionRow>,
    accounts: Vec<AccountRow>,
    upcoming: Vec<Upcoming>,
}

fn account_row(app: &App, a: &accounts::Account) -> AccountRow {
    let state =
        serde_json::to_value(a.state).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
    let d = app.registry.get(&a.connector).map(|c| c.descriptor());
    AccountRow {
        id: a.id.clone(),
        name: a.name.clone(),
        connector: a.connector.clone(),
        connector_name: d.as_ref().map(|d| d.name.clone()).unwrap_or_else(|| a.connector.clone()),
        state_label: state_label(&state),
        state,
        note: a.note.clone().unwrap_or_default(),
        groups: a.groups.join(", "),
        verified: d.as_ref().is_some_and(|d| d.verification.is_verified()),
        badge: d.as_ref().map(|d| d.verification.badge().to_string()).unwrap_or_default(),
        guide: d.as_ref().map(|d| crate::connectors::guide_url(&d.guide)).unwrap_or_default(),
        has_settings: d.is_some_and(|d| !d.account_settings.is_empty()),
    }
}

fn short(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if s.chars().count() > n { format!("{t}…") } else { t }
}

async fn home(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&app, &headers) {
        return r;
    }
    let att = posts::attention(&app).unwrap_or(posts::Attention { targets: vec![], accounts: vec![] });
    let tz = app.time_zone();
    let now = app.now();
    let upcoming = posts::list(
        &app,
        &ListFilter {
            from: Some(crate::core::time::to_rfc3339(now)),
            state: Some(TState::Scheduled),
            include_unscheduled: Some(false),
            limit: Some(10),
            ..Default::default()
        },
    )
    .unwrap_or_default();
    let mut upcoming = upcoming;
    upcoming.reverse();
    render(Home {
        signed_in: true,
        targets: att
            .targets
            .into_iter()
            .map(|t| {
                let st = t.state.as_str().to_string();
                AttentionRow {
                    post_id: t.post_id,
                    target_id: t.target_id,
                    account_name: t.account_name,
                    state_label: state_label(&st),
                    state: st,
                    reason: t.reason.unwrap_or_default(),
                    text: short(&t.text, 80),
                }
            })
            .collect(),
        accounts: att.accounts.iter().map(|a| account_row(&app, a)).collect(),
        upcoming: upcoming
            .into_iter()
            .map(|p| Upcoming {
                when: p
                    .scheduled_at
                    .as_deref()
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    .map(|t| to_local_display(t.timestamp(), tz))
                    .unwrap_or_default(),
                text: short(&p.text, 80),
                targets: p.targets.iter().map(|t| t.account_name.clone()).collect::<Vec<_>>().join(", "),
                id: p.id,
            })
            .collect(),
    })
}

// ---------------------------------------------------------------------------------------------
// Accounts

struct ConnectorRow {
    id: String,
    name: String,
    summary: String,
    verified: bool,
    badge: String,
}

#[derive(Template)]
#[template(path = "accounts.html")]
struct AccountsPage {
    signed_in: bool,
    accounts: Vec<AccountRow>,
    connectors: Vec<ConnectorRow>,
    /// Logins waiting for an account choice: (token, connector name, number found).
    pending: Vec<(String, String, usize)>,
}

async fn accounts_page(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&app, &headers) {
        return r;
    }
    let accs = accounts::list(&app).unwrap_or_default();
    render(AccountsPage {
        signed_in: true,
        accounts: accs.iter().map(|a| account_row(&app, a)).collect(),
        pending: oauth::list_pending(&app)
            .unwrap_or_default()
            .into_iter()
            .map(|p| (p.token, p.connector_name, p.accounts.len()))
            .collect(),
        connectors: app
            .registry
            .all()
            .iter()
            .map(|c| c.descriptor())
            .map(|d| ConnectorRow {
                verified: d.verification.is_verified(),
                badge: d.verification.badge().to_string(),
                id: d.id,
                name: d.name,
                summary: d.summary,
            })
            .collect(),
    })
}

struct FieldRow {
    name: String,
    label: String,
    input_type: String,
    required: bool,
    help: String,
    default: String,
    value: String,
}

fn field_rows(fields: &[crate::connectors::Field], values: &Value) -> Vec<FieldRow> {
    use crate::connectors::FieldKind;
    fields
        .iter()
        .map(|f| {
            let input_type = match f.kind {
                FieldKind::Secret => "password",
                FieldKind::Url => "url",
                FieldKind::Number => "number",
                FieldKind::Bool => "checkbox",
                FieldKind::Textarea => "textarea",
                FieldKind::Text => "text",
            };
            let as_text = |v: &Value| match v {
                Value::String(s) => s.clone(),
                Value::Null => String::new(),
                other => other.to_string(),
            };
            FieldRow {
                name: f.name.clone(),
                label: f.label.clone(),
                input_type: input_type.into(),
                required: f.required,
                help: f.help.clone(),
                default: f.default.as_ref().map(as_text).unwrap_or_default(),
                value: values
                    .get(&f.name)
                    .map(as_text)
                    .or_else(|| f.default.as_ref().map(as_text))
                    .unwrap_or_default(),
            }
        })
        .collect()
}

#[derive(Template)]
#[template(path = "connect.html")]
struct ConnectPage {
    signed_in: bool,
    id: String,
    name: String,
    steps: Vec<String>,
    oauth: bool,
    redirect_uri: String,
    scopes: String,
    has_keys: bool,
    client_id: String,
    client_id_label: String,
    client_secret_label: String,
    fields: Vec<FieldRow>,
    verified: bool,
    badge: String,
    before_you_start: Vec<String>,
    guide: String,
    /// Names of every connector sharing these app keys, when more than this one.
    shared_with: Vec<String>,
}

async fn connect_page(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(connector): Path<String>,
) -> Response {
    if let Err(r) = guard(&app, &headers) {
        return r;
    }
    let Some(c) = app.registry.get(&connector) else {
        return message(
            StatusCode::NOT_FOUND,
            true,
            "Unknown connector",
            &format!("There is no connector '{connector}'."),
            None,
            Some(("/accounts", "Accounts")),
        );
    };
    let d = c.descriptor();
    let keys = accounts::app_keys(&app, &connector).ok().flatten();
    let o = d.oauth.clone();
    render(ConnectPage {
        signed_in: true,
        steps: oauth::setup_steps(&app, &connector).unwrap_or_default(),
        oauth: d.login == crate::connectors::LoginKind::Oauth,
        redirect_uri: app.redirect_uri(&connector),
        scopes: o.as_ref().map(|o| o.scopes.join(", ")).unwrap_or_default(),
        has_keys: keys.is_some(),
        client_id: keys.map(|k| k.client_id).unwrap_or_default(),
        client_id_label: o.as_ref().map(|o| o.client_id_label.clone()).unwrap_or_default(),
        client_secret_label: o.as_ref().map(|o| o.client_secret_label.clone()).unwrap_or_default(),
        fields: field_rows(&d.login_fields, &json!({})),
        verified: d.verification.is_verified(),
        badge: d.verification.badge().to_string(),
        before_you_start: d.before_you_start.clone(),
        shared_with: {
            let m = accounts::family_members(&app, &accounts::app_family(&app, &connector));
            if m.len() > 1 { m } else { vec![] }
        },
        guide: crate::connectors::guide_url(&d.guide),
        id: d.id,
        name: d.name,
    })
}

#[derive(Template)]
#[template(path = "account_settings.html")]
struct AccountSettingsPage {
    signed_in: bool,
    id: String,
    name: String,
    fields: Vec<FieldRow>,
}

async fn account_settings(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(r) = guard(&app, &headers) {
        return r;
    }
    let Ok(a) = accounts::get(&app, &id) else {
        return message(
            StatusCode::NOT_FOUND,
            true,
            "Unknown account",
            "This account is not connected.",
            None,
            Some(("/accounts", "Accounts")),
        );
    };
    let fields = app.registry.get(&a.connector).map(|c| c.descriptor().account_settings).unwrap_or_default();
    render(AccountSettingsPage {
        signed_in: true,
        fields: field_rows(&fields, &a.settings),
        id: a.id,
        name: a.name,
    })
}

struct FoundRow {
    external_id: String,
    name: String,
    handle: String,
    /// A `data:` address: pictures are fetched here, because pages load nothing from elsewhere.
    picture: String,
    initial: String,
}

#[derive(Template)]
#[template(path = "choose.html")]
struct ChoosePage {
    signed_in: bool,
    token: String,
    connector_name: String,
    expires: String,
    accounts: Vec<FoundRow>,
}

/// A small profile picture as a `data:` address, or empty when it cannot be fetched quickly.
async fn picture_data(http: &reqwest::Client, url: &str) -> String {
    use base64::Engine;
    const MAX: usize = 256 * 1024;
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return String::new();
    }
    let Ok(Ok(resp)) = tokio::time::timeout(std::time::Duration::from_secs(5), http.get(url).send()).await
    else {
        return String::new();
    };
    let mime = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if !resp.status().is_success()
        || !["image/jpeg", "image/png", "image/gif", "image/webp"].contains(&mime.as_str())
        || resp.content_length().is_some_and(|n| n as usize > MAX)
    {
        return String::new();
    }
    match tokio::time::timeout(std::time::Duration::from_secs(5), resp.bytes()).await {
        Ok(Ok(b)) if b.len() <= MAX => {
            format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&b))
        }
        _ => String::new(),
    }
}

async fn choose_screen(app: &App, signed_in: bool, p: oauth::PendingLogin) -> Response {
    let mut rows = vec![];
    for a in p.accounts {
        let picture = match &a.picture {
            Some(u) => picture_data(&app.http, u).await,
            None => String::new(),
        };
        rows.push(FoundRow {
            initial: a.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default(),
            external_id: a.external_id,
            name: a.name,
            handle: a.handle.unwrap_or_default(),
            picture,
        });
    }
    let expires = chrono::DateTime::parse_from_rfc3339(&p.expires_at)
        .map(|t| t.with_timezone(&app.time_zone()).format("%H:%M").to_string())
        .unwrap_or(p.expires_at);
    render(ChoosePage {
        signed_in,
        token: p.token,
        connector_name: p.connector_name,
        expires,
        accounts: rows,
    })
}

async fn choose_page(State(app): State<Arc<App>>, headers: HeaderMap, Path(token): Path<String>) -> Response {
    if let Err(r) = guard(&app, &headers) {
        return r;
    }
    match oauth::get_pending(&app, &token) {
        Ok(p) => choose_screen(&app, true, p).await,
        Err(e) => message(
            StatusCode::NOT_FOUND,
            true,
            "This choice has expired",
            &e.errors[0].message,
            e.errors[0].hint.clone(),
            Some(("/accounts", "Back to accounts")),
        ),
    }
}

async fn callback(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(connector): Path<String>,
    Query(cb): Query<CallbackQuery>,
) -> Response {
    // No session check here: the session cookie is `SameSite=Strict`, so the browser leaves it out
    // when the platform redirects back from its own site. The one-time `state`, made for the
    // signed-in owner and checked by `oauth::complete`, is what authorises this request.
    if !auth::setup_done(&app).unwrap_or(false) {
        return guard(&app, &headers).err().unwrap_or_else(|| Redirect::to("/").into_response());
    }
    let signed_in = cookie_value(&headers, SESSION_COOKIE)
        .is_some_and(|s| auth::session_valid(&app, &s).unwrap_or(false));
    let cb = oauth::Callback {
        code: cb.code,
        state: cb.state,
        error: cb.error,
        error_description: cb.error_description,
    };
    match oauth::finish(&app, &connector, &cb).await {
        Ok(oauth::Completed::Choose { pending }) => choose_screen(&app, signed_in, pending).await,
        Ok(oauth::Completed::Saved { accounts: saved }) => {
            let names: Vec<String> = saved.iter().map(|a| a.name.clone()).collect();
            message(
                StatusCode::OK,
                signed_in,
                "Connected",
                &format!("Connected: {}.", names.join(", ")),
                Some("Add the account to a group so the composer can select it in one step.".into()),
                Some(("/accounts", "Back to accounts")),
            )
        }
        Err(e) => {
            let p = &e.errors[0];
            message(
                StatusCode::BAD_REQUEST,
                signed_in,
                "The connection failed",
                &p.message,
                p.hint.clone(),
                Some((&format!("/accounts/connect/{connector}"), "Try again")),
            )
        }
    }
}

#[derive(Deserialize)]
struct CallbackQuery {
    /// MeWe names the code `loginRequestToken`.
    #[serde(alias = "loginRequestToken")]
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    /// MeWe names it `errorDescription`.
    #[serde(alias = "errorDescription")]
    error_description: Option<String>,
}

// ---------------------------------------------------------------------------------------------
// Groups

struct GroupRow {
    id: String,
    name: String,
    /// (account id, account name, member)
    members: Vec<(String, String, bool)>,
}

#[derive(Template)]
#[template(path = "groups.html")]
struct GroupsPage {
    signed_in: bool,
    groups: Vec<GroupRow>,
}

async fn groups_page(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&app, &headers) {
        return r;
    }
    let accs = accounts::list(&app).unwrap_or_default();
    let gs = groups::list(&app).unwrap_or_default();
    render(GroupsPage {
        signed_in: true,
        groups: gs
            .into_iter()
            .map(|g| GroupRow {
                members: accs
                    .iter()
                    .map(|a| {
                        (
                            a.id.clone(),
                            format!("{} ({})", a.name, a.connector),
                            g.accounts.iter().any(|m| m.id == a.id),
                        )
                    })
                    .collect(),
                id: g.id,
                name: g.name,
            })
            .collect(),
    })
}

// ---------------------------------------------------------------------------------------------
// Composer

#[derive(Template)]
#[template(path = "compose.html")]
struct ComposePage {
    signed_in: bool,
    boot: String,
}

#[derive(Deserialize)]
struct ComposeQuery {
    at: Option<String>,
}

async fn compose(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    id: Option<Path<String>>,
    Query(q): Query<ComposeQuery>,
) -> Response {
    if let Err(r) = guard(&app, &headers) {
        return r;
    }
    let post = match id {
        Some(Path(id)) => match posts::get(&app, &id) {
            Ok(p) => Some(p),
            Err(_) => {
                return message(
                    StatusCode::NOT_FOUND,
                    true,
                    "Unknown post",
                    "This post does not exist.",
                    None,
                    Some(("/calendar", "Calendar")),
                );
            }
        },
        None => None,
    };
    let tz = app.time_zone();
    let when = post
        .as_ref()
        .and_then(|p| p.scheduled_at.as_deref())
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|t| to_local_input(t.timestamp(), tz))
        .or(q.at);
    let media: Vec<Value> = post
        .as_ref()
        .map(|p| {
            let mut ids: Vec<String> = p.media.iter().map(|m| m.id.clone()).collect();
            for t in &p.targets {
                for part in t.parts.iter().flatten() {
                    ids.extend(part.media.iter().map(|m| m.id.clone()));
                }
            }
            ids.sort();
            ids.dedup();
            ids.iter()
                .filter_map(|id| app.media.get(&app.store, id).ok())
                .map(|m| serde_json::to_value(m).unwrap_or_default())
                .collect()
        })
        .unwrap_or_default();
    let boot = json!({
        "accounts": accounts::list(&app).unwrap_or_default(),
        "groups": groups::list(&app).unwrap_or_default(),
        "connectors": app.registry.all().iter().map(|c| c.descriptor()).collect::<Vec<_>>(),
        "post": post,
        "media": media,
        "time_zone": tz.name(),
        "when": when,
    });
    render(ComposePage { signed_in: true, boot: boot_json(&boot) })
}

// ---------------------------------------------------------------------------------------------
// Calendar

struct DayPost {
    id: String,
    time: String,
    text: String,
    status: String,
    problem: bool,
}

struct Day {
    label: String,
    in_month: bool,
    posts: Vec<DayPost>,
}

struct TargetRow {
    id: String,
    account: String,
    state: String,
    state_label: String,
    reason: String,
    url: String,
    retry: bool,
}

struct ListPost {
    id: String,
    when: String,
    text: String,
    problem: bool,
    targets: Vec<TargetRow>,
}

#[derive(Template)]
#[template(path = "calendar.html")]
struct CalendarPage {
    signed_in: bool,
    view: String,
    month: String,
    month_label: String,
    account: String,
    group: String,
    accounts: Vec<(String, String)>,
    groups: Vec<String>,
    days: Vec<Day>,
    posts: Vec<ListPost>,
    /// Drafts without a planned time (they have no place on the calendar).
    drafts: Vec<(String, String)>,
    month_link: String,
    list_link: String,
    prev_link: String,
    next_link: String,
    prev_label: String,
    next_label: String,
}

#[derive(Deserialize, Default)]
struct CalendarQuery {
    view: Option<String>,
    month: Option<String>,
    account: Option<String>,
    group: Option<String>,
}

fn has_problem(p: &posts::Post) -> bool {
    p.targets.iter().any(|t| matches!(t.state, TState::Failed | TState::NeedsAttention | TState::Partial))
}

async fn calendar(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(q): Query<CalendarQuery>,
) -> Response {
    if let Err(r) = guard(&app, &headers) {
        return r;
    }
    let tz = app.time_zone();
    let now_local = tz.timestamp_opt(app.now(), 0).single().unwrap();
    let view = if q.view.as_deref() == Some("list") { "list" } else { "month" }.to_string();
    let first = q
        .month
        .as_deref()
        .and_then(|m| NaiveDate::parse_from_str(&format!("{m}-01"), "%Y-%m-%d").ok())
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(now_local.year(), now_local.month(), 1).unwrap());
    let next_first = if first.month() == 12 {
        NaiveDate::from_ymd_opt(first.year() + 1, 1, 1).unwrap()
    } else {
        NaiveDate::from_ymd_opt(first.year(), first.month() + 1, 1).unwrap()
    };
    let prev_first = if first.month() == 1 {
        NaiveDate::from_ymd_opt(first.year() - 1, 12, 1).unwrap()
    } else {
        NaiveDate::from_ymd_opt(first.year(), first.month() - 1, 1).unwrap()
    };
    let account = q.account.clone().filter(|s| !s.is_empty());
    let group = q.group.clone().filter(|s| !s.is_empty());
    let grid_start = first - chrono::Duration::days(first.weekday().num_days_from_monday() as i64);
    let grid_end =
        next_first + chrono::Duration::days((7 - next_first.weekday().num_days_from_monday() as i64) % 7);
    let local_ts = |d: NaiveDate| {
        tz.from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap())
            .earliest()
            .map(|t| t.timestamp())
            .unwrap_or(0)
    };
    let filter = ListFilter {
        from: (view == "month").then(|| crate::core::time::to_rfc3339(local_ts(grid_start))),
        to: (view == "month").then(|| crate::core::time::to_rfc3339(local_ts(grid_end))),
        account: account.clone(),
        group: group.clone(),
        include_unscheduled: Some(false),
        limit: Some(1000),
        ..Default::default()
    };
    let list = posts::list(&app, &filter).unwrap_or_default();
    let drafts: Vec<(String, String)> = posts::list(
        &app,
        &ListFilter {
            account: account.clone(),
            group: group.clone(),
            state: Some(TState::Draft),
            include_unscheduled: Some(true),
            limit: Some(200),
            ..Default::default()
        },
    )
    .unwrap_or_default()
    .into_iter()
    .filter(|p| p.scheduled_at.is_none())
    .map(|p| (p.id, short(if p.text.is_empty() { "(own content per account)" } else { &p.text }, 100)))
    .collect();
    let post_time = |p: &posts::Post| -> Option<i64> {
        p.scheduled_at
            .as_deref()
            .or_else(|| p.targets.iter().filter_map(|t| t.published_at.as_deref()).max())
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|t| t.timestamp())
    };
    let mut days = vec![];
    if view == "month" {
        let mut d = grid_start;
        while d < grid_end {
            let mut day_posts: Vec<(i64, DayPost)> = list
                .iter()
                .filter_map(|p| {
                    let ts = post_time(p)?;
                    let local = tz.timestamp_opt(ts, 0).single()?;
                    (local.date_naive() == d).then(|| {
                        (
                            ts,
                            DayPost {
                                id: p.id.clone(),
                                time: local.format("%H:%M").to_string(),
                                text: short(&p.text, 40),
                                status: p.summary.status.clone(),
                                problem: has_problem(p),
                            },
                        )
                    })
                })
                .collect();
            day_posts.sort_by_key(|(t, _)| *t);
            days.push(Day {
                label: d.day().to_string(),
                in_month: d.month() == first.month(),
                posts: day_posts.into_iter().map(|x| x.1).collect(),
            });
            d += chrono::Duration::days(1);
        }
    }
    let posts_rows = list
        .iter()
        .map(|p| ListPost {
            id: p.id.clone(),
            when: post_time(p).map(|t| to_local_display(t, tz)).unwrap_or_else(|| "draft".into()),
            text: short(if p.text.is_empty() { "(own content per account)" } else { &p.text }, 100),
            problem: has_problem(p),
            targets: p
                .targets
                .iter()
                .map(|t| {
                    let st = t.state.as_str().to_string();
                    TargetRow {
                        id: t.id.clone(),
                        account: t.account_name.clone(),
                        state_label: state_label(&st),
                        state: st,
                        reason: t.reason.clone().unwrap_or_default(),
                        url: t.url.clone().unwrap_or_default(),
                        retry: matches!(t.state, TState::Failed | TState::NeedsAttention | TState::Partial),
                    }
                })
                .collect(),
        })
        .collect();
    let qs = |view: &str, month: NaiveDate| {
        let mut s = format!("/calendar?view={view}&month={}", month.format("%Y-%m"));
        if let Some(a) = &account {
            s.push_str(&format!("&account={a}"));
        }
        if let Some(g) = &group {
            s.push_str(&format!("&group={}", g.replace(' ', "+")));
        }
        s
    };
    render(CalendarPage {
        signed_in: true,
        drafts,
        month_link: qs("month", first),
        list_link: qs("list", first),
        prev_link: qs("month", prev_first),
        next_link: qs("month", next_first),
        prev_label: prev_first.format("%b").to_string(),
        next_label: next_first.format("%b").to_string(),
        month_label: first.format("%B %Y").to_string(),
        month: first.format("%Y-%m").to_string(),
        view,
        account: account.unwrap_or_default(),
        group: group.unwrap_or_default(),
        accounts: accounts::list(&app).unwrap_or_default().into_iter().map(|a| (a.id, a.name)).collect(),
        groups: groups::list(&app).unwrap_or_default().into_iter().map(|g| g.name).collect(),
        days,
        posts: posts_rows,
    })
}

// ---------------------------------------------------------------------------------------------
// Settings

#[derive(Template)]
#[template(path = "settings.html")]
struct SettingsPage {
    signed_in: bool,
    listen: String,
    public_url: String,
    https: bool,
    time_zone: String,
    tokens: Vec<auth::ApiToken>,
    new_token: Option<String>,
    password_message: Option<String>,
}

fn settings_view(app: &App, new_token: Option<String>, password_message: Option<String>) -> Response {
    render(SettingsPage {
        signed_in: true,
        listen: app.config.listen.to_string(),
        public_url: app.config.public_url.clone(),
        https: app.config.public_https(),
        time_zone: app.time_zone().name().into(),
        tokens: auth::list_tokens(app).unwrap_or_default(),
        new_token,
        password_message,
    })
}

async fn settings_page(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&app, &headers) {
        return r;
    }
    settings_view(&app, None, None)
}

#[derive(Deserialize)]
struct TokenForm {
    name: String,
}

async fn create_token(State(app): State<Arc<App>>, headers: HeaderMap, Form(f): Form<TokenForm>) -> Response {
    if let Err(r) = guard(&app, &headers).and_then(|_| check_form_origin(&app, &headers)) {
        return r;
    }
    match auth::create_token(&app, &f.name) {
        Ok((_, secret)) => {
            let mut r = settings_view(&app, Some(secret), None);
            r.headers_mut().insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
            r
        }
        Err(e) => settings_view(&app, None, Some(e.errors[0].message.clone())),
    }
}

async fn revoke_token(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if let Err(r) = guard(&app, &headers).and_then(|_| check_form_origin(&app, &headers)) {
        return r;
    }
    let _ = auth::revoke_token(&app, &id);
    Redirect::to("/settings").into_response()
}

#[derive(Deserialize)]
struct PasswordChange {
    current: String,
    new: String,
}

async fn change_password(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Form(f): Form<PasswordChange>,
) -> Response {
    if let Err(r) = guard(&app, &headers).and_then(|_| check_form_origin(&app, &headers)) {
        return r;
    }
    match auth::change_password(&app, &f.current, &f.new) {
        Ok(()) => {
            // Every session ended; sign this browser in again.
            let token = auth::new_session(&app).unwrap_or_default();
            let mut r = settings_view(
                &app,
                None,
                Some("The password is changed. Other sessions were signed out.".into()),
            );
            r.headers_mut().insert(
                header::SET_COOKIE,
                session_cookie(&app, &token, auth::SESSION_DAYS * 86_400).parse().unwrap(),
            );
            r
        }
        Err(e) => settings_view(&app, None, Some(e.errors[0].message.clone())),
    }
}

#[allow(dead_code)]
fn _unused(_: Request, _: Method, _: Health) {}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
