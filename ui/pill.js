// The pill over Claude Desktop. Click: show/hide the details panel above it.
// Drag: move it (the app remembers where, relative to Claude's window).
const pillEl = document.getElementById('pill');
const pillText = document.getElementById('pill-text');
const dotEl = document.getElementById('dot');
const panelEl = document.getElementById('panel');
const tabsEl = document.getElementById('tabs');
const barsEl = document.getElementById('bars');
const freshnessEl = document.getElementById('freshness');
const rootEl = document.getElementById('root');

let state = null;
let viewOrgId = null;
let open = false;

// Size the window to exactly what's showing.
function fitWindow() {
  requestAnimationFrame(() => {
    const r = rootEl.getBoundingClientRect();
    invoke('pill_resize', { width: Math.ceil(r.width), height: Math.ceil(r.height) });
  });
}

function render() {
  if (!state) return;
  const { orgs, usage, status } = state;
  const stale = staleLabel(status);
  const entry = state.primaryOrgId ? usage[state.primaryOrgId] : null;

  // Pill: this account's 5-hour and weekly numbers.
  const five = entry && !entry.error && entry.five_hour ? Math.round(effectivePct(entry.five_hour)) : null;
  const week = entry && !entry.error && entry.seven_day ? Math.round(effectivePct(entry.seven_day)) : null;
  if (status.loggedOut) {
    pillText.textContent = 'Usage · log in';
    dotEl.style.background = '#706e6b';
  } else if (five === null && week === null) {
    pillText.textContent = 'Usage —';
    dotEl.style.background = '#706e6b';
  } else {
    const parts = [];
    if (five !== null) parts.push(`5h ${five}%`);
    if (week !== null) parts.push(`Wk ${week}%`);
    pillText.textContent = parts.join(' · ');
    dotEl.style.background = stale ? '#706e6b' : colorFor(Math.max(...[five, week].filter((p) => p !== null)));
  }
  // An update is waiting: a small arrow on the pill, and a link in the panel.
  if (state.updateVersion) pillText.textContent += ' ↑';
  pillEl.title = state.updateVersion
    ? `Update ${state.updateVersion} available - click, then "Install update"`
    : 'Claude usage - click for details, drag to move';
  document.getElementById('update-row').hidden = !state.updateVersion;
  document.getElementById('install-update').textContent = state.updateVersion ? `Install update ${state.updateVersion} and restart` : '';

  // Panel
  if (!viewOrgId || !orgs.some((o) => o.uuid === viewOrgId)) viewOrgId = state.primaryOrgId || (orgs[0] && orgs[0].uuid);
  tabsEl.innerHTML = '';
  if (orgs.length > 1) {
    orgs.forEach((org) => {
      const tab = document.createElement('button');
      tab.type = 'button';
      tab.className = `tab${org.uuid === viewOrgId ? ' active' : ''}`;
      tab.textContent = org.name;
      tab.addEventListener('click', () => {
        viewOrgId = org.uuid;
        render();
      });
      tabsEl.append(tab);
    });
  }
  barsEl.innerHTML = '';
  const viewEntry = viewOrgId ? usage[viewOrgId] : null;
  if (status.loggedOut) {
    const p = document.createElement('div');
    p.append(document.createTextNode('Not logged in to claude.ai. '));
    const link = document.createElement('button');
    link.type = 'button';
    link.className = 'link';
    link.textContent = 'Log in';
    link.addEventListener('click', () => invoke('open_login'));
    p.append(link);
    barsEl.append(p);
  } else if (viewEntry && viewEntry.error) {
    barsEl.textContent = `Could not load: ${viewEntry.error}`;
  } else {
    usageRows(viewEntry).forEach(({ label, block }) => barsEl.append(barRow(label, block)));
  }
  freshnessEl.textContent = stale
    ? stale.charAt(0).toUpperCase() + stale.slice(1)
    : status.lastSuccessAt
      ? `Updated ${agoLabel(status.lastSuccessAt)}`
      : 'Unofficial claude.ai usage';
  freshnessEl.className = stale ? 'stale' : '';
  fitWindow();
}

// Click vs drag: a press that moves more than a few pixels starts a window
// drag instead of toggling the panel.
let press = null;
pillEl.addEventListener('mousedown', (e) => {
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
  open = !open;
  panelEl.hidden = !open;
  render();
});

document.getElementById('open-log').addEventListener('click', () => invoke('open_log'));
document.getElementById('install-update').addEventListener('click', (e) => {
  e.target.textContent = 'Installing - the app will restart…';
  invoke('install_update').catch((err) => {
    e.target.textContent = `Update failed: ${err}`;
  });
});
document.getElementById('hide-pill').addEventListener('click', () => {
  open = false;
  panelEl.hidden = true;
  invoke('set_pill_enabled', { enabled: false });
});

// A click anywhere outside the pill closes its panel.
listen('pill-collapse', () => {
  if (!open) return;
  open = false;
  panelEl.hidden = true;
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
  if (open) render();
}, 5000);
