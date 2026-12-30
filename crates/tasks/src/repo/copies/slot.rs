//! The folder of a copy: made ready, tidied and set apart.

use serde_json::Value;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use crate::repo::{decode, git, git_file, git_fine, names, now, path as named, text, Fields, Repo};
use crate::{Caller, Error, Result};
use super::*;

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
            let limit = repo.config().cache_gb as f64 * 1e9;
            trim(caller, path, limit)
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

/// Old builds and test output, the largest first, until the rest fits. Else every copy grows until the disk is full.
fn trim(caller: &Caller, path: &Path, limit: f64) -> Result<()> {
    let mut sizes: Vec<(u64, String)> = ignored(caller, path)?
        .into_iter()
        .filter(|name| !path.join(named(name)).join(".git").exists())
        .map(|name| (size(&path.join(named(name.trim_end_matches('/')))), name))
        .collect();
    sizes.sort_by(|a, b| b.cmp(a));
    let mut total: u64 = sizes.iter().map(|(each, _)| each).sum();
    for (each, name) in sizes {
        if total as f64 <= limit {
            return Ok(());
        }
        remove(&path.join(named(name.trim_end_matches('/'))));
        total -= each;
    }
    Ok(())
}

/// What it takes on the disk.
fn size(file: &Path) -> u64 {
    fn inside(folder: &Path) -> u64 {
        let Ok(entries) = fs::read_dir(folder) else { return 0 };
        entries
            .flatten()
            .map(|entry| {
                let each = entry.path();
                match fs::symlink_metadata(&each) {
                    Ok(about) if about.is_dir() => inside(&each),
                    // A link to a folder counts as a folder, and is not entered.
                    Ok(about) if !(about.is_symlink() && each.is_dir()) => about.blocks() * 512,
                    _ => 0,
                }
            })
            .sum()
    }
    match fs::symlink_metadata(file) {
        Ok(about) if !about.is_symlink() => about.blocks() * 512 + if about.is_dir() { inside(file) } else { 0 },
        _ => 0,
    }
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

/// `shutil.move`: also from one disk to another, and nothing is removed before all of it is there.
fn relocate(source: &Path, target: &Path) -> Result<()> {
    let mut target = target.to_path_buf();
    if target.is_dir() {
        target = target.join(source.file_name().unwrap_or_default());
        if target.exists() {
            return Err(Error::Fault(format!("Destination path '{}' already exists", target.display())));
        }
    }
    if fs::rename(source, &target).is_ok() {
        return Ok(());
    }
    copy_all(source, &target)?;
    if source.is_dir() && !source.is_symlink() {
        fs::remove_dir_all(source)?;
    } else {
        fs::remove_file(source)?;
    }
    Ok(())
}

/// Links as links, files with their mode and time.
fn copy_all(source: &Path, target: &Path) -> Result<()> {
    let about = fs::symlink_metadata(source)?;
    if about.is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(source)?, target)?;
    } else if about.is_dir() {
        fs::create_dir(target)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            copy_all(&entry.path(), &target.join(entry.file_name()))?;
        }
        fs::set_permissions(target, about.permissions())?;
    } else if about.is_file() {
        fs::copy(source, target)?;
        // A file that may not be written keeps the time of now.
        if let Ok(file) = fs::OpenOptions::new().write(true).open(target) {
            file.set_modified(about.modified()?)?;
        }
    } else {
        return Err(Error::Fault(format!("{} is no file that can be moved", source.display())));
    }
    Ok(())
}

/// Take files that a check or proof wrote out of the copy, so the check sees what main will have. Where they are now.
pub fn set_apart(repo: &Repo, task: &Value, path: &Path, files: &[String]) -> Result<PathBuf> {
    let caller = repo.caller;
    let folder = repo.home.join("left-out").join(task.id().to_string());
    let modules = submodules(caller, path)?;
    let parent_of = |file: &Path| file.parent().map_or(Ok(()), fs::create_dir_all);
    for name in files {
        let (source, target) = (path.join(named(name)), folder.join(named(name)));
        if modules.contains(name) {
            // It stays where it is, and its changes become a patch.
            let commit = git(caller, &["rev-parse", &format!("HEAD:{name}")], path)?;
            parent_of(&target)?;
            let output = format!("--output={}.patch", text(&target));
            git(caller, &["diff-index", "-p", "--binary", "--submodule=diff", &output, &commit], &source)?;
            git(caller, &["submodule", "update", "-q", "--force", "--recursive", "--", name], path)?;
            continue;
        }
        // Behind a link it is not in the copy, and moving it would take it from wherever the link points.
        if !behind_link(path, name) && fs::symlink_metadata(&source).is_ok() {
            parent_of(&target)?;
            relocate(&source, &target)?;
        }
        if git_ok(caller, &["cat-file", "-e", &format!("HEAD:{name}")], path)? {
            git(caller, &["checkout", "-q", "HEAD", "--", name], path)?;
        }
    }
    Ok(folder)
}
