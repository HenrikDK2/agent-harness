//! The models by size, for the guard and for `agent task` alike.

use crate::provider::ALL;
use std::path::Path;

pub fn dearest(model: &str) -> bool {
    dearest_family(model).is_some()
}

/// Whether the user wants this model never used.
pub fn never(model: &str) -> bool {
    let model = model.to_ascii_lowercase();
    ALL.into_iter().flat_map(|each| each.never()).any(|name| model.contains(name))
}

/// The name of the strongest model that this one is.
pub fn dearest_family(model: &str) -> Option<&'static str> {
    let model = model.to_ascii_lowercase();
    ALL.into_iter().flat_map(|each| each.strongest()).find(|name| model.contains(**name)).copied()
}

/// What follows a model below the middle one that failed, before any more effort.
pub fn above(model: &str, small: bool) -> Option<&'static str> {
    ALL.into_iter().find_map(|each| each.above(model, small))
}

/// The highest version of this family that T3 Code or Codex lists here: in the list of `instance` first, then in any.
pub fn latest(home: &Path, codex: &Path, family: &str, instance: &str) -> Option<String> {
    let caches = home.join(".t3/caches");
    let lists = |names: &[&str]| {
        let mut best: Option<(Vec<u32>, String)> = None;
        for name in names {
            // Codex keeps a list of its own.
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
    let all: Vec<&str> = ALL.into_iter().flat_map(|each| each.model_lists()).copied().collect();
    Some(instance).filter(|name| !name.is_empty() && !name.contains('/')).and_then(|name| lists(&[name])).or_else(|| lists(&all))
}
