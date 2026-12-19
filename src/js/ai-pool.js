// Verteilt die KI-Fenster einer Seite auf mehrere Hilfs-Worker (js/ai-worker.js).

/** Wie viele Worker? Einen Kern für die Oberfläche freilassen; jeder braucht rund 450 MB Speicher. */
export function poolSize(nav = self.navigator) {
  const cores = nav?.hardwareConcurrency ?? 2;
  const mobile = /Mobi|Android|iPhone|iPad/.test(nav?.userAgent ?? '') || (nav?.platform === 'MacIntel' && nav?.maxTouchPoints > 1);
  const byMemory = mobile || (nav?.deviceMemory ?? 8) <= 4 ? 2 : 6; // deviceMemory gibt es nur in Chromium
  return Math.max(1, Math.min(cores - 1, byMemory));
}

// kleinstes Modul mit einem Relaxed-SIMD-Befehl: gültig nur, wenn der Browser das kann
const RELAXED_SIMD = new Uint8Array([
  0, 97, 115, 109, 1, 0, 0, 0, 1, 5, 1, 96, 0, 1, 123, 3, 2, 1, 0, 10, 15, 1, 13, 0, 65, 1, 253, 15, 65, 2, 253, 15, 253, 128, 2, 11,
]);

/** WebAssembly für die Hilfs-Worker: mit Relaxed-SIMD (rund 30 % schneller), sonst die normale Fassung. */
export async function compileForAi() {
  const load = async (name) => {
    const r = await fetch(new URL(`../pkg/${name}`, import.meta.url));
    if (!r.ok) throw new Error(`${name}: ${r.status}`);
    return WebAssembly.compile(await r.arrayBuffer());
  };
  if (WebAssembly.validate(RELAXED_SIMD)) {
    try {
      return await load('omr_web_relaxed_bg.wasm');
    } catch {
      // nicht mitgebaut → normale Fassung
    }
  }
  return load('omr_web_bg.wasm');
}

export class AiPool {
  /** Startet die Worker; schlägt fehl, wenn auch nur einer nicht startet. */
  static async create(wasm, model, size = poolSize()) {
    const pool = new AiPool();
    pool.workers = Array.from({ length: size }, () => new Worker(new URL('./ai-worker.js', import.meta.url), { type: 'module' }));
    try {
      await Promise.all(
        pool.workers.map(
          (w) =>
            new Promise((resolve, reject) => {
              w.onmessage = (e) => (e.data.ready ? resolve() : reject(new Error(e.data.error)));
              w.onerror = (e) => reject(new Error(e.message || 'KI-Worker'));
              w.postMessage({ wasm, model });
            }),
        ),
      );
    } catch (e) {
      pool.close();
      throw e;
    }
    return pool;
  }

  /** Alle `n` Fenster rechnen. `input(i)` liefert den Ausschnitt, `output(i, prob)` nimmt das Ergebnis. */
  run(n, input, output) {
    let next = 0;
    let done = 0;
    return new Promise((resolve, reject) => {
      if (!n) return resolve();
      const feed = (w) => {
        if (next >= n) return;
        const window = next++;
        const data = input(window);
        w.postMessage({ window, input: data }, [data.buffer]);
      };
      for (const w of this.workers) {
        w.onerror = (e) => reject(new Error(e.message || 'KI-Worker'));
        w.onmessage = (e) => {
          try {
            if (e.data.error) throw new Error(e.data.error);
            output(e.data.window, e.data.prob);
            if (++done === n) resolve();
            else feed(w);
          } catch (err) {
            reject(err);
          }
        };
        feed(w);
      }
    });
  }

  close() {
    for (const w of this.workers) w.terminate();
    this.workers = [];
  }
}
