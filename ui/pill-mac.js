// The Mac pill over Claude Desktop - same look and behaviour as the Chrome
// extension's on-page pill - plus the app's commands in its panel (the Mac
// version has no menu-bar item). Click: open/close the panel. Drag: move it
// (the app remembers where, relative to Claude's window).
const PILL_COLORS = ['#3fb950', '#f5a623', '#e5484d']; // as in the extension
const GREY = '#706e6b';
const MISMATCH_MINUTES = 30; // of Claude in front with no usage change
const $ = (sel) => document.querySelector(sel);
const rootEl = $('#root');
const panel = $('.panel');
const pill = $('.pill');
const dot = $('.dot');
const pillAccount = $('.pill-account');
const pillText = $('.pill-text');

let state = null;
let viewOrgId = null;
let note = ''; // short-lived message (e.g. update check result)
let showMore = false; // the panel's "More" section is open

const pillColor = (pct) => (pct >= 90 ? PILL_COLORS[2] : pct >= 60 ? PILL_COLORS[1] : PILL_COLORS[0]);

// Like the extension's pill: always shows minutes ("resets in 9h 0m").
function pillResetLabel(resetAt) {
  if (!resetAt) return '';
  const ms = new Date(resetAt).getTime() - Date.now();
  if (!Number.isFinite(ms)) return '';
  if (ms <= 0) return 'has reset - waiting for a new reading';
  const mins = Math.round(ms / 60000);
  if (mins < 60) return `resets in ${mins}m`;
  const hours = Math.floor(mins / 60);
  if (hours < 24) return `resets in ${hours}h ${mins % 60}m`;
  return `resets in ${Math.floor(hours / 24)}d ${hours % 24}h`;
}

function barRow(label, block) {
  const row = document.createElement('div');
  row.className = 'usage-bar-row';
  const labelEl = document.createElement('span');
  labelEl.className = 'usage-bar-label';
  labelEl.textContent = label;
  row.append(labelEl);
  if (!block) {
    const none = document.createElement('span');
    none.className = 'usage-bar-unavailable';
    none.textContent = '—';
    row.append(none);
    return row;
  }
  const pct = Math.max(0, Math.min(100, effectivePct(block)));
  const track = document.createElement('div');
  track.className = 'usage-bar-track';
  const fill = document.createElement('div');
  fill.className = 'usage-bar-fill';
  fill.style.width = `${pct}%`;
  fill.style.background = pillColor(pct);
  track.append(fill);
  const pctEl = document.createElement('span');
  pctEl.className = 'usage-bar-pct';
  pctEl.textContent = `${Math.round(pct)}%`;
  const reset = document.createElement('span');
  reset.className = 'usage-bar-reset';
  reset.textContent = pillResetLabel(block.resetAt);
  row.append(track, pctEl, reset);
  return row;
}

function link(text, onClick) {
  const a = document.createElement('a');
  a.textContent = text;
  a.addEventListener('click', onClick);
  return a;
}

// Size the window to exactly what's showing (plus room for the shadow); the
// app keeps its bottom-right corner in place, so the panel grows upward.
function fitWindow() {
  requestAnimationFrame(() => {
    const r = rootEl.getBoundingClientRect();
    invoke('pill_resize', { width: Math.ceil(r.width) + 12, height: Math.ceil(r.height) + 12 });
  });
}

function render() {
  if (!state) return;
  const { orgs, usage, status } = state;
  const stale = staleLabel(status);
  const primary = state.primaryOrgId;
  const entry = primary ? usage[primary] : null;
  const neverRead = !status.lastSuccessAt;

  // ---- Pill
  const primaryOrg = orgs.length > 1 && orgs.find((o) => o.uuid === primary);
  pillAccount.textContent = primaryOrg ? primaryOrg.name.charAt(0).toUpperCase() : '';
  const ok = entry && !entry.error;
  const five = ok && entry.five_hour ? Math.round(effectivePct(entry.five_hour)) : null;
  const week = ok && entry.seven_day ? Math.round(effectivePct(entry.seven_day)) : null;
  let tip = '';
  if (status.loggedOut) {
    pillText.textContent = 'Usage · log in';
    dot.style.background = GREY;
    tip = 'Not logged in to claude.ai - click, then Log in';
  } else if (five === null && week === null) {
    pillText.textContent = 'Usage —';
    dot.style.background = GREY;
    tip = (entry && entry.error) || (neverRead && status.lastError) || 'No usage numbers for this account yet';
  } else {
    const parts = [];
    if (five !== null) parts.push(`5h ${five}%`);
    if (week !== null) parts.push(`Wk ${week}%`);
    pillText.textContent = parts.join(' · ');
    dot.style.background = stale ? GREY : pillColor(Math.max(...[five, week].filter((p) => p !== null)));
    const nextReset = [entry.five_hour, entry.seven_day]
      .filter((b) => b && b.resetAt && !hasReset(b))
      .map((b) => b.resetAt)
      .sort((a, b) => new Date(a) - new Date(b))[0];
    tip = [nextReset ? pillResetLabel(nextReset) : '', stale].filter(Boolean).join(' · ');
  }
  if (state.updateVersion) {
    pillText.textContent += ' ↑';
    tip = [tip, `Update ${state.updateVersion} available - open to install`].filter(Boolean).join(' · ');
  }
  pill.title = [primaryOrg ? primaryOrg.name : '', tip].filter(Boolean).join(' - ');

  // ---- Panel: account tabs
  if (!viewOrgId || !orgs.some((o) => o.uuid === viewOrgId)) viewOrgId = primary || (orgs[0] && orgs[0].uuid);
  const tabs = $('.panel-tabs');
  tabs.replaceChildren();
  if (orgs.length > 1) {
    orgs.forEach((org) => {
      const tab = document.createElement('button');
      tab.type = 'button';
      tab.className = `usage-tab${org.uuid === viewOrgId ? ' active' : ''}`;
      tab.textContent = org.name;
      tab.addEventListener('click', () => {
        viewOrgId = org.uuid;
        render();
      });
      tabs.append(tab);
    });
  }
  // Only when there's something to do: pin the account you're looking at,
  // or go back to following the account in use.
  const accountNote = $('.account-note');
  accountNote.replaceChildren();
  if (orgs.length > 1) {
    const nameOf = (id) => (orgs.find((o) => o.uuid === id) || {}).name || '';
    if (!state.primaryAuto) {
      accountNote.append(`Pill always shows ${nameOf(primary)} · `, link('follow the account I use', () => invoke('set_primary_auto')));
    }
    if (viewOrgId !== primary) {
      if (accountNote.childNodes.length) accountNote.append(' · ');
      accountNote.append(link(`always show ${nameOf(viewOrgId)}`, () => invoke('set_primary', { orgId: viewOrgId })));
    }
  }

  // ---- Panel: bars
  const bars = $('.bars');
  const viewEntry = viewOrgId ? usage[viewOrgId] : null;
  if (status.loggedOut || (neverRead && !viewEntry)) {
    bars.replaceChildren();
  } else if (viewEntry && viewEntry.error) {
    const p = document.createElement('div');
    p.className = 'footnote problem';
    p.textContent = `Could not load: ${viewEntry.error}`;
    bars.replaceChildren(p);
  } else {
    bars.replaceChildren(...usageRows(viewEntry).map(({ label, block }) => barRow(label, block)));
  }

  // ---- Panel: problems and notes (only when there's something to say)
  const statusEl = $('.status');
  statusEl.className = 'status';
  statusEl.replaceChildren();
  if (note) {
    statusEl.textContent = note;
  } else if (status.loggedOut) {
    statusEl.classList.add('problem');
    statusEl.append('Not logged in to claude.ai. ', link('Log in', () => invoke('open_login')));
  } else if (neverRead) {
    statusEl.classList.add('problem');
    statusEl.textContent = status.lastError ? `Can't read usage yet: ${status.lastError}` : 'Checking claude.ai…';
  } else if (state.frontMinutesWithoutChange >= MISMATCH_MINUTES && orgs.length) {
    // Claude has been in use for a while but no account here has moved:
    // maybe Claude Desktop is logged into a different claude.ai login.
    statusEl.classList.add('stale');
    const who = state.accountEmail ? ` than ${state.accountEmail}` : '';
    statusEl.append(
      `Usage hasn't changed in ${state.frontMinutesWithoutChange} min of using Claude. Is Claude Desktop logged into a different account${who}? `,
      link('Log out to switch', () => invoke('sign_out'))
    );
  } else if (stale && status.lastError) {
    statusEl.classList.add('stale');
    statusEl.textContent = status.lastError;
  }

  const set = (act, text, fn) => {
    const a = document.querySelector(`[data-act="${act}"]`);
    a.textContent = text;
    a.onclick = fn;
  };

  // ---- Line 1: freshness, then Refresh (or the update, when there is one)
  const fresh = $('.fresh');
  fresh.textContent = status.lastSuccessAt ? (stale ? `Updated ${stale.replace(/^updated /, '')}` : `Updated ${agoLabel(status.lastSuccessAt)}`) : 'Not updated yet';
  fresh.className = stale ? 'fresh stale' : 'fresh';
  fresh.title = 'Checked every 30 seconds while Claude is in front, every minute while it runs in the background, every 5 minutes otherwise';
  if (state.updateVersion) {
    set('refresh', `Install update ${state.updateVersion}`, () => {
      note = 'Installing the update - the app will restart…';
      render();
      invoke('install_update').catch((err) => {
        note = `Update failed: ${err}`;
        render();
      });
    });
  } else {
    set('refresh', 'Refresh', async () => {
      note = 'Refreshing…';
      render();
      state = await invoke('refresh_now');
      note = '';
      render();
    });
  }

  // ---- Line 2: usage log, More / Less
  set('log', 'Usage log', () => invoke('open_log'));
  set('more', showMore ? 'Less ▴' : 'More ▾', () => {
    showMore = !showMore;
    render();
  });
  $('.more').hidden = !showMore;

  // ---- More: login, updates, account, quit
  set('autostart', `Open at login: ${state.autostart ? 'on' : 'off'}`, () => invoke('set_autostart', { enabled: !state.autostart }));
  $('.version').textContent = `(v${state.version})`;
  set('update', 'Check for updates', async () => {
    note = 'Checking for updates…';
    render();
    note = await invoke('check_updates');
    render();
    setTimeout(() => {
      note = '';
      render();
    }, 8000);
  });
  $('.login-as').textContent = !status.loggedOut && state.accountEmail ? `${state.accountEmail} · ` : '';
  set('login', status.loggedOut ? 'Log in' : 'Log out', () => invoke(status.loggedOut ? 'open_login' : 'sign_out'));
  set('quit', 'Quit', () => invoke('quit_app'));

  fitWindow();
}

// Click vs drag: a press that moves more than a few pixels drags the window.
let press = null;
pill.addEventListener('mousedown', (e) => {
  if (e.button !== 0) return;
  press = { x: e.screenX, y: e.screenY };
});
window.addEventListener('mousemove', (e) => {
  if (!press) return;
  if (Math.abs(e.screenX - press.x) + Math.abs(e.screenY - press.y) > 4) {
    press = null;
    window.__TAURI__.window.getCurrentWindow().startDragging();
  }
});
window.addEventListener('mouseup', () => {
  if (!press) return;
  press = null;
  const open = !panel.classList.contains('open');
  if (open && state) viewOrgId = state.primaryOrgId || viewOrgId; // open on the pill's account
  panel.classList.toggle('open', open);
  render();
  if (open) invoke('refresh_if_stale'); // fresh numbers when you look
});

// Clicking back into Claude (or another app) closes the panel.
listen('pill-collapse', () => {
  if (!panel.classList.contains('open')) return;
  panel.classList.remove('open');
  render();
});

listen('state-changed', (s) => {
  state = s;
  render();
});
invoke('get_state').then((s) => {
  state = s;
  render();
});
keepFresh(render);
// Keep "Updated Xs ago" ticking while the panel is open.
setInterval(() => {
  if (panel.classList.contains('open')) render();
}, 5000);
