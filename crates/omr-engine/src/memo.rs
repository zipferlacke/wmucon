//! Merkt sich Antworten der Erkennungsmodelle je Bildausschnitt. Nach einer Korrektur wird die
//! Seite neu berechnet; dabei fragt die Erkennung fast überall dieselben Stellen im selben Bild
//! noch einmal ab. Mit dem Zwischenspeicher rechnen die Modelle nur noch die neuen Stellen –
//! das macht Korrekturen vor allem in der Browser-Version deutlich schneller.

use image::GrayImage;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Mutex, OnceLock};


/// Kennung eines Bildes: Größe und rund 16 000 gleichmäßig verteilte Pixel. Verschiedene Seiten
/// unterscheiden sich darin praktisch immer; dasselbe Bild (auch als Kopie) ergibt dieselbe Kennung.
pub(crate) fn fingerprint(img: &GrayImage) -> u64 {
    let raw = img.as_raw();
    let step = (raw.len() / 16_384).max(1);
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ ((img.width() as u64) << 32 | img.height() as u64);
    for (i, &b) in raw.iter().step_by(step).enumerate() {
        h ^= b as u64 ^ ((i as u64) << 8);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Zwischenspeicher für ein Modell.
/// `limit`: Höchstzahl gemerkter Antworten (danach wird von vorn begonnen).
pub(crate) struct Memo<K, V> {
    map: OnceLock<Mutex<HashMap<K, V>>>,
    limit: usize,
}

impl<K: Hash + Eq + Clone, V: Clone> Memo<K, V> {
    pub(crate) const fn new(limit: usize) -> Self {
        Self { map: OnceLock::new(), limit }
    }

    fn map(&self) -> &Mutex<HashMap<K, V>> {
        self.map.get_or_init(|| Mutex::new(HashMap::new()))
    }

    pub(crate) fn get(&self, k: &K) -> Option<V> {
        self.map().lock().ok()?.get(k).cloned()
    }

    pub(crate) fn put(&self, k: K, v: V) {
        if let Ok(mut m) = self.map().lock() {
            if m.len() >= self.limit {
                m.clear();
            }
            m.insert(k, v);
        }
    }

    /// Antworten für viele Stellen: bekannte aus dem Speicher, nur die übrigen in einem Rutsch
    /// berechnen. `compute` bekommt die fehlenden Schlüssel und liefert gleich viele Antworten
    /// (oder keine, wenn kein Modell da ist – dann ist das Ergebnis leer).
    pub(crate) fn batch(&self, keys: &[K], compute: impl FnOnce(&[usize]) -> Vec<V>) -> Vec<V> {
        let mut out: Vec<Option<V>> = keys.iter().map(|k| self.get(k)).collect();
        let missing: Vec<usize> = (0..keys.len()).filter(|&i| out[i].is_none()).collect();
        if !missing.is_empty() {
            let got = compute(&missing);
            if got.len() != missing.len() {
                return vec![];
            }
            for (&i, v) in missing.iter().zip(got) {
                self.put(keys[i].clone(), v.clone());
                out[i] = Some(v);
            }
        }
        out.into_iter().map(|v| v.expect("alle gefüllt")).collect()
    }
}

/// Schlüssel für eine Stelle: Bild, Mitte, Linienabstand (exakt, als Bits).
pub(crate) fn key(fp: u64, x: f64, y: f64, il: f64) -> (u64, u64, u64, u64) {
    (fp, x.to_bits(), y.to_bits(), il.to_bits())
}

/// Kennung beliebiger Daten über ihre Debug-Ausgabe (für Notenzeilen o. ä.).
pub(crate) fn hash_debug<T: std::fmt::Debug>(v: &T) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    format!("{v:?}").hash(&mut h);
    h.finish()
}

/// Einstellungen für einen Modellaufruf, von dem mehrere gleichzeitig laufen: ein Rechenfaden je
/// Aufruf. Viele kleine Aufrufe nebeneinander nutzen die Prozessorkerne viel besser aus, als jeden
/// einzelnen auf alle Kerne zu verteilen; das Ergebnis ist dasselbe.
pub(crate) fn one_thread() -> Option<rten::RunOptions> {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    thread_local! {
        static POOL: std::sync::Arc<rten::ThreadPool> = std::sync::Arc::new(rten::ThreadPool::with_num_threads(1));
    }
    let mut opts = rten::RunOptions::default();
    opts.thread_pool = Some(POOL.with(|p| p.clone()));
    Some(opts)
}

/// Laufzeit eines Bausteins messen: mit `OMR_TIME=1` je Aufruf eine Zeile „Zeit <name> <ms>“
/// auf stderr (zum Aufsummieren). Ohne die Variable kostet es nichts – und im Browser, wo es keine
/// Uhr für `Instant` gibt, wird nie gemessen.
pub fn timed<T>(name: &str, f: impl FnOnce() -> T) -> T {
    if std::env::var_os("OMR_TIME").is_none() {
        return f();
    }
    let t = std::time::Instant::now();
    let r = f();
    eprintln!("Zeit {name} {:.1}", t.elapsed().as_secs_f64() * 1000.0);
    r
}
