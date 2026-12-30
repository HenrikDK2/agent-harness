//! What in a repository says where git finds its settings: the copies and the submodules.

use crate::json;
use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use super::mounts::lexical;
use super::places::{real, text};

/// The folders in this one.
fn folders_in(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder).into_iter().flatten().flatten().filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())).map(|entry| entry.path()).collect()
}

/// The git folders of the submodules in this folder of modules, also those of submodules in submodules.
fn modules(folder: &Path) -> Vec<PathBuf> {
    let mut look = vec![folder.to_path_buf()];
    let mut found = Vec::new();
    while let Some(folder) = look.pop() {
        for inner in folders_in(&folder) {
            if inner.join("HEAD").is_file() {
                look.push(inner.join("modules"));
                found.push(inner);
            } else {
                // A name with a slash.
                look.push(inner);
            }
        }
    }
    found
}

/// A repository folder that has no `commondir` gets one that says: here. One that is missing cannot be shut, and it says
/// where git reads the settings. A wrong one is put right.
fn point_here(folder: &Path) -> Result<PathBuf, String> {
    let file = folder.join("commondir");
    let said = text(&file);
    if said.is_empty() || fs::canonicalize(folder.join(said.trim())).ok() != fs::canonicalize(folder).ok() {
        fs::write(&file, ".\n").map_err(|why| format!("{}: {why}", file.display()))?;
    }
    Ok(file)
}

/// The copies that this command works in, each with its folder under `.git/worktrees`: the one it starts in, also one
/// that an app made for its thread, and those of the running tasks of this agent. Where the owner cannot be told, as with
/// `shared`, a running task's copy stays open.
fn works_in(gitdir: &Path, slots: &Path, agent: &str, here: &Path) -> Vec<(PathBuf, PathBuf)> {
    let mut copies = BTreeSet::new();
    match here.strip_prefix(slots) {
        Ok(below) => copies.extend(below.components().next().map(|name| slots.join(name))),
        Err(_) => copies.extend(here.ancestors().find(|at| at.join(".git").exists()).map(Path::to_path_buf)),
    }
    let list = text(gitdir.join("agent/tasks.json"));
    if let Some(book) = json::parse_only(list.as_bytes(), &["shared", "tasks", "tries", "who", "slot", "state"]) {
        let shared = book.get("shared").is_some_and(json::Value::truthy);
        let thread = if shared { String::new() } else { std::env::var("T3CODE_THREAD_ID").unwrap_or_default() };
        // As the task code says who someone is.
        let me = if agent.is_empty() { thread } else { format!("{thread}:{agent}") };
        if let Some(json::Value::Arr(tasks)) = book.get("tasks") {
            for task in tasks {
                let who = match task.get("tries") {
                    Some(json::Value::Arr(tries)) => tries.last().and_then(|last| last.get("who")).and_then(json::Value::str),
                    _ => None,
                };
                let slot = match task.get("slot") {
                    Some(json::Value::Int(slot)) => slot.clone(),
                    _ => continue,
                };
                if task.get("state").and_then(json::Value::str) == Some(b"running") && (shared || who.is_some_and(|who| who.is_empty() || who == me.as_bytes())) {
                    copies.insert(slots.join(slot));
                }
            }
        }
    }
    let of_git = |copy: PathBuf| {
        let dot = copy.join(".git");
        let folder = fs::canonicalize(copy.join(text(&dot).trim().strip_prefix("gitdir: ")?)).ok()?;
        // And git's own entry names this copy, or any file could have one opened.
        let back = folder.join(text(folder.join("gitdir")).trim());
        (folder.parent() == Some(&gitdir.join("worktrees")) && real(&back) == real(&dot)).then_some((copy, folder))
    };
    copies.into_iter().filter_map(of_git).collect()
}

/// What says where a repository or its settings are: git outside runs what those name. So the folders of all copies and
/// of all submodules are read-only, each with one mount however many there are, and what the command works in is opened
/// again, with what points elsewhere held in it.
#[derive(Default)]
pub(super) struct Pointers {
    pub(super) shut: Vec<PathBuf>,
    pub(super) open: Vec<PathBuf>,
    /// The folder that stays writable, and what is read-only in it.
    pub(super) held: Vec<(PathBuf, PathBuf)>,
}

pub(super) fn pointers(gitdir: &Path, slots: &Path, agent: &str, here: &Path) -> Result<Pointers, String> {
    let mut found = Pointers::default();
    for folder in [slots.to_path_buf(), gitdir.join("worktrees"), gitdir.join("modules")] {
        fs::create_dir_all(&folder).map_err(|why| format!("{}: {why}", folder.display()))?;
        found.shut.push(folder);
    }
    found.shut.push(point_here(gitdir)?);
    // With this on, each folder of the repository has settings of its own too.
    let each_has_own = |config: PathBuf| text(config).to_lowercase().contains("worktreeconfig");
    let apart = each_has_own(gitdir.join("config"));
    let own = |folder: &Path, apart: bool| {
        let file = folder.join("config.worktree");
        if apart {
            let _ = OpenOptions::new().append(true).create(true).open(&file);
        }
        file
    };
    found.shut.push(own(gitdir, apart));
    for (copy, folder) in works_in(gitdir, slots, agent, here) {
        found.held.push((copy.clone(), copy.join(".git")));
        for file in [folder.join("commondir"), folder.join("gitdir"), own(&folder, apart)] {
            found.held.push((folder.clone(), file));
        }
        for module in modules(&folder.join("modules")) {
            let config = module.join("config");
            let _ = fs::create_dir_all(module.join("hooks"));
            for file in [point_here(&module)?, config.clone(), own(&module, each_has_own(config.clone())), module.join("hooks")] {
                found.held.push((folder.clone(), file));
            }
            let top = text(&config).lines().filter_map(|line| line.split_once('=')).find(|(key, _)| key.trim() == "worktree").map(|(_, top)| top.trim().to_string());
            found.held.extend(top.map(|top| (copy.clone(), lexical(&module.join(top).join(".git")))));
        }
        let name = copy.file_name().unwrap_or_default().to_string_lossy().into_owned();
        found.open.extend([copy, folder, slots.join(format!("scratch-{name}"))]);
    }
    Ok(found)
}
