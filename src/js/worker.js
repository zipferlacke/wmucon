// Web Worker für die Browser-Version: hier läuft die Erkennung (WebAssembly), damit die
// Oberfläche flüssig bleibt. Nachrichten: { id, method, args } → { id, result | error },
// zwischendurch { progress } für die Fortschrittsanzeige.

import init, { Session } from '../pkg/omr_web.js';
import { AiPool, compileForAi } from './ai-pool.js';

const ready = init();
let session = null;
let models = null; // { det, latin, cyrillic, dict } – einmal geladen, für jede Datei wiederverwendet
let aiModel = null; // KI-Notenerkennung (Bytes)
let aiPool = null; // Hilfs-Worker für die KI, nur während einer Erkennung offen

const MODELS = new URL('../models/', import.meta.url);

const say = (stage, message, percent, log) => self.postMessage({ progress: { stage, message, percent, log } });
// von der Erkennung (WebAssembly) aufgerufen: Schritt einer Seite und dessen fertiger Anteil
self.wmuconStep = (page, step, frac) => self.postMessage({ progress: { stage: 'analyze', page, step, frac } });

async function fetchBytes(name) {
  const r = await fetch(new URL(name, MODELS));
  if (!r.ok) throw new Error(`${name}: ${r.status}`);
  return new Uint8Array(await r.arrayBuffer());
}

async function exists(name) {
  try {
    const r = await fetch(new URL(name, MODELS), { method: 'HEAD' });
    return r.ok;
  } catch {
    return false;
  }
}

async function loadModels(cyrillic, t) {
  if (models && (!cyrillic || models.cyrillic)) return models;
  say('models', t.models, null);
  const [det, latin] = await Promise.all([fetchBytes('PP-OCRv6_det_small.onnx'), fetchBytes('PP-OCRv6_rec_small.onnx')]);
  let cyr = null;
  let dict = null;
  if (cyrillic) {
    try {
      [cyr, dict] = await Promise.all([
        fetchBytes('eslav_PP-OCRv5_rec_mobile.onnx'),
        fetch(new URL('ppocrv5_eslav_dict.txt', MODELS)).then((r) => (r.ok ? r.text() : null)),
      ]);
    } catch {
      cyr = null;
    }
  }
  models = { det, latin, cyrillic: cyr, dict };
  return models;
}

/** KI-Worker beenden, damit ihr Speicher frei wird. */
function closeAiPool() {
  aiPool?.close();
  aiPool = null;
}

/** KI-Worker bereitstellen; `null`, wenn der Browser das nicht kann (dann rechnet dieser Worker allein). */
async function getAiPool() {
  if (aiPool) return aiPool;
  try {
    aiPool = await AiPool.create(await compileForAi(), aiModel);
  } catch (e) {
    console.warn('KI läuft auf einem Kern:', e);
    aiPool = null;
  }
  return aiPool;
}

/** Eine Seite erkennen, die KI auf alle Kerne verteilt. */
async function analyzePage(i, pool) {
  if (!pool) return session.analyzeWithSteps(i);
  const n = session.prepare(i);
  // saubere Digitalseiten brauchen keine KI-Karte (n = 0): den Schritt dann gar nicht melden,
  // sonst lernt die Restzeit eine viel zu kurze Dauer dafür
  if (n) self.wmuconStep(i, 'ai', 0);
  let done = 0;
  await pool.run(
    n,
    (w) => session.aiInput(w),
    (w, prob) => {
      session.aiOutput(w, prob);
      self.wmuconStep(i, 'ai', ++done / n);
    },
  );
  return session.finish();
}

const handlers = {
  async analyze({ bytes, name, ocr, ai, cyrillic, textLang, uiLang, browserLang, t }) {
    say('load', t.load, 0);
    session?.free();
    session = new Session(new Uint8Array(bytes), name);
    session.setUiLanguage(uiLang, browserLang);
    session.setTextLanguage(textLang);
    if (ocr) {
      try {
        const m = await loadModels(cyrillic && (textLang === 'auto' || textLang === 'uk'), t);
        session.loadOcr(m.det.slice(), m.latin.slice(), m.cyrillic?.slice(), m.dict ?? undefined);
      } catch (e) {
        say('models', `${t.noModels} (${e.message ?? e})`, null, `${t.noModels}: ${e.message ?? e}`);
      }
    }
    let pool = null;
    if (ai) {
      try {
        if (!aiModel) {
          say('models', t.ai, null);
          aiModel = await fetchBytes('oemer_seg_net.onnx');
        }
        pool = await getAiPool();
        if (pool) session.useAiPool(true);
        else session.loadAi(aiModel.slice());
      } catch (e) {
        say('models', `${e.message ?? e}`, null, `KI: ${e.message ?? e}`);
      }
    }
    const n = session.pageCount();
    // Plan für die Fortschrittsanzeige, dann je Seite die Schritte melden
    self.postMessage({ progress: { stage: 'plan', steps: session.steps(), pages: n } });
    try {
      for (let i = 0; i < n; i++) {
        say('analyze', t.page.replace('{}', i + 1).replace('{}', n), 0.05 + (0.9 * i) / n);
        const log = await analyzePage(i, pool);
        say('analyze', t.page.replace('{}', i + 1).replace('{}', n), 0.05 + (0.9 * (i + 1)) / n, log);
      }
    } finally {
      closeAiPool();
    }
    const result = JSON.parse(session.result());
    result.pageImages = [];
    for (let i = 0; i < n; i++) result.pageImages.push(session.pagePng(i) ?? null);
    say('done', t.done, 1);
    return result;
  },
  recheck({ page, region, hint }) {
    return JSON.parse(session.recheck(page, region.x, region.y, region.w, region.h, hint));
  },
  classifyRegion({ page, region }) {
    return JSON.parse(session.classifyRegion(page, region.x, region.y, region.w, region.h));
  },
  undoRedo({ redo }) {
    return JSON.parse(session.undoRedo(redo));
  },
  musicxml({ verses } = {}) {
    return session?.musicxml(verses ?? 'auto') ?? null;
  },
  async modelStatus() {
    const [latin, cyr, ai] = await Promise.all([
      exists('PP-OCRv6_rec_small.onnx'),
      exists('eslav_PP-OCRv5_rec_mobile.onnx'),
      exists('oemer_seg_net.onnx'),
    ]);
    return { latinReady: latin, cyrillicReady: cyr, aiReady: ai, dir: MODELS.href };
  },
};

self.onmessage = async (e) => {
  const { id, method, args } = e.data;
  try {
    await ready;
    const result = await handlers[method](args ?? {});
    self.postMessage({ id, result });
  } catch (err) {
    self.postMessage({ id, error: String(err?.message ?? err) });
  }
};
