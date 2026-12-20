/*
 * Service Worker der Browser-Version: aktualisiert sich selbst und läuft auch ohne Netz.
 * Vorlage – tools/web-stamp.py setzt VERSION und BUILD ein und legt sie als sw.js in die Web-Ausgabe.
 *
 *   App (Oberfläche, WebAssembly)   je Fassung ein eigener Speicher, beim Installieren ganz geladen und
 *                                   gegen die Prüfwerte in sw-files.json geprüft. Passt etwas nicht (der
 *                                   Upload läuft noch), wird die Fassung verworfen und die alte bleibt –
 *                                   Alt und Neu mischen sich nie. Unverändertes wird aus der alten
 *                                   Fassung übernommen und nicht noch einmal geladen.
 *   models/                         erst bei Gebrauch, danach aus dem Speicher, bis sich der Prüfwert ändert
 *
 * Eine neue Fassung wartet, bis die Seite „skip-waiting“ schickt (js/update.js) oder alle Tabs zu sind.
 */
const VERSION = '__VERSION__';
const BUILD = '__BUILD__';
const LIST = 'sw-files.json';
const SCOPE = new URL('./', self.location).pathname;
const PREFIX = `wmucon-app:${SCOPE}:`; // mehrere Ausgaben auf einer Domain stören sich nicht
const APP = `${PREFIX}${VERSION}-${BUILD}`;
const MODELS = `wmucon-models:${SCOPE}`;

const pause = (ms) => new Promise((ok) => setTimeout(ok, ms));

async function sha(buf) {
  const d = await crypto.subtle.digest('SHA-256', buf);
  return [...new Uint8Array(d)].map((b) => b.toString(16).padStart(2, '0')).join('').slice(0, 16);
}

self.addEventListener('install', (e) => e.waitUntil(precache()));

async function precache() {
  try {
    const cache = await caches.open(APP);
    let list = null;
    for (let i = 0; i < 4 && list?.build !== BUILD; i++) {
      if (i) await pause(5000);
      list = await fetch(LIST, { cache: 'no-store' }).then((r) => r.json()).catch(() => null);
    }
    if (list?.build !== BUILD) throw new Error(`${LIST} gehört nicht zu dieser Fassung`);
    const old = await oldFiles();
    const queue = Object.entries(list.files);
    const worker = async () => {
      for (let next = queue.shift(); next; next = queue.shift()) await store(cache, old, ...next);
    };
    await Promise.all(Array.from({ length: 6 }, worker));
    await cache.put(LIST, new Response(JSON.stringify(list), { headers: { 'Content-Type': 'application/json' } }));
  } catch (err) {
    await caches.delete(APP);
    throw err;
  }
}

/** Dateien früherer Fassungen: Pfad + Prüfwert → Speicher */
async function oldFiles() {
  const out = new Map();
  for (const key of await caches.keys()) {
    if (!key.startsWith(PREFIX) || key === APP) continue;
    const cache = await caches.open(key);
    const list = await cache.match(LIST).then((r) => r?.json()).catch(() => null);
    for (const [f, hash] of Object.entries(list?.files ?? {})) out.set(`${f} ${hash}`, cache);
  }
  return out;
}

async function store(cache, old, file, hash) {
  const have = await old.get(`${file} ${hash}`)?.match(file);
  if (have) return cache.put(file, have);
  for (let i = 0; i < 4; i++) {
    if (i) await pause(3000);
    try {
      // beim Server nachfragen; nach einem Fehlschlag am Browser-Cache vorbei
      const res = await fetch(file, { cache: i ? 'reload' : 'no-cache' });
      if (res.ok && (await sha(await res.clone().arrayBuffer())) === hash) return await cache.put(file, res);
    } catch {
      // Aussetzer: noch einmal
    }
  }
  throw new Error(`${file} passt nicht zu dieser Fassung`);
}

self.addEventListener('activate', (e) =>
  e.waitUntil(
    (async () => {
      for (const key of await caches.keys()) if (key.startsWith(PREFIX) && key !== APP) await caches.delete(key);
      // Modelle, die es so nicht mehr gibt
      const { models } = await fileList();
      const models_ = await caches.open(MODELS);
      for (const req of await models_.keys()) {
        const url = new URL(req.url);
        if (models[url.pathname.slice(SCOPE.length)] !== url.search.slice(1)) await models_.delete(req);
      }
      await self.clients.claim();
    })(),
  ),
);

async function fileList() {
  const r = await (await caches.open(APP)).match(LIST);
  return r ? r.json() : { files: {}, models: {} };
}

self.addEventListener('message', (e) => {
  if (e.data === 'skip-waiting') self.skipWaiting();
});

self.addEventListener('fetch', (e) => {
  const req = e.request;
  const url = new URL(req.url);
  if (url.origin !== self.location.origin || !url.pathname.startsWith(SCOPE)) return;
  if (req.method !== 'GET' && req.method !== 'HEAD') return;
  const file = decodeURIComponent(url.pathname.slice(SCOPE.length)) || 'index.html';
  e.respondWith(respond(req, file));
});

async function respond(req, file) {
  const hit = file.startsWith('models/') ? await model(req, file) : await (await caches.open(APP)).match(file);
  if (!hit) return fetch(req);
  return req.method === 'HEAD' ? new Response(null, { headers: hit.headers }) : hit;
}

async function model(req, file) {
  const hash = (await fileList()).models[file];
  if (!hash) return null;
  const cache = await caches.open(MODELS);
  const key = `${file}?${hash}`;
  const hit = await cache.match(key);
  if (hit || req.method === 'HEAD') return hit;
  // am Browser-Cache vorbei, sonst läge das Modell doppelt auf dem Gerät
  const res = await fetch(file, { cache: 'no-store' });
  if (!res.ok) return res;
  const buf = await res.arrayBuffer();
  const answer = () => new Response(buf, { headers: res.headers });
  try {
    if ((await sha(buf)) === hash) await cache.put(key, answer());
  } catch {
    // kein Platz: geht auch ohne Speichern
  }
  return answer();
}
