# Claude Usage Tracker for Windows

A small Windows app that shows how much of your Claude usage you've used — the 5-hour limit, the
weekly limit, and per-model limits like Fable — without opening Settings › Usage.

- **Tray icon** (next to the clock) showing your usage % in green / orange / red. Hover for the
  details, click for the full view.
- **Floating pill** on the Claude desktop app, only while Claude is the window in front. Click it
  for details, drag it anywhere on Claude's window (it remembers the spot).
- **Usage log** with a row each time your usage changes.

It counts all your Claude usage — desktop app, claude.ai in a browser, and the phone app — because
the limits belong to your account, not to a device.

This is an unofficial tool: it reads the same usage numbers claude.ai's own Settings page shows.

---

## Install

1. Go to the **[latest release](https://github.com/hibou-hibou/claude-usage-tracker-windows/releases/latest)**
   and download the file ending in **`_x64-setup.exe`**.
2. If Chrome says the file *"isn't commonly downloaded"*, click **Keep** (or the `⋯` / arrow next
   to the download, then **Keep**).
3. Run it. Windows will probably show a blue **"Windows protected your PC"** box — that's because
   the app isn't from a big, registered publisher, not because anything is wrong. Click
   **More info**, then **Run anyway**. You only see this once.
4. The installer finishes by itself (no admin password needed) and starts the app.

### First start: log in to Claude

A window with claude.ai's normal login page opens. Log in exactly as you would on claude.ai — with
your email (claude.ai emails you a code) or the way you usually do. When the login is done, the
window closes by itself and your usage appears.

- The app **never sees your password**: it's claude.ai's own login page, and claude.ai keeps you
  logged in inside the app the same way a browser does.
- If a **"Continue with Google"** login refuses to work in this window, use the email option on
  the same page instead.

### Make the tray icon always visible

Windows 11 hides new tray icons behind the little **`^`** arrow next to the clock. To keep the
usage icon visible: click **`^`** and **drag the icon** down onto the taskbar. (Or: Settings ›
Personalization › Taskbar › Other system tray icons › turn **Claude Usage Tracker** on.)

### Everyday use

- **Hover** the tray icon: a one-line summary. **Click** it: bars, reset times, Fable usage.
- **Right-click** the tray icon for the menu: usage log, floating pill on/off, start with Windows,
  refresh, log out, updates, quit.
- The app starts with Windows (turn that off in the right-click menu if you prefer).
- It checks every minute while Claude is running, every 5 minutes otherwise.
- A grey icon means the numbers are out of date or you're logged out — click it.

### Updates

The app checks for new versions by itself. When one is out, the click-view shows
**"Version x is available — Install and restart"** (and the right-click menu has an
**Install update** item). One click and it updates itself.

### Uninstall

Settings › Apps › Installed apps › **Claude Usage Tracker** › Uninstall.

### Privacy

Everything stays on your computer. The app only talks to **claude.ai** (to read your usage) and to
**GitHub** (to check for updates). There is no server of its own, no analytics, nothing sent
anywhere else. Your usage log is stored in `%APPDATA%\io.github.hibou-hibou.claude-usage-tracker`.

---

## For developers

Built with [Tauri 2](https://tauri.app) (Rust + the WebView2 browser engine built into Windows).

| Path | What |
|---|---|
| `usage-core/` | Parses claude.ai's usage responses and keeps the usage log. No UI, unit-tested (`cargo test -p usage-core`), including against a real response (`tests/paid_account.json`). |
| `src-tauri/src/lib.rs` | The app: tray, polling schedule, login window, popup/log/pill windows, updater. |
| `src-tauri/src/poller.js` | Injected into the app's hidden claude.ai window; fetches the usage endpoints with that window's login and hands the raw responses to the app. |
| `src-tauri/src/claude_desktop.rs` | Windows-only: is Claude Desktop (`claude.exe`) running / in front, and where its window is — for the pill. |
| `src-tauri/src/tray_icon.rs` | Draws the tray icon with the percentage. |
| `ui/` | The popup, pill and usage-log pages (plain HTML/CSS/JS). |

**How usage is read.** The app keeps one hidden window of its own on claude.ai (resting on the
small `/api/organizations` JSON page). `poller.js` runs `fetch()` there — same origin, with that
window's own login cookies — exactly like the Chrome extension
[claude-usage-tracker](https://github.com/hibou-hibou/claude-usage-tracker) does. Per-model limits
come from the `limits` list in the usage response (entries with a `scope.model`, e.g. Fable). The
claude.ai page may only call one app command (`cut_fetch_result`, see `src-tauri/capabilities/`).

**Build locally (on Windows):** install Rust and Node, then `npm ci` and `npx tauri build`
(`npx tauri dev` for a debug run).

**Release:** bump the version in `src-tauri/tauri.conf.json` (and, to keep them in sync,
`src-tauri/Cargo.toml` and `package.json`), add a changelog entry below, and push to `main`. A
version change in `tauri.conf.json` triggers the `Release` workflow, which builds the installer,
creates the `vX.Y.Z` tag and GitHub Release, and uploads the signed `latest.json` that installed
copies update from (it can also be run by hand from the Actions tab). It
needs two repository secrets: `TAURI_SIGNING_PRIVATE_KEY` and
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (the updater signing key; its public half is in
`tauri.conf.json`). Losing that key means installed copies can't auto-update to newer builds.

## Changelog

### 0.1.0
- First version: tray icon with usage %, click-view with 5-hour / weekly / per-model (Fable)
  bars and reset times, floating pill over Claude Desktop (only while it's in front; draggable),
  usage log, log in through claude.ai's own login page, start with Windows, automatic updates.
