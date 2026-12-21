// Dünne Schicht über das Backend:
// - in der App: Tauri-Befehle (Rust)
// - im Browser mit WebAssembly (Ordner pkg/ vorhanden): dieselbe Erkennung im Web Worker (web.js)
// - sonst: Demo mit Beispieldaten (mock.js)

const T = window.__TAURI__;
export const isTauri = Boolean(T?.core?.invoke);

async function probeWasm() {
  if (isTauri) return false;
  const url = new URL('../pkg/omr_web_bg.wasm', import.meta.url);
  try {
    const r = await fetch(url, { method: 'HEAD' });
    if (r.ok) return true;
  } catch {
    // manche Server lassen HEAD nicht zu → unten normal anfragen
  }
  try {
    // nur nachsehen, ob die Datei kommt; den Rest nicht herunterladen
    const r = await fetch(url);
    r.body?.cancel().catch(() => {});
    return r.ok;
  } catch {
    return false;
  }
}
/** Browser-Version mit echter Erkennung (WebAssembly) */
export const isWeb = await probeWasm();
if (isWeb) document.documentElement.classList.add('is-web');

let mock = null;
async function getMock() {
  mock ??= await import(isWeb ? './web.js' : './mock.js');
  return mock;
}

async function call(cmd, args = {}) {
  if (isTauri) return T.core.invoke(cmd, args);
  return (await getMock()).invoke(cmd, args);
}

export const api = {
  engineStatus: () => call('engine_status'),
  loadSettings: () => call('load_settings'),
  saveSettings: (settings) => call('save_settings', { settings }),
  analyze: (path) => call('analyze', { path }),
  startupFile: () => (isTauri ? call('startup_file') : Promise.resolve(null)),
  cancel: () => call('cancel_analysis'),
  recheckRegion: (jobId, page, region, hint) => call('recheck_region', { jobId, page, region, hint }),
  /** Letzte Korrektur zurücknehmen (`redo` = false) bzw. wiederholen; `null`, wenn nichts da ist. */
  undoRedo: (jobId, redo) => call('undo_redo', { jobId, redo }),
  /** Wahrscheinlichste Zeichen im Rechteck: [[Klasse, Wahrscheinlichkeit], …] */
  classifyRegion: (jobId, page, region) => call('classify_region', { jobId, page, region }),
  /** Noten im Rechteck: [{ x, y, value, dot, prob, il }, …] */
  regionNotes: (jobId, page, region) => call('region_notes', { jobId, page, region }),
  /** Mehrere Korrekturen auf einmal: items = [[region, hint], …] (ein Schritt zum Zurücknehmen) */
  recheckRegions: (jobId, page, items) => call('recheck_regions', { jobId, page, items }),
  exportMusicxml: (jobId, dest) => call('export_musicxml', { jobId, dest }),
  /** Versionsnummer der App; im Browser aus sw-files.json (`null`, wenn nicht mitgebaut) */
  appVersion: async () => {
    if (isTauri) return T.app.getVersion().catch(() => null);
    if (!isWeb) return null;
    return fetch(new URL('../sw-files.json', import.meta.url)).then((r) => r.json()).then((l) => l.version ?? null).catch(() => null);
  },
  /** Versionshinweise (appdata/messages.json): [{ version, date, changes }] */
  changelog: async () => {
    const raw = isTauri
      ? await call('changelog')
      : await fetch(new URL('../appdata/messages.json', import.meta.url)).then((r) => {
          if (!r.ok) throw new Error(String(r.status));
          return r.text();
        });
    return JSON.parse(raw).changelog ?? [];
  },
  /** Aktuelles MusicXML als Text (Ergebnis-Ansicht) */
  musicxmlText: (jobId) => call('musicxml_text', { jobId }),
  modelStatus: () => call('model_status'),
  systemLanguage: () => call('system_language'),
  openInMusescore: (jobId) => call('open_in_musescore', { jobId }),
  openJobFolder: (jobId) => call('open_job_folder', { jobId }),
};

/** Fortschritts-Events des Backends abonnieren. */
export async function onProgress(handler) {
  if (isTauri) return T.event.listen('job-progress', (e) => handler(e.payload));
  return (await getMock()).onProgress(handler);
}

/** Dateien, die aufs Fenster gezogen werden (native Pfade). */
export async function onFileDrop({ over, leave, drop }) {
  if (isWeb) return (await getMock()).onFileDrop({ over, leave, drop });
  if (!isTauri) return () => {};
  const win = T.webviewWindow?.getCurrentWebviewWindow?.() ?? T.window?.getCurrentWindow?.();
  if (!win?.onDragDropEvent) return () => {};
  return win.onDragDropEvent((e) => {
    const p = e.payload;
    if (p.type === 'over' || p.type === 'enter') over?.();
    else if (p.type === 'leave') leave?.();
    else if (p.type === 'drop') drop?.(p.paths ?? []);
  });
}

/** Lokale Datei als URL für <image>/<img>. */
export function fileUrl(path) {
  if (!path) return null;
  if (isTauri) return T.core.convertFileSrc(path);
  return path; // Demo: bereits eine data:-URL
}

/** Nativer Datei-öffnen-Dialog. */
export async function pickFile({ title, filters, directory = false } = {}) {
  if (!isTauri) return (await getMock()).pickFile({ title, filters });
  const options = { title, multiple: false, directory, filters };
  const res = T.dialog?.open
    ? await T.dialog.open(options)
    : await T.core.invoke('plugin:dialog|open', { options });
  return Array.isArray(res) ? res[0] : res;
}

/** Nativer Speichern-Dialog. */
export async function pickSavePath({ title, defaultPath, filters } = {}) {
  if (isWeb) return defaultPath; // Browser: wird als Download gespeichert
  if (!isTauri) return null;
  const options = { title, defaultPath, filters };
  return T.dialog?.save
    ? T.dialog.save(options)
    : T.core.invoke('plugin:dialog|save', { options });
}
