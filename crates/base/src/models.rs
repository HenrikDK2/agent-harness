//! The models by size, for the guard and for `agent task` alike.

use std::path::Path;

/// The strongest model of each provider.
pub const DEAREST: [&str; 3] = ["opus", "fable", "astra"];

pub fn dearest(model: &str) -> bool {
    let model = model.to_ascii_lowercase();
    DEAREST.iter().any(|name| model.contains(name))
}

/// The middle and the small model of "Claude", "Codex" or "Google", and the strongest where one can be asked for.
pub fn sizes(provider: &str) -> (&'static str, &'static str, &'static str) {
    match provider {
        "Codex" => ("sol", "luna", "astra"),
        "Google" => ("neon", "helium", ""),
        _ => ("sonnet", "haiku", "opus"),
    }
}

/// What follows a model below the middle one that failed, before any more effort. Terra lies between Luna and Sol, so a
/// `small` task that was too hard for Luna goes there.
pub fn above(model: &str, small: bool) -> Option<&'static str> {
    let steps = [("haiku", "sonnet"), ("luna", if small { "terra" } else { "sol" }), ("terra", "sol"), ("helium", "neon")];
    steps.into_iter().find(|(below, _)| model.contains(below)).map(|(_, next)| next)
}

/// The highest version of this family that T3 Code or Codex lists here: in the list of `instance` first, then in any.
pub fn latest(home: &Path, codex: &Path, family: &str, instance: &str) -> Option<String> {
    let caches = home.join(".t3/caches");
    let lists = |names: &[&str]| {
        let mut best: Option<(Vec<u32>, String)> = None;
        for name in names {
            let file = if *name == "models_cache" { codex.join("models_cache.json") } else { caches.join(format!("{name}.json")) };
            let Ok(text) = std::fs::read_to_string(file) else { continue };
            for after in text.split("\"slug\"").skip(1) {
                let Some(slug) = after.split('"').nth(1).filter(|slug| slug.split('-').any(|part| part == family)) else { continue };
                let version: Vec<u32> = slug.split(['-', '.']).filter_map(|part| part.parse().ok()).collect();
                if best.as_ref().is_none_or(|(held, _)| version > *held) {
                    best = Some((version, slug.into()));
                }
            }
        }
        best.map(|(_, slug)| slug)
    };
    Some(instance).filter(|name| !name.is_empty() && !name.contains('/')).and_then(|name| lists(&[name])).or_else(|| lists(&["claudeAgent", "claudeWorker", "codex", "models_cache", "antigravity"]))
}
