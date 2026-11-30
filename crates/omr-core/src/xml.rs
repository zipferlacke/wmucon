//! Kleine Helfer rund um quick-xml.

use quick_xml::events::BytesStart;
use std::collections::HashMap;

/// Lokaler Elementname ohne Namespace-Präfix.
pub fn local_name(e: &BytesStart) -> String {
    let n = e.local_name();
    let s: &str = n.as_ref();
    s.to_string()
}

/// Alle Attribute eines Elements als Map (Werte unescaped, Fehler werden ignoriert).
pub fn attrs(e: &BytesStart) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for a in e.attributes().flatten() {
        let ln = a.key.local_name();
        let key: String = AsRef::<str>::as_ref(&ln).to_string();
        let raw: String = a.value.to_string();
        let value = quick_xml::escape::unescape(&raw)
            .map(|v| v.into_owned())
            .unwrap_or(raw);
        map.insert(key, value);
    }
    map
}

pub fn get_f64(map: &HashMap<String, String>, key: &str) -> Option<f64> {
    map.get(key).and_then(|v| v.trim().parse::<f64>().ok())
}

pub fn get_i64(map: &HashMap<String, String>, key: &str) -> Option<i64> {
    map.get(key).and_then(|v| v.trim().parse::<f64>().ok()).map(|v| v as i64)
}

/// Audiveris schreibt boolesche Attribute nur, wenn sie wahr sind (`abnormal="true"`).
pub fn get_bool(map: &HashMap<String, String>, key: &str) -> bool {
    matches!(map.get(key).map(|s| s.as_str()), Some("true") | Some("yes") | Some("1"))
}
