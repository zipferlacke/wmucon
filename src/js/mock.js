// Beispieldaten für die Browser-Vorschau (ohne Tauri). Erzeugt eine künstliche
// Notenseite als SVG-Bild und einen dazu passenden Bericht im Format des Rust-Backends.

const CATEGORIES = [
  { id: 'notes', label: 'Noten', color: '#2563eb' },
  { id: 'stems', label: 'Hälse, Fähnchen & Balken', color: '#0891b2' },
  { id: 'rests', label: 'Pausen', color: '#16a34a' },
  { id: 'accidentals', label: 'Vorzeichen & Tonart', color: '#0ea5e9' },
  { id: 'clefs', label: 'Schlüssel', color: '#9333ea' },
  { id: 'time', label: 'Taktart', color: '#c026d3' },
  { id: 'barlines', label: 'Taktstriche & Klammern', color: '#6b7280' },
  { id: 'dots', label: 'Punkte & Artikulation', color: '#059669' },
  { id: 'expression', label: 'Dynamik & Bögen', color: '#0d9488' },
  { id: 'text', label: 'Text & Liedtext', color: '#4b5563' },
  { id: 'ledgers', label: 'Hilfslinien', color: '#64748b' },
  { id: 'other', label: 'Sonstiges', color: '#78716c' },
];

let seed = 7;
const rnd = () => ((seed = (seed * 16807) % 2147483647) / 2147483647);

function makePage(number, { missStaff = -1 } = {}) {
  const W = 1240, H = 1754, IL = 20;
  const img = [`<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}"><rect width="100%" height="100%" fill="white"/>`];
  if (number === 1) img.push(`<text x="${W / 2}" y="120" font-size="44" text-anchor="middle" font-family="serif">Kleines Menuett</text>`);

  const staves = [], systems = [], symbols = [], measures = [], homrStaves = [];
  let id = 1;
  const sym = (kind, shape, category, x, y, w, h, grade = 0.6 + rnd() * 0.4, extra = {}) =>
    symbols.push({ id: id++, kind, shape, category, grade: +grade.toFixed(3), ctxGrade: +Math.min(1, grade + 0.05).toFixed(3), staff: extra.staff ?? null, systemId: extra.systemId ?? 0, abnormal: !!extra.abnormal, x, y, w, h, text: extra.text ?? null, role: extra.role ?? null });
  if (number === 1) {
    sym('sentence', 'TEXT', 'text', 430, 80, 380, 52, 0.9, { text: 'Kleines Menuett', role: 'Title' });
    sym('word', 'TEXT', 'text', 430, 80, 160, 52, 0.9, { text: 'Kleines' });
    sym('word', 'TEXT', 'text', 610, 80, 200, 52, 0.88, { text: 'Menuett' });
    img.push('<text x="110" y="190" font-size="26" font-style="italic" font-family="serif">Allegretto</text>');
    sym('sentence', 'TEXT', 'text', 108, 168, 120, 28, 0.82, { text: 'Allegretto', role: 'Direction' });
    sym('word', 'TEXT', 'text', 108, 168, 120, 28, 0.82, { text: 'Allegretto' });
  }

  for (let s = 0; s < 6; s++) {
    const top = 220 + s * 240, left = 110, right = W - 90;
    const lines = [];
    for (let l = 0; l < 5; l++) {
      const y = top + l * IL;
      img.push(`<line x1="${left}" y1="${y}" x2="${right}" y2="${y}" stroke="black" stroke-width="2.2"/>`);
      lines.push([[left, y], [right, y + 1]]);
    }
    const bars = [left, 370, 610, 850, right];
    bars.forEach((x) => img.push(`<line x1="${x}" y1="${top}" x2="${x}" y2="${top + 4 * IL}" stroke="black" stroke-width="3"/>`));
    img.push(`<text x="${left + 6}" y="${top + 66}" font-size="92" font-family="serif">𝄞</text>`);

    // diese Zeile „übersieht“ Audiveris
    homrStaves.push({ x: left - 4, y: top - 6, w: right - left + 8, h: 4 * IL + 12, grandStaff: false, foundByAudiveris: s !== missStaff });
    if (s === missStaff) {
      for (let k = 0; k < 10; k++) {
        const x = 170 + k * 100, y = top + 10 + Math.round(rnd() * 6) * 10;
        img.push(`<ellipse cx="${x}" cy="${y}" rx="11" ry="8" transform="rotate(-20 ${x} ${y})"/>`, `<line x1="${x + 10}" y1="${y}" x2="${x + 10}" y2="${y - 62}" stroke="black" stroke-width="2.4"/>`);
      }
      continue;
    }

    const sysId = systems.length + 1, staffId = staves.length + 1;
    staves.push({ id: staffId, systemId: sysId, left, right, top, bottom: top + 4 * IL, lines });
    const stacks = [];
    for (let b = 0; b < 4; b++) stacks.push({ id: measures.length + b + 1, left: bars[b], right: bars[b + 1], abnormal: s === 2 && b === 1 });
    systems.push({ id: sysId, staffIds: [staffId], stacks, top, bottom: top + 4 * IL });
    const ex = { staff: staffId, systemId: sysId };

    sym('clef', 'G_CLEF', 'clefs', left + 4, top - 22, 40, 120, 0.95, ex);
    if (s === 0) {
      img.push(`<text x="${left + 52}" y="${top + 38}" font-size="44" font-weight="bold" font-family="serif">3</text><text x="${left + 52}" y="${top + 78}" font-size="44" font-weight="bold" font-family="serif">4</text>`);
      sym('time-pair', 'TIME_THREE_FOUR', 'time', left + 50, top, 30, 80, 0.9, ex);
    }
    bars.forEach((x, i) => sym('barline', i === 4 && s === 5 ? 'FINAL_BARLINE' : 'THIN_BARLINE', 'barlines', x - 3, top, 6, 4 * IL, 0.9, ex));

    for (let b = 0; b < 4; b++) {
      const status = (s * 4 + b) % 11 === 5 ? 'differ' : (s * 4 + b) % 7 === 3 ? 'partial' : (s * 4 + b) % 13 === 8 ? 'unconfirmed' : 'agree';
      const agreement = { agree: 0.95 + rnd() * 0.05, partial: 0.7, differ: 0.35, unconfirmed: null }[status];
      measures.push({ index: measures.length, number: String(measures.length + 1), systemId: sysId, x: bars[b], y: top - IL, w: bars[b + 1] - bars[b], h: 6 * IL, abnormal: stacks[b].abnormal, agreement, status });

      const n = 3;
      for (let k = 0; k < n; k++) {
        const x = bars[b] + 40 + k * ((bars[b + 1] - bars[b] - 60) / n);
        if (b === 3 && k === 2 && s % 2) {
          img.push(`<text x="${x}" y="${top + 52}" font-size="60" font-family="serif">𝄽</text>`);
          sym('rest', 'QUARTER_REST', 'rests', x, top + 10, 18, 50, 0.4 + rnd() * 0.5, ex);
          continue;
        }
        const step = Math.round(rnd() * 8);
        const y = top + 40 - step * (IL / 2) + 20;
        const half = (s + b + k) % 5 === 0;
        img.push(`<ellipse cx="${x + 11}" cy="${y}" rx="11" ry="8" transform="rotate(-20 ${x + 11} ${y})" ${half ? 'fill="white" stroke="black" stroke-width="3"' : ''}/>`);
        img.push(`<line x1="${x + 21}" y1="${y}" x2="${x + 21}" y2="${y - 62}" stroke="black" stroke-width="2.4"/>`);
        const lowConf = (s + k) % 6 === 0 ? 0.3 + rnd() * 0.15 : undefined;
        sym('head', half ? 'NOTEHEAD_VOID' : 'NOTEHEAD_BLACK', 'notes', x, y - 9, 22, 18, lowConf, ex);
        sym('stem', 'STEM', 'stems', x + 19, y - 62, 4, 62, undefined, ex);
        if (y > top + 4 * IL + 5) {
          img.push(`<line x1="${x - 6}" y1="${top + 5 * IL}" x2="${x + 28}" y2="${top + 5 * IL}" stroke="black" stroke-width="2"/>`);
          sym('ledger', 'LEDGER', 'ledgers', x - 6, top + 5 * IL - 2, 34, 4, undefined, ex);
        }
        if ((s + b + k) % 7 === 2) {
          img.push(`<text x="${x - 24}" y="${y + 12}" font-size="40" font-family="serif">♯</text>`);
          sym('alter', 'SHARP', 'accidentals', x - 24, y - 18, 16, 38, undefined, ex);
        }
        if ((s + b + k) % 9 === 4) {
          img.push(`<circle cx="${x + 32}" cy="${y}" r="3.5"/>`);
          sym('augmentation-dot', 'AUGMENTATION_DOT', 'dots', x + 28, y - 4, 8, 8, undefined, ex);
        }
      }
    }
    if (s === 1) {
      img.push(`<text x="140" y="${top + 140}" font-size="34" font-style="italic" font-weight="bold" font-family="serif">mf</text>`);
      sym('dynamics', 'DYNAMICS_MF', 'expression', 138, top + 112, 42, 34, 0.8, ex);
    }
  }
  img.push('</svg>');
  const image = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(img.join(''))}`;
  // Die „übersehene“ Zeile merken, damit „Bereich prüfen“ sie in der Demo finden kann
  const missed = homrStaves
    .filter((b) => !b.foundByAudiveris)
    .map((b) => {
      const top = b.y + 6;
      const lines = [0, 1, 2, 3, 4].map((l) => [[b.x + 4, top + l * IL], [b.x + b.w - 4, top + l * IL + 1]]);
      return { id: 0, systemId: 0, left: b.x + 4, right: b.x + b.w - 4, top, bottom: top + 4 * IL, lines };
    });
  return {
    image,
    missed,
    page: { number, width: W, height: H, interline: IL, imageKind: 'gray', staves, systems, symbols, measures: measures.map((m) => ({ ...m, status: m.status === 'unconfirmed' ? 'partial' : m.status })), homrStaves: [], homrUsed: false, checks: [{ kind: 'gap', x: W * 0.3, y: IL * 6, w: IL * 4, h: IL * 7, staff: 0, measure: 1, missing: 1 }, { kind: 'unknown', x: W * 0.55, y: IL * 8, w: IL * 1.5, h: IL * 2, staff: 0 }], warnings: number === 2 ? ['Schräglage von 0.4° korrigiert.'] : [] },
  };
}

let missedByPage = [];
function makeResult() {
  const p1 = makePage(1);
  const p2 = makePage(2, { missStaff: 3 });
  missedByPage = [p1.missed, p2.missed];
  const pages = [p1.page, p2.page];
  const count = (st) => pages.reduce((n, p) => n + p.measures.filter((m) => m.status === st).length, 0);
  return {
    jobId: 'demo',
    inputName: 'Beispiel-Menuett.pdf',
    pageImages: [p1.image, p2.image],
    report: {
      categories: CATEGORIES,
      pages,
      warnings: [],
      summary: {
        pages: 2,
        symbols: pages.reduce((n, p) => n + p.symbols.length, 0),
        measures: pages.reduce((n, p) => n + p.measures.length, 0),
        agree: count('agree'), partial: count('partial'), differ: count('differ'), unconfirmed: 0, verseBlock: true, lyricVerses: 1,
        missingStaves: 0,
        homrUsed: false,
      },
    },
  };
}

let settings = { musescorePath: null, ocr: true, cyrillic: true, language: 'auto', textLanguage: 'auto' };
const engines = { musescore: null };
let current = null;
let progressHandler = () => {};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export function onProgress(h) {
  progressHandler = h;
  return () => {};
}

export async function pickFile() {
  return '/home/demo/Noten/Beispiel-Menuett.pdf';
}

export async function invoke(cmd, args) {
  switch (cmd) {
    case 'engine_status': return engines;
    case 'load_settings': return settings;
    case 'save_settings': settings = args.settings; return engines;
    case 'analyze': {
      progressHandler({ stage: 'load', message: 'Lade Datei …', percent: 0 });
      await sleep(300);
      progressHandler({ stage: 'analyze', message: 'Seite 1 von 2 erkannt', percent: 0.5, log: 'Seite 1: 6 Notenzeile(n), Linienabstand 20.0 px' });
      await sleep(300);
      progressHandler({ stage: 'analyze', message: 'Seite 2 von 2 erkannt', percent: 0.95, log: 'Seite 2: 5 Notenzeile(n), Linienabstand 20.0 px – Schräglage von 0.4° korrigiert.' });
      progressHandler({ stage: 'done', message: 'Fertig.', percent: 1 });
      current = makeResult();
      return current;
    }
    case 'recheck_region': {
      await sleep(250);
      const { page, region: r, hint } = args;
      const p = current.report.pages[page];
      const inside = (s) => {
        const cx = (s.left + s.right) / 2, cy = (s.top + s.bottom) / 2;
        return cx >= r.x && cx <= r.x + r.w && cy >= r.y && cy <= r.y + r.h;
      };
      let added = 0, removed = 0;
      if (hint === 'nothing') {
        const n = p.staves.length;
        p.staves = p.staves.filter((s) => !inside(s));
        removed = n - p.staves.length;
      } else {
        const found = missedByPage[page].filter(inside);
        missedByPage[page] = missedByPage[page].filter((s) => !inside(s));
        added = found.length;
        p.staves = [...p.staves, ...found].sort((a, b) => a.top - b.top);
      }
      return { report: current.report, added, removed };
    }
    case 'undo_redo': return null;
    case 'classify_region': return [['sharp', 0.91], ['natural', 0.06]];
    case 'region_notes': return [];
    case 'recheck_regions': await sleep(250); return { report: current.report, added: args.items.length, removed: 0 };
    case 'cancel_analysis': return null;
    case 'open_job_folder': throw new Error('In der Browser-Vorschau nicht verfügbar.');
    case 'open_in_musescore': throw new Error('In der Browser-Vorschau nicht verfügbar.');
    case 'export_musicxml': return args.dest ?? 'Beispiel.musicxml';
    case 'model_status': return { latinReady: false, cyrillicReady: false, dir: '' };
    case 'system_language': return navigator.language;
    default: throw new Error(`Unbekannter Befehl ${cmd}`);
  }
}
