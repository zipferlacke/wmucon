// Hilfs-Worker der Browser-Version: rechnet einzelne KI-Fenster einer Seite. js/worker.js startet
// mehrere davon, damit die KI alle Prozessorkerne nutzt. Jeder hat seinen eigenen Speicher,
// deshalb braucht der Server keine besonderen Header (COOP/COEP).

import { initSync, AiModel } from '../pkg/omr_web.js';

let model = null;

self.onmessage = (e) => {
  const m = e.data;
  try {
    if (m.wasm) {
      initSync({ module: m.wasm });
      model = new AiModel(m.model);
      self.postMessage({ ready: true });
      return;
    }
    const prob = model.infer(m.input);
    self.postMessage({ window: m.window, prob }, [prob.buffer]);
  } catch (err) {
    self.postMessage({ error: String(err?.message ?? err) });
  }
};
