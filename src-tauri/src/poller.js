// Injected into the app's own (hidden) claude.ai window. The app asks this
// page to read claude.ai's usage endpoints - from inside claude.ai, with the
// login cookies this window already has, exactly like the Chrome extension
// does - and gets the raw response back. Nothing else is read from the page.
(function () {
  if (location.hostname !== 'claude.ai' || window.__cutFetch) return;

  function report(id, status, body) {
    try {
      window.__TAURI_INTERNALS__.invoke('cut_fetch_result', { id: id, status: status, body: body });
    } catch (err) {
      /* app bridge not ready - the app times out and retries */
    }
  }

  window.__cutFetch = async function (id, path) {
    // Only claude.ai's own account/usage endpoints.
    if (typeof path !== 'string' || !/^\/api\/(organizations(\/[0-9a-f-]+\/usage)?|account)$/.test(path)) {
      report(id, 0, 'refused path');
      return;
    }
    try {
      const res = await fetch(path, { credentials: 'include', headers: { Accept: 'application/json' } });
      report(id, res.status, await res.text());
    } catch (err) {
      report(id, 0, 'fetch failed: ' + (err && err.message ? err.message : String(err)));
    }
  };
})();
