// Legende als Baum: Kategorie (z. B. „Noten“) → konkreter Typ (z. B. „Schwarzer Notenkopf“).
// Checkboxen blenden aus, Hover hebt im Bild hervor.

import { categoryLabel, shapeLabel } from './labels.js';
import { t } from './i18n.js';
import { escapeXml } from './viewer.js';

export class Legend {
  constructor(root, { onChange, onHover }) {
    this.root = root;
    this.onChange = onChange;
    this.onHover = onHover;
    this.hidden = new Set();
    this.open = new Set(); // aufgeklappte Kategorien bleiben beim Seitenwechsel offen

    root.addEventListener('change', (e) => this.#onToggle(e));
    root.addEventListener('pointerover', (e) => {
      const item = e.target.closest('[data-cat]');
      if (!item) return;
      const { cat, shape } = item.dataset;
      this.onHover((s) => s.category === cat && (!shape || s.shape === shape));
    });
    root.addEventListener('pointerleave', () => this.onHover(null));
    root.addEventListener('toggle', (e) => {
      const d = e.target;
      if (d.tagName !== 'DETAILS') return;
      if (d.open) this.open.add(d.dataset.group);
      else this.open.delete(d.dataset.group);
    }, true);
  }

  /** Baum für eine Seite neu aufbauen. */
  render(page, categories) {
    const byCat = new Map(categories.map((c) => [c.id, { info: c, total: 0, shapes: new Map() }]));
    for (const s of page.symbols) {
      if (!(s.w > 0)) continue;
      const g = byCat.get(s.category) ?? byCat.get('other');
      g.total++;
      g.shapes.set(s.shape, (g.shapes.get(s.shape) ?? 0) + 1);
    }

    const html = [];
    for (const { info, total, shapes } of byCat.values()) {
      if (!total) continue;
      const catHidden = this.hidden.has(info.id);
      const leaves = [...shapes.entries()]
        .sort((a, b) => b[1] - a[1])
        .map(([shape, n]) => {
          const key = `${info.id}|${shape}`;
          return `<label class="leaf" data-cat="${info.id}" data-shape="${escapeXml(shape)}">
              <input type="checkbox" data-key="${escapeXml(key)}" ${this.hidden.has(key) || catHidden ? '' : 'checked'} ${catHidden ? 'disabled' : ''}>
              <span class="label" title="${escapeXml(shape)}">${escapeXml(shapeLabel(shape))}</span>
              <span class="count">${n}</span>
            </label>`;
        })
        .join('');
      html.push(`<details data-group="${info.id}" ${this.open.has(info.id) ? 'open' : ''}>
          <summary data-cat="${info.id}">
            <input type="checkbox" data-key="${info.id}" ${catHidden ? '' : 'checked'} title="${t('legend.toggle')}">
            <span class="swatch" style="background:${info.color}"></span>
            <span class="label">${escapeXml(categoryLabel(info))}</span>
            <span class="count">${total}</span>
          </summary>
          <div class="leaves">${leaves}</div>
        </details>`);
    }
    this.root.innerHTML = html.join('') || `<p class="muted small">${t('legend.empty')}</p>`;

    // Klick auf die Checkbox soll nicht auf-/zuklappen
    for (const cb of this.root.querySelectorAll('summary input')) {
      cb.addEventListener('click', (e) => e.stopPropagation());
    }
  }

  #onToggle(e) {
    const key = e.target.dataset?.key;
    if (!key) return;
    if (e.target.checked) this.hidden.delete(key);
    else this.hidden.add(key);

    // Kategorie aus → Untereinträge deaktiviert darstellen
    if (!key.includes('|')) {
      const details = e.target.closest('details');
      for (const leaf of details.querySelectorAll('.leaves input')) {
        leaf.disabled = !e.target.checked;
        leaf.checked = e.target.checked && !this.hidden.has(leaf.dataset.key);
      }
    }
    this.onChange(new Set(this.hidden));
  }
}
