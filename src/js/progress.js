// Fortschritt der Erkennung: alle Schritte als Liste (fertig schwarz, laufend fett, kommend grau)
// mit Prozent, ein stetig laufender Balken und eine ruhige Restzeit.
// Die Dauer je Schritt wird aus früheren Läufen auf diesem Rechner gelernt; während des Laufs
// wird sie mit dem gemessenen Tempo nachgeführt.

import { t } from './i18n.js';

const KEY = 'wmucon.stepSecs';
// Erstschätzung je Seite in Sekunden (wird nach dem ersten Lauf durch Messwerte ersetzt)
const DEFAULT_SECS = { staves: 2, ai: 12, ocr: 6, symbols: 6 };
const LOAD_SECS = 1;
const FINISH_SECS = 1;

const now = () => performance.now() / 1000;

function learned() {
  try {
    return { ...DEFAULT_SECS, ...JSON.parse(localStorage.getItem(KEY) ?? '{}') };
  } catch {
    return { ...DEFAULT_SECS };
  }
}

/** Anteil eines laufenden Schritts: bis 90 % nach der Schätzung, danach immer langsamer (nie 100 %). */
function fraction(item, k, tNow) {
  if (item.end != null) return 1;
  if (item.start == null) return 0;
  const x = (tNow - item.start) / Math.max(0.2, item.secs * k);
  return x < 0.9 ? x : 0.9 + 0.09 * (1 - Math.exp(-(x - 0.9) * 3));
}

export const fmtSecs = (s) => {
  s = Math.max(1, Math.round(s));
  return s < 60 ? t('progress.secs', { n: s }) : t('progress.mins', { m: Math.floor(s / 60), s: String(s % 60).padStart(2, '0') });
};

export class ProgressTracker {
  constructor({ list, bar, eta }) {
    this.list = list;
    this.bar = bar;
    this.eta = eta;
    this.timer = null;
  }

  start() {
    this.t0 = now();
    this.items = [{ key: 'load', label: t('step.load'), secs: LOAD_SECS, start: this.t0, end: null }];
    this.finish = { key: 'finish', label: t('step.finish'), secs: FINISH_SECS, start: null, end: null };
    this.pages = 0;
    this.maxParallel = 1;
    this.shown = null;
    this.lastTick = null;
    this.render();
    clearInterval(this.timer);
    this.timer = setInterval(() => this.tick(), 250);
  }

  stop() {
    clearInterval(this.timer);
    this.timer = null;
  }

  /** Meldung aus der Erkennung (`plan` mit Schritten und Seiten, sonst Seite + Schritt). */
  handle(p) {
    if (!this.items) return;
    const tNow = now();
    if (p.stage === 'plan' && p.steps?.length) {
      const secs = learned();
      this.pages = p.pages ?? 1;
      this.items[0].end = tNow;
      for (let page = 0; page < this.pages; page++) {
        for (const step of p.steps) {
          this.items.push({
            key: step,
            page,
            label: t('step.onPage', { n: page + 1, s: t(`step.${step}`) }),
            secs: secs[step] ?? 5,
            start: null,
            end: null,
          });
        }
      }
      this.items.push(this.finish);
      this.render();
    } else if (p.page != null && p.step) {
      if (this.items[0].end == null) this.items[0].end = tNow;
      const mine = this.items.filter((it) => it.page === p.page);
      const at = mine.findIndex((it) => it.key === p.step);
      mine.forEach((it, j) => {
        if (p.step === 'done' || (at >= 0 && j < at)) {
          it.start ??= tNow;
          it.end ??= tNow;
        } else if (j === at) {
          it.start ??= tNow;
        }
      });
      // alle Seiten fertig → Ergebnis zusammenstellen
      if (this.pages && this.items.every((it) => it.page == null || it.end != null)) this.finish.start ??= tNow;
      const running = new Set(this.items.filter((it) => it.page != null && it.start != null && it.end == null).map((it) => it.page));
      this.maxParallel = Math.max(this.maxParallel, running.size);
    }
    this.tick();
  }

  /** Erkennung fertig: Zeiten je Schritt für das nächste Mal merken. */
  done() {
    const tNow = now();
    for (const it of this.items ?? []) {
      it.start ??= tNow;
      it.end ??= tNow;
    }
    const sums = {};
    for (const it of this.items ?? []) {
      if (it.page == null) continue;
      (sums[it.key] ??= []).push(it.end - it.start);
    }
    try {
      const old = JSON.parse(localStorage.getItem(KEY) ?? '{}');
      for (const [k, v] of Object.entries(sums)) {
        const mean = v.reduce((a, b) => a + b, 0) / v.length;
        old[k] = old[k] ? 0.5 * old[k] + 0.5 * mean : mean;
      }
      localStorage.setItem(KEY, JSON.stringify(old));
    } catch {}
    this.tick();
    this.stop();
  }

  /** Tempo dieses Laufs im Vergleich zur Schätzung (abgeschlossene Seiten-Schritte, vorsichtig gemittelt). */
  #speed() {
    let act = 3;
    let exp = 3;
    for (const it of this.items) {
      if (it.page == null || it.end == null) continue;
      act += it.end - it.start;
      exp += it.secs;
    }
    return act / exp;
  }

  tick() {
    if (!this.items) return;
    const tNow = now();
    const k = this.#speed();
    let total = 0;
    let doneW = 0;
    let rest = 0;
    this.items.forEach((it, i) => {
      const f = fraction(it, k, tNow);
      it.f = f;
      total += it.secs;
      doneW += f * it.secs;
      if (it.key !== 'load') rest += (1 - f) * it.secs * k;
      const li = this.list.children[i];
      if (!li) return;
      li.className = it.end != null ? 'is-done' : it.start != null ? 'is-running' : 'is-pending';
      li.querySelector('.pct').textContent = `${Math.floor(f * 100)} %`;
    });
    this.bar.value = this.pages ? doneW / total : 0;
    const elapsed = tNow - this.t0;
    if (!this.pages) {
      this.eta.textContent = t('progress.elapsed', { e: fmtSecs(elapsed) });
      return;
    }
    // Seiten laufen teils parallel: Restarbeit durch die beobachtete Parallelität
    const est = rest / this.maxParallel;
    const dt = this.lastTick == null ? 0 : tNow - this.lastTick;
    this.lastTick = tNow;
    let s;
    if (this.shown == null) s = est;
    else {
      // ruhig: zählt sekundenweise herunter, holt eine kleinere Schätzung zügig ein,
      // springt nur hoch, wenn die Schätzung deutlich darüber liegt
      s = this.shown - dt;
      if (est < s) s = Math.max(est, this.shown - 3 * dt);
      if (est > s * 1.3 + 2) s = est;
    }
    this.shown = Math.max(0, s);
    const r = this.shown < 1.5 ? t('progress.almost') : fmtSecs(this.shown);
    this.eta.textContent = t('progress.eta', { r, e: fmtSecs(elapsed) });
    // laufenden Schritt sichtbar halten (nur beim Wechsel)
    const run = this.list.querySelector('.is-running');
    if (run && run !== this.lastRun) {
      this.lastRun = run;
      this.list.scrollTop = run.offsetTop - this.list.clientHeight / 2;
    }
  }

  render() {
    this.list.replaceChildren(
      ...this.items.map((it) => {
        const li = document.createElement('li');
        const name = document.createElement('span');
        name.className = 'name';
        name.textContent = it.label;
        const pct = document.createElement('span');
        pct.className = 'pct';
        li.append(name, pct);
        return li;
      }),
    );
  }
}
