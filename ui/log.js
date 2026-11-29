const accountSelect = document.getElementById('account');
const headEl = document.getElementById('head');
const bodyEl = document.getElementById('body');
const emptyEl = document.getElementById('empty');

function fmtCell(pct, delta) {
  if (typeof pct !== 'number') return '—';
  const big = delta !== null && Math.abs(delta) >= 3;
  const d = delta === null ? '' : ` (${delta > 0 ? '+' : ''}${delta.toFixed(1)})`;
  return `<span${big ? ' class="big"' : ''}>${Math.round(pct)}%${d}</span>`;
}

const diff = (a, b) => (typeof a === 'number' && typeof b === 'number' ? a - b : null);

async function load() {
  const { orgs, history } = await invoke('get_history');

  const prev = accountSelect.value;
  accountSelect.innerHTML = '<option value="">All accounts</option>';
  orgs.forEach((org) => {
    const opt = document.createElement('option');
    opt.value = org.uuid;
    opt.textContent = org.name;
    accountSelect.append(opt);
  });
  accountSelect.hidden = orgs.length < 2;
  if (orgs.some((o) => o.uuid === prev)) accountSelect.value = prev;

  const selected = accountSelect.value;
  const rows = selected ? history.filter((h) => h.orgId === selected) : history;
  const modelKeys = [...new Set(rows.flatMap((r) => Object.keys(r.modelPcts || {})))].sort(compareModelKeys);
  const showAccount = orgs.length > 1 || new Set(rows.map((r) => r.orgId)).size > 1;
  const headers = ['Time', ...(showAccount ? ['Account'] : []), '5 hour', 'Weekly', ...modelKeys.map(modelLabel)];
  headEl.innerHTML = headers.map((h) => `<th>${escapeHtml(h)}</th>`).join('');

  emptyEl.hidden = rows.length > 0;
  // Changes are per account, against that account's previous row.
  const lastByOrg = {};
  const out = rows.map((s) => {
    const p = lastByOrg[s.orgId];
    lastByOrg[s.orgId] = s;
    const pm = (p && p.modelPcts) || {};
    const m = s.modelPcts || {};
    const name = (orgs.find((o) => o.uuid === s.orgId) || {}).name || s.orgName || '';
    return `<tr>
      <td>${new Date(s.ts).toLocaleString([], { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' })}</td>
      ${showAccount ? `<td>${escapeHtml(name)}</td>` : ''}
      <td>${fmtCell(s.fiveHourPct, p ? diff(s.fiveHourPct, p.fiveHourPct) : null)}</td>
      <td>${fmtCell(s.sevenDayPct, p ? diff(s.sevenDayPct, p.sevenDayPct) : null)}</td>
      ${modelKeys.map((k) => `<td>${fmtCell(m[k], p ? diff(m[k], pm[k]) : null)}</td>`).join('')}
    </tr>`;
  });
  bodyEl.innerHTML = out.reverse().join('');
}

accountSelect.addEventListener('change', load);
document.getElementById('refresh').addEventListener('click', async (e) => {
  e.target.disabled = true;
  await invoke('refresh_now');
  await load();
  e.target.disabled = false;
});
document.getElementById('clear').addEventListener('click', async () => {
  if (!confirm('Delete every row in the usage log? Current usage numbers are kept.')) return;
  await invoke('clear_history');
  await load();
});
listen('state-changed', load);
load();
