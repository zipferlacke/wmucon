// Ergebnis-Ansicht: das erkannte MusicXML mit Verovio setzen – so, wie es MuseScore zeigt.
// Die Noten tragen im MusicXML die Kennung `n{Seite}-{Takt}-{Zeile}-{Ereignis}`; darüber werden
// sie den erkannten Noten (Seitenbericht `notes`) zugeordnet und bleiben anklickbar.

let toolkitPromise = null;
let loadedXml = null;
let loadedSize = null;

/** Verovio erst laden, wenn die Ergebnis-Ansicht gebraucht wird (rund 8 MB). */
function toolkit() {
  toolkitPromise ??= (async () => {
    const [{ default: createModule }, { VerovioToolkit }] = await Promise.all([
      import('../libs/verovio/verovio-module.mjs'),
      import('../libs/verovio/verovio.mjs'),
    ]);
    return new VerovioToolkit(await createModule());
  })();
  toolkitPromise.catch(() => (toolkitPromise = null));
  return toolkitPromise;
}

let splitFor = null;
let split = null;

/**
 * Freie Texte (Titel, Komponist, Fußnoten …) aus dem MusicXML lösen: Verovio setzt sie alle oben
 * in die Kopfzeile; die Ansicht zeichnet sie stattdessen an ihre Stelle wie im Original.
 */
function splitCredits(xml) {
  if (splitFor === xml) return split;
  const doc = new DOMParser().parseFromString(xml, 'application/xml');
  const pw = Number(doc.querySelector('defaults page-layout page-width')?.textContent) || null;
  const ph = Number(doc.querySelector('defaults page-layout page-height')?.textContent) || null;
  const credits = [];
  for (const c of [...doc.querySelectorAll('score-partwise > credit')]) {
    const w = c.querySelector('credit-words');
    if (w && pw && ph) {
      credits.push({
        page: Number(c.getAttribute('page') ?? 1) - 1,
        x: Number(w.getAttribute('default-x')) / pw,
        y: (ph - Number(w.getAttribute('default-y'))) / ph,
        size: Number(w.getAttribute('font-size') ?? 12),
        justify: w.getAttribute('justify') ?? 'left',
        text: w.textContent,
      });
    }
    c.remove();
  }
  splitFor = xml;
  split = { xml: credits.length ? new XMLSerializer().serializeToString(doc) : xml, credits, pageWidthTenths: pw };
  return split;
}

/**
 * Seite `pageIndex` (0-basiert) setzen. Verovio setzt nur den Notenbereich – von knapp über der
 * ersten bis vor die Texte unter der letzten Notenzeile, mit den Rändern des Originals; Zeilen- und
 * Seitenumbrüche wie im MusicXML. Liefert den SVG-Text, den Bereich (`y`, `h` in Seitenpixeln) und
 * die freien Texte der Seite (`x`, `y` als Anteil der Seite, `size` in Punkt).
 */
export async function engravePage(source, pageIndex, page) {
  const { xml, credits: all } = splitCredits(source);
  const credits = all.filter((c) => c.page === pageIndex);
  const { width: W, height: H } = page;
  const st = page.staves ?? [];
  const first = st.length ? Math.min(...st.map((s) => s.top)) : 0.06 * H;
  const last = st.length ? Math.max(...st.map((s) => s.bottom)) : 0.94 * H;
  const left = st.length ? Math.min(...st.map((s) => s.left)) : 0.08 * W;
  const right = st.length ? Math.max(...st.map((s) => s.right)) : 0.92 * W;
  // oben: Platz für Bogen/Noten über der ersten Zeile (Titel steht darüber)
  const il = page.interline ?? 20;
  const y = Math.max(0, first - 4 * il);
  // unten: bis zum ersten freien Text unter der letzten Zeile (Fußnote, Seitenzahl), sonst Seitenende
  const below = credits.map((c) => c.y * H).filter((cy) => cy > last + 2 * il);
  const bottom = below.length ? Math.min(...below) - il : 0.97 * H;
  const h = Math.max(bottom - y, last - y + 4 * il);

  const tk = await toolkit();
  const pageWidth = 2100;
  const unit = pageWidth / W; // Verovio-Einheiten je Seitenpixel
  const pageHeight = Math.round(h * unit);
  const clamp = (v) => Math.round(Math.min(500, Math.max(0, v)));
  const opts = {
    pageWidth,
    pageHeight,
    // links etwas Platz für Klammern und Stimmnamen
    pageMarginLeft: clamp((left - 2.5 * il) * unit),
    pageMarginRight: clamp((W - right) * unit),
    pageMarginTop: clamp(3 * il * unit),
    pageMarginBottom: clamp(il * unit),
    // Notengröße wie im Original (Verovio: Linienabstand = 2 Einheiten)
    unit: Math.round(Math.min(12, Math.max(4.5, (il * unit) / 2)) * 10) / 10,
  };
  const size = JSON.stringify(opts);
  if (loadedXml !== xml || loadedSize !== size) {
    tk.setOptions({
      ...opts,
      breaks: 'encoded',
      adjustPageHeight: false,
      justifyVertically: true,
      scale: 100,
      svgViewBox: true,
      font: 'Leland',
      header: 'none',
      footer: 'none',
      systemDivider: 'none',
      mnumInterval: 0,
      svgAdditionalAttribute: ['measure@n', 'staff@n'],
    });
    if (!tk.loadData(xml)) throw new Error('Verovio: MusicXML nicht lesbar');
    loadedXml = xml;
    loadedSize = size;
  }
  const n = Math.min(pageIndex + 1, tk.getPageCount());
  return { svg: tk.renderToSVG(n), area: { y, h }, credits };
}

const ID = /^n(\d+)-(\d+)-(\d+)-(\d+)(?:-\d+)?$/;

/**
 * Gesetzte Noten den erkannten zuordnen: `r-hit` + `data-n` (anklickbar, Tooltip), `is-bad`
 * (Takt geht nicht auf). Liefert je Takt/Zeile das Notensystem-Element für die Prüfmarken.
 */
export function linkNotes(root, page, pageIndex) {
  const byKey = new Map((page.notes ?? []).map((n, i) => [`${n.measure}-${n.staff}-${n.ev}`, i]));
  const staffOf = new Map(); // "Takt-Zeile" → g.staff
  for (const el of root.querySelectorAll('g[id^="n"]')) {
    const m = ID.exec(el.id);
    if (!m || Number(m[1]) !== pageIndex) continue;
    const staff = el.closest('g.staff');
    if (staff) staffOf.set(`${m[2]}-${m[3]}`, staff);
    const i = byKey.get(`${m[2]}-${m[3]}-${m[4]}`);
    if (i == null) continue;
    // Akkord: die ganze Gruppe (mit Hals) gehört zur Note
    const targets = [el, el.parentElement?.closest('g.chord')].filter(Boolean);
    for (const g of targets) {
      g.classList.add('r-hit');
      g.dataset.n = i;
      if (page.notes[i].bad) g.classList.add('is-bad');
    }
  }
  return staffOf;
}

/** Rahmen der fünf Notenlinien eines gesetzten Systems (in Koordinaten von `svg`). */
export function staffBox(svg, staffEl) {
  const lines = [...staffEl.children].filter((c) => c.tagName === 'path');
  const els = lines.length ? lines : [staffEl];
  const inv = svg.getScreenCTM()?.inverse();
  if (!inv) return null;
  let box = null;
  for (const el of els) {
    const r = el.getBoundingClientRect();
    const a = new DOMPoint(r.left, r.top).matrixTransform(inv);
    const b = new DOMPoint(r.right, r.bottom).matrixTransform(inv);
    box = box
      ? { x0: Math.min(box.x0, a.x), y0: Math.min(box.y0, a.y), x1: Math.max(box.x1, b.x), y1: Math.max(box.y1, b.y) }
      : { x0: a.x, y0: a.y, x1: b.x, y1: b.y };
  }
  return box;
}
