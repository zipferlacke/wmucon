// Benachrichtigungen über das Banner aus wuefl-libs; Ersatz, falls die Bibliothek fehlt.

let showBanner = null;
try {
  ({ showBanner } = await import('../libs/wuefl-libs/banner/banner.js'));
} catch {
  showBanner = null;
}

function fallback(content, type, duration) {
  let host = document.querySelector('.fallback-toasts');
  if (!host) {
    host = document.createElement('div');
    host.className = 'fallback-toasts';
    document.body.append(host);
  }
  const el = document.createElement('div');
  el.className = type;
  el.textContent = content;
  host.prepend(el);
  setTimeout(() => el.remove(), duration);
}

/** @param {'info'|'success'|'warning'|'error'} type */
export function notify(content, type = 'info', duration = 5000) {
  // banner.js akzeptiert HTML → Text vorher maskieren
  const safe = String(content).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
  if (showBanner) showBanner(safe, type, duration);
  else fallback(content, type, duration);
}
