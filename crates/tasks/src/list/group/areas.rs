//! Compare tasks by their changed files and the folders that contain them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::repo::{git_fine, Fields, Repo};
use crate::Result;
use serde_json::Value;

pub(super) type Paths = BTreeSet<String>;
type Weights = BTreeMap<String, f64>;

pub(super) struct Files {
    pub(super) paths: Paths,
    from_branch: bool,
}

fn source(name: &str) -> bool {
    !matches!(Path::new(name).extension().and_then(|ext| ext.to_str()).unwrap_or_default().to_ascii_lowercase().as_str(),
        "md" | "markdown" | "lock" | "html" | "htm" | "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico" | "avif" | "tiff")
}

pub(super) fn named(root: &Path, task: &Value) -> Paths {
    task.strs("words").into_iter().chain([task.str("brief")])
        .flat_map(|words| words.split(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '-' | '.' | '/')))
        .filter_map(|word| {
            let name = word.trim_end_matches('.').trim_start_matches("./");
            if name.is_empty() || name == "." || name.split('/').any(|part| matches!(part, "" | ".." | ".git")) {
                return None;
            }
            (root.join(name).is_file() && source(name)).then(|| name.to_string())
        })
        .collect()
}

pub(super) fn paths(repo: &Repo, root: &Path, task: &Value) -> Result<Files> {
    let range = format!("{}...refs/heads/agent-work/{}", repo.main, task.id());
    let diff = git_fine(repo.caller, &["diff", "-z", "--name-only", "--no-renames", &range, "--"], &repo.home)?;
    if !diff.status.success() {
        return Ok(Files { paths: named(root, task), from_branch: false });
    }
    let names = crate::repo::decode(&diff.stdout);
    let paths = names.split('\0').filter(|name| !name.is_empty() && source(name)).map(str::to_string).collect();
    Ok(Files { paths, from_branch: true })
}

fn folders(name: &str) -> impl Iterator<Item = &str> {
    name.match_indices('/').enumerate().filter(|(at, _)| (2..7).contains(at)).map(|(_, (end, _))| &name[..end])
}

fn features(files: &Files) -> Weights {
    let mut weights = Weights::new();
    let weight = if files.from_branch { 2.0 } else { 1.0 };
    for file in &files.paths {
        *weights.entry(file.clone()).or_default() += weight;
        for folder in folders(file) {
            *weights.entry(folder.to_string()).or_default() += 1.0;
        }
    }
    weights
}

pub(super) fn shared(ids: &[i64], paths: &BTreeMap<i64, Files>) -> Option<String> {
    let mut counts = BTreeMap::new();
    for id in ids {
        let folders: BTreeSet<_> = paths.get(id).into_iter().flat_map(|files| &files.paths).flat_map(|name| {
            name.match_indices('/').map(move |(at, _)| &name[..at])
        }).collect();
        for folder in folders {
            *counts.entry(folder).or_insert(0) += 1;
        }
    }
    counts.into_iter().filter(|(_, count)| *count >= 2).max_by_key(|(name, count)| (*count, name.len())).map(|(name, _)| name.to_string())
}

pub(super) struct Similarity(BTreeMap<(i64, i64), f64>);

impl Similarity {
    pub(super) fn new(paths: &BTreeMap<i64, Files>) -> Self {
        let mut vectors: BTreeMap<_, _> = paths.iter().map(|(&id, paths)| (id, features(paths))).collect();
        let mut df = BTreeMap::new();
        for vector in vectors.values() {
            for word in vector.keys() {
                *df.entry(word.clone()).or_insert(0) += 1;
            }
        }
        let count = (1 + vectors.len()) as f64;
        for vector in vectors.values_mut() {
            for (word, weight) in vector.iter_mut() {
                *weight = (1.0 + weight.ln()) * (count / f64::from(df[word])).ln();
            }
            let length = vector.values().map(|weight| weight * weight).sum::<f64>().sqrt();
            for weight in vector.values_mut() {
                *weight /= length;
            }
        }
        let mut pairs = BTreeMap::new();
        for (&a, left) in &vectors {
            for (&b, right) in vectors.range((std::ops::Bound::Excluded(a), std::ops::Bound::Unbounded)) {
                let score = left.iter().filter_map(|(word, weight)| right.get(word).map(|other| weight * other)).sum();
                pairs.insert((a, b), score);
            }
        }
        Self(pairs)
    }

    pub(super) fn between(&self, left: &[i64], right: &[i64]) -> f64 {
        left.iter().flat_map(|&a| right.iter().map(move |&b| self.0[&(a.min(b), a.max(b))])).sum::<f64>()
            / (left.len() * right.len()) as f64
    }
}
