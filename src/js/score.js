// Notenzeichen (SMuFL, Schrift Bravura) für Kästen, Beschriftungen, Menüs und die Ergebnisansicht.
// Ergebnisansicht: die erkannten Noten werden lagegleich zum Original neu gezeichnet – an
// derselben Stelle, auf denselben Notenlinien –, damit beide Ansichten gemeinsam scrollen.

import { t } from './i18n.js';

export const G = {
  headBreve: '', headWhole: '', headHalf: '', headBlack: '',
  flag8Up: '', flag8Down: '', flag16Up: '', flag16Down: '', flag32Up: '', flag32Down: '',
  dot: '',
  flat: '', natural: '', sharp: '', dsharp: '', dflat: '',
  restBreve: '', restWhole: '', restHalf: '', restQuarter: '', rest8: '', rest16: '', rest32: '',
  clefG: '', clefF: '', clefC: '',
  noteBreve: '', noteWhole: '', noteHalf: '', noteQuarter: '', note8: '', note16: '', note32: '',
  accent: '', staccato: '', tenuto: '', staccatissimo: '', marcato: '', fermata: '',
  trill: '', turn: '', inverted_mordent: '', mordent: '', breath: '', tremolo: '',
};

// Schlüssel: Zeichen, Stufe der Schlüssellinie, kleine 8 (−1 darunter, 1 darüber)
const CLEFS = {
  treble: [G.clefG, 2, 0], bass: [G.clefF, 6, 0], alto: [G.clefC, 4, 0], tenor: [G.clefC, 6, 0], soprano: [G.clefC, 0, 0],
  treble8: [G.clefG, 2, -1], treble8up: [G.clefG, 2, 1], bass8: [G.clefF, 6, -1],
};

/** Stufen der Tonart-Vorzeichen (über der untersten Linie) je Schlüssel – wie Clef::key_places. */
function keyPlaces(clef, key) {
  const flats = key < 0;
  const list = flats ? [4, 7, 3, 6, 2, 5, 1] : [8, 5, 9, 6, 3, 7, 4];
  const own = {
    bass: list.map((s) => s - 2), bass8: list.map((s) => s - 2), alto: list.map((s) => s - 1),
    tenor: flats ? list.map((s) => s + 1) : [2, 6, 3, 7, 4, 8, 5],
    soprano: flats ? [6, 2, 5, 1, 4, 0, 3] : [3, 7, 4, 8, 5, 2, 6],
  }[clef];
  return (own ?? list).slice(0, Math.abs(key));
}

const NOTE_OF = { breve: G.noteBreve, whole: G.noteWhole, half: G.noteHalf, quarter: G.noteQuarter, eighth: G.note8, '16th': G.note16, '32nd': G.note32 };
const REST_OF = { breve: G.restBreve, whole: G.restWhole, half: G.restHalf, quarter: G.restQuarter, eighth: G.rest8, '16th': G.rest16, '32nd': G.rest32 };
const HEAD_OF = { breve: G.headBreve, whole: G.headWhole, half: G.headHalf };
const FLAGS = { eighth: 1, '16th': 2, '32nd': 3 };
const ACC_OF = { 2: G.dsharp, 1: G.sharp, 0: G.natural, '-1': G.flat, '-2': G.dflat };

/** Zeichen für einen Notenwert (Note oder Pause) inkl. Punkte – für Beschriftungen und Knöpfe. */
export function valueGlyph(base, dots = 0, rest = false) {
  return (rest ? REST_OF : NOTE_OF)[base] + (dots ? ' ' + G.dot.repeat(dots) : '');
}

/** Name eines Notenwerts („punktierte Halbe“). */
export function valueName(n) {
  const name = t(`${n.rest ? 'rest' : 'value'}.${n.base}`);
  const dotted = n.dots === 1 ? t('value.dotted') : n.dots === 2 ? t('value.doubleDotted') : '';
  const s = `${dotted}${name}`;
  const full = s.charAt(0).toUpperCase() + s.slice(1);
  return n.grace ? `${t('value.grace')} (${full})` : full;
}

const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);

/** Bogen als Pfad (Bauch über bzw. unter der Verbindungslinie der Enden). */
export function arcPath(a, il, fill = false) {
  const [, by, , bh] = a.bbox;
  const apex = a.above ? by : by + bh;
  const mx = (a.x0 + a.x1) / 2;
  const cy = 2 * apex - (a.y0 + a.y1) / 2;
  if (!fill) return `M${a.x0.toFixed(1)} ${a.y0.toFixed(1)} Q${mx.toFixed(1)} ${cy.toFixed(1)} ${a.x1.toFixed(1)} ${a.y1.toFixed(1)}`;
  // gefüllt: in der Mitte dicker, wie gestochen
  const d = (a.above ? 1 : -1) * il * 0.22;
  return `M${a.x0.toFixed(1)} ${a.y0.toFixed(1)} Q${mx.toFixed(1)} ${cy.toFixed(1)} ${a.x1.toFixed(1)} ${a.y1.toFixed(1)} Q${mx.toFixed(1)} ${(cy + d).toFixed(1)} ${a.x0.toFixed(1)} ${a.y0.toFixed(1)}Z`;
}

/** Bögen mit breiter, unsichtbarer Trefferfläche. */
function arcsSvg(page, fill) {
  const il = page.interline ?? 20;
  const out = ['<g class="g-arcs">'];
  (page.arcs ?? []).forEach((a, i) => {
    out.push(`<path class="arc${a.tie ? ' is-tie' : ''}" d="${arcPath(a, il, fill)}"/>`);
    out.push(`<path class="arc-hit" data-a="${i}" d="${arcPath(a, il)}" stroke-width="${il * 0.8}"/>`);
  });
  out.push('</g>');
  return out.join('');
}

/** Kästen um ganze Noten und um Bögen (für die Original-Ansicht – nur Kästen, das Scanbild bleibt frei). */
export function notesOverlay(page) {
  const il = page.interline ?? 20;
  const out = ['<g class="g-notes">'];
  (page.notes ?? []).forEach((n, i) => {
    const [x, y, w, h] = n.bbox;
    const cls = ['note', n.rest ? 'is-rest' : '', n.bad ? 'is-bad' : '', n.fixed ? 'is-fixed' : ''].join(' ');
    out.push(`<rect class="${cls}" data-n="${i}" x="${x}" y="${y}" width="${w}" height="${h}" rx="${il * 0.2}"/>`);
  });
  out.push('</g><g class="g-arcs">');
  (page.arcs ?? []).forEach((a, i) => {
    const [x, y, w, h] = a.bbox;
    out.push(`<rect class="arc-box arc-hit${a.tie ? ' is-tie' : ''}" data-a="${i}" x="${x}" y="${y}" width="${Math.max(w, 1)}" height="${Math.max(h, 1)}" rx="${il * 0.2}"/>`);
  });
  out.push('</g>');
  return out.join('');
}

/** Lagegleiche Neuzeichnung der erkannten Musik (Ergebnisansicht). */
export function resultContent(page) {
  const out = [];
  const glyph = (ch, x, y, size, cls = '') => out.push(`<text class="smufl ${cls}" x="${x.toFixed(1)}" y="${y.toFixed(1)}" font-size="${(size * 4).toFixed(1)}">${ch}</text>`);
  const line = (x1, y1, x2, y2, cls) => out.push(`<line class="${cls}" x1="${x1.toFixed(1)}" y1="${y1.toFixed(1)}" x2="${x2.toFixed(1)}" y2="${y2.toFixed(1)}"/>`);
  const geo = (k, x) => {
    const st = page.staves[k];
    const lineY = (l) => {
      const pts = st.lines[l] ?? [];
      if (!pts.length) return st.top + (l * (st.bottom - st.top)) / 4;
      let p0 = pts[0];
      for (const p of pts) {
        if (p[0] >= x) {
          const f = p[0] === p0[0] ? 0 : (x - p0[0]) / (p[0] - p0[0]);
          return p0[1] + f * (p[1] - p0[1]);
        }
        p0 = p;
      }
      return p0[1];
    };
    const bottom = lineY(4);
    const half = (bottom - lineY(0)) / 8;
    return { bottom, half, il: 2 * half }; // Linienabstand je Zeile (Zeilen können verschieden groß sein)
  };
  // kleine 8 unter (−1) bzw. über (1) dem Schlüssel
  const eight = (oct, x, g, size) => {
    if (oct) out.push(`<text class="r-words" x="${(x - size * 0.4).toFixed(1)}" y="${(oct < 0 ? g.bottom + size * 3.1 : g.bottom - 8 * g.half - size * 1.7).toFixed(1)}" font-size="${(size * 1.5).toFixed(1)}">8</text>`);
  };
  const info = (k) => (page.staffInfo ?? [])[k] ?? { clef: 'treble', key: 0 };

  // Notenlinien, Klammern, Schlüssel, Tonart, Taktart
  out.push('<g class="r-staves">');
  page.staves.forEach((st, k) => {
    for (let l = 0; l < 5; l++) {
      const a = geo(k, st.left), b = geo(k, st.right);
      line(st.left, a.bottom - (4 - l) * 2 * a.half, st.right, b.bottom - (4 - l) * 2 * b.half, 'r-line');
    }
    const inf = info(k);
    const g0 = geo(k, st.left);
    const il = g0.il;
    let cx = st.left + il * 0.6;
    const clef = CLEFS[inf.clef] ?? CLEFS.treble;
    glyph(clef[0], cx, g0.bottom - clef[1] * g0.half, il, 'r-clef');
    eight(clef[2], cx + il * 1.2, g0, il);
    for (const [x, c] of inf.clefChanges ?? []) {
      const [ch, line, oct] = CLEFS[c] ?? CLEFS.treble;
      const g = geo(k, x);
      glyph(ch, x - 0.9 * g.il, g.bottom - line * g.half, 0.75 * g.il, 'r-clef');
      eight(oct, x, g, 0.8 * g.il);
    }
    // Tonartwechsel in der Zeile: Auflösungszeichen für die alte, dann die neue Tonart
    let oldKey = inf.key;
    for (const [x, key] of inf.keyChanges ?? []) {
      const g = geo(k, x);
      const clefAt = (inf.clefChanges ?? []).filter((c) => c[0] < x + 2 * g.il).pop()?.[1] ?? inf.clef;
      const places = (n) => keyPlaces(clefAt, n);
      const keep = oldKey * key > 0 ? Math.min(Math.abs(oldKey), Math.abs(key)) : 0;
      const signs = [...places(oldKey).slice(keep).map((s) => [G.natural, s]), ...places(key).map((s) => [key > 0 ? G.sharp : G.flat, s])];
      signs.forEach(([ch, s], i) => glyph(ch, x + g.il * (0.6 + i * 0.9), g.bottom - s * g.half, g.il));
      oldKey = key;
    }
    // Oktavzeichen mit gestrichelter Linie
    for (const [x0, x1, shift, y] of inf.ottavas ?? []) {
      out.push(`<text class="r-words" x="${(x0 + 0.6 * il).toFixed(1)}" y="${(y + 0.5 * il).toFixed(1)}" font-size="${(il * 1.5).toFixed(1)}">8${shift > 0 ? 'va' : 'vb'}</text>`);
      out.push(`<line class="r-line" stroke-dasharray="${(il * 0.6).toFixed(1)}" x1="${(x0 + 3.2 * il).toFixed(1)}" y1="${y.toFixed(1)}" x2="${x1.toFixed(1)}" y2="${y.toFixed(1)}"/>`);
    }
    const order = keyPlaces(inf.clef, inf.key);
    for (let i = 0; i < Math.abs(inf.key); i++) {
      glyph(inf.key > 0 ? G.sharp : G.flat, cx + il * (3.2 + i * 1.0), g0.bottom - order[i] * g0.half, il);
    }
    cx += il * (3.4 + Math.abs(inf.key) * 1.0);
    // Taktart wie im Export: Zeichen (C/¢) oder Zahlen – nur im ersten System der Seite
    const m0 = (page.measures ?? [])[0];
    const firstSystem = !m0 || (st.top >= m0.y - il && st.bottom <= m0.y + m0.h + il);
    if (!firstSystem) {
      // nichts
    } else if (inf.timeSymbol === 'cut' || inf.timeSymbol === 'common') {
      glyph(inf.timeSymbol === 'cut' ? '' : '', cx, g0.bottom - 4 * g0.half, il);
    } else if (inf.time) {
      const digits = (n) => String(n).split('').map((d) => String.fromCharCode(0xe080 + Number(d))).join('');
      glyph(digits(inf.time[0]), cx, g0.bottom - 6 * g0.half, il);
      glyph(digits(inf.time[1]), cx, g0.bottom - 2 * g0.half, il);
    }
    // Akkolade/Klammer und Systemstrich
    if (inf.group) {
      const [first, last, kind] = inf.group;
      const a = page.staves[first], b = page.staves[last];
      const x = Math.min(a.left, b.left) - il * 0.8;
      if (kind === 'brace') {
        const h = b.bottom - a.top;
        const m = (a.top + b.bottom) / 2;
        out.push(`<path class="r-brace" d="M${x + il * 0.6} ${a.top} C${x - il * 0.4} ${a.top + h * 0.15} ${x + il * 0.6} ${m - h * 0.1} ${x - il * 0.3} ${m} C${x + il * 0.6} ${m + h * 0.1} ${x - il * 0.4} ${b.bottom - h * 0.15} ${x + il * 0.6} ${b.bottom}"/>`);
      } else {
        line(x + il * 0.3, a.top - il * 0.3, x + il * 0.3, b.bottom + il * 0.3, 'r-bracket');
      }
    }
  });
  out.push('</g>');

  // Taktstriche je Notenzeile
  out.push('<g class="r-bars">');
  for (const m of page.measures ?? []) {
    for (const st of page.staves) {
      if (st.bottom < m.y || st.top > m.y + m.h) continue;
      line(m.x + m.w, st.top, m.x + m.w, st.bottom, 'r-bar');
    }
  }
  out.push('</g>');

  // Balken wie MuseScore: Achtel und kürzer innerhalb einer Zählzeitgruppe (bei 4/4, 2/2, ¢, C: je
  // halbe Note, bei 3/4, 2/4: je Viertel, bei 6/8: je punktierte Viertel), ohne Pause dazwischen
  const notes = page.notes ?? [];
  const groupLen = (k) => {
    const inf = info(k);
    if (inf.timeSymbol) return 2;
    const [b, d] = inf.time ?? [4, 4];
    if (d === 8 && b % 3 === 0) return 1.5;
    if (d === 4 && b === 4) return 2;
    if (d === 2) return 2;
    return 1;
  };
  const beamOf = new Map(); // Notenindex → Gruppe
  {
    const byVoice = new Map();
    notes.forEach((n, i) => {
      if (n.grace) return;
      const key = `${n.staff}:${n.measure}:${n.voice}`;
      if (!byVoice.has(key)) byVoice.set(key, []);
      byVoice.get(key).push(i);
    });
    for (const idx of byVoice.values()) {
      idx.sort((a, b) => notes[a].onset - notes[b].onset);
      let cur = [];
      const flush = () => {
        if (cur.length >= 2) cur.forEach((i) => beamOf.set(i, cur));
        cur = [];
      };
      for (const i of idx) {
        const n = notes[i];
        const beamable = !n.rest && FLAGS[n.base];
        const g = groupLen(n.staff);
        const prev = cur.length ? notes[cur[cur.length - 1]] : null;
        const sameGroup = prev && Math.floor((prev.onset + 1e-6) / g) === Math.floor((n.onset + 1e-6) / g) && Math.abs(prev.onset + prev.dur - n.onset) < 1e-6;
        if (!beamable) {
          flush();
          continue;
        }
        if (!sameGroup) flush();
        cur.push(i);
      }
      flush();
    }
  }
  // Hälse der Balkengruppen: gemeinsame Richtung, Halsenden auf einer (leicht schrägen) Geraden
  const stemEnd = new Map();
  for (const grp of new Set(beamOf.values())) {
    const ns = grp.map((i) => notes[i]);
    const up = ns.filter((n) => n.up).length * 2 >= ns.length;
    const g0 = geo(ns[0].staff, ns[0].x);
    const il = g0.il;
    const pts = ns.map((n) => {
      const { bottom, half } = geo(n.staff, n.x);
      const ys = n.steps.map((s) => bottom - s * half);
      const hw = il * 1.18;
      const sx = up ? n.x - hw / 2 + hw - il * 0.06 : n.x - hw / 2 + il * 0.06;
      return { sx, near: up ? Math.min(...ys) : Math.max(...ys) };
    });
    const first = pts[0], last = pts[pts.length - 1];
    const dx = last.sx - first.sx || 1;
    let slope = (last.near - first.near) / dx;
    slope = Math.max(-0.12, Math.min(0.12, slope));
    const minLen = il * 2.8;
    let y0 = up ? Math.min(...pts.map((p) => p.near - minLen - slope * (p.sx - first.sx))) : Math.max(...pts.map((p) => p.near + minLen - slope * (p.sx - first.sx)));
    grp.forEach((i, j) => stemEnd.set(i, { up, sx: pts[j].sx, tip: y0 + slope * (pts[j].sx - first.sx) }));
    // Balken: Hauptbalken über die Gruppe, weitere für Sechzehntel usw.
    const th = il * 0.48, gap = il * 0.75, dir = up ? 1 : -1;
    const bar = (xa, xb, level, cls) => {
      const ya = y0 + slope * (xa - first.sx) + dir * level * gap;
      const yb = y0 + slope * (xb - first.sx) + dir * level * gap;
      out.push(`<path class="r-beam ${cls}" d="M${xa.toFixed(1)} ${ya.toFixed(1)} L${xb.toFixed(1)} ${yb.toFixed(1)} L${xb.toFixed(1)} ${(yb + dir * th).toFixed(1)} L${xa.toFixed(1)} ${(ya + dir * th).toFixed(1)}Z"/>`);
    };
    const bad = ns.some((n) => n.bad) ? 'is-bad' : '';
    bar(first.sx, last.sx, 0, bad);
    for (let level = 1; level < 3; level++) {
      for (let j = 0; j < ns.length; j++) {
        if ((FLAGS[ns[j].base] ?? 0) <= level) continue;
        const next = j + 1 < ns.length && (FLAGS[ns[j + 1].base] ?? 0) > level;
        const prev = j > 0 && (FLAGS[ns[j - 1].base] ?? 0) > level;
        if (next) bar(pts[j].sx, pts[j + 1].sx, level, bad);
        else if (!prev) {
          // Teilbalken zur Nachbarnote hin
          const toLeft = j === ns.length - 1;
          bar(toLeft ? pts[j].sx - il * 1.1 : pts[j].sx, toLeft ? pts[j].sx : pts[j].sx + il * 1.1, level, bad);
        }
      }
    }
  }

  // Noten und Pausen
  out.push('<g class="r-notes">');
  notes.forEach((n, i) => {
    const { bottom, half, il: full } = geo(n.staff, n.x);
    const il = n.grace ? full * 0.62 : full; // Vorschlagsnoten klein
    const cls = n.bad ? 'is-bad' : '';
    out.push(`<g class="r-note ${cls}" data-n="${i}">`);
    if (n.rest) {
      const mid = bottom - 4 * half;
      const y = n.base === 'whole' ? mid - 2 * half : mid;
      glyph(REST_OF[n.base] ?? G.restQuarter, n.x - il * 0.5, y, il);
      for (let d = 0; d < n.dots; d++) glyph(G.dot, n.x + il * (0.9 + d * 0.5), mid - half, il);
    } else {
      const hw = il * 1.18; // Kopfbreite
      const x0 = n.x - hw / 2;
      const head = HEAD_OF[n.base] ?? G.headBlack;
      const ys = n.steps.map((s) => bottom - s * half);
      const be = stemEnd.get(i);
      const up = be ? be.up : n.up;
      // Sekunden im Akkord: Kopf auf die andere Halsseite
      const shift = new Array(n.steps.length).fill(0);
      const order = n.steps.map((s, j) => [s, j]).sort((a, b) => (up ? a[0] - b[0] : b[0] - a[0]));
      for (let q = 1; q < order.length; q++) {
        if (Math.abs(order[q][0] - order[q - 1][0]) === 1 && shift[order[q - 1][1]] === 0) shift[order[q][1]] = up ? hw - il * 0.08 : -(hw - il * 0.08);
      }
      n.steps.forEach((s, j) => {
        const y = ys[j];
        const hx = x0 + shift[j];
        glyph(head, hx, y, il);
        // Hilfslinien
        for (let l = -2; l >= s; l -= 2) line(hx - il * 0.3, bottom - l * half, hx + hw + il * 0.3, bottom - l * half, 'r-ledger');
        for (let l = 10; l <= s; l += 2) line(hx - il * 0.3, bottom - l * half, hx + hw + il * 0.3, bottom - l * half, 'r-ledger');
        // Punkte (auf einer Linie: in den Zwischenraum darüber)
        const dy = s % 2 === 0 ? -half : 0;
        for (let d = 0; d < n.dots; d++) glyph(G.dot, x0 + Math.max(0, shift[j]) + hw + il * (0.35 + d * 0.5), y + dy, il);
        // Vorzeichen
        const a = n.accs?.[j];
        if (a != null) glyph(ACC_OF[a], x0 + Math.min(0, shift[j]) - il * 1.15, y, il);
      });
      // Hals; Fähnchen nur ohne Balken
      if (!['whole', 'breve'].includes(n.base)) {
        const top = Math.min(...ys), bot = Math.max(...ys);
        const flags = FLAGS[n.base] ?? 0;
        if (be) {
          line(be.sx, up ? bot : top, be.sx, be.tip, 'r-stem');
        } else {
          const len = il * (3.5 + Math.max(0, flags - 1) * 0.75);
          if (up) {
            const sx = x0 + hw - il * 0.06;
            line(sx, bot, sx, top - len, 'r-stem');
            if (flags) glyph([G.flag8Up, G.flag16Up, G.flag32Up][flags - 1], sx - il * 0.06, top - len, il);
          } else {
            const sx = x0 + il * 0.06;
            line(sx, top, sx, bot + len, 'r-stem');
            if (flags) glyph([G.flag8Down, G.flag16Down, G.flag32Down][flags - 1], sx - il * 0.06, bot + len, il);
          }
        }
      }
      // Artikulation über/unter der Note
      (n.notations ?? []).forEach((a, j) => {
        const ch = G[a];
        if (!ch) return;
        if (a === 'breath') {
          // Atemzeichen: über der Zeile, hinter der Note
          if (n.voice !== 2) glyph(ch, n.x + il * 1.7, bottom - 8 * half + il * 0.3, il, 'r-art');
          return;
        }
        // Fermate über bzw. unter dem System, sonst dicht an den Kopf – gegenüber vom Hals
        const outside = a === 'fermata';
        const above = outside ? n.voice !== 2 : !up;
        const top = outside ? Math.min(...ys, bottom - 8 * half) - il * 0.8 : Math.min(...ys) - il * 0.9;
        const low = outside ? Math.max(...ys, bottom) + il * 1.6 : Math.max(...ys) + il * 1.3;
        const y = above ? top - il * j : low + il * j;
        glyph(ch, n.x - il * 0.5, y, il, 'r-art');
      });
    }
    // Liedtext unter der Zeile (je Strophe eine Reihe)
    for (const [verse, text, syl] of n.lyrics ?? []) {
      const y = bottom + il * (2.6 + 1.7 * (verse - 1));
      const dash = syl === 'begin' || syl === 'middle' ? ' -' : '';
      out.push(`<text class="r-lyric" x="${n.x.toFixed(1)}" y="${y.toFixed(1)}" font-size="${(il * 1.45).toFixed(1)}">${esc(text)}${dash}</text>`);
    }
    // Trefferfläche (anklicken)
    const [bx, by, bw, bh] = n.bbox;
    out.push(`<rect class="r-hit" data-n="${i}" x="${bx}" y="${by}" width="${bw}" height="${bh}"/>`);
    out.push('</g>');
  });
  out.push('</g>');

  // Dynamik (unter der Zeile) und Texte (über der Zeile)
  out.push('<g class="r-dirs">');
  const DYN = { p: '', m: '', f: '', r: '', s: '', z: '' };
  for (const [k, x, kind, text] of page.directions ?? []) {
    const { bottom, half, il } = geo(k, x);
    if (kind === 'dynamics') {
      const ch = [...text].map((c) => DYN[c] ?? '').join('');
      if (ch) glyph(ch, x - il * 0.5, bottom + il * 2.2, il, 'r-dyn');
    } else {
      out.push(`<text class="r-words" x="${x.toFixed(1)}" y="${(bottom - 8 * half - il * 1.2).toFixed(1)}" font-size="${(il * 1.3).toFixed(1)}">${esc(text)}</text>`);
    }
  }
  out.push('</g>');
  out.push(arcsSvg(page, true));
  return out.join('');
}

/** Tooltip-Text eines Bogens. */
export function arcText(a) {
  return `<b>${t(a.tie ? 'arc.tie' : 'arc.slur')}</b><br><span class="muted">${t('note.clickToEdit')}</span>`;
}

/** Tooltip-Text einer Note. */
export function noteText(n) {
  const what = valueName(n);
  const pitch = n.rest ? '' : ` · ${esc(n.names.join(' '))}`;
  const bad = n.bad ? `<br><span class="clr-danger">${t('note.badMeasure')}</span>` : '';
  return `<b>${what}</b>${pitch}<br>${t('note.voiceMeasure', { v: n.voice, m: n.measure + 1 })}${bad}<br><span class="muted">${t('note.clickToEdit')}</span>`;
}
