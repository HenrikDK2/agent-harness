//! The folder of a copy: made ready, tidied and set apart.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use crate::repo::{decode, git, git_file, git_fine, names, now, path as named, text, Repo};
use crate::{Caller, Error, Result};
use super::*;
use super::disk;

/// What a killed command left in a copy: git's lock, and live files that belong to the main checkout.
pub fn tidy(caller: &Caller, path: &Path) -> Result<()> {
    let lock = git_file(caller, path, "index.lock")?;
    if lock.exists() && now() - (fs::metadata(&lock)?.mtime() as f64) > 60.0 {
        fs::remove_file(&lock)?;
    }
    let note = git_file(caller, path, "agent-live")?;
    if !note.exists() {
        return Ok(());
    }
    let listed = decode(&fs::read(&note)?);
    let files: Vec<String> = listed.split('\0').filter(|name| !name.is_empty()).map(String::from).collect();
    clear(path, &files)?;
    for name in &files {
        if git_ok(caller, &["cat-file", "-e", &format!("HEAD:{name}")], path)? {
            git(caller, &["checkout", "-q", "HEAD", "--", name], path)?;
        }
    }
    fs::remove_file(&note)?;
    Ok(())
}

/// What git ignores here. A folder counts as one name.
pub fn ignored(caller: &Caller, path: &Path) -> Result<Vec<String>> {
    let mut listed = names(caller, &["ls-files", "--others", "--ignored", "--exclude-standard", "--directory"], path)?;
    listed.sort();
    let (mut found, mut folder) = (Vec::new(), String::new());
    for name in listed {
        if !folder.is_empty() && name.starts_with(&folder) {
            continue;
        }
        if name.ends_with('/') {
            folder = name.clone();
        }
        found.push(name);
    }
    Ok(found)
}

/// Keep a copy that git cannot read or save. Returns where its files are now.
pub(super) fn set_aside(caller: &Caller, path: &Path) -> Result<String> {
    let kept = path.with_file_name(format!("{}-broken-{}", text(Path::new(path.file_name().unwrap_or_default())), now() as i64));
    let kept = path.with_file_name(named(&text(&kept)).file_name().unwrap_or_default());
    let (from, to) = (text(path), text(&kept));
    // Locked, so that git keeps what it knows about this copy, such as commits inside submodules.
    git_fine(caller, &["update-ref", "--no-deref", "HEAD", "HEAD"], path)?; // Leaves the task's branch, also in the middle of a conflict.
    git_fine(caller, &["worktree", "lock", "--reason", "agent task kept it", &from], path)?;
    fs::rename(path, &kept)?;
    git_fine(caller, &["worktree", "repair", &to], &kept)?;
    caller.warn(format!("agent task: git cannot save {from}. Its files are kept in {to}"));
    Ok(to)
}

/// A clean copy at `revision`. Ignored files such as build caches stay, which keeps builds fast.
pub fn prepare(repo: &Repo, path: &Path, revision: &str, keep: bool) -> Result<()> {
    let caller = repo.caller;
    // The limit is kept apart, so that a copy is handed out without a walk over it.
    disk::look(caller);
    if path.join(".git").exists() {
        let cleaned = (|| {
            tidy(caller, path)?;
            if keep {
                save_leftovers(caller, path, "found in a copy nobody was using", "agent-work/leftover")?;
            } else {
                git(caller, &["add", "-A", "--sparse"], path)?;
            }
            let force: &[&str] = if keep { &[] } else { &["--force"] };
            git(caller, &[&["checkout", "-q"], force, &["--detach", revision]].concat(), path)?;
            fresh_submodules(repo, path, false)?;
            Ok(())
        })();
        match cleaned {
            Err(Error::Stop(_)) => set_aside(caller, path)?,
            done => return done,
        };
    } else if path.exists() {
        set_aside(caller, path)?;
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    git(caller, &["worktree", "prune"], &repo.home)?;
    git(caller, &["worktree", "add", "-q", "--force", "--detach", &text(path), revision], &repo.home)?;
    fresh_submodules(repo, path, false)
}

/// A folder with all inside, or one file or link. What cannot be removed stays.
pub fn remove(file: &Path) {
    if file.is_dir() && !file.is_symlink() {
        if let Ok(entries) = fs::read_dir(file) {
            entries.flatten().for_each(|entry| remove(&entry.path()));
        }
        let _ = fs::remove_dir(file);
    } else {
        let _ = fs::remove_file(file);
    }
}
