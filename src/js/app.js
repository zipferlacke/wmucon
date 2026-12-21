// WMucon – Oberfläche: Startseite → Fortschritt → Viewer.

import { ProgressTracker } from './progress.js';
import { api, fileUrl, isTauri, isWeb, onFileDrop, onProgress, pickFile, pickSavePath } from './api.js';
import { Legend } from './legend.js';
import { categoryLabel, kindLabel, roleLabel, shapeLabel } from './labels.js';
import { notify } from './notify.js';
import { initUpdates, newFile, viewChanged } from './update.js';
import { locale, setLang, t } from './i18n.js';
import { checkText, confidence, escapeXml, Viewer } from './viewer.js';
import { valueGlyph, valueName } from './score.js';

const $ = (sel) => document.querySelector(sel);
const inputFilters = () => [
  { name: t('filter.scores'), extensions: ['pdf', 'png', 'jpg', 'jpeg', 'tif', 'tiff', 'bmp', 'gif', 'webp'] },
];

const state = {
  settings: null,
  engines: null,
  result: null,
  pageIndex: 0,
};

const setView = (v) => {
  document.body.dataset.view = v;
  viewChanged(v);
};
const pct = (v) => (v == null ? '–' : `${Math.round(v * 100)} %`);

// ====================================================================== Viewer-Teile
const viewer = new Viewer($('#canvas'), $('#tooltip'), {
  onSelect: showDetails,
  onZoom: (z) => {
    $('#zoom-label').textContent = `${Math.round(z * 100)} %`;
    syncView(viewer, resultView);
  },
  onRegion: showRegionMenu,
  onCheck: (i, at) => openCheck(i, at),
  onNote: (i, at, p) => showNoteMenu(i, at, p),
  onArc: (i, at) => showArcMenu(i, at),
});
// Ergebnisansicht: lagegleich neu gezeichnet, scrollt und zoomt mit dem Original
const resultView = new Viewer($('#canvas-result'), $('#tooltip'), {
  mode: 'result',
  onZoom: () => syncView(resultView, viewer),
  onCheck: (i, at) => openCheck(i, at),
  onNote: (i, at, p) => showNoteMenu(i, at, p),
  onArc: (i, at) => showArcMenu(i, at),
});
const resultOn = () => !$('#canvas-result').hidden;
// Ansicht, über der die Maus zuletzt war (Zoom-Knöpfe und Tasten zoomen dort zur Mausposition)
let paneUnderMouse = viewer;
$('#canvas').addEventListener('pointerenter', () => (paneUnderMouse = viewer));
$('#canvas-result').addEventListener('pointerenter', () => (paneUnderMouse = resultView));
const lastPane = () => (paneUnderMouse === resultView && resultOn() ? resultView : viewer);

/** Zoom und Scrollposition von `src` auf `dst` übertragen (beide Seiten gleich groß). */
/**
 * Gleichlauf Original ↔ Ergebnis. Der Satz verteilt die Takte anders als das Original; deshalb
 * wird über die Takte abgebildet: was in der Mitte der einen Ansicht steht (Takt und Stelle darin),
 * kommt in die Mitte der anderen. Ohne Zuordnung (eigene Zeichnung) laufen beide 1:1.
 */
let syncLock = null;
function syncView(src, dst) {
  if (!resultOn() || !src.svg || !dst.svg) return;
  // die Gegenrichtung des eben selbst ausgelösten Scrollens nicht zurückspiegeln
  if (syncLock === src) return;
  syncLock = dst;
  requestAnimationFrame(() => requestAnimationFrame(() => (syncLock = null)));
  if (Math.abs(dst.zoom - src.zoom) > 1e-6) dst.setZoom(src.zoom);
  const pairs = resultView.pairs;
  if (!pairs?.length) {
    if (Math.abs(dst.canvas.scrollLeft - src.canvas.scrollLeft) > 1) dst.canvas.scrollLeft = src.canvas.scrollLeft;
    if (Math.abs(dst.canvas.scrollTop - src.canvas.scrollTop) > 1) dst.canvas.scrollTop = src.canvas.scrollTop;
    return;
  }
  const [from, to] = src === resultView ? ['r', 'o'] : ['o', 'r'];
  const sc = src.canvas.getBoundingClientRect();
  const p = new DOMPoint(sc.left + sc.width / 2, sc.top + sc.height / 2).matrixTransform(src.svg.getScreenCTM().inverse());
  const q = mapPoint(pairs, p, from, to);
  const at = new DOMPoint(q.x, q.y).matrixTransform(dst.svg.getScreenCTM());
  const dc = dst.canvas.getBoundingClientRect();
  const dx = at.x - (dc.left + dc.width / 2);
  const dy = at.y - (dc.top + dc.height / 2);
  if (Math.abs(dx) > 1) dst.canvas.scrollLeft += dx;
  if (Math.abs(dy) > 1) dst.canvas.scrollTop += dy;
}

/** Punkt über den nächstgelegenen Takt (Anteil in x und y) von einer Ansicht in die andere abbilden. */
function mapPoint(pairs, p, from, to) {
  const dist = (b) => Math.hypot(Math.max(b.x0 - p.x, 0, p.x - b.x1), Math.max(b.y0 - p.y, 0, p.y - b.y1));
  let best = pairs[0];
  for (const pr of pairs) if (dist(pr[from]) < dist(best[from])) best = pr;
  const a = best[from];
  const b = best[to];
  const clamp = (v) => Math.min(1.5, Math.max(-0.5, v));
  const fx = clamp((p.x - a.x0) / Math.max(1, a.x1 - a.x0));
  const fy = clamp((p.y - a.y0) / Math.max(1, a.y1 - a.y0));
  return { x: b.x0 + fx * (b.x1 - b.x0), y: b.y0 + fy * (b.y1 - b.y0) };
}
// sobald der Satz steht (asynchron), an das Original angleichen
resultView.onEngraved = () => syncView(viewer, resultView);
$('#canvas').addEventListener('scroll', () => syncView(viewer, resultView), { passive: true });
$('#canvas-result').addEventListener('scroll', () => syncView(resultView, viewer), { passive: true });

function setResultView(on) {
  $('#canvas-result').hidden = !on;
  $('#splitter').hidden = !on;
  $('#panes').classList.toggle('is-split', on);
  $('#btn-result').setAttribute('aria-pressed', String(on));
  try {
    localStorage.setItem('wmucon.result', on ? '1' : '0');
  } catch {}
  if (on && state.result) showResultPage();
}

// ---------------------------------------------------------------- Prüf-Markierungen ein/aus
const marksOn = () => {
  try {
    return localStorage.getItem('wmucon.marks') !== '0';
  } catch {
    return true;
  }
};
function setMarks(on) {
  try {
    localStorage.setItem('wmucon.marks', on ? '1' : '0');
  } catch {}
  applyMarks();
}
/** Orange Takte und rote Stellen in beiden Ansichten zeigen oder verbergen. */
function applyMarks() {
  const on = marksOn();
  $('#panes').classList.toggle('no-marks', !on);
  const b = $('#btn-marks');
  b.setAttribute('aria-pressed', String(on));
  b.querySelector('.msr').textContent = on ? 'visibility' : 'visibility_off';
}

// ---------------------------------------------------------------- Trenner Original | Ergebnis
const SPLIT_KEY = 'wmucon.split';
function setSplit(f) {
  f = Math.min(0.85, Math.max(0.15, f));
  $('#panes').style.setProperty('--split', String(f));
  $('#splitter').setAttribute('aria-valuenow', String(Math.round(f * 100)));
  try {
    localStorage.setItem(SPLIT_KEY, String(f));
  } catch {}
}
function initSplitter() {
  const panes = $('#panes');
  const sp = $('#splitter');
  let saved = 0.5;
  try {
    saved = Number(localStorage.getItem(SPLIT_KEY)) || 0.5;
  } catch {}
  setSplit(saved);
  sp.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    sp.setPointerCapture(e.pointerId);
    sp.classList.add('is-dragging');
    const move = (ev) => {
      const r = panes.getBoundingClientRect();
      setSplit((ev.clientX - r.left) / r.width);
    };
    const up = () => {
      sp.classList.remove('is-dragging');
      sp.removeEventListener('pointermove', move);
      sp.removeEventListener('pointerup', up);
      sp.removeEventListener('pointercancel', up);
    };
    sp.addEventListener('pointermove', move);
    sp.addEventListener('pointerup', up);
    sp.addEventListener('pointercancel', up);
  });
  sp.addEventListener('dblclick', () => setSplit(0.5));
  sp.addEventListener('keydown', (e) => {
    const cur = Number(panes.style.getPropertyValue('--split')) || 0.5;
    if (e.key === 'ArrowLeft') setSplit(cur - 0.05);
    else if (e.key === 'ArrowRight') setSplit(cur + 0.05);
    else return;
    e.preventDefault();
  });
}

/**
 * Ergebnis-Ansicht der aktuellen Seite: das aktuelle MusicXML (nach jeder Korrektur neu) mit
 * Verovio gesetzt; ohne MusicXML die eigene Zeichnung.
 */
let resultRequest = 0;
async function showResultPage(opts = {}) {
  if (!resultOn() || !state.result) return;
  const { report, jobId } = state.result;
  const i = state.pageIndex;
  const page = report.pages[i];
  if (!page) return;
  const req = ++resultRequest;
  let xml = null;
  if (state.result.hasMusicxml !== false) {
    xml = await api.musicxmlText(jobId).catch(() => null);
  }
  if (req !== resultRequest || state.result?.report !== report || state.pageIndex !== i) return;
  resultView.setPage(page, null, report.categories, { ...opts, xml, pageIndex: i });
  applyMarks();
  syncView(viewer, resultView);
}

// Trackpad-Pinch (Linux: kommt vom GTK-Fenster, sonst würde die ganze Oberfläche gezoomt)
window.wmuconPinch = (f, x, y) => {
  if (document.body.dataset.view !== 'viewer') return;
  const r = $('#canvas-result');
  const target = x < 0 ? lastPane() : resultOn() && x >= r.getBoundingClientRect().left ? resultView : viewer;
  target.zoomBy(f, x >= 0 ? { x, y } : undefined);
};
const legend = new Legend($('#legend'), {
  onChange: (hidden) => viewer.setHidden(hidden),
  onHover: (pred) => viewer.highlight(pred),
});

// ====================================================================== Start
async function init() {
  // Ohne Icon-Schrift würden Ligaturen wie „settings“ als Text erscheinen
  document.fonts.ready.then(() => {
    const loaded = [...document.fonts].some(
      (f) => f.family.replaceAll('"', '') === 'Material Symbols Rounded' && f.status === 'loaded',
    );
    if (!loaded) document.documentElement.classList.add('no-icons');
  });
  

  try {
    state.settings = await api.loadSettings();
  } catch (e) {
    notify(t('settings.loadFailed', { e }), 'error');
    state.settings = {};
  }
  // Texterkennung und kyrillische Schrift sind immer an (nicht mehr abschaltbar); welche
  // Schrift gelesen wird, kommt über die Liedtext-Sprache auf der Startseite
  if (state.settings.ocr === false || state.settings.cyrillic === false) {
    state.settings = { ...state.settings, ocr: true, cyrillic: true };
    api.saveSettings(state.settings).catch(() => {});
  }
  const sysLang = isTauri ? await api.systemLanguage().catch(() => navigator.language) : navigator.language;
  state.sysLang = sysLang;
  if (isWeb) document.querySelector('[data-export="musicxml"]').dataset.i18n = 'export.download';
  setLang(state.settings.language ?? 'auto', sysLang);
  applyConfidence();
  if (!isTauri && !isWeb) notify(t('demo'), 'warning', 20000);
  if (isWeb) initUpdates(() => notify(t('web.updateReady'), 'info', 8000));
  refreshEngines();

  await onProgress(handleProgress);
  await onFileDrop({
    over: () => $('#drop').classList.add('is-over'),
    leave: () => $('#drop').classList.remove('is-over'),
    drop: (paths) => {
      $('#drop').classList.remove('is-over');
      if (document.body.dataset.view === 'progress') return;
      if (paths.length) startAnalysis(paths[0]);
    },
  });

  $('#btn-open').addEventListener('click', async () => {
    const path = await pickFile({ title: t('start.pickTitle'), filters: inputFilters() });
    if (path) startAnalysis(path);
  });
  $('#btn-new').addEventListener('click', () => {
    setView('start');
    newFile();
  });
  $('#btn-cancel').addEventListener('click', () => {
    api.cancel();
    $('#progress-stage').textContent = t('progress.cancelling');
  });
  $('#export-menu').addEventListener('click', onExportClick);
  document.addEventListener('click', (e) => {
    if (!e.target.closest('#export-menu')) $('#export-menu').open = false;
  });

  $('#layers').addEventListener('input', applyLayers);
  $('#show-mode').addEventListener('change', applyLayers);
  $('#conf').addEventListener('input', applyConfidence);
  document.querySelectorAll('[data-zoom]').forEach((b) =>
    b.addEventListener('click', () => {
      const z = b.dataset.zoom;
      const v = lastPane();
      if (z === 'in') v.zoomBy(1.25);
      else if (z === 'out') v.zoomBy(1 / 1.25);
      else viewer.fit();
    }),
  );
  // Textsprache: beim Erkennen wählbar, wird gespeichert
  $('#text-lang').value = state.settings.textLanguage ?? 'auto';
  $('#text-lang').addEventListener('change', async (e) => {
    state.settings = { ...state.settings, textLanguage: e.target.value };
    try {
      await api.saveSettings(state.settings);
    } catch (err) {
      notify(t('settings.saveFailed', { e: err }), 'error');
    }
  });
  // Strophen-Anordnung in der Ausgabe (Export-Menü), wird gespeichert
  for (const r of document.querySelectorAll('input[name="verse-layout"]')) {
    r.addEventListener('change', async () => {
      state.settings = { ...state.settings, verseLayout: r.value };
      try {
        await api.saveSettings(state.settings);
      } catch (err) {
        notify(t('settings.saveFailed', { e: err }), 'error');
      }
    });
  }
  $('#btn-region').addEventListener('click', () => setRegionMode(!viewer.regionMode));
  document.addEventListener('keydown', (e) => {
    if (document.body.dataset.view !== 'viewer' || e.target.closest('input, textarea, dialog')) return;
    if (e.key === 'r' || e.key === 'R') setRegionMode(!viewer.regionMode);
    if (e.key === 'PageUp' || e.key === 'PageDown') {
      e.preventDefault();
      showPage(state.pageIndex + (e.key === 'PageDown' ? 1 : -1));
    }
    if (e.key === 'n' || e.key === 'N') gotoCheck(e.shiftKey ? -1 : 1);
    if ((e.key === 'm' || e.key === 'M') && !e.ctrlKey && !e.metaKey) setMarks(!marksOn());
    if ((e.ctrlKey || e.metaKey) && (e.key === 'z' || e.key === 'Z')) {
      e.preventDefault();
      undoRedo(e.shiftKey);
      return;
    }
    if ((e.ctrlKey || e.metaKey) && (e.key === 'y' || e.key === 'Y')) {
      e.preventDefault();
      undoRedo(true);
      return;
    }
    if (e.key === '+' || e.key === '=') lastPane().zoomBy(1.25);
    if (e.key === '-') lastPane().zoomBy(1 / 1.25);
    if (e.key === 'Escape') viewer.cancelPick();
    if (e.key === 'Escape') {
      hideRegionMenu();
      setRegionMode(false);
    }
  });
  $('#region-menu').addEventListener('click', onRegionChoice);
  $('#note-menu').addEventListener('click', onNoteChoice);
  $('#btn-result').addEventListener('click', () => setResultView(!resultOn()));
  $('#btn-marks').addEventListener('click', () => setMarks(!marksOn()));
  initSplitter();
  $('#btn-undo').addEventListener('click', () => undoRedo(false));
  $('#btn-redo').addEventListener('click', () => undoRedo(true));
  // Seitenleiste ein-/ausblenden (wird gemerkt)
  const setSidebar = (on) => {
    $('.view-viewer').classList.toggle('no-sidebar', !on);
    $('#btn-sidebar').setAttribute('aria-pressed', String(on));
    $('#btn-sidebar .msr').textContent = on ? 'left_panel_close' : 'left_panel_open';
    try {
      localStorage.setItem('wmucon.sidebar', on ? '1' : '0');
    } catch {}
  };
  $('#btn-sidebar').addEventListener('click', () => setSidebar($('.view-viewer').classList.contains('no-sidebar')));
  try {
    if (localStorage.getItem('wmucon.sidebar') === '0') setSidebar(false);
  } catch {}
  try {
    if (localStorage.getItem('wmucon.result') === '1') setResultView(true);
  } catch {}
  // Klick außerhalb schließt das Notenmenü
  document.addEventListener('pointerdown', (e) => {
    if (!$('#note-menu').hidden && !e.target.closest('#note-menu, .canvas')) hideNoteMenu();
  });
  $('#region-suggest').addEventListener('click', onSuggestion);
  // Liste der offenen Stellen: beim Aufklappen frisch, Klick springt hin
  $('#checks-menu').addEventListener('toggle', (e) => {
    if (e.target.open) renderChecksList();
  });
  $('#checks-list').addEventListener('click', (e) => {
    const b = e.target.closest('[data-check]');
    if (!b) return;
    $('#checks-menu').open = false;
    const [pi, i] = b.dataset.check.split(':').map(Number);
    if (pi !== state.pageIndex) showPage(pi, {});
    openCheck(i);
  });
  document.addEventListener('click', (e) => {
    if (!e.target.closest('#checks-menu')) $('#checks-menu').open = false;
  });
  initSettingsDialog();

  // `wmucon datei.pdf` → direkt loslegen
  const start = await api.startupFile().catch(() => null);
  if (start) startAnalysis(start);
}

async function refreshEngines() {
  try {
    state.engines = await api.engineStatus();
    renderEngines();
  } catch (e) {
    notify(t('engine.checkFailed', { e }), 'error');
  }
}

function renderEngines() {
  const tool = state.engines?.musescore;
  const chip = document.querySelector('#engines [data-engine="musescore"]');
  chip.dataset.state = tool ? 'ok' : 'optional';
  chip.title = tool ? t('engine.found', { p: tool.display }) : t('engine.musescoreMissing');
}

// ====================================================================== Erkennung
async function startAnalysis(path) {
  setView('progress');
  $('#progress-title').textContent = t('progress.title');
  $('#progress-file').textContent = typeof path === 'string' ? path : (path?.name ?? '');
  $('#progress-stage').textContent = t('progress.starting');
  $('#progress-log').textContent = '';
  $('#progress-eta').textContent = '';
  progress.start();
  if (!isTauri && !isWeb) notify(t('demoFile'), 'warning', 8000);
  try {
    const result = await api.analyze(path);
    progress.done();
    showResult(result);
  } catch (e) {
    progress.stop();
    setView('start');
    notify(String(e), 'error', 12000);
  }
}

const LOG_LIMIT = 400;
let logLines = [];
const progress = new ProgressTracker({ list: $('#progress-steps'), bar: $('#progress-bar'), eta: $('#progress-eta') });

function handleProgress(p) {
  // Seiten-Schritte zeigt die Liste; hier nur Laden, Modelle, Hinweise
  if (p.stage === 'plan') $('#progress-stage').textContent = '';
  else if (p.message && p.stage !== 'analyze') $('#progress-stage').textContent = p.message;
  progress.handle(p);
  const line = p.log ?? (p.message ? `» ${p.message}` : null);
  if (line) {
    logLines.push(line);
    if (logLines.length > LOG_LIMIT) logLines = logLines.slice(-LOG_LIMIT);
    const pre = $('#progress-log');
    pre.textContent = logLines.join('\n');
    pre.scrollTop = pre.scrollHeight;
  }
}

// ====================================================================== Ergebnis
function showResult(result) {
  state.result = result;
  setHistory(null);
  logLines = [];
  setView('viewer');
  document.title = `WMucon – ${result.inputName}`;
  $('#show-mode').show.value = 'errors';
  renderSummary();
  renderPageTabs();
  showPage(0);

  const staves = result.report.pages.reduce((n, p) => n + p.staves.length, 0);
  const sm = result.report.summary;
  notify(
    !staves
      ? t('done.noStaves')
      : sm.differ + sm.partial
        ? t('done.check', { n: sm.measures })
        : t('done.ok', { n: sm.measures }),
    !staves ? 'warning' : sm.differ ? 'warning' : 'success',
    7000,
  );
}

function renderSummary() {
  const { report } = state.result;
  const staves = report.pages.reduce((n, p) => n + p.staves.length, 0);
  const s = report.summary;
  const el = $('#summary');
  el.classList.add('summary');
  // Strophen-Auswahl nur anbieten, wenn es weitere Strophen gibt
  $('#verse-layout').hidden = !(s.verseBlock || s.lyricVerses >= 2);
  const vl = state.settings.verseLayout ?? 'auto';
  for (const r of document.querySelectorAll('input[name="verse-layout"]')) r.checked = r.value === vl;

  const compared = s.agree + s.partial + s.differ + s.unconfirmed;
  const bar = compared
    ? `<div class="ampel" title="${t('summary.compare')}">
        ${['agree', 'partial', 'differ', 'unconfirmed']
          .map((k) => `<span class="dot ${k}" style="width:${(s[k] / compared) * 100}%;border-radius:0"></span>`)
          .join('')}
      </div>
      <p class="small">
        <span class="dot agree"></span> ${s.agree} ${t('summary.ok')} &nbsp;
        <span class="dot partial"></span> ${s.partial} ${t('summary.unsure')} &nbsp;
        <span class="dot differ"></span> ${s.differ} ${t('summary.check')}
      </p>`
    : '';

  const warnings = [...report.warnings];
  el.innerHTML = `
    <h3>${escapeXml(state.result.inputName)}</h3>
    <dl class="stats">
      <dt>${t('summary.pages')}</dt><dd>${s.pages}</dd>
      <dt>${t('summary.staves')}</dt><dd>${staves}</dd>
      ${s.symbols ? `<dt>${t('summary.symbols')}</dt><dd>${s.symbols.toLocaleString(locale())}</dd>` : ''}
      ${s.measures ? `<dt>${t('summary.measures')}</dt><dd>${s.measures}</dd>` : ''}
    </dl>
    ${bar}
    <ul class="warnings" id="page-warnings">${warnings.map((w) => `<li>${escapeXml(w)}</li>`).join('')}</ul>`;
}

function renderPageTabs() {
  $('#btn-page-prev').onclick = () => showPage(state.pageIndex - 1);
  $('#btn-page-next').onclick = () => showPage(state.pageIndex + 1);
  renderThumbs();
}

/** Seiten als Miniaturen in der Seitenleiste (wie in einem PDF-Betrachter). */
function renderThumbs() {
  const { report, pageImages } = state.result;
  $('#thumbs').innerHTML = report.pages
    .map((p, i) => {
      const src = fileUrl(pageImages[i]);
      return `<li><button type="button" data-page="${i}" title="${t('page', { n: p.number })}">
        ${src ? `<img src="${escapeXml(src)}" alt="" loading="lazy" width="${p.width}" height="${p.height}">` : ''}
        <span>${t('page', { n: p.number })}</span>
        <span class="badge" hidden></span>
      </button></li>`;
    })
    .join('');
  $('#thumbs').onclick = (e) => {
    const b = e.target.closest('[data-page]');
    if (b) showPage(Number(b.dataset.page));
  };
}

function showPage(i, opts = {}) {
  const { report, pageImages } = state.result;
  const page = report.pages[i];
  if (!page) return;
  state.pageIndex = i;
  const n = report.pages.length;
  $('#pager').hidden = n < 2;
  $('#pager-label').textContent = t('pager.label', { n: page.number, t: n });
  $('#btn-page-prev').disabled = i === 0;
  $('#btn-page-next').disabled = i === n - 1;
  for (const b of document.querySelectorAll('#thumbs [data-page]')) {
    b.setAttribute('aria-current', String(Number(b.dataset.page) === i));
  }
  viewer.setPage(page, fileUrl(pageImages[i]), report.categories, opts);
  showResultPage(opts);
  hideNoteMenu();
  const hasSymbols = page.symbols.length > 0;
  $('#conf-panel').hidden = !hasSymbols;
  $('#legend-panel').hidden = !hasSymbols;
  legend.render(page, report.categories);
  viewer.setHidden(new Set(legend.hidden));
  applyLayers();
  applyConfidence();
  showDetails(null);
  applyDismissed();
  renderChecksNav();

  // Seitenhinweise unter die Zusammenfassung
  const list = $('#page-warnings');
  if (list) {
    const general = report.warnings.map((w) => `<li>${escapeXml(w)}</li>`);
    const own = page.warnings.map((w) => `<li><b>${t('page', { n: page.number })}:</b> ${escapeXml(w)}</li>`);
    list.innerHTML = [...general, ...own].join('');
  }
  $('#canvas').focus({ preventScroll: true });
}

// ====================================================================== Bereich neu prüfen
let pendingRegion = null;
let pendingCheck = null;

// ---------------------------------------------------------------------- Bitte prüfen
// Stellen, die der Nutzer als „stimmt so“ bestätigt hat (bleiben bis zum nächsten Öffnen)
const dismissed = new Set();
let checkIndex = -1;
const checkKey = (page, c) => `${page}:${c.kind}:${Math.round(c.x / 10)}:${Math.round(c.y / 10)}`;
const openChecks = (pi) =>
  (state.result?.report.pages[pi]?.checks ?? [])
    .map((c, i) => ({ c, i }))
    .filter(({ c }) => !dismissed.has(checkKey(pi, c)));

function applyDismissed() {
  const page = state.result.report.pages[state.pageIndex];
  (page.checks ?? []).forEach((c, i) => {
    viewer.svg?.querySelector(`.check[data-c="${i}"]`)?.classList.toggle('is-ok', dismissed.has(checkKey(state.pageIndex, c)));
  });
}

function renderChecksNav() {
  const pages = state.result.report.pages;
  const here = openChecks(state.pageIndex).length;
  const total = pages.reduce((n, _, i) => n + openChecks(i).length, 0);
  $('#checks-nav').hidden = total === 0;
  $('#checks-count').textContent = here === total ? t('check.count', { n: total }) : t('check.countPage', { n: here, t: total });
  // Miniaturen: dieselbe Zahl offener Stellen je Seite
  for (const b of document.querySelectorAll('#thumbs [data-page]')) {
    const n = openChecks(Number(b.dataset.page)).length;
    const badge = b.querySelector('.badge');
    badge.hidden = n === 0;
    badge.textContent = n;
    badge.title = t('check.count', { n });
  }
}

/** Aufgeklappte Liste aller offenen Stellen, nach Art gruppiert, darin nach Seite und Takt. */
function renderChecksList() {
  const pages = state.result?.report.pages ?? [];
  const groups = new Map();
  pages.forEach((p, pi) => {
    for (const { c, i } of openChecks(pi)) {
      if (!groups.has(c.kind)) groups.set(c.kind, []);
      groups.get(c.kind).push({ c, i, pi, p });
    }
  });
  const order = ['gap', 'overfull', 'unknown', 'ink', 'auto'];
  const kinds = [...groups.keys()].sort((a, b) => order.indexOf(a) - order.indexOf(b));
  $('#checks-list').innerHTML = kinds
    .map((k) => {
      const items = groups.get(k).map(({ c, i, pi, p }) => {
        const where = [pages.length > 1 ? t('page', { n: p.number }) : '', c.measure != null ? t('check.measure', { n: c.measure + 1 }) : '']
          .filter(Boolean)
          .join(' · ');
        const here = pi === state.pageIndex && i === checkIndex ? ' aria-current="true"' : '';
        return `<button type="button" data-check="${pi}:${i}"${here}>${escapeXml(where || t('check.spot'))}</button>`;
      });
      return `<div class="checks-group ${k}"><b>${t(`checkKind.${k}`)} <span class="muted">${items.length}</span></b>${items.join('')}</div>`;
    })
    .join('');
}

/** Nächste/vorige offene Prüfstelle (auch auf anderen Seiten), Taste N bzw. Umschalt+N. */
function gotoCheck(dir) {
  const pages = state.result?.report.pages ?? [];
  if (!pages.length) return;
  let pi = state.pageIndex;
  let list = openChecks(pi);
  let pos = list.findIndex(({ i }) => i === checkIndex);
  let next = pos < 0 ? (dir > 0 ? 0 : list.length - 1) : pos + dir;
  for (let n = 0; n <= pages.length && (next < 0 || next >= list.length); n++) {
    pi = (pi + dir + pages.length) % pages.length;
    list = openChecks(pi);
    next = dir > 0 ? 0 : list.length - 1;
  }
  if (!list.length || next < 0) return;
  if (pi !== state.pageIndex) showPage(pi, {});
  openCheck(list[next].i);
}

/** Prüfstelle öffnen: angeklickt (`click` = Mausposition) ohne die Ansicht zu bewegen, beim Weiterblättern hinfahren. */
function openCheck(i, click = null) {
  const page = state.result.report.pages[state.pageIndex];
  const c = page.checks?.[i];
  if (!c) return;
  checkIndex = i;
  const at = click ? (viewer.focusCheck(i, false), click) : viewer.focusCheck(i);
  // Bereich etwas größer als die Markierung, damit das Zeichen sicher drin ist
  const pad = (page.interline ?? 20) * 0.2;
  showRegionMenu({ x: c.x - pad, y: c.y - pad, w: c.w + 2 * pad, h: c.h + 2 * pad }, at ?? { x: innerWidth / 2, y: innerHeight / 2 }, c);
}

function setRegionMode(on) {
  viewer.setRegionMode(on);
  $('#btn-region').setAttribute('aria-pressed', String(on));
  if (on) notify(t('region.howto'), 'info', 4000);
}

function showRegionMenu(region, at, check = null) {
  pendingRegion = region;
  pendingCheck = check;
  const m = $('#region-menu');
  // zwei Arten: Prüfstelle (rot) oder selbst gezogenes Rechteck
  m.classList.toggle('is-check', !!check);
  $('#region-title').textContent = check ? t('check.title') : t('region.title');
  const issue = $('#region-issue');
  issue.hidden = !check;
  issue.innerHTML = check ? checkText(check).replace(/^<b>[^<]*<\/b><br>/, '').replace(/<br><span class="muted">.*<\/span>$/, '') : '';
  $('#region-ok').hidden = !check;
  $('#region-mark').hidden = !check;
  $('#region-staff').hidden = !!check;
  $('#region-ok').querySelector('[data-i18n]').textContent = t(['unknown', 'ink'].includes(check?.kind) ? 'check.irrelevant' : 'region.ok');
  renderSuggestions(check);
  // Zeichenauswahl: im Prüf-Dialog eingeklappt, beim eigenen Rechteck offen, solange nichts erkannt ist
  $('#region-palette').open = false;
  const auto = $('#region-auto');
  auto.hidden = true;
  auto.innerHTML = '';
  // eigenes Rechteck und unbekannte Stellen: gleich ansehen lassen, was dort steht (genau der Fleck)
  if (!check) autoRecognize(region);
  else if (['unknown', 'ink'].includes(check.kind)) autoRecognize(region, { x: check.x, y: check.y, w: check.w, h: check.h });
  m.hidden = false;
  placeMenu(m, at);
}

function placeMenu(m, at) {
  const r = m.getBoundingClientRect();
  m.style.left = `${Math.max(8, Math.min(at.x + 8, window.innerWidth - r.width - 8))}px`;
  m.style.top = `${Math.max(8, Math.min(at.y + 8, window.innerHeight - r.height - 8))}px`;
}

// Erkannte Klasse → Korrektur (Hinweis an die Erkennung) und Zeichen zum Anzeigen
const CLASS_HINT = {
  sharp: ['sharp', '\uE262'], flat: ['flat', '\uE260'], natural: ['natural', '\uE261'],
  rest_whole: ['restWhole', '\uE4E3'], rest_half: ['restHalf', '\uE4E4'], rest_quarter: ['restQuarter', '\uE4E5'],
  rest_8: ['restEighth', '\uE4E6'], rest_16: ['restSixteenth', '\uE4E7'], dot: ['dot', '\uE1E7'],
  head_filled: ['head', '\uE0A4'], head_half: ['hollow', '\uE0A3'], head_whole: ['noteWhole', '\uE1D2'], head_breve: ['breve', '\uE1D0'],
  note_whole: ['noteWhole', '\uE1D2'], note_half: ['noteHalf', '\uE1D3'], note_quarter: ['noteQuarter', '\uE1D5'],
  note_eighth: ['noteEighth', '\uE1D7'], note_sixteenth: ['noteSixteenth', '\uE1D9'], note_breve: ['breve', '\uE1D0'],
};

/** Rechteck selbst gezogen: erkennen lassen, was darin ist, und die passende Korrektur anbieten. */
async function autoRecognize(region, look = region) {
  const box = $('#region-auto');
  box.hidden = false;
  box.innerHTML = `<p class="small muted">${t('region.recognizing')}</p>`;
  let res = [];
  let notes = [];
  try {
    [res, notes] = await Promise.all([
      api.classifyRegion(state.result.jobId, state.pageIndex, look).catch(() => []),
      api.regionNotes(state.result.jobId, state.pageIndex, look).catch(() => []),
    ]);
  } catch {
    res = [];
  }
  res ??= [];
  notes ??= [];
  if (pendingRegion !== region) return; // Dialog inzwischen zu
  const items = [];
  // mehrere Noten im Rechteck: alle auf einmal übernehmen (gleichzeitige als Akkord zusammengefasst)
  pendingNotes = notes.length >= 2 ? notes : null;
  if (pendingNotes) items.push(notesButton(pendingNotes));
  for (const [cls, p] of res) {
    const dotted = cls.endsWith('_dot');
    const base = dotted ? cls.slice(0, -4) : cls;
    const h = CLASS_HINT[base];
    if (!h) continue;
    const name = base.startsWith('note_')
      ? (dotted ? t('value.dotted') : '') + t(`value.${{ note_sixteenth: '16th' }[base] ?? base.slice(5)}`)
      : t(`guess.${base}`);
    items.push(
      `<button type="button" data-auto="${h[0]}" data-dot="${dotted ? 1 : 0}"><span class="smufl">${h[1]}${dotted ? ' \uE1E7' : ''}</span><span>${t('region.recognized', { what: name, p: Math.round(p * 100) })}</span></button>`,
    );
  }
  if (items.length) {
    box.innerHTML = `<p class="small muted">${t('region.apply')}</p>${items.slice(0, pendingNotes ? 4 : 3).join('')}`;
  } else if (pendingCheck) {
    box.hidden = true; // Prüf-Dialog: Auswahl bleibt eingeklappt, Erklärung steht schon oben
  } else {
    box.innerHTML = `<p class="small muted">${t('region.nothingRecognized')}</p>`;
    $('#region-palette').open = true;
  }
  placeMenu($('#region-menu'), { x: parseFloat($('#region-menu').style.left) - 8, y: parseFloat($('#region-menu').style.top) - 8 });
}

let pendingNotes = null;
const NOTE_GLYPH = { breve: '\uE1D0', whole: '\uE1D2', half: '\uE1D3', quarter: '\uE1D5', eighth: '\uE1D7', sixteenth: '\uE1D9' };
const NOTE_HINT = { breve: 'breve', whole: 'noteWhole', half: 'noteHalf', quarter: 'noteQuarter', eighth: 'noteEighth', sixteenth: 'noteSixteenth' };

/** Noten nach Zeitpunkt gruppieren: Köpfe übereinander (fast gleiches x) klingen gleichzeitig. */
function noteGroups(notes) {
  const groups = [];
  for (const n of notes) {
    const g = groups.find((g) => Math.abs(g[0].x - n.x) < 0.7 * n.il);
    if (g) g.push(n);
    else groups.push([n]);
  }
  return groups.sort((a, b) => a[0].x - b[0].x);
}

/** Knopf „3 Noten übernehmen“ mit den erkannten Notenwerten. */
function notesButton(notes) {
  const name = (n) => (n.dot ? t('value.dotted') : '') + t(`value.${n.value === 'sixteenth' ? '16th' : n.value}`);
  const parts = noteGroups(notes).map((g) => (g.length > 1 ? t('region.together', { what: g.map(name).join(' + ') }) : name(g[0])));
  const glyphs = noteGroups(notes)
    .map((g) => g.map((n) => NOTE_GLYPH[n.value] + (n.dot ? '\uE1E7' : '')).join(''))
    .join(' ');
  return `<button type="button" data-notes="1"><span class="smufl">${glyphs}</span><span>${t('region.notes', { n: notes.length, what: parts.join(', ') })}</span></button>`;
}

/** Alle Noten aus `pendingNotes` als Korrekturen anwenden (je Kopf ein kleines Rechteck). */
async function applyNotes(notes) {
  const items = [];
  for (const n of notes) {
    const r = { x: n.x - 0.5 * n.il, y: n.y - 0.35 * n.il, w: n.il, h: 0.7 * n.il };
    items.push([r, NOTE_HINT[n.value] ?? 'noteQuarter']);
    if (n.dot) items.push([r, 'dot']);
  }
  if (document.body.dataset.loading !== undefined) return;
  try {
    hideRegionMenu();
    const res = await busy(() => api.recheckRegions(state.result.jobId, state.pageIndex, items));
    state.result.report = res.report;
    setHistory(res);
    renderSummary();
    renderPageTabs();
    showPage(state.pageIndex, { keepView: true, fresh: [] });
    notify(t('region.notesApplied', { n: notes.length }), 'success', 3000);
  } catch (err) {
    notify(String(err), 'error', 8000);
  }
}

function hideRegionMenu() {
  $('#region-menu').hidden = true;
  viewer.clearRegion();
  pendingRegion = null;
  pendingCheck = null;
  pendingNotes = null;
}

// ---------------------------------------------------------------------- Vorschläge an Prüfstellen
const VALUE_NAMES = { 4: 'Whole', 2: 'Half', 1: 'Quarter', 0.5: 'Eighth', 0.25: 'Sixteenth' };

/** Passende Schnell-Korrekturen für eine Prüfstelle (z. B. „fehlende Achtel als Pause einfügen“). */
function renderSuggestions(check) {
  const box = $('#region-suggest');
  const items = [];
  if (check?.kind === 'gap' && check.missing > 0) {
    const v = VALUE_NAMES[check.missing];
    const cap = (x) => x.charAt(0).toUpperCase() + x.slice(1);
    const d0 = t(`dur.${{ 4: 'whole', 2: 'half', 1: 'quarter', 0.5: 'eighth', 0.25: 'sixteenth' }[check.missing] ?? 'quarter'}`);
    const d = d0;
    if (v) {
      items.push(`<button type="button" data-suggest="rest" data-h="rest${v}"><span class="msr" aria-hidden="true">add</span>${cap(t('suggest.rest', { d }))}</button>`);
      items.push(`<button type="button" data-suggest="note" data-h="note${v}"><span class="msr" aria-hidden="true">touch_app</span>${cap(t('suggest.note', { d }))}</button>`);
    }
    items.push(`<button type="button" data-suggest="dot"><span class="msr" aria-hidden="true">touch_app</span>${t('suggest.dot')}</button>`);
    items.push(`<button type="button" data-suggest="pick"><span class="msr" aria-hidden="true">touch_app</span>${t('suggest.value')}</button>`);
  } else if (check?.kind === 'overfull') {
    items.push(`<button type="button" data-suggest="pick"><span class="msr" aria-hidden="true">touch_app</span>${t('suggest.value')}</button>`);
    items.push(`<button type="button" data-suggest="dot"><span class="msr" aria-hidden="true">touch_app</span>${t('suggest.undot')}</button>`);
  } else if (check?.kind === 'unknown' || check?.kind === 'ink') {
    items.push(`<p class="small">${t('suggest.relevant')}</p>`);
  }
  box.innerHTML = items.join('');
  box.hidden = !items.length;
}

/** Wartet auf einen Klick ins Notenbild und liefert einen kleinen Bereich um die Stelle. */
async function pickSpot(message) {
  notify(message, 'info', 6000);
  const p = await viewer.pick();
  if (!p) return null;
  const il = state.result.report.pages[state.pageIndex].interline ?? 20;
  return { x: p.x - 0.6 * il, y: p.y - 0.45 * il, w: 1.2 * il, h: 0.9 * il };
}

async function onSuggestion(e) {
  const b = e.target.closest('[data-suggest]');
  if (!b || !pendingRegion) return;
  const region = pendingRegion;
  const kind = b.dataset.suggest;
  hideRegionMenu();
  if (kind === 'rest') return applyHint(region, b.dataset.h);
  if (kind === 'note') {
    const r = await pickSpot(t('suggest.pickPitch'));
    if (r) await applyHint(r, b.dataset.h);
  } else if (kind === 'dot') {
    const r = await pickSpot(t('suggest.pickNote'));
    if (r) await applyHint(r, 'dot');
  } else if (kind === 'pick') {
    const r = await pickSpot(t('suggest.pickNote'));
    if (r) {
      const at = viewer.svg?.getBoundingClientRect();
      showRegionMenu(r, { x: (at?.left ?? 0) + innerWidth / 2, y: innerHeight / 3 });
    }
  }
}

async function onRegionChoice(e) {
  if (e.target.closest('[data-notes]') && pendingNotes) {
    const notes = pendingNotes;
    $('#region-menu').hidden = true;
    return applyNotes(notes);
  }
  const a = e.target.closest('[data-auto]');
  if (a && pendingRegion) {
    const region = pendingRegion;
    const dot = a.dataset.dot === '1';
    $('#region-menu').hidden = true;
    await applyHint(region, a.dataset.auto);
    if (dot) await applyHint(region, 'dot');
    return;
  }
  const b = e.target.closest('[data-hint]');
  if (!b || !pendingRegion) return;
  const hint = b.dataset.hint;
  const region = pendingRegion;
  const check = pendingCheck;
  $('#region-menu').hidden = true;
  if (hint === 'cancel') return hideRegionMenu();
  if (hint === 'mark') {
    // Prüfstelle: selbst ein Rechteck eng um das Zeichen ziehen – dann wird es gezielt erkannt
    hideRegionMenu();
    setRegionMode(true);
    return;
  }
  if (hint === 'ok') {
    if (check) dismissed.add(checkKey(state.pageIndex, check));
    hideRegionMenu();
    applyDismissed();
    renderChecksNav();
    // dauerhaft merken: auch nach einer neuen Erkennung dort nichts mehr melden (bei Takten der ganze Takt)
    const a = check?.area && ['gap', 'overfull'].includes(check.kind) ? { x: check.area[0], y: check.area[1], w: check.area[2], h: check.area[3] } : region;
    await applyHint(a, 'ignore');
    return;
  }
  await applyHint(region, hint);
}

/**
 * Während die Seite neu berechnet wird: Ansicht abdecken (Ladeanzeige aus wuefl-libs), damit zu
 * sehen ist, dass etwas passiert, und keine zweite Änderung dazwischenkommt. Erst nach kurzer
 * Zeit, damit schnelle Änderungen nicht flackern.
 */
async function busy(work) {
  const timer = setTimeout(() => (document.body.dataset.loading = ''), 250);
  try {
    return await work();
  } finally {
    clearTimeout(timer);
    delete document.body.dataset.loading;
  }
}

/** Korrektur anwenden: Bereich mit Hinweis neu erkennen lassen, Ansicht aktualisieren. */
async function applyHint(region, hint) {
  if (document.body.dataset.loading !== undefined) return;
  const before = state.result.report.pages[state.pageIndex].staves.map((s) => `${Math.round(s.top)}:${Math.round(s.left)}`);
  try {
    hideRegionMenu();
    const res = await busy(() => api.recheckRegion(state.result.jobId, state.pageIndex, region, hint));
    state.result.report = res.report;
    setHistory(res);
    const page = res.report.pages[state.pageIndex];
    const fresh = page.staves
      .map((s, k) => (before.includes(`${Math.round(s.top)}:${Math.round(s.left)}`) ? -1 : k))
      .filter((k) => k >= 0);
    renderSummary();
    renderPageTabs();
    showPage(state.pageIndex, { keepView: true, fresh });
    if (hint === 'staff') {
      notify(
        res.added
          ? res.removed
            ? t('region.foundReplaced', { n: res.added, r: res.removed })
            : t('region.found', { n: res.added })
          : t('region.notFound'),
        res.added ? 'success' : 'warning',
        5000,
      );
    } else if (hint === 'nothing') {
      notify(res.removed ? t('region.removed', { n: res.removed }) : t('region.nothingThere'), 'info', 3500);
    } else if (['flat', 'sharp', 'natural'].includes(hint) && !res.added) {
      // Vorzeichen ohne Note: nichts geändert – sagen, statt „übernommen“ zu melden
      notify(t('region.noNoteForAcc'), 'warning', 7000);
    } else {
      notify(t('region.corrected'), 'success', 3000);
    }
  } catch (err) {
    notify(String(err), 'error', 8000);
  } finally {
    hideRegionMenu();
  }
}

// ====================================================================== Rückgängig / Wiederholen
function setHistory(res) {
  $('#btn-undo').disabled = !res?.canUndo;
  $('#btn-redo').disabled = !res?.canRedo;
}

/** Strg+Z (redo = false) bzw. Strg+Umschalt+Z / Strg+Y (redo = true). */
async function undoRedo(redo) {
  if (!state.result || busyHistory) return;
  busyHistory = true;
  try {
    const res = await busy(() => api.undoRedo(state.result.jobId, redo));
    if (!res) {
      notify(t(redo ? 'history.nothingRedo' : 'history.nothingUndo'), 'info', 2500);
      return;
    }
    state.result.report = res.report;
    setHistory(res);
    renderSummary();
    renderPageTabs();
    showPage(res.page, { keepView: res.page === state.pageIndex });
    notify(t(redo ? 'history.redone' : 'history.undone'), 'success', 2000);
  } catch (err) {
    notify(String(err), 'error', 8000);
  } finally {
    busyHistory = false;
  }
}
let busyHistory = false;

// ====================================================================== Note bearbeiten
let noteSel = null; // { n, i, head, at }
const VALUE_HINT = { whole: 'Whole', half: 'Half', quarter: 'Quarter', eighth: 'Eighth', '16th': 'Sixteenth' };

function showNoteMenu(i, at, p) {
  hideRegionMenu();
  const page = state.result.report.pages[state.pageIndex];
  const n = page.notes?.[i];
  if (!n) return;
  // angeklickter Kopf (bei Akkorden der nächstgelegene)
  let head = 0;
  if (p && n.ys.length > 1) {
    let best = Infinity;
    n.ys.forEach((y, j) => {
      if (Math.abs(y - p.y) < best) {
        best = Math.abs(y - p.y);
        head = j;
      }
    });
  }
  noteSel = { n, i, head, at };
  $('#note-value-row').hidden = false;
  $('#note-menu [data-note="erase"] [data-i18n]').textContent = t('note.delete');
  $('#note-glyph').textContent = valueGlyph(n.base, n.dots, n.rest);
  $('#note-title').textContent = valueName(n) + (n.rest ? '' : ` · ${n.names.join(' ')}`);
  $('#note-sub').textContent = t('note.voiceMeasure', { v: n.voice, m: n.measure + 1 }) + (n.fixed ? ` · ${t('note.fixed')}` : '');
  $('#note-bad').hidden = !n.bad;
  $('#note-bad').textContent = t('note.badMeasure');
  $('#note-pitch-row').hidden = n.rest;
  for (const b of document.querySelectorAll('#note-value-row [data-v]')) {
    b.querySelector('.smufl').textContent = valueGlyph(b.dataset.v, 0, n.rest);
    b.title = t(`${n.rest ? 'rest' : 'value'}.${b.dataset.v}`);
    b.classList.toggle('is-current', b.dataset.v === n.base);
  }
  // aktueller Zustand: Punkt und Vorzeichen des angeklickten Kopfes hervorheben
  $('#note-menu [data-note="dot"]').classList.toggle('is-current', n.dots > 0);
  const acc = n.accs?.[head];
  for (const [k, v] of [['sharp', 1], ['flat', -1], ['natural', 0]]) {
    $(`#note-menu [data-note="${k}"]`).classList.toggle('is-current', acc === v);
  }
  placeNoteMenu(at);
}

/** Menü für einen Bogen: nur löschen bzw. Bereich bestimmen. */
function showArcMenu(i, at) {
  hideRegionMenu();
  const a = state.result.report.pages[state.pageIndex].arcs?.[i];
  if (!a) return;
  noteSel = { arc: a, at };
  $('#note-glyph').textContent = '';
  $('#note-title').textContent = t(a.tie ? 'arc.tie' : 'arc.slur');
  $('#note-sub').textContent = '';
  $('#note-bad').hidden = true;
  $('#note-pitch-row').hidden = true;
  $('#note-value-row').hidden = true;
  $('#note-menu [data-note="erase"] [data-i18n]').textContent = t('arc.delete');
  placeNoteMenu(at);
}

function placeNoteMenu(at) {
  const m = $('#note-menu');
  m.hidden = false;
  const r = m.getBoundingClientRect();
  m.style.left = `${Math.max(8, Math.min(at.x + 12, innerWidth - r.width - 8))}px`;
  m.style.top = `${Math.max(8, Math.min(at.y + 12, innerHeight - r.height - 8))}px`;
}

function hideNoteMenu() {
  $('#note-menu').hidden = true;
  noteSel = null;
}

async function onNoteChoice(e) {
  const b = e.target.closest('[data-note], [data-v]');
  if (!b || !noteSel) return;
  if (noteSel.arc) {
    const { arc: a, at } = noteSel;
    const what = b.dataset.note;
    hideNoteMenu();
    const [bx, by, bw, bh] = a.bbox;
    if (what === 'erase') {
      // kleiner Bereich um die Mitte des Bogens – so bleiben Noten darunter stehen
      const cx = (a.x0 + a.x1) / 2, cy = by + bh / 2, d = 3;
      return applyHint({ x: cx - d, y: cy - d, w: 2 * d, h: 2 * d }, 'erase');
    }
    if (what === 'region') return showRegionMenu({ x: bx, y: by, w: bw, h: bh }, at);
    return;
  }
  const { n, head, at } = noteSel;
  const il = state.result.report.pages[state.pageIndex].interline ?? 20;
  const [bx, by, bw, bh] = n.bbox;
  const box = { x: bx, y: by, w: bw, h: bh };
  // nur der angeklickte Kopf bzw. alle Köpfe der Note
  const one = n.rest ? box : { x: n.x - 0.6 * il, y: n.ys[head] - 0.45 * il, w: 1.2 * il, h: 0.9 * il };
  const all = n.rest
    ? box
    : { x: n.x - 0.6 * il, y: Math.min(...n.ys) - 0.45 * il, w: 1.2 * il, h: Math.max(...n.ys) - Math.min(...n.ys) + 0.9 * il };
  const what = b.dataset.note;
  if (what === 'close') return hideNoteMenu();
  hideNoteMenu();
  if (b.dataset.v) return applyHint(all, `${n.rest ? 'rest' : 'note'}${VALUE_HINT[b.dataset.v]}`);
  if (what === 'region') return showRegionMenu(box, at);
  if (what === 'erase') return applyHint(box, 'erase');
  if (what === 'dot') return applyHint(all, 'dot');
  return applyHint(one, what); // pitchUp/pitchDown/sharp/flat/natural/accNone
}

/** Liste der erkannten Texte: Sätze (mit Rolle) bzw. einzelne Wörter ohne Satz. */
function applyLayers() {
  const f = $('#layers');
  const onlyErrors = $('#show-mode').show.value !== 'all';
  // Konfidenz und Legende wirken nur auf die Boxen aller Zeichen
  $('#conf-panel').classList.toggle('is-off', onlyErrors);
  $('#legend-panel').classList.toggle('is-off', onlyErrors);
  $('#conf').disabled = onlyErrors;
  viewer.setLayers({
    notes: f.notes.checked,
    arcs: f.arcs.checked,
    symbols: f.symbols.checked,
    staves: f.staves.checked,
    measures: f.measures.checked,
    homr: f.homr.checked,
    onlyErrors,
  });
}

function applyConfidence() {
  const v = Number($('#conf').value) / 100;
  $('#conf-label').textContent = v >= 1 ? t('conf.all') : t('conf.below', { n: Math.round(v * 100) });
  viewer.setConfidenceMax(v);
}

function showDetails(sym) {
  const box = $('#details');
  if (!sym) {
    box.hidden = true;
    return;
  }
  const page = state.result.report.pages[state.pageIndex];
  const cat = state.result.report.categories.find((c) => c.id === sym.category);
  const conf = confidence(sym);
  const confColor = conf == null ? '#94a3b8' : conf >= 0.75 ? 'var(--clr-agree)' : conf >= 0.5 ? 'var(--clr-partial)' : 'var(--clr-differ)';
  const measure = page.measures.find(
    (m) => sym.x + sym.w / 2 >= m.x && sym.x + sym.w / 2 <= m.x + m.w && sym.y >= m.y && sym.y <= m.y + m.h,
  );
  box.innerHTML = `
    <header>
      <span class="swatch" style="display:inline-block;width:.9rem;height:.9rem;border-radius:.2rem;background:${cat?.color ?? '#666'}"></span>
      <h3>${escapeXml(sym.text ? (roleLabel(sym.role) ?? kindLabel(sym.kind)) : shapeLabel(sym.shape, sym.kind))}</h3>
      <button type="button" class="button btn-ghost icon-only" data-shape="square" data-fallback="✕" id="details-close" title="${t('details.close')}"><span class="msr">close</span></button>
    </header>
    <dl>
      <dt>${t('details.category')}</dt><dd>${escapeXml(categoryLabel(cat) ?? sym.category)}</dd>
      <dt>${t('details.type')}</dt><dd>${escapeXml(kindLabel(sym.kind))}${sym.role ? ` (${escapeXml(roleLabel(sym.role) ?? sym.role)})` : ''}</dd>
      ${sym.text ? `<dt>${t('details.text')}</dt><dd><b>${escapeXml(sym.text)}</b></dd>` : ''}
      <dt>${t('details.shape')}</dt><dd><code>${escapeXml(sym.shape || '–')}</code></dd>
      <dt>${t('details.conf')}</dt><dd>${pct(conf)}<div class="conf-bar"><span style="width:${(conf ?? 0) * 100}%;background:${confColor}"></span></div></dd>
      <dt>${t('details.own')}</dt><dd>${pct(sym.grade)}</dd>
      <dt>${t('details.staff')}</dt><dd>${sym.staff ?? '–'}</dd>
      <dt>${t('details.measure')}</dt><dd>${measure ? escapeXml(measure.number ?? String(measure.index + 1)) : '–'}</dd>
      <dt>${t('details.position')}</dt><dd>${Math.round(sym.x)}, ${Math.round(sym.y)} (${Math.round(sym.w)}×${Math.round(sym.h)} px)</dd>
      <dt>ID</dt><dd>${sym.id}</dd>
    </dl>
    ${sym.abnormal ? `<p class="small">${t('details.abnormal')}</p>` : ''}
    <p class="muted small">${t('details.fix')}</p>`;
  box.hidden = false;
  $('#details-close').onclick = () => viewer.select(null);
}

// ====================================================================== Export
async function openInMusescore() {
  try {
    const name = await api.openInMusescore(state.result.jobId);
    if (isWeb) notify(t('web.openHint', { p: name }), 'info', 9000);
  } catch (e) {
    notify(String(e), 'error', 8000);
  }
}

async function onExportClick(e) {
  const b = e.target.closest('[data-export]');
  if (!b || b.disabled) return;
  $('#export-menu').open = false;
  try {
    if (b.dataset.export === 'folder') return await api.openJobFolder(state.result.jobId);
    if (b.dataset.export === 'musescore') return await openInMusescore();
    const base = state.result.inputName.replace(/\.[^.]+$/, '');
    const dest = await pickSavePath({
      title: t('export.saveTitle'),
      defaultPath: `${base}.musicxml`,
      filters: [{ name: 'MusicXML', extensions: ['musicxml', 'xml'] }],
    });
    if (!dest) return;
    const written = await api.exportMusicxml(state.result.jobId, dest);
    notify(t(isWeb ? 'web.downloaded' : 'export.saved', { p: written }), 'success', 6000);
  } catch (err) {
    notify(String(err), 'error', 8000);
  }
}

// ====================================================================== Einstellungen
function initSettingsDialog() {
  const dlg = $('#settings-dialog');
  const f = $('#settings-form');

  $('#btn-settings').addEventListener('click', async () => {
    const s = state.settings;
    f.musescorePath.value = s.musescorePath ?? '';
    f.language.value = s.language ?? 'auto';
    api.modelStatus().then((m) => {
      $('#model-status').textContent = !m.latinReady
        ? t('settings.modelsLater')
        : !m.cyrillicReady
          ? t('settings.cyrillicMissing')
          : t('settings.modelsReady');
    }).catch(() => {});
    showFound();
    showAbout();
    dlg.showModal();
  });
  $('#settings-cancel').addEventListener('click', () => dlg.close());

  f.addEventListener('click', async (e) => {
    const b = e.target.closest('[data-browse]');
    if (!b) return;
    const path = await pickFile({ title: t('settings.pickProgram') });
    if (path) f[b.dataset.browse].value = path;
  });

  f.addEventListener('submit', async (e) => {
    e.preventDefault();
    const val = (n) => f[n].value.trim() || null;
    state.settings = {
      ...state.settings,
      musescorePath: val('musescorePath'),
      ocr: true,
      cyrillic: true,
      language: f.language.value,
    };
    try {
      state.engines = await api.saveSettings(state.settings);
      renderEngines();
      showFound();
      dlg.close();
      // Sprache sofort umstellen und alles neu zeichnen
      setLang(state.settings.language, state.sysLang);
      applyConfidence();
      if (state.result) {
        renderSummary();
        renderPageTabs();
        showPage(state.pageIndex, { keepView: true });
      }
      renderEngines();
      notify(t('settings.saved'), 'success', 2500);
    } catch (err) {
      notify(t('settings.saveFailed', { e: err }), 'error');
    }
  });

  function showFound() {
    for (const el of f.querySelectorAll('[data-found]')) {
      const tool = state.engines?.[el.dataset.found];
      el.dataset.state = tool ? 'ok' : 'missing';
      el.textContent = tool ? t('engine.found', { p: tool.display }) : t('engine.notFound');
    }
  }
}

// ====================================================================== Einstellungen: Version und Neuerungen
function showAbout() {
  api.appVersion().then((v) => {
    $('#app-version').textContent = v ? t('settings.version', { v }) : t('settings.versionWeb');
  });
  const box = $('#changelog');
  api
    .changelog()
    .then((entries) => {
      box.innerHTML = entries
        .map(
          (e) => `<section>
            <h4>${escapeXml(e.version)} <span class="muted small">${e.date ? escapeXml(new Date(e.date).toLocaleDateString(locale())) : ''}</span></h4>
            <ul>${(e.changes ?? []).map((c) => `<li>${escapeXml(c)}</li>`).join('')}</ul>
          </section>`,
        )
        .join('');
    })
    .catch(() => {
      box.innerHTML = `<p class="muted">${t('info.noChanges')}</p>`;
    });
}

init();
