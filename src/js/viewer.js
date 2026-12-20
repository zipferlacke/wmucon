// Zeichnet eine Seite als SVG: das Scanbild, darüber nur Kästen (Takte, Notenzeilen, Noten, Bögen,
// Symbole, Prüfstellen). „Nur Fehler“ zeigt allein, was rot oder orange ist.
// Zoom: Strg/⌘ + Mausrad, Buttons oder Tasten + − 0. Verschieben: ziehen.

import { kindLabel, shapeLabel, statusLabel } from './labels.js';
import { t } from './i18n.js';
import { arcText, noteText, notesOverlay, resultContent } from './score.js';
import { engravePage, linkNotes, staffBox } from './engrave.js';

const SVG_NS = 'http://www.w3.org/2000/svg';
const LOW_CONF = 0.5;

export const confidence = (s) => s.ctxGrade ?? s.grade ?? null;
const pct = (v) => (v == null ? '–' : `${Math.round(v * 100)} %`);

export class Viewer {
  /** @param opts.mode `original` (Bild mit Erkennung) oder `result` (lagegleich neu gezeichnet) */
  constructor(canvas, tooltip, { onSelect, onZoom, onRegion, onCheck, onNote, onArc, mode = 'original' } = {}) {
    this.mode = mode;
    this.onNote = onNote ?? (() => {});
    this.onArc = onArc ?? (() => {});
    this.canvas = canvas;
    this.tooltip = tooltip;
    this.onSelect = onSelect ?? (() => {});
    this.onZoom = onZoom ?? (() => {});
    this.onRegion = onRegion ?? (() => {});
    this.onCheck = onCheck ?? (() => {});
    this.pickHandler = null;
    this.regionMode = false;
    this.zoom = 1;
    this.page = null;
    this.colors = {};
    this.hidden = new Set(); // "kategorie" oder "kategorie|SHAPE"
    this.confMax = 1; // nur Symbole mit Konfidenz < confMax (1 = alle)
    this.selected = null;
    this.#bindEvents();
  }

  /**
   * @param page PageReport  @param imageUrl string|null  @param categories CategoryInfo[]
   * @param opts.keepView Zoom & Scrollposition behalten  @param opts.fresh Indizes neu gefundener Notenzeilen
   */
  setPage(page, imageUrl, categories, { keepView = false, fresh = [], xml = null, pageIndex = 0 } = {}) {
    const view = keepView && this.svg ? { z: this.zoom, sl: this.canvas.scrollLeft, st: this.canvas.scrollTop } : null;
    this.page = page;
    this.colors = Object.fromEntries(categories.map((c) => [c.id, c.color]));
    this.selected = null;
    const { width: W, height: H } = page;

    const parts = [];
    parts.push(`<svg xmlns="${SVG_NS}" class="ov ${this.mode === 'result' ? 'is-result' : ''}" viewBox="0 0 ${W} ${H}">`);
    if (this.mode === 'result') {
      // Ergebnis: Papier, das MusicXML mit Verovio gesetzt (wie in MuseScore), darunter die Prüfstellen.
      // Ohne MusicXML (oder wenn Verovio nicht lädt): eigene, lagegleiche Zeichnung.
      parts.push(`<rect class="r-paper" x="0" y="0" width="${W}" height="${H}"/>`);
      const token = (this.renderToken = (this.renderToken ?? 0) + 1);
      const fallback = () => {
        if (token !== this.renderToken || !this.svg) return;
        this.svg.querySelector('.r-engraved')?.remove();
        this.svg.insertAdjacentHTML('beforeend', checksSvg(page, false) + resultContent(page));
      };
      this.pairs = null;
      if (xml) {
        parts.push('<g class="r-checks"></g><g class="r-engraved"></g>');
        engravePage(xml, pageIndex, page)
          .then(({ svg, area, credits }) => {
            if (token !== this.renderToken || !this.svg) return;
            this.#placeEngraved(svg, page, pageIndex, area, credits);
          })
          .catch((e) => {
            console.warn('Verovio', e);
            fallback();
          });
      } else {
        parts.push(checksSvg(page, false));
        parts.push(resultContent(page));
      }
      parts.push('</svg>');
      this.canvas.innerHTML = parts.join('');
      this.svg = this.canvas.querySelector('svg');
      this.rects = new Map();
      if (view) {
        this.setZoom(view.z);
        this.canvas.scrollLeft = view.sl;
        this.canvas.scrollTop = view.st;
      } else {
        this.fit();
      }
      return;
    }
    if (imageUrl) {
      parts.push(`<image class="page-image" href="${imageUrl}" x="0" y="0" width="${W}" height="${H}" preserveAspectRatio="none"/>`);
    }

    // Notenzeilen: nur ein Kasten je Zeile
    parts.push('<g class="g-staves">');
    page.staves.forEach((st, k) => {
      const pad = (page.interline ?? 20) * 0.5;
      parts.push(`<rect class="staff-box${fresh.includes(k) ? ' is-new' : ''}" data-s="${k}" x="${st.left}" y="${st.top - pad}" width="${st.right - st.left}" height="${st.bottom - st.top + 2 * pad}"/>`);
    });
    parts.push('</g>');

    // Takte: grauer Rahmen, unsichere orange, fehlerhafte rot (über den Notenzeilen, damit sichtbar)
    parts.push('<g class="g-measures">');
    for (const m of page.measures) {
      const problem = m.status === 'differ' || m.abnormal ? ' is-bad' : m.status === 'partial' ? ' is-unsure' : '';
      parts.push(`<rect class="measure${problem}" data-m="${m.index}" x="${m.x}" y="${m.y}" width="${m.w}" height="${m.h}"/>`);
      if (m.number) parts.push(`<text class="measure-label${problem}" x="${m.x + 4}" y="${m.y - 6}">${escapeXml(m.number)}</text>`);
    }
    parts.push('</g>');

    // homr-Notenzeilen
    parts.push('<g class="g-homr">');
    page.homrStaves.forEach((b, i) => {
      parts.push(`<rect class="homr-box ${b.foundByAudiveris ? '' : 'missing'}" data-h="${i}" x="${b.x}" y="${b.y}" width="${b.w}" height="${b.h}"/>`);
    });
    parts.push('</g>');

    // Symbole (große zuerst, damit kleine darüber klickbar bleiben)
    // Köpfe und Hälse zeigt der Kasten um die ganze Note
    const wholeNotes = (page.notes ?? []).length > 0;
    const order = page.symbols
      .map((s, i) => i)
      .filter((i) => page.symbols[i].w > 0 && page.symbols[i].h > 0)
      .filter((i) => !(wholeNotes && ['head', 'stem', 'flag', 'beam', 'augmentation-dot'].includes(page.symbols[i].kind)))
      // Bögen haben einen eigenen Kasten (g-arcs), Takte ihren Rahmen
      .filter((i) => !((page.arcs ?? []).length && page.symbols[i].kind === 'slur'))
      .sort((a, b) => page.symbols[b].w * page.symbols[b].h - page.symbols[a].w * page.symbols[a].h);
    parts.push('<g class="g-symbols">');
    for (const i of order) {
      const s = page.symbols[i];
      const c = this.colors[s.category] ?? '#666';
      const conf = confidence(s);
      const low = conf != null && conf < LOW_CONF ? ' is-low' : '';
      parts.push(`<rect class="sym${low}" data-i="${i}" x="${s.x}" y="${s.y}" width="${s.w}" height="${s.h}" fill="${c}" stroke="${c}"/>`);
    }
    parts.push('</g>');

    // ganze Noten mit Notenwert
    parts.push(notesOverlay(page));

    // „Bitte prüfen“: rot (Lücke, zu voll, unbekanntes Zeichen), gelb (vom Programm ergänzt)
    parts.push(checksSvg(page, true));
    parts.push('</svg>');

    this.canvas.innerHTML = parts.join('');
    this.svg = this.canvas.querySelector('svg');
    this.rects = new Map([...this.svg.querySelectorAll('.sym')].map((r) => [Number(r.dataset.i), r]));
    this.applyFilters();
    if (view) {
      this.setZoom(view.z);
      this.canvas.scrollLeft = view.sl;
      this.canvas.scrollTop = view.st;
    } else {
      this.fit();
    }
  }

  /** Gesetzte Seite einfügen, Noten zuordnen und die Prüfstellen auf die gesetzten Takte legen. */
  #placeEngraved(svgText, page, pageIndex, area, credits = []) {
    const doc = new DOMParser().parseFromString(svgText, 'image/svg+xml');
    const inner = doc.documentElement;
    if (inner.nodeName !== 'svg') throw new Error('Verovio: kein SVG');
    for (const [k, v] of Object.entries({ x: 0, y: area.y, width: page.width, height: area.h, preserveAspectRatio: 'xMidYMin meet' })) {
      inner.setAttribute(k, v);
    }
    const host = this.svg.querySelector('.r-engraved');
    host.replaceChildren(document.importNode(inner, true));
    // Titel, Komponist, Fußnoten an ihrer Stelle (Schriftgröße: Punkt → Seitenpixel bei A4-Breite)
    const px = page.width / (210 / 0.3528);
    const texts = credits.map((c) => {
      const size = c.size * px;
      const anchor = c.justify === 'center' ? 'middle' : c.justify === 'right' ? 'end' : 'start';
      return `<text class="r-credit" x="${c.x * page.width}" y="${c.y * page.height + size * 0.8}" font-size="${size}" text-anchor="${anchor}">${escapeXml(c.text)}</text>`;
    });
    host.insertAdjacentHTML('beforeend', texts.join(''));
    const staffOf = linkNotes(host, page, pageIndex);
    // Takt im Original ↔ gesetzter Takt (für den Gleichlauf der beiden Ansichten)
    const boxes = new Map();
    for (const [key, el] of staffOf) {
      const m = Number(key.split('-')[0]);
      const b = staffBox(this.svg, el);
      if (!b) continue;
      const u = boxes.get(m);
      boxes.set(m, u ? { x0: Math.min(u.x0, b.x0), y0: Math.min(u.y0, b.y0), x1: Math.max(u.x1, b.x1), y1: Math.max(u.y1, b.y1) } : b);
    }
    this.pairs = [];
    (page.measures ?? []).forEach((mm, i) => {
      const r = boxes.get(i);
      if (r && mm.w > 0) this.pairs.push({ o: { x0: mm.x, y0: mm.y, x1: mm.x + mm.w, y1: mm.y + mm.h }, r });
    });
    // Prüfstellen: Takt orange (je Zeile), anklickbar wie im Original
    const out = [];
    const seen = new Set();
    (page.checks ?? []).forEach((c, i) => {
      if (c.measure == null || c.staff == null) return;
      const key = `${c.measure}-${c.staff}`;
      if (seen.has(key)) return;
      const el = staffOf.get(key);
      const b = el && staffBox(this.svg, el);
      if (!b) return;
      seen.add(key);
      const pad = (b.y1 - b.y0) * 0.35;
      out.push(`<rect class="r-check" data-c="${i}" x="${b.x0}" y="${b.y0 - pad}" width="${b.x1 - b.x0}" height="${b.y1 - b.y0 + 2 * pad}"/>`);
    });
    this.svg.querySelector('.r-checks').innerHTML = out.join('');
    this.onEngraved?.();
  }

  /** Auf den nächsten Klick ins Notenbild warten (Seitenkoordinaten); `null` bei Abbruch (Esc). */
  pick() {
    this.cancelPick();
    this.canvas.classList.add('is-picking');
    return new Promise((resolve) => {
      this.pickHandler = resolve;
    });
  }

  cancelPick() {
    if (!this.pickHandler) return;
    const done = this.pickHandler;
    this.pickHandler = null;
    this.canvas.classList.remove('is-picking');
    done(null);
  }

  /**
   * Prüfstelle hervorheben und ihre Position auf dem Bildschirm liefern; mit `move` (Weiterblättern)
   * auch hinzoomen und zentrieren – beim direkten Anklicken bleibt die Ansicht, wo sie ist.
   */
  focusCheck(i, move = true) {
    const c = this.page?.checks?.[i];
    if (!c || !this.svg) return null;
    for (const r of this.svg.querySelectorAll('.check.is-current')) r.classList.remove('is-current');
    const rect = this.svg.querySelector(`.check[data-c="${i}"]`);
    rect?.classList.add('is-current');
    if (!move) {
      const b = rect?.getBoundingClientRect();
      return b ? { x: b.right, y: b.top } : null;
    }
    // so zoomen, dass ca. 12 Linienabstände um die Stelle sichtbar sind
    const il = this.page.interline ?? 20;
    const want = Math.min(2, Math.max(0.3, this.canvas.clientHeight / ((c.h + 10 * il) * 1.2)));
    if (Math.abs(want - this.zoom) / this.zoom > 0.15) this.setZoom(want);
    const b = rect.getBoundingClientRect();
    const v = this.canvas.getBoundingClientRect();
    this.canvas.scrollLeft += b.left + b.width / 2 - (v.left + v.width / 2);
    this.canvas.scrollTop += b.top + b.height / 2 - (v.top + v.height / 2);
    const nb = rect.getBoundingClientRect();
    return { x: nb.right, y: nb.top };
  }

  /** Modus „Bereich markieren“ an/aus. */
  setRegionMode(on) {
    this.regionMode = on;
    this.canvas.classList.toggle('is-region', on);
    this.clearRegion();
  }

  clearRegion() {
    this.svg?.querySelector('.region-rect')?.remove();
  }

  /** Bildschirmkoordinaten → Seitenkoordinaten */
  #toPage(e) {
    const m = this.svg.getScreenCTM().inverse();
    const p = new DOMPoint(e.clientX, e.clientY).matrixTransform(m);
    return { x: Math.max(0, Math.min(this.page.width, p.x)), y: Math.max(0, Math.min(this.page.height, p.y)) };
  }

  /** Ebenen ein-/ausblenden. */
  setLayers({ symbols, staves, measures, homr, notes = true, arcs = true, onlyErrors = false }) {
    if (!this.svg) return;
    this.svg.classList.toggle('only-errors', onlyErrors);
    this.svg.classList.toggle('hide-notes', !notes);
    this.svg.classList.toggle('hide-arcs', !arcs);
    this.svg.classList.toggle('hide-symbols', !symbols);
    this.svg.classList.toggle('hide-staves', !staves);
    this.svg.classList.toggle('hide-measures', !measures);
    this.svg.classList.toggle('hide-homr', !homr);
  }

  setHidden(hidden) {
    this.hidden = hidden;
    this.applyFilters();
  }

  setConfidenceMax(v) {
    this.confMax = v;
    this.applyFilters();
  }

  isVisible(s) {
    if (this.hidden.has(s.category) || this.hidden.has(`${s.category}|${s.shape}`)) return false;
    if (this.confMax < 1) {
      const c = confidence(s);
      if (c == null || c >= this.confMax) return false;
    }
    return true;
  }

  applyFilters() {
    if (!this.page) return;
    for (const [i, r] of this.rects) {
      r.style.display = this.isVisible(this.page.symbols[i]) ? '' : 'none';
    }
  }

  /** Symbole hervorheben (Legende-Hover). `pred` = null → aufheben. */
  highlight(pred) {
    for (const [i, r] of this.rects) {
      r.classList.toggle('is-hl', Boolean(pred && pred(this.page.symbols[i])));
    }
  }

  select(i) {
    this.rects.get(this.selected)?.classList.remove('is-selected');
    this.selected = i;
    if (i != null) this.rects.get(i)?.classList.add('is-selected');
    this.onSelect(i == null ? null : this.page.symbols[i]);
  }

  /** Symbol auswählen und in den sichtbaren Bereich scrollen. */
  reveal(i) {
    const r = this.rects.get(i);
    if (!r) return;
    r.style.display = '';
    this.select(i);
    const b = r.getBoundingClientRect();
    const c = this.canvas.getBoundingClientRect();
    this.canvas.scrollLeft += b.left + b.width / 2 - (c.left + c.width / 2);
    this.canvas.scrollTop += b.top + b.height / 2 - (c.top + c.height / 2);
  }

  // ------------------------------------------------------------------ Zoom
  setZoom(z, anchor) {
    if (!this.svg) return;
    z = Math.min(8, Math.max(0.05, z));
    const before = this.svg.getBoundingClientRect();
    // Punkt unter dem Mauszeiger relativ zum Inhalt (0..1)
    const ax = anchor ? (anchor.x - before.left) / before.width : 0.5;
    const ay = anchor ? (anchor.y - before.top) / before.height : 0.5;

    this.zoom = z;
    // Beschriftungen erst ab lesbarer Größe
    this.svg.classList.toggle('is-small', z < 0.45);
    this.svg.setAttribute('width', Math.round(this.page.width * z));
    this.svg.setAttribute('height', Math.round(this.page.height * z));

    const after = this.svg.getBoundingClientRect();
    const target = anchor ?? {
      x: this.canvas.getBoundingClientRect().left + this.canvas.clientWidth / 2,
      y: this.canvas.getBoundingClientRect().top + this.canvas.clientHeight / 2,
    };
    this.canvas.scrollLeft += after.left + ax * after.width - target.x;
    this.canvas.scrollTop += after.top + ay * after.height - target.y;
    this.onZoom(z);
  }

  fit() {
    if (!this.page) return;
    const w = this.canvas.clientWidth - 32;
    // Seitenbreite einpassen (Höhe darf scrollen), aber nie größer als 100 %
    this.setZoom(Math.min(1, Math.max(0.05, w / this.page.width)));
    this.canvas.scrollTop = 0;
  }

  /** Zoomen um den Faktor `f` – ohne Ankerpunkt zur letzten Mausposition über den Noten. */
  zoomBy(f, anchor) {
    this.setZoom(this.zoom * f, anchor ?? this.pointerAnchor());
  }

  /** Letzte Zeigerposition über der Notenfläche (sonst Mitte). */
  pointerAnchor() {
    const r = this.canvas.getBoundingClientRect();
    const p = this.lastPointer;
    if (p && p.x >= r.left && p.x <= r.right && p.y >= r.top && p.y <= r.bottom) return p;
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
  }

  // ------------------------------------------------------------------ Events
  #bindEvents() {
    const c = this.canvas;
    c.addEventListener('pointermove', (e) => (this.lastPointer = { x: e.clientX, y: e.clientY }), { passive: true });

    c.addEventListener('wheel', (e) => {
      if (!(e.ctrlKey || e.metaKey)) return;
      e.preventDefault();
      // Trackpad-Pinch kommt als Strg+Rad mit kleinen Schritten → stufenlos zoomen
      const f = Math.abs(e.deltaY) < 10 ? Math.exp(-e.deltaY * 0.02) : e.deltaY < 0 ? 1.15 : 1 / 1.15;
      this.zoomBy(f, { x: e.clientX, y: e.clientY });
    }, { passive: false });
    // Safari/WebKit (macOS): Pinch-Gesten statt Seitenzoom
    let gScale = 1;
    c.addEventListener('gesturestart', (e) => {
      e.preventDefault();
      gScale = 1;
    });
    c.addEventListener('gesturechange', (e) => {
      e.preventDefault();
      this.zoomBy(e.scale / gScale, { x: e.clientX, y: e.clientY });
      gScale = e.scale;
    });
    c.addEventListener('gestureend', (e) => e.preventDefault());

    // Ziehen = verschieben, Klick = auswählen
    let drag = null;
    let region = null;
    c.addEventListener('pointerdown', (e) => {
      if (this.regionMode && e.button === 0 && this.svg) {
        e.preventDefault();
        this.clearRegion();
        const start = this.#toPage(e);
        const rect = document.createElementNS(SVG_NS, 'rect');
        rect.setAttribute('class', 'region-rect');
        this.svg.append(rect);
        region = { start, rect };
        c.setPointerCapture(e.pointerId);
        return;
      }
      if (e.button !== 0 && e.button !== 1) return;
      drag = { x: e.clientX, y: e.clientY, sl: c.scrollLeft, st: c.scrollTop, moved: false };
      c.setPointerCapture(e.pointerId);
    });
    c.addEventListener('pointermove', (e) => {
      if (region) {
        const p = this.#toPage(e);
        const r = norm(region.start, p);
        region.box = r;
        for (const [k, v] of Object.entries({ x: r.x, y: r.y, width: r.w, height: r.h })) region.rect.setAttribute(k, v);
        return;
      }
      if (drag) {
        const dx = e.clientX - drag.x;
        const dy = e.clientY - drag.y;
        if (!drag.moved && Math.hypot(dx, dy) > 4) {
          drag.moved = true;
          c.classList.add('is-panning');
          this.#hideTooltip();
        }
        if (drag.moved) {
          c.scrollLeft = drag.sl - dx;
          c.scrollTop = drag.st - dy;
          return;
        }
      }
      this.#hover(e);
    });
    const end = (e) => {
      if (region) {
        const box = region.box;
        region = null;
        // Zu kleine Markierung = Klick → ignorieren
        if (!box || box.w < 10 || box.h < 10) {
          this.clearRegion();
          return;
        }
        this.onRegion(box, { x: e.clientX, y: e.clientY });
        return;
      }
      if (!drag) return;
      const wasClick = !drag.moved;
      drag = null;
      c.classList.remove('is-panning');
      if (wasClick && this.pickHandler) {
        const done = this.pickHandler;
        this.pickHandler = null;
        c.classList.remove('is-picking');
        done(this.#toPage(e));
        return;
      }
      if (wasClick) {
        const el = this.#elementAt(e);
        if ((el?.classList?.contains('check') || el?.classList?.contains('r-check')) && this.#noteAt(e) == null && this.#arcAt(e) == null) {
          this.onCheck(Number(el.dataset.c), { x: e.clientX, y: e.clientY });
          return;
        }
        const note = this.#noteAt(e);
        if (note != null) {
          this.onNote(note, { x: e.clientX, y: e.clientY }, this.#toPage(e));
          return;
        }
        const arc = this.#arcAt(e);
        if (arc != null) {
          this.onArc(arc, { x: e.clientX, y: e.clientY });
          return;
        }
        const hit = this.#hitSymbol(e);
        this.select(hit);
      }
    };
    c.addEventListener('pointerup', end);
    c.addEventListener('pointercancel', () => {
      drag = null;
      region = null;
      this.clearRegion();
      c.classList.remove('is-panning');
    });
    c.addEventListener('pointerleave', () => this.#hideTooltip());
    c.addEventListener('pointerdown', () => this.#hideTooltip());

    c.addEventListener('keydown', (e) => {
      if (e.key === '+' || e.key === '=') this.zoomBy(1.25);
      else if (e.key === '-') this.zoomBy(1 / 1.25);
      else if (e.key === '0') this.fit();
      else if (e.key === 'Escape') this.select(null);
    });
  }

  // Bei Pointer-Capture liefert e.target immer das Canvas → Element unter dem Zeiger selbst suchen
  #elementAt(e) {
    return document.elementFromPoint(e.clientX, e.clientY);
  }

  /** Note unter dem Zeiger (Kasten im Original, Trefferfläche in der Ergebnisansicht). */
  #noteAt(e) {
    for (const el of document.elementsFromPoint(e.clientX, e.clientY)) {
      if (el.classList?.contains('note') && el.dataset.n != null) return Number(el.dataset.n);
      // gesetzte Noten (Verovio): getroffen wird ein Teil der Note, die Kennung hängt an der Gruppe
      const hit = el.closest?.('.r-hit');
      if (hit) return Number(hit.dataset.n);
      if (el === this.canvas) break;
    }
    return null;
  }

  #arcAt(e) {
    for (const el of document.elementsFromPoint(e.clientX, e.clientY)) {
      if (el.classList?.contains('arc-hit')) return Number(el.dataset.a);
      if (el === this.canvas) break;
    }
    return null;
  }

  #hitSymbol(e) {
    const el = this.#elementAt(e);
    return el?.classList?.contains('sym') ? Number(el.dataset.i) : null;
  }

  #hover(e) {
    const el = this.#elementAt(e);
    if (!el || !this.page) return this.#hideTooltip();
    let html = null;
    const note = this.#noteAt(e);
    const arc = note == null ? this.#arcAt(e) : null;
    if (note != null) {
      html = noteText(this.page.notes[note]);
    } else if (arc != null) {
      html = arcText(this.page.arcs[arc]);
    } else if (el.classList.contains('sym')) {
      const s = this.page.symbols[Number(el.dataset.i)];
      const title = s.text ? `„${s.text}“` : shapeLabel(s.shape, s.kind);
      html = `<b>${escapeXml(title)}</b><br>${escapeXml(kindLabel(s.kind))} · ${t('tip.confidence')} ${pct(confidence(s))}${s.abnormal ? `<br>${t('tip.abnormal')}` : ''}`;
    } else if (el.classList.contains('staff-box')) {
      const st = this.page.staves[Number(el.dataset.s)];
      html = `<b>${t('tip.staff', { n: Number(el.dataset.s) + 1 })}</b><br>${t('tip.staffInfo', { w: Math.round(st.right - st.left), il: ((st.bottom - st.top) / 4).toFixed(1) })}`;
    } else if (el.classList.contains('homr-box')) {
      const b = this.page.homrStaves[Number(el.dataset.h)];
      html = b.foundByAudiveris
        ? t('tip.staff', { n: Number(el.dataset.h) + 1 })
        : `<b>${t('tip.staff', { n: Number(el.dataset.h) + 1 })}</b>`;
    } else if (el.classList.contains('check') || el.classList.contains('r-check')) {
      html = checkText(this.page.checks[Number(el.dataset.c)]);
    } else if (el.classList.contains('measure')) {
      const m = this.page.measures[Number(el.dataset.m)];
      html = `<b>${t('tip.measure', { n: escapeXml(m.number ?? String(m.index + 1)) })}</b><br>${statusLabel(m.status)}${m.agreement != null ? ` (${pct(m.agreement)})` : ''}${m.abnormal ? `<br>${t('tip.abnormal')}` : ''}`;
    }
    if (!html) return this.#hideTooltip();
    this.tooltip.innerHTML = html;
    this.tooltip.hidden = false;
    const pad = 14;
    const r = this.tooltip.getBoundingClientRect();
    const x = Math.min(e.clientX + pad, window.innerWidth - r.width - 8);
    const y = Math.min(e.clientY + pad, window.innerHeight - r.height - 8);
    this.tooltip.style.left = `${x}px`;
    this.tooltip.style.top = `${y}px`;
  }

  #hideTooltip() {
    this.tooltip.hidden = true;
  }
}

/**
 * Prüfstellen: der betroffene Takt (je Zeile) violett, die vermutete Fehlerstelle rot.
 * Lässt sich die Stelle nicht eingrenzen, ist der ganze Takt rot.
 */
function checksSvg(page, labels) {
  const out = ['<g class="g-checks">'];
  const seen = new Set();
  for (const c of page.checks ?? []) {
    if (!c.area) continue;
    const key = c.area.map((v) => Math.round(v)).join(',');
    if (seen.has(key)) continue;
    seen.add(key);
    const [x, y, w, h] = c.area;
    out.push(`<rect class="check-area" x="${x}" y="${y}" width="${w}" height="${h}"/>`);
  }
  (page.checks ?? []).forEach((c, i) => {
    if (!labels && c.kind === 'unknown') return;
    out.push(`<rect class="check ${c.kind}" data-c="${i}" x="${c.x}" y="${c.y}" width="${c.w}" height="${c.h}"/>`);
    if (labels) out.push(`<text class="check-label" x="${c.x + c.w / 2}" y="${c.y - 6}">?</text>`);
  });
  out.push('</g>');
  return out.join('');
}

/** Beschreibung einer Prüfstelle (Tooltip und Menü). */
export function checkText(c) {
  const dur = (q) => {
    const names = { 8: 'breve', 4: 'whole', 3: 'halfDot', 2: 'half', 1.5: 'quarterDot', 1: 'quarter', 0.75: 'eighthDot', 0.5: 'eighth', 0.25: 'sixteenth' };
    const k = names[Math.abs(q)];
    return k ? t(`dur.${k}`) : t('dur.quarters', { n: Math.abs(q) });
  };
  const m = (c.measure != null ? t('check.inMeasure', { n: c.measure + 1 }) : '') + (c.voice ? t('check.inVoice', { v: c.voice }) : '');
  const hint = `<br><span class="muted">${t('check.clickToFix')}</span>`;
  // vermutliche Ursache je nach fehlender Länge
  const dottedGap = [0.375, 0.75, 1.5, 3].includes(Math.abs(c.missing ?? 0));
  switch (c.kind) {
    case 'gap':
      return `<b>${t('check.title')}</b><br>${t('check.gap', { d: dur(c.missing) })}${m}<br>${t(dottedGap ? 'check.causeDot' : 'check.causeGap', { d: dur(c.missing) })}${hint}`;
    case 'overfull':
      return `<b>${t('check.title')}</b><br>${t('check.overfull', { d: dur(c.missing) })}${m}<br>${t('check.causeOver')}${hint}`;
    case 'unknown': {
      const g = c.guess ? `<br>${t('check.guess', { g: t(`guess.${c.guess}`) })}` : '';
      return `<b>${t('check.title')}</b><br>${t('check.unknown')}${g}${hint}`;
    }
    case 'ink': return `<b>${t('check.title')}</b><br>${t('check.ink')}${m}${hint}`;
    case 'auto': return `<b>${t('check.titleAuto')}</b><br>${t('check.auto')}`;
    default: return t('check.title');
  }
}

function norm(a, b) {
  return { x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), w: Math.abs(a.x - b.x), h: Math.abs(a.y - b.y) };
}

export function escapeXml(s) {
  return String(s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
}
