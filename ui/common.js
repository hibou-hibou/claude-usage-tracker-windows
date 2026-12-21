// Helpers shared by the popup, the pill and the usage log (same rules as the
// Chrome extension's popup/widget, so both show identical labels/colours).

const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args);
const listen = (event, fn) => window.__TAURI__.event.listen(event, (e) => fn(e.payload));

const STALE_AFTER_MS = 10 * 60 * 1000;
const MODEL_FIELD_RE = /^(five_hour|seven_day)_([a-z0-9_]+)$/;
const MODEL_ORDER = ['fable', 'opus', 'sonnet', 'haiku'];

function escapeHtml(str) {
  return String(str).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
}

function colorFor(pct) {
  if (pct >= 90) return '#d92d20';
  if (pct >= 60) return '#f79009';
  return '#12b76a';
}

// A reading whose reset time has passed is out of date: the window rolled
// over since it was fetched, so the real number is (close to) 0.
function hasReset(block) {
  if (!block || !block.resetAt) return false;
  const t = new Date(block.resetAt).getTime();
  return Number.isFinite(t) && t <= Date.now();
}

function effectivePct(block) {
  return hasReset(block) ? 0 : block.pct;
}

function resetLabel(resetAt) {
  if (!resetAt) return '';
  const ms = new Date(resetAt).getTime() - Date.now();
  if (!Number.isFinite(ms)) return '';
  if (ms <= 0) return 'has reset - waiting for a new reading';
  const mins = Math.round(ms / 60000);
  if (mins < 60) return `resets in ${mins}m`;
  const hours = Math.floor(mins / 60);
  if (hours < 24) return `resets in ${hours}h${mins % 60 ? ` ${mins % 60}m` : ''}`;
  const days = Math.floor(hours / 24);
  return `resets in ${days}d ${hours % 24}h`;
}

// "updated 12m ago", or '' while numbers are fresh.
function staleLabel(status) {
  const ts = status && status.lastSuccessAt;
  if (!ts) return '';
  const ms = Date.now() - ts;
  if (ms < STALE_AFTER_MS) return '';
  const mins = Math.round(ms / 60000);
  if (mins < 60) return `updated ${mins}m ago`;
  const hours = Math.round(mins / 60);
  return hours < 48 ? `updated ${hours}h ago` : `updated ${Math.round(hours / 24)}d ago`;
}

// "just now" / "25s ago" / "3m ago" for the last successful check.
function agoLabel(ts) {
  const secs = Math.max(0, Math.round((Date.now() - ts) / 1000));
  if (secs < 5) return 'just now';
  if (secs < 60) return `${secs}s ago`;
  return `${Math.round(secs / 60)}m ago`;
}

// "seven_day_fable" -> "Weekly (Fable)".
function modelLabel(key) {
  const m = key.match(MODEL_FIELD_RE);
  if (!m) return key;
  const name = m[2].replace(/_/g, ' ').replace(/\b\w/g, (c) => c.toUpperCase());
  return `${m[1] === 'five_hour' ? '5 hour' : 'Weekly'} (${name})`;
}

function compareModelKeys(a, b) {
  const key = (k) => {
    const m = k.match(MODEL_FIELD_RE);
    const model = m ? m[2] : k;
    const rank = MODEL_ORDER.indexOf(model);
    return [rank === -1 ? MODEL_ORDER.length : rank, model, m && m[1] === 'five_hour' ? 0 : 1];
  };
  const ka = key(a);
  const kb = key(b);
  for (let i = 0; i < ka.length; i++) {
    if (ka[i] < kb[i]) return -1;
    if (ka[i] > kb[i]) return 1;
  }
  return 0;
}

// [{ label, block }] for an account: 5 hour, weekly, then per-model limits.
function usageRows(entry) {
  const rows = [
    { label: '5 hour', block: entry ? entry.five_hour : null },
    { label: 'Weekly', block: entry ? entry.seven_day : null }
  ];
  const models = (entry && entry.models) || {};
  Object.keys(models).sort(compareModelKeys).forEach((key) => rows.push({ label: modelLabel(key), block: models[key] }));
  return rows;
}

// One bar row: label, bar, percentage, and the reset countdown under it.
function barRow(label, block) {
  const row = document.createElement('div');
  row.className = 'bar-row';
  const labelEl = document.createElement('span');
  labelEl.className = 'bar-label';
  labelEl.textContent = label;
  row.append(labelEl);
  if (!block) {
    const none = document.createElement('span');
    none.className = 'bar-none';
    none.textContent = '—';
    row.append(none);
    return row;
  }
  const pct = Math.max(0, Math.min(100, effectivePct(block)));
  const track = document.createElement('div');
  track.className = 'bar-track';
  const fill = document.createElement('div');
  fill.className = 'bar-fill';
  fill.style.width = `${pct}%`;
  fill.style.background = colorFor(pct);
  track.append(fill);
  const pctEl = document.createElement('span');
  pctEl.className = 'bar-pct';
  pctEl.textContent = `${Math.round(pct)}%`;
  const reset = document.createElement('span');
  reset.className = 'bar-reset';
  reset.textContent = resetLabel(block.resetAt);
  row.append(track, pctEl, reset);
  return row;
}

// Re-render once a minute so countdowns and "updated Xm ago" stay current.
function keepFresh(render) {
  setInterval(render, 60 * 1000);
}
