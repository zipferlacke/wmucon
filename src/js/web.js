// Browser-Version: dieselben Befehle wie das Tauri-Backend, nur dass die Erkennung als
// WebAssembly im Web Worker läuft (js/worker.js). Einstellungen liegen im localStorage.

import { getLang, t } from './i18n.js';

const KEY = 'wmucon.settings';
const DEFAULTS = { musescorePath: null, ocr: true, cyrillic: true, language: 'auto', textLanguage: 'auto', verseLayout: 'auto' };

let worker = null;
let seq = 0;
const pending = new Map();
let progressHandler = () => {};
let imageUrls = [];
let inputName = 'noten';

function getWorker() {
  if (worker) return worker;
  worker = new Worker(new URL('./worker.js', import.meta.url), { type: 'module' });
  worker.onmessage = (e) => {
    const m = e.data;
    if (m.progress) return progressHandler(m.progress);
    const p = pending.get(m.id);
    if (!p) return;
    pending.delete(m.id);
    if (m.error) p.reject(new Error(m.error));
    else p.resolve(m.result);
  };
  worker.onerror = (e) => {
    for (const p of pending.values()) p.reject(new Error(e.message || 'Worker-Fehler'));
    pending.clear();
  };
  return worker;
}

function call(method, args = {}, transfer = []) {
  const id = ++seq;
  return new Promise((resolve, reject) => {
    pending.set(id, { resolve, reject });
    getWorker().postMessage({ id, method, args }, transfer);
  });
}

function loadSettings() {
  try {
    return { ...DEFAULTS, ...JSON.parse(localStorage.getItem(KEY) ?? '{}') };
  } catch {
    return { ...DEFAULTS };
  }
}

function saveSettings(s) {
  try {
    localStorage.setItem(KEY, JSON.stringify(s));
  } catch {
    // privater Modus o. ä.: Einstellungen gelten nur bis zum Neuladen
  }
}

function download(blob, name) {
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = name;
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(a.href), 10000);
}

async function musicxmlBlob() {
  const xml = await call('musicxml', { verses: loadSettings().verseLayout ?? 'auto' });
  if (!xml) throw new Error(t('web.noMusic'));
  return new Blob([xml], { type: 'application/vnd.recordare.musicxml+xml' });
}

export function onProgress(h) {
  progressHandler = h;
  return () => {};
}

/** Datei wählen: liefert ein File-Objekt (statt eines Pfads). */
export function pickFile({ filters } = {}) {
  return new Promise((resolve) => {
    const input = document.createElement('input');
    input.type = 'file';
    const exts = (filters ?? []).flatMap((f) => f.extensions ?? []);
    if (exts.length) input.accept = exts.map((e) => `.${e}`).join(',');
    input.addEventListener('change', () => resolve(input.files?.[0] ?? null));
    input.addEventListener('cancel', () => resolve(null));
    input.click();
  });
}

/** Dateien, die aufs Fenster gezogen werden. */
export function onFileDrop({ over, leave, drop }) {
  let depth = 0;
  window.addEventListener('dragenter', (e) => {
    e.preventDefault();
    if (depth++ === 0) over?.();
  });
  window.addEventListener('dragover', (e) => e.preventDefault());
  window.addEventListener('dragleave', () => {
    if (--depth <= 0) {
      depth = 0;
      leave?.();
    }
  });
  window.addEventListener('drop', (e) => {
    e.preventDefault();
    depth = 0;
    drop?.([...(e.dataTransfer?.files ?? [])]);
  });
  return () => {};
}

export async function invoke(cmd, args = {}) {
  switch (cmd) {
    case 'engine_status':
      return { musescore: null };
    case 'load_settings':
      return loadSettings();
    case 'save_settings':
      saveSettings(args.settings);
      return { musescore: null };
    case 'system_language':
      return navigator.language;
    case 'model_status':
      return call('modelStatus');
    case 'analyze': {
      const file = args.path;
      if (!(file instanceof Blob)) throw new Error(t('web.pickFile'));
      inputName = file.name ?? 'noten';
      const s = loadSettings();
      const bytes = await file.arrayBuffer();
      const texts = {
        load: t('web.load'),
        models: t('web.models'),
        noModels: t('web.noModels'),
        page: t('web.page'),
        done: t('web.done'),
      };
      const result = await call(
        'analyze',
        {
          bytes,
          name: inputName,
          ocr: s.ocr !== false,
          cyrillic: s.cyrillic !== false,
          textLang: s.textLanguage ?? 'auto',
          uiLang: getLang(),
          browserLang: navigator.language,
          t: texts,
        },
        [bytes],
      );
      imageUrls.forEach((u) => URL.revokeObjectURL(u));
      imageUrls = result.pageImages.map((png) => (png ? URL.createObjectURL(new Blob([png], { type: 'image/png' })) : null));
      result.pageImages = imageUrls;
      return result;
    }
    case 'recheck_region':
      return call('recheck', { page: args.page, region: args.region, hint: args.hint });
    case 'classify_region':
      return call('classifyRegion', { page: args.page, region: args.region });
    case 'region_notes':
      return call('regionNotes', { page: args.page, region: args.region });
    case 'recheck_regions':
      return call('recheckMany', { page: args.page, items: args.items });
    case 'undo_redo':
      return call('undoRedo', { redo: args.redo });
    case 'cancel_analysis':
      // Erkennung abbrechen = Worker beenden; der nächste Auftrag startet einen neuen
      worker?.terminate();
      worker = null;
      for (const p of pending.values()) p.reject(new Error(t('web.cancelled')));
      pending.clear();
      return null;
    case 'musicxml_text':
      return call('musicxml', { verses: loadSettings().verseLayout ?? 'auto' });
    case 'export_musicxml': {
      const name = args.dest ?? `${inputName.replace(/\.[^.]+$/, '')}.musicxml`;
      download(await musicxmlBlob(), name);
      return name;
    }
    case 'open_in_musescore': {
      // Im Browser kann kein Programm gestartet werden: Datei herunterladen, in MuseScore öffnen
      const name = `${inputName.replace(/\.[^.]+$/, '')}.musicxml`;
      download(await musicxmlBlob(), name);
      return name;
    }
    case 'open_job_folder':
      throw new Error(t('web.noFolder'));
    case 'startup_file':
      return null;
    default:
      throw new Error(`Unbekannter Befehl ${cmd}`);
  }
}
