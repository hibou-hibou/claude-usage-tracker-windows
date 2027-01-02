# Claude Usage Tracker for Windows and Mac

A small app that shows how much of your Claude usage you've used — the 5-hour limit, the weekly
limit, and per-model limits like Fable — without opening Settings › Usage.

- **Tray icon** (Windows, next to the clock) showing your usage % in green / orange / red. Hover
  for the details, click for the full view. (The Mac version has no menu-bar item: everything is
  in the floating pill.)
- **Floating pill** on the Claude desktop app, only while Claude is the window in front. Click it
  for details, drag it anywhere on Claude's window (it remembers the spot).
- **Usage log** with a row each time your usage changes.

It counts all your Claude usage — desktop app, claude.ai in a browser, and the phone app — because
the limits belong to your account, not to a device.

This is an unofficial tool: it reads the same usage numbers claude.ai's own Settings page shows.

---

## Install on Windows

1. Go to the **[latest release](https://github.com/hibou-hibou/claude-usage-tracker-windows/releases/latest)**
   and download the file ending in **`_x64-setup.exe`**.
2. If Chrome says the file *"isn't commonly downloaded"*, click **Keep** (or the `⋯` / arrow next
   to the download, then **Keep**).
3. Run it. Windows will probably show a blue **"Windows protected your PC"** box — that's because
   the app isn't from a big, registered publisher, not because anything is wrong. Click
   **More info**, then **Run anyway**. You only see this once.
4. The installer finishes by itself (no admin password needed) and starts the app.

## Install on a Mac

1. Go to the **[latest release](https://github.com/hibou-hibou/claude-usage-tracker-windows/releases/latest)**
   and download the file ending in **`.dmg`** (one file for both Apple-silicon and Intel Macs).
2. Open it and drag **Claude Usage Tracker** onto the **Applications** folder.
3. Open it from Applications. The first time, macOS says it *"cannot verify"* the app is free of
   malware (or that it "can't be opened") — that's because it isn't from a registered Apple
   developer, not because anything is wrong. Click **Done** (not "Move to Trash"), then:
   **System Settings › Privacy & Security**, scroll down to the line about Claude Usage Tracker,
   click **Open Anyway** and confirm with your password. You only do this once; updates install
   without it.
4. There's no Dock icon or menu-bar item: the app lives in the **pill** that appears on the Claude
   desktop app while it's in front. Click the pill for the details and everything else (usage log,
   refresh, open at login, updates, log out, quit). Opening the app again from Applications while
   it's running shows a usage window.

## First start: log in to Claude

A window with claude.ai's normal login page opens. Log in exactly as you would on claude.ai — with
your email (claude.ai emails you a code) or the way you usually do. When the login is done, the
window closes by itself and your usage appears.

- The app **never sees your password**: it's claude.ai's own login page, and claude.ai keeps you
  logged in inside the app the same way a browser does.
- If a **"Continue with Google"** login refuses to work in this window, use the email option on
  the same page instead.

## Make the tray icon always visible (Windows)

Windows 11 hides new tray icons behind the little **`^`** arrow next to the clock. To keep the
usage icon visible: click **`^`** and **drag the icon** down onto the taskbar. (Or: Settings ›
Personalization › Taskbar › Other system tray icons › turn **Claude Usage Tracker** on.)

## Everyday use

- **Hover** the tray icon / menu-bar item: a one-line summary. **Click** it: bars, reset times,
  Fable usage.
- **Right-click** it (on a Mac also Control-click) for the menu: usage log, floating pill on/off,
  start with Windows / open at login, refresh, log out, updates, quit.
- The app starts automatically when you log in (turn that off in the same menu if you prefer).
- More than one Claude account (e.g. personal and a team workspace)? On the Mac the pill shows the
  account you're using (the one whose usage last went up); pick an account in its panel and
  **"always show …"** to fix it instead. On Windows: click an account's name in the click-view,
  then **"Show this account on the tray icon and pill"**.
- It checks every minute while Claude is running, every 5 minutes otherwise.
- A grey icon means the numbers are out of date or you're logged out — click it.

## Updates

The app checks for new versions by itself. When one is out, the click-view shows
**"Version x is available — Install and restart"** (and the right-click menu has an
**Install update** item). One click and it updates itself.

## Uninstall

- Windows: Settings › Apps › Installed apps › **Claude Usage Tracker** › Uninstall.
- Mac: **Quit** it from its menu, then drag it from Applications to the Bin.

## Privacy

Everything stays on your computer. The app only talks to **claude.ai** (to read your usage) and to
**GitHub** (to check for updates). There is no server of its own, no analytics, nothing sent
anywhere else. Your usage log is stored in `%APPDATA%\io.github.hibou-hibou.claude-usage-tracker`
(Windows) or `~/Library/Application Support/io.github.hibou-hibou.claude-usage-tracker` (Mac).

---

## For developers

Built with [Tauri 2](https://tauri.app) (Rust + the system browser engine: WebView2 on Windows,
WebKit on macOS).

| Path | What |
|---|---|
| `usage-core/` | Parses claude.ai's usage responses and keeps the usage log. No UI, unit-tested (`cargo test -p usage-core`), including against a real response (`tests/paid_account.json`). |
| `src-tauri/src/lib.rs` | The app: tray, polling schedule, login window, popup/log/pill windows, updater. |
| `src-tauri/src/poller.js` | Injected into the app's hidden claude.ai window; fetches the usage endpoints with that window's login and hands the raw responses to the app. |
| `src-tauri/src/claude_desktop.rs` | Is Claude Desktop running / in front, where its window is, and showing the pill over it without taking focus — Windows (`claude.exe`, Win32) and macOS ("Claude", window-server list + AppKit). |
| `src-tauri/src/tray_icon.rs` | Draws the tray icon with the percentage. |
| `ui/` | The popup, pill and usage-log pages (plain HTML/CSS/JS). |

**How usage is read.** The app keeps one hidden window of its own on claude.ai (resting on the
small `/api/organizations` JSON page). `poller.js` runs `fetch()` there — same origin, with that
window's own login cookies — exactly like the Chrome extension
[claude-usage-tracker](https://github.com/hibou-hibou/claude-usage-tracker) does. Per-model limits
come from the `limits` list in the usage response (entries with a `scope.model`, e.g. Fable). The
claude.ai page may only call one app command (`cut_fetch_result`, see `src-tauri/capabilities/`).

**Build locally (on Windows or a Mac):** install Rust and Node, then `npm ci` and `npx tauri build`
(`npx tauri dev` for a debug run). The Mac app is ad-hoc signed only (no Apple Developer ID), hence
the one-time "Open Anyway" step on first install.

**Releases — Windows and Mac have separate versions and update feeds**, so a change to one never
shows an update to users of the other:

| | Version lives in | Released by | Tag | Installed copies update from |
|---|---|---|---|---|
| Windows | `src-tauri/tauri.conf.json` (keep `src-tauri/Cargo.toml` and `package.json` equal to it) | `Release Windows` workflow | `vX.Y.Z` (the repo's "latest" release) | `releases/latest/download/latest.json` |
| Mac | `src-tauri/tauri.macos.conf.json` | `Release Mac` workflow | `mac-vX.Y.Z` (marked pre-release) | `releases/download/mac-updates/latest.json` |

To release: bump that platform's version, add a changelog entry below (prefixed **Windows** or
**Mac**), and push to `main` — the version change triggers that platform's workflow (they can also
be run by hand from the Actions tab). Both need two repository secrets: `TAURI_SIGNING_PRIVATE_KEY` and
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (the updater signing key; its public half is in
`tauri.conf.json`). Losing that key means installed copies can't auto-update to newer builds.

## Changelog

### Mac — not yet released
- No change in behaviour: app commands that touch windows now run asynchronously (needed on
  Windows to avoid a freeze; harmless on the Mac).
- In the panel's More section, the version is shown as plain text before the link:
  "v0.2.7 · check for updates".

### Mac 0.2.7
- **Compact panel:** the bottom is two lines - "Updated 10s ago · Refresh" and "Usage log ·
  More" - with Open at login, Check for updates (and the version), your login, Log out and Quit
  under **More**. An available update replaces "Refresh" with "Install update …"; problems and
  notes still show above. How often it checks is in the tooltip on "Updated …".
- The "Pill shows the account you're using" line is gone; account links appear only when there's
  something to do (pin the account you're viewing, or go back to following the one in use).
- (The "Updated … ago" helper moved into code shared with Windows.)

### Mac 0.2.6
- The pill's panel shows **which claude.ai login the app uses** ("Logged in as …"), right before
  Log out.
- If Claude has been in front for 30 minutes and none of the app's accounts' usage has moved, the
  panel asks whether **Claude Desktop is logged into a different account**, with a link to log out
  and switch. (The app can't see Claude Desktop's login itself; usage is reported in whole
  percents, hence the generous 30 minutes.)

### Mac 0.2.5
- **"Open at login" keeps working after you move or rename the app's folder.** The login item
  remembered the app's old location, so after a move it silently failed at the next login. The app
  now re-registers it from its current location every time it starts.

### Mac 0.2.4
- **Usage updates more often and on time:** every 30 seconds while Claude is the app in front
  (every minute while it's running in the background, every 5 minutes otherwise), and right away
  when you open the pill's panel. macOS "App Nap" had been slowing the app's timer down while it
  had no visible window, so "every minute" could stretch to several minutes; it's now exempt (idle
  sleep still works).
- The panel says **when the numbers were last updated** ("Updated 25s ago") - the Chrome extension
  (1.9.3) shows the same, so it's easy to see which one is more recent.
- **The pill stays on Claude's main window** when Claude opens a dialog (e.g. the "Add folders"
  file picker) instead of jumping to the dialog's corner.

### Mac 0.2.2
- **One click opens the pill's panel** (before, the first click only switched to the app and a
  second click opened it).
- **Clicking back into Claude (or any other app) closes the panel.**
- A small **↑** on the pill when an update is waiting; open the panel to install it.

### Mac 0.2.1
- **No menu-bar item any more:** everything it had (usage log, refresh, open at login, check for /
  install updates, log in / out, quit) is now in the pill's panel.
- **The pill looks exactly like the Chrome extension's** on-page pill (same layout, font, sizes and
  colours), with the account's initial when you have more than one.
- **It shows the account you're using**, instead of always the first one (which made it show
  "Usage —" when that account had no numbers): the account whose usage last went up, else one that
  has numbers. Pick an account in the panel and "always show …" to fix it.
- **Opening the panel no longer jumps:** it grows upward from the pill in one step instead of first
  opening downward.
- The panel now always says what's wrong when there are no numbers (not logged in, or the reason
  usage can't be read), with a Log in link.

### Mac 0.2.0
- **First Mac version** (Apple silicon and Intel): your usage % in the menu bar next to a coloured
  dot, the click-view, the usage log, and the floating pill over the Claude desktop app while it's
  in front (also over full-screen Claude, without taking focus from it). A menu-bar app with no
  Dock icon; opens at login and updates itself from its own Mac update feed.

### Windows 0.2.3
- **Fix: the pill's "Usage log" link froze the app** (a blank log window that wouldn't close, and
  no update checks until the app was ended in Task Manager). Commands that open or change windows
  no longer run in a way that can deadlock on Windows.

### Windows 0.2.2
- **Opening the pill's panel no longer jumps:** it grows upward from the pill in one step instead
  of first opening downward.
- **Updates are easier to notice:** a small **↑** on the pill and an "Install update … and restart"
  link in its panel, and "Update … available" at the top of the tray icon's hover text.

### Windows 0.2.1
- **The pill really stays on Claude's main window now**, including when a Save dialog or file
  picker is open: it attaches to Claude's largest window instead of relying on which window owns
  the dialog (0.2.0's fix missed dialogs that aren't owned by the main window).
- **Clicking anywhere outside the pill closes its panel**, including clicks inside Claude.
- (Removed an unused internal dependency.)

### Windows 0.2.0
- **The pill stays on Claude's main window** when Claude opens a dialog (e.g. the "Add folders"
  file picker) instead of jumping to the dialog's corner.
- The click-view and the pill's panel say **when the numbers were last updated** ("Updated 25s
  ago").
- The tray menu shows **which claude.ai login the app uses** ("Logged in as …"), right above
  Log out.
- Under the hood: the code was reorganised to share it with the new Mac version; nothing else
  changes on Windows.

### Windows 0.1.0
- First version: tray icon with usage %, click-view with 5-hour / weekly / per-model (Fable)
  bars and reset times, floating pill over Claude Desktop (only while it's in front; draggable),
  usage log, log in through claude.ai's own login page, start with Windows, automatic updates.
