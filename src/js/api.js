// Dünne Schicht über Tauri. Ohne Tauri (normaler Browser) läuft eine Demo mit Beispieldaten.

const T = window.__TAURI__;
export const isTauri = Boolean(T?.core?.invoke);

let mock = null;
async function getMock() {
  mock ??= await import('./mock.js');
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
  exportMusicxml: (jobId, dest) => call('export_musicxml', { jobId, dest }),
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
  if (!isTauri) return (await getMock()).pickFile();
  const options = { title, multiple: false, directory, filters };
  const res = T.dialog?.open
    ? await T.dialog.open(options)
    : await T.core.invoke('plugin:dialog|open', { options });
  return Array.isArray(res) ? res[0] : res;
}

/** Nativer Speichern-Dialog. */
export async function pickSavePath({ title, defaultPath, filters } = {}) {
  if (!isTauri) return null;
  const options = { title, defaultPath, filters };
  return T.dialog?.save
    ? T.dialog.save(options)
    : T.core.invoke('plugin:dialog|save', { options });
}
