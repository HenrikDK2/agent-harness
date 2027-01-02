//! Submodules inside a copy.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use crate::repo::{decode, git_file, git_fine, names, os, path as named, text, Repo};
use crate::{stop, Caller, Result};
use super::*;

/// The submodules that are there, also those of submodules.
pub fn submodules(caller: &Caller, path: &Path) -> Result<Vec<String>> {
    let mut all = Vec::new();
    if !path.join(".gitmodules").is_file() {
        return Ok(all);
    }
    let run = git_fine(caller, &["config", "-z", "-f", ".gitmodules", "--get-regexp", r"\.path$"], path)?; // Fails when the last one was removed.
    for entry in decode(&run.stdout).split('\0').filter(|entry| !entry.is_empty()) {
        let module = entry.split_once('\n').map_or("", |(_, value)| value);
        if path.join(named(module)).join(".git").exists() {
            all.push(module.to_string());
            all.extend(submodules(caller, &path.join(named(module)))?.into_iter().map(|inner| format!("{module}/{inner}")));
        }
    }
    Ok(all)
}

/// (submodule, name) of each new file inside one.
pub fn inside_submodules(caller: &Caller, path: &Path) -> Result<BTreeSet<(String, String)>> {
    let mut found = BTreeSet::new();
    for module in submodules(caller, path)? {
        for name in names(caller, &["ls-files", "--others", "--exclude-standard"], &path.join(named(&module)))? {
            found.insert((module.clone(), name));
        }
    }
    Ok(found)
}

/// Let git ignore these new files inside submodules, in this copy only. What was built there can be used again.
pub fn hide(caller: &Caller, path: &Path, files: &BTreeSet<(String, String)>) -> Result<()> {
    for (module, name) in files {
        let exclude = git_file(caller, &path.join(named(module)), "info/exclude")?;
        if let Some(parent) = exclude.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut line = String::from("\n/");
        for c in name.chars() {
            if r"\*?[] ".contains(c) {
                line.push('\\');
            }
            line.push(c);
        }
        fs::OpenOptions::new().append(true).create(true).open(&exclude)?.write_all(os(&line).as_bytes())?;
    }
    Ok(())
}

/// What was committed inside submodules here goes to the same ones of the main checkout, as main will name it. Those that could not.
pub fn hand_over(repo: &Repo, path: &Path) -> Result<Vec<String>> {
    let (caller, checkout, mut lost) = (repo.caller, repo.checkout(), Vec::new());
    for name in submodules(caller, path)? {
        let from = path.join(named(&name));
        let commit = git_said(caller, &["rev-parse", "HEAD"], &from)?;
        // Fetched from its own origin: all can get it there.
        if !git_said(caller, &["branch", "-r", "--contains", &commit], &from)?.is_empty() {
            continue;
        }
        let to = checkout.as_ref().map(|checkout| checkout.join(named(&name))).filter(|to| to.join(".git").exists());
        if to.as_ref().is_some_and(|to| git_ok(caller, &["cat-file", "-e", &commit], to).unwrap_or(false)) {
            continue;
        }
        let kept = to.is_some_and(|to| git_fine(caller, &["fetch", "-q", &text(&from), &format!("{commit}:refs/heads/agent-work/{}", &commit[..commit.len().min(10)])], &to).is_ok_and(|run| run.status.success()));
        if !kept {
            lost.push(name);
        }
    }
    Ok(lost)
}

/// The submodules in use, at the commits this copy names. Only for a copy with nothing unsaved.
pub fn fresh_submodules(repo: &Repo, path: &Path, must: bool) -> Result<()> {
    let caller = repo.caller;
    if !path.join(".gitmodules").is_file() {
        return Ok(());
    }
    // Also those that only an earlier worker fetched here.
    let checkout = repo.checkout();
    let mut used: Vec<String> = Vec::new();
    for folder in checkout.iter().map(PathBuf::as_path).chain([path]) {
        let run = git_fine(caller, &["submodule", "status"], folder)?;
        for line in decode(&run.stdout).lines().filter(|line| !line.starts_with('-')) {
            if let Some(name) = line.get(1..).and_then(|rest| rest.split_whitespace().nth(1)) {
                if !used.iter().any(|each| each == name) {
                    used.push(name.to_string());
                }
            }
        }
    }
    for name in &used {
        let update = || git_fine(caller, &["submodule", "update", "-q", "--init", "--recursive", "--", name], path);
        if update()?.status.success() {
            continue;
        }
        // A commit that nobody pushed yet is still in the copy where it was made.
        let commit = git_said(caller, &["rev-parse", "-q", "--verify", &format!(":{name}")], path)?;
        let mut others: Vec<PathBuf> = fs::read_dir(&repo.slots).map(|slots| slots.flatten().map(|slot| slot.path().join(named(name)).join(".git")).collect()).unwrap_or_default();
        others.extend(checkout.iter().map(|checkout| checkout.join(named(name)).join(".git")));
        for other in others {
            let Some(at) = other.parent() else { continue };
            let inside = path.join(named(name));
            if other.exists() && at != inside && git_ok(caller, &["cat-file", "-e", &commit], at)? {
                git_fine(caller, &["fetch", "-q", &text(at), &commit], &inside)?;
                break;
            }
        }
        let failed = update()?;
        if !failed.status.success() {
            if must && path.join(named(name)).join(".git").exists() {
                // Else `done` would take the submodule back to where it is now.
                let why = decode(&failed.stderr).trim().to_string();
                let from = why.chars().count().saturating_sub(300);
                return stop(format!("Could not get the right commit of submodule {name}: {}\nTell the user.", why.chars().skip(from).collect::<String>()));
            }
            caller.warn(format!("agent task: could not get submodule {name}"));
        }
    }
    Ok(())
}
