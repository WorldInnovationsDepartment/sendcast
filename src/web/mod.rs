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
use chrono::{Datelike, NaiveDate, NaiveDateTime, TimeZone, Timelike};
use serde::Deserialize;
use serde_json::{Value, json};

mod performance;

use crate::api::{SESSION_COOKIE, cookie_value, same_origin};
use crate::app::App;
use crate::core::accounts::{self, Health};
use crate::core::posts::{self, ListFilter, State as TState};
use crate::core::time::{to_local_display, to_local_input};
use crate::core::{auth, groups, oauth, two_factor};

pub const APP_CSS: &str = include_str!("../../static/app.css");
pub const APP_JS: &str = include_str!("../../static/app.js");
pub const COMPOSER_JS: &str = include_str!("../../static/composer.js");

/// The brand files the instance serves itself (`brand/logo/final/web`, plus the stacked mark for
/// the sign-in column): served name, content type, bytes. Embedded, so offline is no problem.
pub const BRAND: &[(&str, &str, &[u8])] = &[
    ("favicon.ico", "image/x-icon", include_bytes!("../../static/brand/favicon.ico")),
    ("favicon.svg", "image/svg+xml", include_bytes!("../../static/brand/favicon.svg")),
    ("favicon-16.png", "image/png", include_bytes!("../../static/brand/favicon-16.png")),
    ("favicon-32.png", "image/png", include_bytes!("../../static/brand/favicon-32.png")),
    ("favicon-48.png", "image/png", include_bytes!("../../static/brand/favicon-48.png")),
    ("apple-touch-icon.png", "image/png", include_bytes!("../../static/brand/apple-touch-icon.png")),
    ("icon-192.png", "image/png", include_bytes!("../../static/brand/icon-192.png")),
    ("icon-512.png", "image/png", include_bytes!("../../static/brand/icon-512.png")),
    ("maskable-512.png", "image/png", include_bytes!("../../static/brand/maskable-512.png")),
    ("site.webmanifest", "application/manifest+json", include_bytes!("../../static/brand/site.webmanifest")),
    (
        "sendcast-stacked-dark.svg",
        "image/svg+xml",
        include_bytes!("../../static/brand/sendcast-stacked-dark.svg"),
    ),
    (
        "sendcast-stacked-light.svg",
        "image/svg+xml",
        include_bytes!("../../static/brand/sendcast-stacked-light.svg"),
    ),
];

/// JetBrains Mono (SIL OFL 1.1, Latin subset) for times, counters, state labels and the nav, and
/// its licence, which travels with the font files.
pub const FONTS: &[(&str, &str, &[u8])] = &[
    ("jetbrains-mono-400.woff2", "font/woff2", include_bytes!("../../static/fonts/jetbrains-mono-400.woff2")),
    ("jetbrains-mono-600.woff2", "font/woff2", include_bytes!("../../static/fonts/jetbrains-mono-600.woff2")),
    ("OFL.txt", "text/plain; charset=utf-8", include_bytes!("../../static/fonts/OFL.txt")),
];

fn embedded(files: &'static [(&str, &str, &[u8])], name: &str, cache: &'static str) -> Response {
    match files.iter().find(|(n, _, _)| *n == name) {
        Some((_, ty, bytes)) => {
            ([(header::CONTENT_TYPE, *ty), (header::CACHE_CONTROL, cache)], *bytes).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Every action the screens offer and the operation it calls (`None`: a web-only action that is
/// deliberately not an operation, with the reason). The coverage test checks this list against
/// the scripts and the registry.
pub const ACTIONS: &[(&str, Option<&str>)] = &[
    ("home: retry a target", Some("retry-target")),
    ("home: dismiss a target", Some("dismiss-target")),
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
    ("calendar: retry a comment", Some("retry-comment")),
    ("compose: retry a comment", Some("retry-comment")),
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
    ("performance: list posts", Some("analytics-posts")),
    ("performance: one post", Some("analytics-post")),
    ("performance: account totals", Some("analytics-accounts")),
    ("accounts: analytics on or off", Some("analytics-set")),
    ("accounts: collect analytics now", Some("analytics-collect")),
    ("accounts: scan all posts for analytics", Some("analytics-scan")),
    ("accounts: import an analytics export", Some("analytics-import")),
    ("settings: time zone", Some("set-time-zone")),
    ("settings: alerts address", Some("set-alerts")),
    ("settings: send a test alert", Some("test-alert")),
    ("settings: turn the MCP server on or off", Some("set-mcp-server")),
    ("settings: status", Some("status")),
    ("settings: create API token", None), // a token is shown once, to the person; never returned by an operation
    ("settings: revoke API token", None), // part of the token screen; `sendcast token revoke` locally
    ("settings: change password", None),  // the owner's password never goes through the agent interface
    ("sign in / sign out / setup", None), // sessions are for the browser only
    ("public: front page, privacy policy, terms", None), // static public pages, no action
];

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/", get(home))
        .route("/signin", get(signin_page).post(signin))
        .route("/signout", post(signout))
        .route("/signin/two-factor", get(two_factor_page).post(two_factor_submit))
        .route("/about", get(about_page))
        .route("/privacy", get(privacy_page))
        .route("/terms", get(terms_page))
        .route("/setup", get(setup_page).post(setup))
        .route("/compose", get(compose))
        .route("/compose/{id}", get(compose))
        .route("/calendar", get(calendar))
        .route("/accounts", get(accounts_page))
        .route("/accounts/connect/{connector}", get(connect_page))
        .route("/accounts/{id}/settings", get(account_settings))
        .route("/performance", get(performance::page))
        .route("/performance/{id}", get(performance::post))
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
        .route(
            "/static/brand/{file}",
            get(|Path(file): Path<String>| async move { embedded(BRAND, &file, "public, max-age=86400") }),
        )
        .route("/favicon.ico", get(|| async { embedded(BRAND, "favicon.ico", "public, max-age=86400") }))
        .route(
            "/static/fonts/{file}",
            get(|Path(file): Path<String>| async move {
                embedded(FONTS, &file, "public, max-age=31536000, immutable")
            }),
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

/// The page chrome every screen gets: which destination is current, and the footer line of a
/// signed-in screen (`sendcast 0.1.0  up 3 d 4 h  14 MB`).
struct Chrome {
    page: &'static str,
    version: &'static str,
    uptime: String,
    /// Resident memory, where the operating system reports it (Linux).
    rss_mb: Option<u32>,
}

impl Chrome {
    fn new(app: &App, page: &'static str) -> Chrome {
        Chrome {
            page,
            version: env!("CARGO_PKG_VERSION"),
            uptime: uptime_label(app.started.elapsed().as_secs()),
            rss_mb: rss_mb(),
        }
    }
}

/// The largest two units: `40 s`, `12 min`, `4 h 12 min`, `3 d 4 h`.
fn uptime_label(secs: u64) -> String {
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    if d > 0 {
        format!("{d} d {h} h")
    } else if h > 0 {
        format!("{h} h {m} min")
    } else if m > 0 {
        format!("{m} min")
    } else {
        format!("{secs} s")
    }
}

fn rss_mb() -> Option<u32> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/self/status").ok().and_then(|s| vm_rss_mb(&s))
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// Resident memory in megabytes from the text of `/proc/self/status` (`VmRSS:   14336 kB`).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn vm_rss_mb(status: &str) -> Option<u32> {
    let kb: u64 = status
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))?
        .trim()
        .strip_suffix("kB")?
        .trim()
        .parse()
        .ok()?;
    u32::try_from((kb + 512) / 1024).ok()
}

/// The cookie holding when this browser last viewed a signed-in screen (Unix seconds). A target
/// published after it is "fresh" and plays the leave once (design decision 6).
const SEEN_COOKIE: &str = "sc_seen";

fn last_seen(headers: &HeaderMap) -> Option<i64> {
    cookie_value(headers, SEEN_COOKIE).and_then(|v| v.parse().ok())
}

/// Render a signed-in screen and move this browser's last visit to now.
fn render_page(app: &App, t: impl Template) -> Response {
    let mut r = render(t);
    let secure = if app.config.public_https() { "; Secure" } else { "" };
    let cookie =
        format!("{SEEN_COOKIE}={}; Path=/; HttpOnly; SameSite=Lax; Max-Age=31536000{secure}", app.now());
    if let Ok(v) = cookie.parse() {
        r.headers_mut().append(header::SET_COOKIE, v);
    }
    r
}

/// One grain of a target strip: `queued`, `sent`, `failed` or `empty` (design decision 5).
struct GrainView {
    state: &'static str,
    fresh: bool,
}

/// One grain per target, in the post's target order, and the text that names each one.
struct StripView {
    grains: Vec<GrainView>,
    label: String,
}

fn grain_state(s: TState) -> &'static str {
    match s {
        TState::Draft | TState::Scheduled | TState::Publishing | TState::Processing => "queued",
        TState::Published => "sent",
        TState::Partial | TState::Failed | TState::NeedsAttention => "failed",
        TState::Cancelled => "empty",
    }
}

/// The strip of a post's targets. With `seen` (the last visit), a target published after it is fresh.
fn strip(targets: &[posts::Target], seen: Option<i64>) -> StripView {
    let published_after = |t: &posts::Target| {
        let at = t.published_at.as_deref().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok());
        matches!((at, seen), (Some(at), Some(seen)) if at.timestamp() > seen)
    };
    StripView {
        grains: targets
            .iter()
            .map(|t| GrainView {
                state: grain_state(t.state),
                fresh: t.state == TState::Published && published_after(t),
            })
            .collect(),
        label: targets
            .iter()
            .map(|t| format!("{}: {}", t.account_name, state_label(t.state.as_str())))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

#[derive(Template)]
#[template(path = "message.html")]
struct Message {
    signed_in: bool,
    chrome: Chrome,
    heading: String,
    message: String,
    hint: Option<String>,
    link: Option<(String, String)>,
}

fn message(
    app: &App,
    status: StatusCode,
    signed_in: bool,
    heading: &str,
    message: &str,
    hint: Option<String>,
    link: Option<(&str, &str)>,
) -> Response {
    let mut r = render(Message {
        signed_in,
        chrome: Chrome::new(app, ""),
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

/// Marks a browser that has signed in before (`auth::known_device`). Sent to the sign-in pages only.
const DEVICE_COOKIE: &str = "sendcast_device";
const DEVICE_DAYS: i64 = 180;

fn known_device(app: &App, headers: &HeaderMap) -> Option<String> {
    cookie_value(headers, DEVICE_COOKIE).and_then(|c| auth::known_device(app, &c))
}

/// Give the browser a session, and with a full one, the mark of a known device.
fn set_session(app: &App, r: &mut Response, token: &str, full: bool) {
    let h = r.headers_mut();
    h.append(header::SET_COOKIE, session_cookie(app, token, auth::SESSION_DAYS * 86_400).parse().unwrap());
    if full && let Ok(device) = auth::new_device(app) {
        let secure = if app.config.public_https() { "; Secure" } else { "" };
        let cookie = format!(
            "{DEVICE_COOKIE}={device}; Path=/signin; HttpOnly; SameSite=Strict; Max-Age={}{secure}",
            DEVICE_DAYS * 86_400
        );
        h.append(header::SET_COOKIE, cookie.parse().unwrap());
    }
}

/// The page guard: setup first, then a session.
fn guard(app: &App, headers: &HeaderMap) -> Result<String, Response> {
    if !auth::setup_done(app).unwrap_or(false) {
        return Err(message(
            app,
            StatusCode::OK,
            false,
            "Finish setup first",
            "This instance has no password yet. Open the one-time setup link that Sendcast printed when it started.",
            Some("Print a new one with `sendcast setup-link` on the machine it runs on.".into()),
            None,
        ));
    }
    match cookie_value(headers, SESSION_COOKIE) {
        Some(s) => match auth::session_stage(app, &s).unwrap_or(None) {
            Some(auth::SessionStage::Full) => Ok(s),
            // Password only, or a session from before two-step sign-in: the second step first.
            Some(auth::SessionStage::NeedsSecondStep) => Err(Redirect::to(TWO_FACTOR).into_response()),
            None => Err(Redirect::to("/signin").into_response()),
        },
        None => Err(Redirect::to("/signin").into_response()),
    }
}

const TWO_FACTOR: &str = "/signin/two-factor";

/// Where a correct password leads: the second step when it is on, else `then`.
fn after_password(app: &App, then: &str, token: &str) -> Response {
    let to = if app.config.two_factor { TWO_FACTOR } else { then };
    let mut r = Redirect::to(to).into_response();
    set_session(app, &mut r, token, !app.config.two_factor);
    r
}

/// A form post must come from our own pages.
fn check_form_origin(app: &App, headers: &HeaderMap) -> Result<(), Response> {
    if same_origin(app, headers) {
        Ok(())
    } else {
        Err(message(
            app,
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
    // `<` only ever appears inside JSON strings, where this escape means the same.
    v.to_string().replace('<', "\\u003c")
}

// ---------------------------------------------------------------------------------------------
// Sign-in and setup

#[derive(Template)]
#[template(path = "signin.html")]
struct SignIn {
    signed_in: bool,
    chrome: Chrome,
    error: Option<String>,
}

/// The date the privacy policy and terms were last changed; change it with their text.
const LEGAL_UPDATED: &str = "31 December 2026";

/// What the public pages (front page, privacy policy, terms) say about who runs the instance.
struct Operator {
    /// `SENDCAST_OPERATOR`, or a description of the role.
    operator: String,
    /// `SENDCAST_CONTACT` as a link: its address and its label.
    contact: Option<(String, String)>,
    /// The instance's public address.
    site: String,
}

impl Operator {
    fn of(app: &App) -> Operator {
        let c = &app.config;
        Operator {
            operator: c.operator.clone().unwrap_or_else(|| "the owner of this Sendcast instance".into()),
            contact: c.contact.as_deref().map(contact_link),
            site: c.public_url.clone(),
        }
    }
}

/// An email address becomes a `mailto:` link; an address with a scheme is linked as it is.
fn contact_link(contact: &str) -> (String, String) {
    let href = if contact.contains("://") || contact.starts_with("mailto:") {
        contact.to_string()
    } else if contact.contains('@') {
        format!("mailto:{contact}")
    } else {
        format!("https://{contact}")
    };
    (href, contact.trim_start_matches("mailto:").to_string())
}

#[derive(Template)]
#[template(path = "welcome.html")]
struct Welcome {
    signed_in: bool,
    chrome: Chrome,
    operator: String,
    contact: Option<(String, String)>,
    site: String,
}

#[derive(Template)]
#[template(path = "privacy.html")]
struct Privacy {
    signed_in: bool,
    chrome: Chrome,
    operator: String,
    contact: Option<(String, String)>,
    site: String,
    updated: &'static str,
}

#[derive(Template)]
#[template(path = "terms.html")]
struct Terms {
    signed_in: bool,
    chrome: Chrome,
    operator: String,
    contact: Option<(String, String)>,
    site: String,
    updated: &'static str,
}

/// Whether the request carries a valid session; the public pages show the signed-in chrome then.
fn has_session(app: &App, headers: &HeaderMap) -> bool {
    cookie_value(headers, SESSION_COOKIE).is_some_and(|s| auth::session_valid(app, &s).unwrap_or(false))
}

async fn about_page(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    welcome(&app, has_session(&app, &headers))
}

async fn privacy_page(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let o = Operator::of(&app);
    render(Privacy {
        signed_in: has_session(&app, &headers),
        chrome: Chrome::new(&app, ""),
        operator: o.operator,
        contact: o.contact,
        site: o.site,
        updated: LEGAL_UPDATED,
    })
}

async fn terms_page(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let o = Operator::of(&app);
    render(Terms {
        signed_in: has_session(&app, &headers),
        chrome: Chrome::new(&app, ""),
        operator: o.operator,
        contact: o.contact,
        site: o.site,
        updated: LEGAL_UPDATED,
    })
}

/// The front page a signed-out visitor sees at `/`, and anyone at `/about`: what the instance is,
/// with the sign-in, privacy policy and terms links that platform reviews (TikTok's) look for on
/// the website address. `/about` stays public when a proxy guards everything else.
fn welcome(app: &App, signed_in: bool) -> Response {
    let o = Operator::of(app);
    render(Welcome {
        signed_in,
        chrome: Chrome::new(app, ""),
        operator: o.operator,
        contact: o.contact,
        site: o.site,
    })
}

async fn signin_page(State(app): State<Arc<App>>) -> Response {
    if !auth::setup_done(&app).unwrap_or(false) {
        return guard(&app, &HeaderMap::new()).err().unwrap_or_else(|| Redirect::to("/").into_response());
    }
    render(SignIn { signed_in: false, chrome: Chrome::new(&app, ""), error: None })
}

#[derive(Deserialize)]
struct PasswordForm {
    password: String,
}

async fn signin(State(app): State<Arc<App>>, headers: HeaderMap, Form(f): Form<PasswordForm>) -> Response {
    if let Err(r) = check_form_origin(&app, &headers) {
        return r;
    }
    match auth::sign_in(&app, &f.password, known_device(&app, &headers).as_deref()) {
        Ok(token) => after_password(&app, "/", &token),
        Err(e) => {
            let mut r = render(SignIn {
                signed_in: false,
                chrome: Chrome::new(&app, ""),
                error: Some(e.errors[0].message.clone()),
            });
            *r.status_mut() = StatusCode::from_u16(e.kind.http_status()).unwrap_or(StatusCode::UNAUTHORIZED);
            r
        }
    }
}

#[derive(Template)]
#[template(path = "two_factor.html")]
struct TwoFactor {
    signed_in: bool,
    chrome: Chrome,
    /// Set while no authenticator is set up: the QR code and key to add.
    enroll: Option<two_factor::Enrollment>,
    error: Option<String>,
}

/// The password-only session of this request, or where to send it instead.
fn second_step_session(app: &App, headers: &HeaderMap) -> Result<String, Response> {
    let s = cookie_value(headers, SESSION_COOKIE);
    match s.as_deref().map(|s| auth::session_stage(app, s).unwrap_or(None)) {
        Some(Some(auth::SessionStage::NeedsSecondStep)) => Ok(s.unwrap()),
        Some(Some(auth::SessionStage::Full)) => Err(Redirect::to("/").into_response()),
        _ => Err(Redirect::to("/signin").into_response()),
    }
}

fn two_factor_screen(app: &App, session: &str, error: Option<String>) -> Response {
    let enroll = match two_factor::enrolled(app) {
        Ok(true) => None,
        Ok(false) => match two_factor::pending(app, session) {
            Ok(e) => Some(e),
            Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
        },
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    };
    let mut r = render(TwoFactor { signed_in: false, chrome: Chrome::new(app, ""), enroll, error });
    r.headers_mut().insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    r
}

async fn two_factor_page(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    match second_step_session(&app, &headers) {
        Ok(session) => two_factor_screen(&app, &session, None),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct CodeForm {
    code: String,
}

async fn two_factor_submit(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Form(f): Form<CodeForm>,
) -> Response {
    if let Err(r) = check_form_origin(&app, &headers) {
        return r;
    }
    let session = match second_step_session(&app, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let device = known_device(&app, &headers);
    let done = match two_factor::enrolled(&app) {
        Ok(true) => two_factor::verify(&app, &session, &f.code, device.as_deref()),
        Ok(false) => two_factor::enroll(&app, &session, &f.code, device.as_deref()),
        Err(e) => Err(e),
    };
    match done {
        Ok(token) => {
            let mut r = Redirect::to("/").into_response();
            set_session(&app, &mut r, &token, true);
            r
        }
        Err(e) => {
            let mut r = two_factor_screen(&app, &session, Some(e.errors[0].message.clone()));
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
    chrome: Chrome,
    token: String,
    time_zone: String,
    zones: Vec<&'static str>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct SetupQuery {
    token: Option<String>,
}

fn setup_refused(app: &App) -> Response {
    message(
        app,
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
        return setup_refused(&app);
    }
    render(Setup {
        signed_in: false,
        chrome: Chrome::new(&app, ""),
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
        return setup_refused(&app);
    }
    match auth::complete_setup(&app, &f.token, &f.password, &f.time_zone) {
        Ok(session) => after_password(&app, "/accounts", &session),
        Err(e) => render(Setup {
            signed_in: false,
            chrome: Chrome::new(&app, ""),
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
    /// A browser login: the row offers "Reconnect", which renews the login in place.
    reconnect: bool,
    /// "reconnect to collect analytics" when the login lacks the analytics permission.
    analytics_note: String,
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
    strip: StripView,
}

#[derive(Template)]
#[template(path = "home.html")]
struct Home {
    signed_in: bool,
    chrome: Chrome,
    targets: Vec<AttentionRow>,
    accounts: Vec<AccountRow>,
    ahead: Vec<AheadRow>,
    upcoming: Vec<Upcoming>,
}

/// A finding about posts that are still to go out.
struct AheadRow {
    problem: bool,
    message: String,
    /// The first posts it is about: id, time and title.
    posts: Vec<(String, String, String)>,
    more: usize,
}

/// How far ahead the first screen looks, and how many posts it names per finding.
const AHEAD_DAYS: u32 = 7;
const AHEAD_POSTS: usize = 3;

fn ahead_rows(app: &App) -> Vec<AheadRow> {
    let findings = crate::core::checkup::quick(app, AHEAD_DAYS).unwrap_or_else(|e| {
        tracing::error!("looking ahead: {e}");
        vec![]
    });
    let tz = app.time_zone();
    let when = |at: &str| {
        chrono::DateTime::parse_from_rfc3339(at)
            .map(|t| to_local_display(t.timestamp(), tz))
            .unwrap_or_default()
    };
    findings
        .into_iter()
        .map(|f| AheadRow {
            problem: f.severity == crate::core::checkup::Severity::Problem,
            message: f.message,
            more: f.posts.len().saturating_sub(AHEAD_POSTS),
            posts: f
                .posts
                .into_iter()
                .take(AHEAD_POSTS)
                .map(|p| (p.post_id, when(&p.at), short(&p.title, 60)))
                .collect(),
        })
        .collect()
}

/// The choices of an account filter: each account's id and its name with its platform, such as
/// `Danylo Vorvul · LinkedIn`, so two accounts with the same name on different platforms can
/// be told apart.
pub(crate) fn filter_accounts(app: &App) -> Vec<(String, String)> {
    accounts::list(app)
        .unwrap_or_default()
        .into_iter()
        .map(|a| {
            let platform = platform_name(app, &a.connector);
            (a.id, format!("{} · {}", a.name, platform))
        })
        .collect()
}

/// A connector's display name, such as `LinkedIn` for `linkedin`; its id if it is not installed.
pub(crate) fn platform_name(app: &App, connector: &str) -> String {
    app.registry.get(connector).map(|c| c.descriptor().name).unwrap_or_else(|| connector.to_string())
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
        reconnect: d.as_ref().is_some_and(|d| d.login == crate::connectors::LoginKind::Oauth),
        has_settings: d.is_some_and(|d| !d.account_settings.is_empty())
            || app.registry.get(&a.connector).is_some_and(|c| !c.analytics().is_none()),
        analytics_note: crate::analytics::report::status(app, &a.id)
            .ok()
            .and_then(|s| s.needs)
            .map(|n| format!("Analytics: {n}"))
            .unwrap_or_default(),
    }
}

fn short(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if s.chars().count() > n { format!("{t}…") } else { t }
}

async fn home(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&app, &headers) {
        // Signed out after setup: the public front page instead of a bare redirect to sign in.
        let to_signin = r.headers().get(header::LOCATION).is_some_and(|l| l == "/signin");
        if to_signin && auth::setup_done(&app).unwrap_or(false) {
            return welcome(&app, false);
        }
        return r;
    }
    let seen = last_seen(&headers);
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
    render_page(
        &app,
        Home {
            signed_in: true,
            chrome: Chrome::new(&app, "home"),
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
            ahead: ahead_rows(&app),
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
                    strip: strip(&p.targets, seen),
                    id: p.id,
                })
                .collect(),
        },
    )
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
    chrome: Chrome,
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
    render_page(
        &app,
        AccountsPage {
            signed_in: true,
            chrome: Chrome::new(&app, "accounts"),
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
        },
    )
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

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Escapes a setup text for HTML and turns every mention of a guide in the repository
/// (`docs/….md`) into a link to the published guide.
fn link_docs(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find("docs/") {
        let tail = &rest[i..];
        let len = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '-' | '_')))
            .unwrap_or(tail.len());
        let path = tail[..len].trim_end_matches('.');
        let starts_word = rest[..i].chars().last().is_none_or(|c| !c.is_ascii_alphanumeric());
        if starts_word && path.ends_with(".md") {
            out.push_str(&escape_html(&rest[..i]));
            let url = crate::connectors::guide_url(path);
            out.push_str(&format!(
                "<a href=\"{}\" target=\"_blank\" rel=\"noopener\">{}</a>",
                escape_html(&url),
                escape_html(path)
            ));
            rest = &tail[path.len()..];
        } else {
            out.push_str(&escape_html(&rest[..i + 5]));
            rest = &tail[5..];
        }
    }
    out.push_str(&escape_html(rest));
    out
}

#[cfg(test)]
mod link_docs_tests {
    use super::link_docs;

    #[test]
    fn guide_paths_become_links_and_the_rest_is_escaped() {
        let html = link_docs("See the Meta setup (docs/connectors/meta.md). <b>&</b>");
        assert_eq!(
            html,
            "See the Meta setup (<a href=\"https://github.com/WorldInnovationsDepartment/sendcast/blob/main/docs/connectors/meta.md\" target=\"_blank\" rel=\"noopener\">docs/connectors/meta.md</a>). &lt;b&gt;&amp;&lt;/b&gt;"
        );
    }

    #[test]
    fn text_without_a_guide_is_only_escaped() {
        assert_eq!(link_docs("mydocs/x.md and docs/ alone"), "mydocs/x.md and docs/ alone");
    }
}

#[derive(Template)]
#[template(path = "connect.html")]
struct ConnectPage {
    signed_in: bool,
    chrome: Chrome,
    /// The account being reconnected, by name: the login renews it in place.
    reconnecting: Option<String>,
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

#[derive(Deserialize, Default)]
struct ConnectQuery {
    /// An account to reconnect.
    account: Option<String>,
}

async fn connect_page(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(connector): Path<String>,
    Query(q): Query<ConnectQuery>,
) -> Response {
    if let Err(r) = guard(&app, &headers) {
        return r;
    }
    let Some(c) = app.registry.get(&connector) else {
        return message(
            &app,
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
    render_page(
        &app,
        ConnectPage {
            signed_in: true,
            chrome: Chrome::new(&app, "accounts"),
            reconnecting: q
                .account
                .as_deref()
                .and_then(|id| accounts::get(&app, id).ok())
                .filter(|a| a.connector == connector)
                .map(|a| a.name),
            steps: oauth::setup_steps(&app, &connector)
                .unwrap_or_default()
                .iter()
                .map(|s| link_docs(s))
                .collect(),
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
            before_you_start: d.before_you_start.iter().map(|s| link_docs(s)).collect(),
            shared_with: {
                let m = accounts::family_members(&app, &accounts::app_family(&app, &connector));
                if m.len() > 1 { m } else { vec![] }
            },
            guide: crate::connectors::guide_url(&d.guide),
            id: d.id,
            name: d.name,
        },
    )
}

#[derive(Template)]
#[template(path = "account_settings.html")]
struct AccountSettingsPage {
    signed_in: bool,
    chrome: Chrome,
    id: String,
    name: String,
    fields: Vec<FieldRow>,
    analytics: Option<performance::AnalyticsView>,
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
            &app,
            StatusCode::NOT_FOUND,
            true,
            "Unknown account",
            "This account is not connected.",
            None,
            Some(("/accounts", "Accounts")),
        );
    };
    let fields = app.registry.get(&a.connector).map(|c| c.descriptor().account_settings).unwrap_or_default();
    render_page(
        &app,
        AccountSettingsPage {
            signed_in: true,
            chrome: Chrome::new(&app, "accounts"),
            fields: field_rows(&fields, &a.settings),
            analytics: performance::analytics_view(&app, &a.id, &a.connector),
            id: a.id,
            name: a.name,
        },
    )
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
    chrome: Chrome,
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
    let Ok(Ok(mut resp)) =
        tokio::time::timeout(std::time::Duration::from_secs(5), http.get(url).send()).await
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
    let mut b: Vec<u8> = vec![];
    let read = async {
        while let Ok(chunk) = resp.chunk().await {
            let Some(chunk) = chunk else { return true };
            if b.len() + chunk.len() > MAX {
                return false;
            }
            b.extend_from_slice(&chunk);
        }
        false
    };
    match tokio::time::timeout(std::time::Duration::from_secs(5), read).await {
        Ok(true) => format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&b)),
        _ => String::new(),
    }
}

async fn choose_screen(app: &App, signed_in: bool, p: oauth::PendingLogin) -> Response {
    let mut rows = vec![];
    for a in p.accounts {
        let picture = match &a.picture {
            Some(u) => picture_data(&app.downloads, u).await,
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
    let page = ChoosePage {
        signed_in,
        chrome: Chrome::new(app, "accounts"),
        token: p.token,
        connector_name: p.connector_name,
        expires,
        accounts: rows,
    };
    if signed_in { render_page(app, page) } else { render(page) }
}

async fn choose_page(State(app): State<Arc<App>>, headers: HeaderMap, Path(token): Path<String>) -> Response {
    if let Err(r) = guard(&app, &headers) {
        return r;
    }
    match oauth::get_pending(&app, &token) {
        Ok(p) => choose_screen(&app, true, p).await,
        Err(e) => message(
            &app,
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
                &app,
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
                &app,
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
    chrome: Chrome,
    groups: Vec<GroupRow>,
}

async fn groups_page(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&app, &headers) {
        return r;
    }
    let accs = accounts::list(&app).unwrap_or_default();
    let gs = groups::list(&app).unwrap_or_default();
    render_page(
        &app,
        GroupsPage {
            signed_in: true,
            chrome: Chrome::new(&app, "groups"),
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
        },
    )
}

// ---------------------------------------------------------------------------------------------
// Composer

#[derive(Template)]
#[template(path = "compose.html")]
struct ComposePage {
    signed_in: bool,
    chrome: Chrome,
    boot: String,
    /// The time field's value, rendered so it is there before (or without) the script.
    when: String,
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
                    &app,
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
        .or(q.at.filter(|at| NaiveDateTime::parse_from_str(at, "%Y-%m-%dT%H:%M").is_ok()));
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
        "connectors": app.registry.all().iter().map(|c| crate::connectors::Declaration::of(c.as_ref())).collect::<Vec<_>>(),
        "post": post,
        "media": media,
        "time_zone": tz.name(),
        "when": &when,
    });
    render_page(
        &app,
        ComposePage {
            signed_in: true,
            chrome: Chrome::new(&app, "compose"),
            boot: boot_json(&boot),
            when: when.unwrap_or_default(),
        },
    )
}

// ---------------------------------------------------------------------------------------------
// Calendar

struct DayPost {
    id: String,
    time: String,
    text: String,
    /// The longer text for the day sheet on a phone.
    full_text: String,
    status: String,
    problem: bool,
    strip: StripView,
}

struct Day {
    label: String,
    /// `2026-12-05`, for the day sheet's anchor.
    iso: String,
    /// `Saturday 5 December`.
    long: String,
    in_month: bool,
    /// The current day in the instance's time zone.
    today: bool,
    posts: Vec<DayPost>,
    /// `YYYY-MM-DDTHH:MM` for `/compose?at=` when a new post can still start on this day.
    compose_at: Option<String>,
}

struct TargetRow {
    id: String,
    account: String,
    state: String,
    state_label: String,
    reason: String,
    url: String,
    retry: bool,
    /// The comment under the post: its state word, label, reason and address ("" when none).
    comment_state: String,
    comment_label: String,
    comment_reason: String,
    comment_url: String,
    comment_retry: bool,
}

struct ListPost {
    id: String,
    when: String,
    text: String,
    problem: bool,
    targets: Vec<TargetRow>,
    strip: StripView,
}

#[derive(Template)]
#[template(path = "calendar.html")]
struct CalendarPage {
    signed_in: bool,
    chrome: Chrome,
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
    today_link: String,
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

/// The time a new post started from `day` in the month view gets, as a wall time in `tz`; `None`
/// when the day can no longer take one. A future day starts at 09:00, today at the first whole
/// hour at least 30 real minutes after `now` (measured in elapsed time, so a clock change cannot
/// shorten it). Hours in `taken` (those a post on that day already starts in) and hours a clock
/// change skips are passed over, never past the end of the day.
fn default_compose_at(
    day: NaiveDate,
    now: chrono::DateTime<chrono_tz::Tz>,
    taken: &[u32],
) -> Option<NaiveDateTime> {
    let tz = now.timezone();
    let today = now.date_naive();
    let hour = chrono::Duration::hours(1);
    let earliest = now.timestamp() + 30 * 60;
    let mut at = if day < today {
        return None;
    } else if day > today {
        day.and_hms_opt(9, 0, 0)?
    } else {
        let lead = now.naive_local() + chrono::Duration::minutes(30);
        let whole = lead.date().and_hms_opt(lead.hour(), 0, 0)?;
        if whole == lead { whole } else { whole + hour }
    };
    while at.date() == day {
        let fits = tz.from_local_datetime(&at).earliest().is_some_and(|t| t.timestamp() >= earliest);
        if fits && !taken.contains(&at.hour()) {
            return Some(at);
        }
        at += hour;
    }
    None
}

async fn calendar(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(q): Query<CalendarQuery>,
) -> Response {
    if let Err(r) = guard(&app, &headers) {
        return r;
    }
    let seen = last_seen(&headers);
    let tz = app.time_zone();
    let now_local = tz.timestamp_opt(app.now(), 0).single().unwrap();
    let today = now_local.date_naive();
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
                                full_text: short(
                                    if p.text.is_empty() { "(own content per account)" } else { &p.text },
                                    100,
                                ),
                                status: p.summary.status.clone(),
                                problem: has_problem(p),
                                strip: strip(&p.targets, seen),
                            },
                        )
                    })
                })
                .collect();
            day_posts.sort_by_key(|(t, _)| *t);
            // A cancelled post will not go out, so its hour stays free.
            let taken: Vec<u32> = day_posts
                .iter()
                .filter(|(_, p)| p.status != "cancelled")
                .filter_map(|(ts, _)| tz.timestamp_opt(*ts, 0).single().map(|t| t.hour()))
                .collect();
            let compose_at =
                default_compose_at(d, now_local, &taken).map(|t| t.format("%Y-%m-%dT%H:%M").to_string());
            days.push(Day {
                label: d.day().to_string(),
                iso: d.format("%Y-%m-%d").to_string(),
                long: d.format("%A %-d %B").to_string(),
                in_month: d.month() == first.month(),
                today: d == today,
                posts: day_posts.into_iter().map(|x| x.1).collect(),
                compose_at,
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
            strip: strip(&p.targets, seen),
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
                        comment_state: t
                            .comment
                            .as_ref()
                            .map(|c| c.state.as_str().to_string())
                            .unwrap_or_default(),
                        comment_label: t
                            .comment
                            .as_ref()
                            .map(|c| format!("comment {}", c.state.as_str().replace('_', " ")))
                            .unwrap_or_default(),
                        comment_reason: t.comment.as_ref().and_then(|c| c.reason.clone()).unwrap_or_default(),
                        comment_url: t.comment.as_ref().and_then(|c| c.url.clone()).unwrap_or_default(),
                        comment_retry: t.comment.as_ref().is_some_and(|c| {
                            matches!(
                                c.state,
                                crate::core::comments::CommentState::Failed
                                    | crate::core::comments::CommentState::NeedsAttention
                            )
                        }),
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
    render_page(
        &app,
        CalendarPage {
            signed_in: true,
            chrome: Chrome::new(&app, "calendar"),
            drafts,
            month_link: qs("month", first),
            list_link: qs("list", first),
            today_link: qs(&view, NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap()),
            prev_link: qs("month", prev_first),
            next_link: qs("month", next_first),
            prev_label: prev_first.format("%b").to_string(),
            next_label: next_first.format("%b").to_string(),
            month_label: first.format("%B %Y").to_string(),
            month: first.format("%Y-%m").to_string(),
            view,
            account: account.unwrap_or_default(),
            group: group.unwrap_or_default(),
            accounts: filter_accounts(&app),
            groups: groups::list(&app).unwrap_or_default().into_iter().map(|g| g.name).collect(),
            days,
            posts: posts_rows,
        },
    )
}

// ---------------------------------------------------------------------------------------------
// Settings

#[derive(Template)]
#[template(path = "settings.html")]
struct SettingsPage {
    signed_in: bool,
    chrome: Chrome,
    listen: String,
    public_url: String,
    https: bool,
    time_zone: String,
    /// The host alerts go to; empty when they are off.
    alerts_host: String,
    mcp_enabled: bool,
    /// `<public_url>/mcp`, single-quoted for a shell: zsh reads an IPv6 address's brackets as a glob.
    mcp_url_shell: String,
    tokens: Vec<auth::ApiToken>,
    new_token: Option<String>,
    password_message: Option<String>,
}

fn settings_view(app: &App, new_token: Option<String>, password_message: Option<String>) -> Response {
    render_page(
        app,
        SettingsPage {
            signed_in: true,
            chrome: Chrome::new(app, "settings"),
            listen: app.config.listen.to_string(),
            public_url: app.config.public_url.clone(),
            https: app.config.public_https(),
            time_zone: app.time_zone().name().into(),
            alerts_host: crate::core::alerts::view(app).ok().and_then(|v| v.host).unwrap_or_default(),
            mcp_enabled: app.mcp_enabled(),
            mcp_url_shell: shell_quote(&format!("{}/mcp", app.config.public_url)),
            tokens: auth::list_tokens(app).unwrap_or_default(),
            new_token,
            password_message,
        },
    )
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
    let session = match guard(&app, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    if let Err(r) = check_form_origin(&app, &headers) {
        return r;
    }
    match auth::change_password(&app, &session, &f.current, &f.new) {
        Ok(token) => {
            let mut r = settings_view(
                &app,
                None,
                Some("The password is changed. Other sessions were signed out.".into()),
            );
            set_session(&app, &mut r, &token, true);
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

/// `s` as one single-quoted shell word.
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}
