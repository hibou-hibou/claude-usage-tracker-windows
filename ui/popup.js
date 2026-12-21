const tabsEl = document.getElementById('tabs');
const barsEl = document.getElementById('bars');
const bannerEl = document.getElementById('banner');
const freshnessEl = document.getElementById('freshness');
const refreshBtn = document.getElementById('refresh');

let state = null;
let viewOrgId = null;

function setBanner(text, linkText, onClick) {
  bannerEl.innerHTML = '';
  if (!text) {
    bannerEl.hidden = true;
    return;
  }
  bannerEl.hidden = false;
  bannerEl.append(document.createTextNode(text));
  if (linkText) {
    const link = document.createElement('button');
    link.type = 'button';
    link.className = 'link';
    link.textContent = linkText;
    link.addEventListener('click', onClick);
    bannerEl.append(document.createTextNode(' '), link);
  }
}

function render() {
  if (!state) return;
  const { orgs, usage, status } = state;
  document.getElementById('version').textContent = `v${state.version}`;

  if (status.loggedOut) {
    setBanner('Not logged in to claude.ai.', 'Log in', () => invoke('open_login'));
  } else if (state.updateVersion) {
    setBanner(`Version ${state.updateVersion} is available.`, 'Install and restart', () => {
      setBanner('Installing the update…');
      invoke('install_update').catch((err) => setBanner(`Update failed: ${err}`));
    });
  } else {
    setBanner('');
  }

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
  const entry = viewOrgId ? usage[viewOrgId] : null;
  if (!entry && !status.loggedOut && !status.lastSuccessAt) {
    const p = document.createElement('p');
    p.className = 'muted';
    p.textContent = status.lastError ? `Checking claude.ai… (${status.lastError})` : 'Checking claude.ai…';
    barsEl.append(p);
  } else if (entry && entry.error) {
    const p = document.createElement('p');
    p.className = 'warn';
    p.textContent = `Could not load usage: ${entry.error}`;
    barsEl.append(p);
  } else {
    usageRows(entry).forEach(({ label, block }) => barsEl.append(barRow(label, block)));
  }
  if (orgs.length > 1 && viewOrgId && viewOrgId !== state.primaryOrgId) {
    const setPrimary = document.createElement('button');
    setPrimary.type = 'button';
    setPrimary.className = 'link';
    setPrimary.textContent = 'Show this account on the tray icon and pill';
    setPrimary.addEventListener('click', () => invoke('set_primary', { orgId: viewOrgId }));
    barsEl.append(setPrimary);
  }

  const stale = staleLabel(status);
  if (stale && !status.loggedOut) {
    freshnessEl.textContent = `Numbers may be out of date: ${stale}${status.lastError ? ` (${status.lastError})` : ''}`;
    freshnessEl.className = 'warn';
  } else if (status.loggedOut) {
    freshnessEl.textContent = '';
  } else {
    const rate = state.claudeRunning ? 'every minute while Claude is running' : 'every 5 minutes';
    freshnessEl.textContent = status.lastSuccessAt ? `Updated ${agoLabel(status.lastSuccessAt)} · ${rate}` : `Refreshed ${rate}`;
    freshnessEl.className = 'muted';
  }
}

refreshBtn.addEventListener('click', async () => {
  refreshBtn.disabled = true;
  try {
    state = await invoke('refresh_now');
    render();
  } finally {
    refreshBtn.disabled = false;
  }
});
document.getElementById('open-log').addEventListener('click', () => invoke('open_log'));
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') window.__TAURI__.window.getCurrentWindow().hide();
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
// Keep "Updated Xs ago" ticking while the window is showing.
setInterval(() => {
  if (state && document.visibilityState === 'visible') render();
}, 5000);
