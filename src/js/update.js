// Browser-Version: neue Fassungen automatisch übernehmen (Service Worker sw.js aus tools/web-sw.js).
// Sie lädt im Hintergrund und gilt, sobald kein Tab mehr mit einem Notenblatt arbeitet: beim Öffnen,
// solange noch nichts angefasst wurde, und bei „Neue Datei“. Eine offene Korrektur geht nie verloren.

const LOCK = 'wmucon-busy'; // hält jeder Tab, in dem gerade ein Notenblatt offen ist
const sw = navigator.serviceWorker;

let reg = null;
let touched = false;
let release = null; // gibt LOCK wieder frei
let notice = () => {};

/** @param {() => void} onWaiting Hinweis, dass eine neue Fassung bereitliegt */
export async function initUpdates(onWaiting) {
  if (!sw) return; // ohne https gibt es keine Service Worker
  notice = onWaiting;
  for (const type of ['pointerdown', 'keydown', 'dragenter']) window.addEventListener(type, () => (touched = true), { capture: true });
  // beim allerersten Besuch übernimmt der Service Worker die Seite, ohne dass sich etwas ändert
  let hadController = Boolean(sw.controller);
  sw.addEventListener('controllerchange', () => {
    if (hadController && !release) location.reload();
    hadController = true;
  });
  try {
    reg = await sw.register(new URL('../sw.js', import.meta.url), { updateViaCache: 'none' });
  } catch {
    return; // z. B. nicht mitgebaut
  }
  const watch = (w) => w?.addEventListener('statechange', () => w.state === 'installed' && sw.controller && ready());
  watch(reg.installing);
  reg.addEventListener('updatefound', () => watch(reg.installing));
  if (reg.waiting) ready();
  const check = () => document.visibilityState === 'visible' && reg.update().catch(() => {});
  document.addEventListener('visibilitychange', check);
  setInterval(check, 60 * 60 * 1000);
}

function ready() {
  if (touched || release) notice();
  else activate();
}

/** Wartende Fassung übernehmen – nur, wenn in keinem Tab ein Notenblatt offen ist. */
function activate() {
  const go = () => reg?.waiting?.postMessage('skip-waiting');
  if (!reg?.waiting) return;
  if (!navigator.locks) return go();
  navigator.locks.request(LOCK, { ifAvailable: true }, (lock) => {
    if (lock) go();
  });
}

/** Ansicht gewechselt: Solange ein Notenblatt offen ist, aktualisiert sich kein Tab. */
export function viewChanged(view) {
  if (view === 'start') {
    release?.();
    release = null;
  } else if (!release) {
    const done = new Promise((free) => (release = free));
    navigator.locks?.request(LOCK, { mode: 'shared' }, () => done);
  }
}

/** „Neue Datei“: guter Moment für eine bereitliegende Fassung. */
export function newFile() {
  touched = false;
  setTimeout(activate, 100); // erst muss LOCK frei sein
}
