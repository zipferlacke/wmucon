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
  return s.charAt(0).toUpperCase() + s.slice(1);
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

/** Kästen um ganze Noten mit Notenwert darüber (für die Original-Ansicht). */
export function notesOverlay(page) {
  const il = page.interline ?? 20;
  const out = ['<g class="g-notes">'];
  (page.notes ?? []).forEach((n, i) => {
    const [x, y, w, h] = n.bbox;
    const cls = ['note', n.rest ? 'is-rest' : '', n.bad ? 'is-bad' : '', n.fixed ? 'is-fixed' : ''].join(' ');
    out.push(`<rect class="${cls}" data-n="${i}" x="${x}" y="${y}" width="${w}" height="${h}" rx="${il * 0.2}"/>`);
    const above = n.rest || n.up || n.voice !== 2;
    const ly = above ? y - il * 0.35 : y + h + il * 1.9;
    out.push(`<text class="note-label${n.bad ? ' is-bad' : ''}" x="${x + w / 2}" y="${ly}" font-size="${il * 2.2}">${valueGlyph(n.base, n.dots, n.rest)}</text>`);
  });
  out.push('</g>');
  out.push(arcsSvg(page, false));
  return out.join('');
}

/** Lagegleiche Neuzeichnung der erkannten Musik (Ergebnisansicht). */
export function resultContent(page) {
  const il = page.interline ?? 20;
  const fs = il * 4; // SMuFL: 1 em = 4 Linienabstände
  const out = [];
  const glyph = (ch, x, y, cls = '') => out.push(`<text class="smufl ${cls}" x="${x.toFixed(1)}" y="${y.toFixed(1)}" font-size="${fs}">${ch}</text>`);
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
    return { bottom, half: (bottom - lineY(0)) / 8 };
  };

  // Notenlinien (gerade, über die erkannte Länge)
  out.push('<g class="r-staves">');
  page.staves.forEach((st, k) => {
    for (let l = 0; l < 5; l++) {
      const a = geo(k, st.left), b = geo(k, st.right);
      line(st.left, a.bottom - (4 - l) * 2 * a.half, st.right, b.bottom - (4 - l) * 2 * b.half, 'r-line');
    }
    // Schlüssel und Tonart
    const info = (page.staffInfo ?? [])[k] ?? { clef: 'treble', key: 0 };
    const g0 = geo(k, st.left);
    const cx = st.left + il * 0.6;
    const clef = { treble: [G.clefG, 2], bass: [G.clefF, 6], alto: [G.clefC, 4] }[info.clef] ?? [G.clefG, 2];
    glyph(clef[0], cx, g0.bottom - clef[1] * g0.half, 'r-clef');
    const off = { treble: 0, bass: -2, alto: -1 }[info.clef] ?? 0;
    const order = info.key > 0 ? [8, 5, 9, 6, 3, 7, 4] : [4, 7, 3, 6, 2, 5, 1];
    for (let i = 0; i < Math.abs(info.key); i++) {
      glyph(info.key > 0 ? G.sharp : G.flat, cx + il * (3.2 + i * 1.0), g0.bottom - (order[i] + off) * g0.half);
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

  // Noten und Pausen
  out.push('<g class="r-notes">');
  (page.notes ?? []).forEach((n, i) => {
    const { bottom, half } = geo(n.staff, n.x);
    const cls = n.bad ? 'is-bad' : '';
    out.push(`<g class="r-note ${cls}" data-n="${i}">`);
    if (n.rest) {
      const mid = bottom - 4 * half;
      const y = n.base === 'whole' ? mid - 2 * half : mid;
      glyph(REST_OF[n.base] ?? G.restQuarter, n.x - il * 0.5, y);
      for (let d = 0; d < n.dots; d++) glyph(G.dot, n.x + il * (0.9 + d * 0.5), mid - half);
    } else {
      const hw = il * 1.18; // Kopfbreite
      const x0 = n.x - hw / 2;
      const head = HEAD_OF[n.base] ?? G.headBlack;
      const ys = n.steps.map((s) => bottom - s * half);
      n.steps.forEach((s, j) => {
        const y = ys[j];
        glyph(head, x0, y);
        // Hilfslinien
        for (let l = -2; l >= s; l -= 2) line(x0 - il * 0.3, bottom - l * half, x0 + hw + il * 0.3, bottom - l * half, 'r-ledger');
        for (let l = 10; l <= s; l += 2) line(x0 - il * 0.3, bottom - l * half, x0 + hw + il * 0.3, bottom - l * half, 'r-ledger');
        // Punkte (auf einer Linie: in den Zwischenraum darüber)
        const dy = s % 2 === 0 ? -half : 0;
        for (let d = 0; d < n.dots; d++) glyph(G.dot, x0 + hw + il * (0.35 + d * 0.5), y + dy);
        // Vorzeichen
        const a = n.accs?.[j];
        if (a != null) glyph(ACC_OF[a], x0 - il * 1.15, y);
      });
      // Hals und Fähnchen
      if (!['whole', 'breve'].includes(n.base)) {
        const top = Math.min(...ys), bot = Math.max(...ys);
        const flags = FLAGS[n.base] ?? 0;
        const len = il * (3.5 + Math.max(0, flags - 1) * 0.75);
        if (n.up) {
          const sx = x0 + hw - il * 0.06;
          line(sx, bot, sx, top - len, 'r-stem');
          if (flags) glyph([G.flag8Up, G.flag16Up, G.flag32Up][flags - 1], sx - il * 0.06, top - len);
        } else {
          const sx = x0 + il * 0.06;
          line(sx, top, sx, bot + len, 'r-stem');
          if (flags) glyph([G.flag8Down, G.flag16Down, G.flag32Down][flags - 1], sx - il * 0.06, bot + len);
        }
      }
      // Artikulation über/unter der Note
      (n.notations ?? []).forEach((a, j) => {
        const ch = G[a];
        if (!ch) return;
        // Fermate über bzw. unter dem System, sonst dicht an den Kopf – gegenüber vom Hals
        const outside = a === 'fermata';
        const above = outside ? n.voice !== 2 : !n.up;
        const top = outside ? Math.min(...ys, bottom - 8 * half) - il * 0.8 : Math.min(...ys) - il * 0.9;
        const low = outside ? Math.max(...ys, bottom) + il * 1.6 : Math.max(...ys) + il * 1.3;
        const y = above ? top - il * j : low + il * j;
        glyph(ch, n.x - il * 0.5, y, 'r-art');
      });
    }
    // Trefferfläche (anklicken)
    const [bx, by, bw, bh] = n.bbox;
    out.push(`<rect class="r-hit" data-n="${i}" x="${bx}" y="${by}" width="${bw}" height="${bh}"/>`);
    out.push('</g>');
  });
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
