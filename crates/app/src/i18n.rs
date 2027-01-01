//! Every visible text, by key, from `lang/es*.json`. A missing key shows itself, so mistakes are easy to see.
use std::{
    collections::{HashMap, HashSet},
    sync::{Mutex, OnceLock},
};

/// Each tab has its own file, next to the common one.
const FILES: [(&str, &str); 6] = [
    ("es.json", include_str!("../lang/es.json")),
    ("es.color.json", include_str!("../lang/es.color.json")),
    ("es.audio.json", include_str!("../lang/es.audio.json")),
    ("es.scene3d.json", include_str!("../lang/es.scene3d.json")),
    ("es.texture.json", include_str!("../lang/es.texture.json")),
    ("es.export.json", include_str!("../lang/es.export.json")),
];

fn table() -> &'static HashMap<String, String> {
    static T: OnceLock<HashMap<String, String>> = OnceLock::new();
    T.get_or_init(|| {
        FILES
            .iter()
            .flat_map(|(name, text)| {
                serde_json::from_str(text).unwrap_or_else(|e| {
                    log::error!("{name}: {e}");
                    HashMap::new()
                })
            })
            .collect()
    })
}

/// Text for `key`.
pub fn t(key: &str) -> &'static str {
    if let Some(v) = table().get(key) {
        return v;
    }
    static MISSING: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let Ok(mut m) = MISSING.get_or_init(Default::default).lock() else { return "?" };
    if let Some(k) = m.get(key) {
        return k;
    }
    log::warn!("missing text: {key}");
    // Kept for the whole run; there are as many as mistakes in the code.
    let k: &'static str = Box::leak(key.to_owned().into_boxed_str());
    m.insert(k);
    k
}

/// Text for `key` with `{name}` replaced by the values given.
pub fn tf(key: &str, args: &[(&str, &str)]) -> String {
    args.iter().fold(t(key).to_owned(), |s, (k, v)| s.replace(&format!("{{{k}}}"), v))
}

/// Whether the text exists.
pub fn has(key: &str) -> bool {
    table().contains_key(key)
}

/// Every key there is.
#[cfg(test)]
pub(crate) fn keys() -> impl Iterator<Item = &'static str> {
    table().keys().map(String::as_str)
}

/// `1,5` instead of `1.5`, without useless zeros after `decimals`.
pub fn number(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    let s = if decimals > 0 { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    if s == "-0" { "0".into() } else { s.replace('.', ",") }
}

/// Reads a number typed with comma or point.
pub fn parse_number(s: &str) -> Option<f64> {
    let s: String =
        s.trim().replace(',', ".").chars().take_while(|c| c.is_ascii_digit() || "+-.".contains(*c)).collect();
    s.parse().ok()
}
