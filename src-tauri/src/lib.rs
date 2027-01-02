//! Claude Usage Tracker for Windows: a tray app that shows claude.ai's
//! 5-hour, weekly and per-model (e.g. Fable) usage, plus a small pill that
//! floats over Claude Desktop while it's the window in front.
//!
//! How usage is read: the app keeps one hidden window of its own on
//! claude.ai, logged in once by the user (claude.ai's own login page - the
//! app never sees a password). poller.js in that window fetches claude.ai's
//! usage endpoints with that login, exactly like the Chrome extension, and
//! hands the raw responses to `usage_core` for parsing and the usage log.

mod claude_desktop;
mod tray_icon;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_updater::UpdaterExt;
use tokio::sync::oneshot;
use usage_core::{Org, Store};

const CLAUDE_WINDOW: &str = "claude";
const POPUP_WINDOW: &str = "popup";
const LOG_WINDOW: &str = "log";
const PILL_WINDOW: &str = "pill";

/// The hidden window rests on this (small, plain JSON) claude.ai page
/// instead of the full claude.ai app, to keep memory use low.
const CLAUDE_REST_URL: &str = "https://claude.ai/api/organizations";
const CLAUDE_LOGIN_URL: &str = "https://claude.ai/login";

const POLL_FRONT_SECS: i64 = 30; // Mac: Claude Desktop is the app in front
const POLL_ACTIVE_SECS: i64 = 60; // Claude Desktop running
const POLL_IDLE_SECS: i64 = 300; // not running (phone / web usage still counts)
const POLL_RETRY_SECS: i64 = 60; // after a failed check
const POLL_LOGIN_SECS: i64 = 4; // while the login window is open
const STALE_AFTER_MS: i64 = 10 * 60 * 1000;
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);

const POLLER_JS: &str = include_str!("poller.js");

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    #[serde(rename = "pillEnabled")]
    pill_enabled: bool,
    /// Where the pill sits, as the distance from Claude's window bottom-right
    /// corner to the pill's bottom-right corner (physical px on Windows,
    /// points on macOS - see claude_desktop.rs).
    #[serde(rename = "pillOffset")]
    pill_offset: (f64, f64),
    #[serde(rename = "autostartConfigured")]
    autostart_configured: bool,
    #[serde(rename = "everLoggedIn")]
    ever_logged_in: bool,
    /// Show whichever account is in use (its usage last went up) instead of
    /// a fixed one. Default on the Mac; picking an account turns it off.
    #[serde(rename = "primaryAuto")]
    primary_auto: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            pill_enabled: true,
            pill_offset: (20.0, 20.0),
            autostart_configured: false,
            ever_logged_in: false,
            primary_auto: cfg!(target_os = "macos"),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct SavedFile {
    #[serde(default)]
    store: Store,
    #[serde(default)]
    settings: Settings,
}

struct MenuHandles {
    account: MenuItem<tauri::Wry>,
    login: MenuItem<tauri::Wry>,
    pill: CheckMenuItem<tauri::Wry>,
    autostart: CheckMenuItem<tauri::Wry>,
    update: MenuItem<tauri::Wry>,
}

struct AppState {
    store: Mutex<Store>,
    settings: Mutex<Settings>,
    data_path: PathBuf,
    poll_lock: tokio::sync::Mutex<()>,
    pending: Mutex<HashMap<u64, oneshot::Sender<(u16, String)>>>,
    next_fetch_id: AtomicU64,
    last_attempt: AtomicI64,
    last_attempt_failed: AtomicBool,
    login_visible: AtomicBool,
    claude_running: AtomicBool,
    claude_front: AtomicBool,
    popup_hidden_at: AtomicI64,
    update_version: Mutex<Option<String>>,
    /// Email of the claude.ai login this app uses (shown before "Log out").
    account_email: Mutex<Option<String>>,
    /// Time Claude has been in front since any account's usage last moved -
    /// a long stretch hints Claude Desktop uses a different login.
    front_ms_without_change: AtomicI64,
    menu: Mutex<Option<MenuHandles>>,
}

impl AppState {
    fn save(&self) {
        let file = SavedFile { store: self.store.lock().unwrap().clone(), settings: self.settings.lock().unwrap().clone() };
        if let Some(dir) = self.data_path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // Write to a temp file and rename, so a crash mid-write can't corrupt it.
        let tmp = self.data_path.with_extension("json.tmp");
        if let Ok(text) = serde_json::to_string(&file) {
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, &self.data_path);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Talking to claude.ai through the hidden window
// ---------------------------------------------------------------------------

/// GET a claude.ai API path from inside the app's claude.ai window.
async fn claude_get(app: &AppHandle, path: &str) -> Result<(u16, String), String> {
    let state = app.state::<AppState>();
    let window = app.get_webview_window(CLAUDE_WINDOW).ok_or("claude.ai window missing")?;
    let id = state.next_fetch_id.fetch_add(1, Ordering::SeqCst);
    let (tx, rx) = oneshot::channel();
    state.pending.lock().unwrap().insert(id, tx);
    let script = format!("window.__cutFetch && window.__cutFetch({id}, {})", serde_json::to_string(path).unwrap());
    if let Err(err) = window.eval(script) {
        state.pending.lock().unwrap().remove(&id);
        return Err(format!("couldn't reach the claude.ai window: {err}"));
    }
    match tokio::time::timeout(FETCH_TIMEOUT, rx).await {
        Ok(Ok(result)) => Ok(result),
        _ => {
            state.pending.lock().unwrap().remove(&id);
            Err("claude.ai didn't answer (still loading, or offline)".into())
        }
    }
}

/// Called by poller.js with a response. The only command claude.ai's page
/// may call (see capabilities/claude.json).
#[tauri::command]
fn cut_fetch_result(state: tauri::State<AppState>, id: u64, status: u16, body: String) {
    if let Some(tx) = state.pending.lock().unwrap().remove(&id) {
        let _ = tx.send((status, body));
    }
}

enum OrgsResult {
    Ok(Vec<Org>),
    LoggedOut,
    Failed(String),
}

fn classify_orgs_response(status: u16, body: &str) -> OrgsResult {
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    match (status, parsed) {
        (200, Some(v)) => {
            let orgs = usage_core::parse_orgs(&v);
            if orgs.is_empty() {
                OrgsResult::Failed("no Claude chat account found for this login".into())
            } else {
                OrgsResult::Ok(orgs)
            }
        }
        // A JSON 401/403 is claude.ai saying "not logged in". A non-JSON one
        // is usually a Cloudflare check page - transient, not a logout.
        (401 | 403, Some(_)) => OrgsResult::LoggedOut,
        (0, _) => OrgsResult::Failed(body.chars().take(120).collect()),
        (code, _) => OrgsResult::Failed(format!("claude.ai returned HTTP {code}")),
    }
}

/// One check of every account's usage. Polls never overlap.
async fn poll_once(app: &AppHandle, force_log: bool) {
    let state = app.state::<AppState>();
    let _guard = state.poll_lock.lock().await;
    state.last_attempt.store(now_ms(), Ordering::SeqCst);

    let mut orgs_body = None;
    let orgs = match claude_get(app, "/api/organizations").await {
        Ok((status, body)) => {
            let result = classify_orgs_response(status, &body);
            orgs_body = Some(body);
            result
        }
        Err(err) => OrgsResult::Failed(err),
    };
    let orgs = match orgs {
        OrgsResult::Ok(orgs) => orgs,
        OrgsResult::LoggedOut => {
            {
                let mut store = state.store.lock().unwrap();
                store.status.logged_out = true;
                store.status.last_error = Some("Not logged in to claude.ai".into());
            }
            state.last_attempt_failed.store(false, Ordering::SeqCst);
            after_change(app);
            return;
        }
        OrgsResult::Failed(err) => {
            state.store.lock().unwrap().status.last_error = Some(err);
            state.last_attempt_failed.store(true, Ordering::SeqCst);
            after_change(app);
            return;
        }
    };

    // Which login this is (asked once per login; the account endpoint, else
    // the personal workspace's name, which claude.ai bases on the email).
    if state.account_email.lock().unwrap().is_none() {
        let from_account = match claude_get(app, "/api/account").await {
            Ok((200, body)) => serde_json::from_str::<Value>(&body).ok().and_then(|v| usage_core::email_from_account(&v)),
            _ => None,
        };
        let email = from_account.or_else(|| {
            orgs_body.as_deref().and_then(|b| serde_json::from_str::<Value>(b).ok()).and_then(|v| usage_core::email_from_orgs(&v))
        });
        *state.account_email.lock().unwrap() = email;
    }

    let mut results = Vec::new();
    for org in &orgs {
        let path = format!("/api/organizations/{}/usage", org.uuid);
        let result = match claude_get(app, &path).await {
            Ok((200, body)) => serde_json::from_str::<Value>(&body)
                .map(|v| usage_core::parse_usage(&v))
                .map_err(|_| "unexpected usage response".to_string()),
            Ok((code, _)) => Err(format!("HTTP {code}")),
            Err(err) => Err(err),
        };
        results.push((org.clone(), result));
    }

    let now = now_ms();
    let mut any_ok = false;
    {
        let mut store = state.store.lock().unwrap();
        store.set_orgs(orgs);
        let mut last_err = None;
        for (org, result) in results {
            match result {
                Ok(usage) => {
                    any_ok = true;
                    if store.record_usage(&org, usage, now, force_log) {
                        state.front_ms_without_change.store(0, Ordering::SeqCst);
                    }
                }
                Err(err) => {
                    store.record_error(&org, &err, now);
                    last_err = Some(err);
                }
            }
        }
        store.trim_history(now);
        if state.settings.lock().unwrap().primary_auto {
            store.primary_org_id = store.most_recently_used_org();
        }
        store.status.logged_out = false;
        if any_ok {
            store.status.last_success_at = Some(now);
            store.status.last_error = None;
        } else {
            store.status.last_error = last_err;
        }
    }
    state.last_attempt_failed.store(!any_ok, Ordering::SeqCst);
    state.settings.lock().unwrap().ever_logged_in = true;
    // Just logged in through the login window: put it away again.
    if state.login_visible.swap(false, Ordering::SeqCst) {
        if let Some(w) = app.get_webview_window(CLAUDE_WINDOW) {
            let _ = w.hide();
            if let Ok(url) = CLAUDE_REST_URL.parse() {
                let _ = w.navigate(url);
            }
        }
        show_popup_near_tray(app, None);
    }
    after_change(app);
}

/// Save, refresh the tray, and tell every open window.
fn after_change(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.save();
    refresh_tray(app);
    let _ = app.emit("state-changed", state_json(app));
}

fn poll_interval_secs(app: &AppHandle) -> i64 {
    let state = app.state::<AppState>();
    if state.login_visible.load(Ordering::SeqCst) {
        POLL_LOGIN_SECS
    } else if state.last_attempt_failed.load(Ordering::SeqCst) {
        POLL_RETRY_SECS
    } else if cfg!(target_os = "macos") && state.claude_front.load(Ordering::SeqCst) {
        POLL_FRONT_SECS
    } else if state.claude_running.load(Ordering::SeqCst) {
        POLL_ACTIVE_SECS
    } else {
        POLL_IDLE_SECS
    }
}

fn start_scheduler(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        // Give the hidden claude.ai window a moment to load first.
        tokio::time::sleep(Duration::from_secs(4)).await;
        let mut first = true;
        let mut login_auto_shown = false;
        loop {
            let state = app.state::<AppState>();
            let running = claude_desktop::claude_running();
            state.claude_running.store(running, Ordering::SeqCst);
            let since = now_ms() - state.last_attempt.load(Ordering::SeqCst);
            if first || since >= poll_interval_secs(&app) * 1000 - 1500 {
                first = false;
                poll_once(&app, false).await;
                // Very first run: open the login window by itself (once).
                // Later (login expired) the grey tray icon / its tooltip say
                // so, and clicking it opens the login window.
                let (logged_out, never) = {
                    let store = state.store.lock().unwrap();
                    (store.status.logged_out, !state.settings.lock().unwrap().ever_logged_in)
                };
                if logged_out && never && !login_auto_shown {
                    login_auto_shown = true;
                    show_login(&app);
                }
            }
            let tick = if state.login_visible.load(Ordering::SeqCst) {
                2
            } else if cfg!(target_os = "macos") {
                5 // fine enough for the 30-second rate
            } else {
                10
            };
            tokio::time::sleep(Duration::from_secs(tick)).await;
        }
    });
}

// ---------------------------------------------------------------------------
// State for the UI
// ---------------------------------------------------------------------------

fn state_json(app: &AppHandle) -> Value {
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap();
    let settings = state.settings.lock().unwrap();
    json!({
        "orgs": store.orgs,
        "usage": store.usage,
        "primaryOrgId": store.primary_org_id,
        "status": store.status,
        "pillEnabled": settings.pill_enabled,
        "primaryAuto": settings.primary_auto,
        "accountEmail": *state.account_email.lock().unwrap(),
        "frontMinutesWithoutChange": state.front_ms_without_change.load(Ordering::SeqCst) / 60_000,
        "autostart": app.autolaunch().is_enabled().unwrap_or(false),
        "claudeRunning": state.claude_running.load(Ordering::SeqCst),
        "updateVersion": *state.update_version.lock().unwrap(),
        "version": app.package_info().version.to_string(),
    })
}

#[tauri::command]
fn get_state(app: AppHandle) -> Value {
    state_json(&app)
}

#[tauri::command]
fn get_history(app: AppHandle) -> Value {
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap();
    json!({ "orgs": store.orgs, "history": store.history })
}

// Commands that touch windows are async: on Windows, creating a window (or
// waiting on one) from a synchronous command deadlocks the app - the pill's
// "Usage log" link froze it with a blank window. Async commands run off the
// main thread, so they can't.
#[tauri::command]
async fn clear_history(app: AppHandle) {
    app.state::<AppState>().store.lock().unwrap().history.clear();
    after_change(&app);
}

#[tauri::command]
async fn refresh_now(app: AppHandle) -> Value {
    poll_once(&app, false).await;
    state_json(&app)
}

/// Opening the pill's panel: refresh unless the last check was moments ago.
#[tauri::command]
async fn refresh_if_stale(app: AppHandle) {
    let last = app.state::<AppState>().last_attempt.load(Ordering::SeqCst);
    if now_ms() - last > 10_000 {
        poll_once(&app, false).await;
    }
}

#[tauri::command]
async fn set_primary(app: AppHandle, org_id: String) {
    {
        let state = app.state::<AppState>();
        let mut store = state.store.lock().unwrap();
        if store.orgs.iter().any(|o| o.uuid == org_id) {
            store.primary_org_id = Some(org_id);
            state.settings.lock().unwrap().primary_auto = false;
        }
    }
    after_change(&app);
}

/// Go back to showing whichever account is in use.
#[tauri::command]
async fn set_primary_auto(app: AppHandle) {
    {
        let state = app.state::<AppState>();
        state.settings.lock().unwrap().primary_auto = true;
        let mut store = state.store.lock().unwrap();
        store.primary_org_id = store.most_recently_used_org();
    }
    after_change(&app);
}

#[tauri::command]
async fn set_autostart(app: AppHandle, enabled: bool) {
    let launcher = app.autolaunch();
    let _ = if enabled { launcher.enable() } else { launcher.disable() };
    if let Some(m) = app.state::<AppState>().menu.lock().unwrap().as_ref() {
        let _ = m.autostart.set_checked(launcher.is_enabled().unwrap_or(enabled));
    }
    after_change(&app);
}

/// Looks for an update and says what it found (installing is install_update).
#[tauri::command]
async fn check_updates(app: AppHandle) -> String {
    check_for_update(&app, false).await;
    let found = app.state::<AppState>().update_version.lock().unwrap().clone();
    match found {
        Some(v) => format!("Version {v} is available"),
        None => "You have the latest version".into(),
    }
}

#[tauri::command]
async fn sign_out(app: AppHandle) {
    log_out(&app);
}

#[tauri::command]
async fn quit_app(app: AppHandle) {
    app.exit(0);
}

#[tauri::command]
async fn set_pill_enabled(app: AppHandle, enabled: bool) {
    set_pill(&app, enabled);
}

#[tauri::command]
async fn open_log(app: AppHandle) {
    show_log(&app);
}

#[tauri::command]
async fn open_login(app: AppHandle) {
    show_login(&app);
}

#[tauri::command]
async fn pill_resize(app: AppHandle, width: f64, height: f64) {
    if let Some(w) = app.get_webview_window(PILL_WINDOW) {
        claude_desktop::resize_pill(&w, width.clamp(40.0, 400.0), height.clamp(20.0, 600.0));
    }
}

#[tauri::command]
async fn install_update(app: AppHandle) -> Result<(), String> {
    let update = app.updater().map_err(|e| e.to_string())?.check().await.map_err(|e| e.to_string())?;
    let Some(update) = update else { return Err("Already up to date".into()) };
    update.download_and_install(|_, _| {}, || {}).await.map_err(|e| e.to_string())?;
    app.restart();
}

// ---------------------------------------------------------------------------
// Tray
// ---------------------------------------------------------------------------

fn refresh_tray(app: &AppHandle) {
    let state = app.state::<AppState>();
    let (pct, color, tooltip, logged_out) = {
        let store = state.store.lock().unwrap();
        let now = now_ms();
        let stale = store.status.last_success_at.map_or(true, |t| now - t > STALE_AFTER_MS);
        let entry = store.primary_entry().filter(|e| e.error.is_none());
        let five = entry.and_then(|e| e.five_hour.as_ref()).map(|b| usage_core::effective_pct(b, now));
        let week = entry.and_then(|e| e.seven_day.as_ref()).map(|b| usage_core::effective_pct(b, now));
        let max = five.into_iter().chain(week).fold(None, |m: Option<f64>, p| Some(m.map_or(p, |m| m.max(p))));
        let mut parts = Vec::new();
        if let Some(p) = five {
            parts.push(format!("5h {}%", p.round()));
        }
        if let Some(p) = week {
            parts.push(format!("Week {}%", p.round()));
        }
        if let Some(e) = entry {
            for (key, b) in &e.models {
                let name = key.splitn(3, '_').nth(2).unwrap_or(key);
                let mut name = name.replace('_', " ");
                if let Some(first) = name.get(0..1) {
                    name = first.to_uppercase() + &name[1..];
                }
                let window = if key.starts_with("five_hour") { " 5h" } else { "" };
                parts.push(format!("{name}{window} {}%", usage_core::effective_pct(b, now).round()));
            }
        }
        let mut tooltip = if store.status.logged_out {
            "Claude usage: not logged in - click to log in".to_string()
        } else if parts.is_empty() {
            "Claude usage: no numbers yet".to_string()
        } else {
            format!("Claude usage: {}", parts.join(" · "))
        };
        if stale && !store.status.logged_out && store.status.last_success_at.is_some() {
            tooltip.push_str(" (out of date)");
        }
        if let Some(v) = state.update_version.lock().unwrap().as_ref() {
            // Put it first, so Windows' 127-character tooltip limit can't cut it off.
            tooltip = format!("Update {v} available - click to install\n{tooltip}");
        }
        let color = match max {
            Some(p) if !stale => tray_icon::color_for(p),
            _ => tray_icon::GREY,
        };
        (max.map(|p| p.round() as u32), color, tooltip, store.status.logged_out)
    };
    if let Some(tray) = app.tray_by_id("main") {
        let _ = tray.set_icon(Some(tray_icon::image(pct, color)));
        // Windows tray tooltips are cut off at 127 characters.
        let _ = tray.set_tooltip(Some(tooltip.chars().take(127).collect::<String>()));
    }
    if let Some(menu) = state.menu.lock().unwrap().as_ref() {
        let account_text = match (logged_out, state.account_email.lock().unwrap().clone()) {
            (false, Some(email)) => format!("Logged in as {email}"),
            (false, None) => "Logged in to claude.ai".to_string(),
            (true, _) => "Not logged in".to_string(),
        };
        let _ = menu.account.set_text(account_text);
        let _ = menu.login.set_text(if logged_out { "Log in to claude.ai…" } else { "Log out" });
        if let Some(v) = state.update_version.lock().unwrap().as_ref() {
            let _ = menu.update.set_text(format!("Install update {v} and restart"));
        }
    };
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Show usage", true, None::<&str>)?;
    let log = MenuItem::with_id(app, "log", "Usage log…", true, None::<&str>)?;
    let pill_on = app.state::<AppState>().settings.lock().unwrap().pill_enabled;
    let pill = CheckMenuItem::with_id(app, "pill", "Floating pill over Claude", true, pill_on, None::<&str>)?;
    let autostart_on = app.autolaunch().is_enabled().unwrap_or(false);
    let autostart_label = if cfg!(target_os = "macos") { "Open at login" } else { "Start with Windows" };
    let autostart = CheckMenuItem::with_id(app, "autostart", autostart_label, true, autostart_on, None::<&str>)?;
    let refresh = MenuItem::with_id(app, "refresh", "Refresh now", true, None::<&str>)?;
    // Information only (greyed out): which claude.ai login this app uses.
    let account = MenuItem::with_id(app, "account", "Not logged in", false, None::<&str>)?;
    let login = MenuItem::with_id(app, "login", "Log out", true, None::<&str>)?;
    let update = MenuItem::with_id(app, "update", "Check for updates", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let sep = || PredefinedMenuItem::separator(app);
    let menu = Menu::with_items(
        app,
        &[&show, &log, &sep()?, &pill, &autostart, &sep()?, &refresh, &account, &login, &update, &sep()?, &quit],
    )?;
    *app.state::<AppState>().menu.lock().unwrap() =
        Some(MenuHandles { account, login, pill, autostart, update });

    TrayIconBuilder::with_id("main")
        .icon(tray_icon::image(None, tray_icon::GREY))
        .tooltip("Claude usage")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, rect, .. } = event {
                let app = tray.app_handle();
                if app.state::<AppState>().store.lock().unwrap().status.logged_out {
                    show_login(app);
                } else {
                    toggle_popup(app, Some(rect));
                }
            }
        })
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => show_popup_near_tray(app, None),
            "log" => show_log(app),
            "pill" => {
                let on = !app.state::<AppState>().settings.lock().unwrap().pill_enabled;
                set_pill(app, on);
            }
            "autostart" => {
                let launcher = app.autolaunch();
                let on = launcher.is_enabled().unwrap_or(false);
                let _ = if on { launcher.disable() } else { launcher.enable() };
                if let Some(m) = app.state::<AppState>().menu.lock().unwrap().as_ref() {
                    let _ = m.autostart.set_checked(launcher.is_enabled().unwrap_or(!on));
                }
            }
            "refresh" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move { poll_once(&app, false).await });
            }
            "login" => {
                if app.state::<AppState>().store.lock().unwrap().status.logged_out {
                    show_login(app);
                } else {
                    log_out(app);
                }
            }
            "update" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move { check_for_update(&app, true).await });
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;
    refresh_tray(app);
    Ok(())
}

fn set_pill(app: &AppHandle, enabled: bool) {
    let state = app.state::<AppState>();
    state.settings.lock().unwrap().pill_enabled = enabled;
    if let Some(m) = state.menu.lock().unwrap().as_ref() {
        let _ = m.pill.set_checked(enabled);
    }
    if !enabled {
        if let Some(w) = app.get_webview_window(PILL_WINDOW) {
            let _ = w.hide();
        }
    }
    after_change(app);
}

async fn check_for_update(app: &AppHandle, user_asked: bool) {
    let state = app.state::<AppState>();
    if user_asked && state.update_version.lock().unwrap().is_some() {
        // The menu item already says "Install update ...": install it.
        if let Err(err) = install_update(app.clone()).await {
            eprintln!("update failed: {err}");
        }
        return;
    }
    let found = match app.updater() {
        Ok(updater) => updater.check().await.ok().flatten().map(|u| u.version),
        Err(_) => None,
    };
    let none_found = found.is_none();
    *state.update_version.lock().unwrap() = found;
    if let Some(m) = state.menu.lock().unwrap().as_ref() {
        if none_found && user_asked {
            let _ = m.update.set_text("Up to date - check again");
        }
    }
    after_change(app);
}

// ---------------------------------------------------------------------------
// Windows
// ---------------------------------------------------------------------------

fn create_claude_window(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let window = WebviewWindowBuilder::new(app, CLAUDE_WINDOW, WebviewUrl::External(CLAUDE_REST_URL.parse().unwrap()))
        .title("Log in to Claude - Claude Usage Tracker")
        .inner_size(500.0, 760.0)
        .center()
        .visible(false)
        .initialization_script(POLLER_JS)
        .build()?;
    let app2 = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            // Closing the login window just puts it away - it has to stay
            // alive (hidden) to read usage.
            api.prevent_close();
            app2.state::<AppState>().login_visible.store(false, Ordering::SeqCst);
            if let Some(w) = app2.get_webview_window(CLAUDE_WINDOW) {
                let _ = w.hide();
            }
        }
    });
    Ok(window)
}

fn show_login(app: &AppHandle) {
    let Some(w) = app.get_webview_window(CLAUDE_WINDOW) else { return };
    if let Ok(url) = CLAUDE_LOGIN_URL.parse() {
        let _ = w.navigate(url);
    }
    app.state::<AppState>().login_visible.store(true, Ordering::SeqCst);
    let _ = w.show();
    let _ = w.unminimize();
    let _ = w.set_focus();
}

fn log_out(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(CLAUDE_WINDOW) {
        let _ = w.clear_all_browsing_data();
    }
    {
        let state = app.state::<AppState>();
        let mut store = state.store.lock().unwrap();
        store.orgs.clear();
        store.usage.clear();
        store.primary_org_id = None;
        store.status = usage_core::Status { logged_out: true, last_error: Some("Logged out".into()), ..Default::default() };
        *state.account_email.lock().unwrap() = None;
        state.front_ms_without_change.store(0, Ordering::SeqCst);
    }
    if let Some(w) = app.get_webview_window(POPUP_WINDOW) {
        let _ = w.hide();
    }
    after_change(app);
    show_login(app);
}

fn popup_window(app: &AppHandle) -> Option<WebviewWindow> {
    if let Some(w) = app.get_webview_window(POPUP_WINDOW) {
        return Some(w);
    }
    let w = WebviewWindowBuilder::new(app, POPUP_WINDOW, WebviewUrl::App("popup.html".into()))
        .title("Claude usage")
        .inner_size(340.0, 420.0)
        .decorations(false)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .visible(false)
        .build()
        .ok()?;
    let app2 = app.clone();
    w.on_window_event(move |event| {
        if let WindowEvent::Focused(false) = event {
            if let Some(w) = app2.get_webview_window(POPUP_WINDOW) {
                let _ = w.hide();
                app2.state::<AppState>().popup_hidden_at.store(now_ms(), Ordering::SeqCst);
            }
        }
    });
    Some(w)
}

fn toggle_popup(app: &AppHandle, tray_rect: Option<tauri::Rect>) {
    let state = app.state::<AppState>();
    // A click on the tray icon while the popup is open first blurs (hides)
    // it - don't immediately reopen it on that same click.
    if now_ms() - state.popup_hidden_at.load(Ordering::SeqCst) < 400 {
        return;
    }
    if let Some(w) = app.get_webview_window(POPUP_WINDOW) {
        if w.is_visible().unwrap_or(false) {
            let _ = w.hide();
            return;
        }
    }
    show_popup_near_tray(app, tray_rect);
}

/// Show the popup above the tray icon (or bottom-right of the screen).
fn show_popup_near_tray(app: &AppHandle, tray_rect: Option<tauri::Rect>) {
    let Some(w) = popup_window(app) else { return };
    let size = w.outer_size().unwrap_or(tauri::PhysicalSize::new(340, 420));
    let anchor = tray_rect.map(|r| {
        let p = r.position.to_physical::<f64>(1.0);
        let s = r.size.to_physical::<f64>(1.0);
        (p.x + s.width / 2.0, p.y)
    });
    let monitor = match anchor {
        Some((x, y)) => app.monitor_from_point(x, y).ok().flatten(),
        None => app.primary_monitor().ok().flatten(),
    };
    if let Some(m) = monitor {
        let area = m.work_area();
        let (ax, ay, aw, ah) = (area.position.x, area.position.y, area.size.width as i32, area.size.height as i32);
        let (w_px, h_px) = (size.width as i32, size.height as i32);
        let (mut x, mut y) = match anchor {
            Some((cx, cy)) => (cx as i32 - w_px / 2, cy as i32 - h_px - 8),
            None => (ax + aw - w_px - 12, ay + ah - h_px - 12),
        };
        // Taskbar at the top/left/right: keep it on screen.
        x = x.clamp(ax + 8, ax + aw - w_px - 8);
        if y < ay {
            y = ay + 8;
        }
        y = y.min(ay + ah - h_px - 8);
        let _ = w.set_position(tauri::PhysicalPosition::new(x, y));
    }
    let _ = w.show();
    let _ = w.set_focus();
    let _ = app.emit_to(POPUP_WINDOW, "state-changed", state_json(app));
}

fn show_log(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LOG_WINDOW) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    let _ = WebviewWindowBuilder::new(app, LOG_WINDOW, WebviewUrl::App("log.html".into()))
        .title("Claude usage log")
        .inner_size(860.0, 620.0)
        .center()
        .build();
}

fn create_pill_window(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    // The Mac pill matches the Chrome extension's on-page pill and also holds
    // the app's commands (there's no menu-bar item on the Mac).
    let page = if cfg!(target_os = "macos") { "pill-mac.html" } else { "pill.html" };
    let w = WebviewWindowBuilder::new(app, PILL_WINDOW, WebviewUrl::App(page.into()))
        .title("Claude usage pill")
        .inner_size(150.0, 30.0)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .focused(false)
        // macOS: the first click on the pill (while Claude is the active app)
        // counts as a click, instead of only bringing this app forward.
        .accept_first_mouse(true)
        .visible(false)
        .build()?;
    claude_desktop::prepare_pill(&w);
    Ok(w)
}

/// Keeps the pill on Claude Desktop's window: shown only while Claude (or
/// the pill itself) is in front, following the window when it moves, and
/// remembering where the user dragged it to (relative to the window's
/// bottom-right corner).
fn start_pill_follower(app: AppHandle) {
    use claude_desktop::Front;
    std::thread::spawn(move || {
        let mut last_claude: Option<claude_desktop::Frame> = None;
        let mut last_set: Option<(f64, f64)> = None;
        let mut offset_dirty_since: Option<std::time::Instant> = None;
        let mut was_own_front = false;
        let mut mouse_was_down = false;
        let mut last_tick = std::time::Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(150));
            let Some(pill) = app.get_webview_window(PILL_WINDOW) else { continue };
            let state = app.state::<AppState>();
            let enabled = state.settings.lock().unwrap().pill_enabled;
            let visible = claude_desktop::pill_visible(&pill);

            let front = claude_desktop::front();
            // Leaving this app (e.g. clicking back into Claude) after using
            // the pill closes its panel. On the Mac, clicking the pill makes
            // this app the active one; on Windows the pill never takes focus,
            // so this doesn't happen there.
            let own_front = matches!(front, Some(Front::Own));
            if (was_own_front && !own_front) || claude_desktop::clicked_outside_pill(&pill, &mut mouse_was_down) {
                let _ = app.emit_to(PILL_WINDOW, "pill-collapse", ());
            }
            was_own_front = own_front;
            app.state::<AppState>()
                .claude_front
                .store(matches!(front, Some(Front::Claude(_)) | Some(Front::Own)), Ordering::SeqCst);
            // Time spent in Claude since usage last moved (see AppState).
            let tick_ms = last_tick.elapsed().as_millis().min(1000) as i64;
            last_tick = std::time::Instant::now();
            if matches!(front, Some(Front::Claude(_))) {
                app.state::<AppState>().front_ms_without_change.fetch_add(tick_ms, Ordering::SeqCst);
            }
            let target = match front {
                Some(Front::Claude(frame)) => Some(frame),
                // The pill (or another window of ours) was clicked: keep showing.
                Some(Front::Own) if visible => last_claude,
                _ => None,
            };
            let Some(c) = target.filter(|_| enabled) else {
                if visible {
                    claude_desktop::hide_pill(&pill);
                }
                last_set = None;
                continue;
            };
            last_claude = Some(c);
            let Some(p) = claude_desktop::pill_frame(&pill) else { continue };
            let (pw, ph) = (p.right - p.left, p.bottom - p.top);

            // Moved by the user (dragged) since we last placed it? Then
            // that's the new spot - remember it relative to Claude's corner.
            if visible && last_set.map_or(false, |(x, y)| (x - p.left).abs() > 2.0 || (y - p.top).abs() > 2.0) {
                state.settings.lock().unwrap().pill_offset = (c.right - p.right, c.bottom - p.bottom);
                offset_dirty_since = Some(std::time::Instant::now());
            }
            let (ox, oy) = state.settings.lock().unwrap().pill_offset;
            // Keep it inside Claude's window.
            let ox = ox.clamp(0.0, (c.right - c.left - pw).max(0.0));
            let oy = oy.clamp(0.0, (c.bottom - c.top - ph).max(0.0));
            let (x, y) = (c.right - ox - pw, c.bottom - oy - ph);
            if !visible || (x - p.left).abs() > 0.5 || (y - p.top).abs() > 0.5 {
                claude_desktop::show_pill_at(&pill, x, y);
            }
            last_set = Some((x, y));

            if offset_dirty_since.map_or(false, |t| t.elapsed() > Duration::from_secs(1)) {
                offset_dirty_since = None;
                state.save();
            }
        }
    });
}

// ---------------------------------------------------------------------------

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // Started again (e.g. from the Start menu) while already running.
            if app.state::<AppState>().store.lock().unwrap().status.logged_out {
                show_login(app);
            } else {
                show_popup_near_tray(app, None);
            }
        }))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--autostart"])))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            cut_fetch_result,
            get_state,
            get_history,
            clear_history,
            refresh_now,
            set_primary,
            set_pill_enabled,
            open_log,
            open_login,
            pill_resize,
            install_update,
            set_primary_auto,
            set_autostart,
            check_updates,
            sign_out,
            quit_app,
            refresh_if_stale
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let data_path = app.path().app_data_dir()?.join("state.json");
            let saved: SavedFile = std::fs::read_to_string(&data_path)
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default();
            app.manage(AppState {
                store: Mutex::new(saved.store),
                settings: Mutex::new(saved.settings),
                data_path,
                poll_lock: tokio::sync::Mutex::new(()),
                pending: Mutex::new(HashMap::new()),
                next_fetch_id: AtomicU64::new(1),
                last_attempt: AtomicI64::new(0),
                last_attempt_failed: AtomicBool::new(false),
                login_visible: AtomicBool::new(false),
                claude_running: AtomicBool::new(false),
                claude_front: AtomicBool::new(false),
                popup_hidden_at: AtomicI64::new(0),
                update_version: Mutex::new(None),
                account_email: Mutex::new(None),
                front_ms_without_change: AtomicI64::new(0),
                menu: Mutex::new(None),
            });

            // Start at login: on by default, set up once on first run.
            {
                let state = app.state::<AppState>();
                let mut settings = state.settings.lock().unwrap();
                if !settings.autostart_configured {
                    let _ = handle.autolaunch().enable();
                    settings.autostart_configured = true;
                } else if cfg!(target_os = "macos") && handle.autolaunch().is_enabled().unwrap_or(false) {
                    // The login item stores the app's location. Re-register
                    // it from wherever the app is now, so moving or renaming
                    // its folder doesn't leave a login item that can't start.
                    let launcher = handle.autolaunch();
                    let _ = launcher.disable();
                    let _ = launcher.enable();
                }
            }

            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            claude_desktop::prevent_app_nap();

            create_claude_window(&handle)?;
            create_pill_window(&handle)?;
            // Windows: tray icon + menu. Mac: no menu-bar item - the pill's
            // panel has everything the menu had.
            #[cfg(not(target_os = "macos"))]
            build_tray(&handle)?;
            start_scheduler(handle.clone());
            start_pill_follower(handle.clone());

            // Look for updates shortly after start, then twice a day.
            let updater_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(30)).await;
                loop {
                    check_for_update(&updater_handle, false).await;
                    tokio::time::sleep(Duration::from_secs(12 * 3600)).await;
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while starting Claude Usage Tracker")
        .run(|_app, event| {
            // A tray app: closing the last visible window must not quit it.
            if let RunEvent::ExitRequested { api, code, .. } = event {
                if code.is_none() {
                    api.prevent_exit();
                }
            }
        });
}
