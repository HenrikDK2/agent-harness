//! The workers' own copies of the code, and the branches that keep unfinished work.

use regex::Regex;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::ffi::CString;
use std::fs;
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

use super::repo::{decode, dirty, find, find_mut, git, git_file, git_fine, git_in, git_with, moved_on, names, now, os, path as named, text, Fields, Repo, DAY};
use super::{stop, Caller, Error, Result};

/// The last lines, indented. 12 where Python says nothing.
pub fn tail(text: &str, lines: usize) -> String {
    let kept: Vec<String> = text.split(['\n', '\r']).filter(|line| !line.trim().is_empty()).map(|line| line.chars().take(220).collect()).collect();
    let from = kept.len().saturating_sub(lines);
    kept[from..].iter().map(|line| format!("  {line}")).collect::<Vec<_>>().join("\n")
}

/// Git with more in its environment or on its input, and a refusal when it fails.
pub(crate) fn git_given(caller: &Caller, args: &[&str], cwd: &Path, env: &[(&str, &str)], given: Option<&[u8]>) -> Result<String> {
    let run = git_with(caller, args, cwd, env, given)?;
    if !run.status.success() {
        let said = if run.stderr.is_empty() { &run.stdout } else { &run.stderr };
        return stop(format!("git {} failed: {}", args[0], decode(said).trim()));
    }
    Ok(decode(&run.stdout).trim_end_matches('\n').to_string())
}

/// Whether git ends with 0.
pub(crate) fn git_ok(caller: &Caller, args: &[&str], cwd: &Path) -> Result<bool> {
    Ok(git_fine(caller, args, cwd)?.status.success())
}

/// What git printed, also when it failed, without the blanks around it.
pub(crate) fn git_said(caller: &Caller, args: &[&str], cwd: &Path) -> Result<String> {
    Ok(decode(&git_fine(caller, args, cwd)?.stdout).trim().to_string())
}

/// The name itself, or with the first free number behind it.
pub fn unused(caller: &Caller, name: &str, cwd: &Path) -> Result<String> {
    let (mut number, mut free) = (1, name.to_string());
    while git_ok(caller, &["rev-parse", "-q", "--verify", &format!("refs/heads/{free}")], cwd)? {
        number += 1;
        free = format!("{name}-{number}");
    }
    Ok(free)
}

pub fn within(caller: &Caller, commit: &str, tip: &str, path: &Path) -> Result<bool> {
    git_ok(caller, &["merge-base", "--is-ancestor", commit, tip], path)
}

/// The state of main that this copy is built on, also when the user has removed that from main since.
pub fn origin(caller: &Caller, task: &Value, path: &Path, main: &str) -> Result<String> {
    for each in task.strs("brought").into_iter().rev() {
        if within(caller, each, "HEAD", path)? {
            if !within(caller, each, main, path)? {
                return Ok(each.to_string());
            }
            break;
        }
    }
    git(caller, &["merge-base", main, "HEAD"], path)
}

pub fn conflicts(caller: &Caller, path: &Path) -> Result<Vec<String>> {
    names(caller, &["diff", "--name-only", "--diff-filter=U"], path)
}

/// The git operation that is half done in a folder, if any.
pub fn unfinished(caller: &Caller, path: &Path) -> Result<String> {
    let steps = [("MERGE_HEAD", "merge"), ("rebase-merge", "rebase"), ("rebase-apply", "rebase"), ("CHERRY_PICK_HEAD", "cherry-pick"), ("REVERT_HEAD", "revert"), ("BISECT_START", "bisect")];
    for (file, name) in steps {
        if git_file(caller, path, file)?.exists() {
            return Ok(name.into());
        }
    }
    Ok(String::new())
}

/// Keep a half-made merge on a branch of its own. The work itself goes back to before it.
fn undo_half(caller: &Caller, path: &Path, name: &str, branch: &str) -> Result<()> {
    let operation = unfinished(caller, path)?;
    if operation.is_empty() {
        return Ok(());
    }
    let file = git_file(caller, path, "agent-index")?;
    let file = text(&file);
    let index = [("GIT_INDEX_FILE", file.as_str())];
    git_given(caller, &["read-tree", "HEAD"], path, &index, None)?;
    git_given(caller, &["add", "-A"], path, &index, None)?;
    let written = git_given(caller, &["write-tree"], path, &index, None)?;
    let commit = git(caller, &["commit-tree", &written, "-p", "HEAD", "-m", &format!("Half a {operation}: {name}")], path)?;
    let free = unused(caller, &format!("{branch}-half-merged"), path)?;
    git(caller, &["branch", &free, &commit], path)?;
    git(caller, &[&operation, if operation == "bisect" { "reset" } else { "--abort" }], path)?;
    Ok(())
}

/// Commit whatever is unfinished in a copy, so nothing is ever lost.
fn save_leftovers(caller: &Caller, path: &Path, name: &str, branch: &str) -> Result<()> {
    undo_half(caller, path, name, branch)?;
    if !dirty(caller, path, &[])?.is_empty() {
        git(caller, &["add", "-A", "--sparse"], path)?;
        let left = names(caller, &["diff", "--name-only", "--ignore-submodules=none"], path)?;
        if !left.is_empty() {
            return stop(format!("Unsaved work inside {}, which is a repository of its own", left.join(", ")));
        }
        git(caller, &["commit", "-q", "--no-verify", "--allow-empty", "-m", &format!("Unfinished: {name}")], path)?;
        if git(caller, &["branch", "--show-current"], path)?.is_empty() {
            let free = unused(caller, branch, path)?;
            git(caller, &["branch", &free], path)?;
        }
    }
    if git_file(caller, path, "sequencer")?.exists() {
        // Else the next task here cannot pick commits.
        git_fine(caller, &["cherry-pick", "--quit"], path)?;
    }
    Ok(())
}

/// Whether a folder on the way is a link, so this name is really a file somewhere else.
pub fn behind_link(folder: &Path, name: &str) -> bool {
    named(name).ancestors().skip(1).any(|parent| if parent.as_os_str().is_empty() { folder.is_symlink() } else { folder.join(parent).is_symlink() })
}

/// Where a name below a folder really is: the folder that holds it, opened one step at a time, and its last part.
enum Way {
    Open(OwnedFd, CString),
    /// This part of the name is a link, so what follows it is somewhere else.
    Link(PathBuf),
    Missing,
}

/// Nothing that is written or removed in the main checkout or a copy goes through a link that lies on the way, and
/// nothing leaves the folder. By hand, as `openat2` is not there on older kernels. `make`: make the folders on the way.
fn way(root: &Path, name: &str, make: bool) -> Result<Way> {
    let spelled = named(name);
    let mut parts = Vec::new();
    for part in spelled.components() {
        let Component::Normal(part) = part else { return Err(Error::Fault(format!("{name} is not a name inside {}", text(root)))) };
        parts.push(CString::new(part.as_bytes()).map_err(|why| Error::Fault(why.to_string()))?);
    }
    let Some(leaf) = parts.pop() else { return Ok(Way::Missing) };
    let mut folder: OwnedFd = fs::OpenOptions::new().read(true).custom_flags(libc::O_PATH | libc::O_DIRECTORY).open(root)?.into();
    let flags = libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    for (at, part) in parts.iter().enumerate() {
        let enter = || {
            let found = unsafe { libc::openat(folder.as_raw_fd(), part.as_ptr(), flags) };
            if found < 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(unsafe { OwnedFd::from_raw_fd(found) })
            }
        };
        let mut entered = enter();
        if make && entered.as_ref().is_err_and(|why| why.kind() == io::ErrorKind::NotFound) {
            if unsafe { libc::mkdirat(folder.as_raw_fd(), part.as_ptr(), 0o777) } != 0 {
                let why = io::Error::last_os_error();
                if why.kind() != io::ErrorKind::AlreadyExists {
                    return Err(why.into());
                }
            }
            entered = enter();
        }
        folder = match entered {
            Ok(next) => next,
            Err(why) => {
                let prefix: PathBuf = spelled.components().take(at + 1).collect();
                if root.join(&prefix).is_symlink() {
                    return Ok(Way::Link(prefix));
                }
                if !make && matches!(why.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) {
                    return Ok(Way::Missing);
                }
                return Err(why.into());
            }
        };
    }
    Ok(Way::Open(folder, leaf))
}

fn unlink(folder: &OwnedFd, name: &CString, flags: i32) -> io::Result<()> {
    match unsafe { libc::unlinkat(folder.as_raw_fd(), name.as_ptr(), flags) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Remove these files and the folders that they leave empty. A file may become a folder, or the other way round.
fn clear(path: &Path, files: &[String]) -> Result<()> {
    let mut sorted: Vec<&String> = files.iter().filter(|name| !name.is_empty()).collect();
    sorted.sort(); // A link before the names behind it.
    for name in sorted {
        let Way::Open(folder, leaf) = way(path, name, false)? else { continue };
        if let Err(why) = unlink(&folder, &leaf, 0) {
            use io::ErrorKind::{IsADirectory, NotADirectory, NotFound, PermissionDenied};
            // The last is a folder on macOS.
            if !matches!(why.kind(), NotFound | NotADirectory | IsADirectory | PermissionDenied) {
                return Err(why.into());
            }
        }
        for parent in named(name).ancestors().skip(1).filter(|parent| !parent.as_os_str().is_empty()) {
            let Way::Open(folder, leaf) = way(path, &self::text(parent), false)? else { break };
            if unlink(&folder, &leaf, libc::AT_REMOVEDIR).is_err() {
                break;
            }
        }
    }
    Ok(())
}

fn through_a_link<T>(checkout: &Path, link: &Path, name: &str) -> Result<T> {
    stop(format!(
        "{} in your copy is a link, so {name} from {} cannot be put there without being written where the link points. Make it a folder again, then run the same `done` again.",
        text(&link),
        text(checkout)
    ))
}

/// Said before anything waits on these files: with a link on the way the copy can never take them.
pub fn no_link_on_the_way(repo: &Repo, path: &Path, files: &[String]) -> Result<()> {
    let Some(checkout) = repo.checkout() else { return Ok(()) };
    for name in files {
        let source = checkout.join(named(name));
        if !behind_link(&checkout, name) && (source.is_symlink() || source.is_file()) {
            if let Way::Link(link) = way(path, name, false)? {
                return through_a_link(&checkout, &link, name);
            }
        }
    }
    Ok(())
}

/// Put a live file, or a link that is itself the file, into a copy: with the time of now, so that builds see the change.
fn copy_live(checkout: &Path, path: &Path, name: &str) -> Result<()> {
    let source = checkout.join(named(name));
    let (folder, leaf) = match way(path, name, true)? {
        Way::Open(folder, leaf) => (folder, leaf),
        Way::Link(link) => return through_a_link(checkout, &link, name),
        Way::Missing => return Err(Error::Fault(format!("There is no place for {name} in {}", self::text(path)))),
    };
    // Whatever has the name goes, and a link there is not followed.
    if let Err(why) = unlink(&folder, &leaf, 0) {
        if why.kind() != io::ErrorKind::NotFound && unlink(&folder, &leaf, libc::AT_REMOVEDIR).is_err() {
            return stop(format!("{name} in your copy is a folder with files in it, so the file of that name cannot be put there. Move it away, then run the same `done` again."));
        }
    }
    if source.is_symlink() {
        let to = CString::new(fs::read_link(&source)?.into_os_string().into_encoded_bytes()).map_err(|why| Error::Fault(why.to_string()))?;
        if unsafe { libc::symlinkat(to.as_ptr(), folder.as_raw_fd(), leaf.as_ptr()) } != 0 {
            return Err(io::Error::last_os_error().into());
        }
        return Ok(());
    }
    let mut from = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(&source)?;
    let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    let made = unsafe { libc::openat(folder.as_raw_fd(), leaf.as_ptr(), flags, 0o600) };
    if made < 0 {
        return Err(io::Error::last_os_error().into());
    }
    let mut into = unsafe { fs::File::from_raw_fd(made) };
    io::copy(&mut from, &mut into)?;
    into.set_permissions(from.metadata()?.permissions())?;
    Ok(())
}

/// The worker's copy with the live files on top, as main will be once both have landed. They are noted, in case this is killed.
/// Python's `with with_live_files(repo, path, files):` runs `what` inside.
pub fn with_live_files<T>(repo: &Repo, path: &Path, files: &[String], what: impl FnOnce() -> Result<T>) -> Result<T> {
    let caller = repo.caller;
    if !files.is_empty() {
        // In one step: half a name could be another file, which would then be cleared.
        let note = git_file(caller, path, "agent-live")?;
        let new = note.with_file_name("agent-live.new");
        fs::write(&new, os(&files.join("\0")).as_bytes())?;
        fs::rename(&new, &note)?;
    }
    let result = (|| {
        clear(path, files)?;
        let checkout = repo.checkout();
        for name in files {
            let Some(checkout) = &checkout else { break };
            let source = checkout.join(named(name));
            if !behind_link(checkout, name) && (source.is_symlink() || source.is_file()) {
                copy_live(checkout, path, name)?;
            }
        }
        what()
    })();
    tidy(caller, path)?;
    result
}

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
fn set_aside(caller: &Caller, path: &Path) -> Result<String> {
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

/// Put the task's own branch in its copy. Safe to repeat after a crash at any point.
pub fn settle(repo: &Repo, task: &Value, clean: bool, same: bool) -> Result<()> {
    let caller = repo.caller;
    let (path, branch) = (repo.slot(task.text("slot")), format!("agent-work/{}", task.id()));
    if same && path.join(".git").exists() {
        match tidy(caller, &path).and_then(|()| own_branch(repo, task, &path, false)) {
            Ok(()) | Err(Error::Stop(_)) => {}
            failed => return failed,
        }
    }
    if path.join(".git").exists() && git_said(caller, &["branch", "--show-current"], &path)? == branch {
        return Ok(());
    }
    prepare(repo, &path, &repo.main, true)?;
    let mut exists = git_ok(caller, &["rev-parse", "-q", "--verify", &format!("refs/heads/{branch}")], &path)?;
    if exists && clean {
        // Keep the old try to look at.
        let free = unused(caller, &format!("{branch}-try"), &path)?;
        git(caller, &["branch", "-m", &branch, &free], &path)?;
        exists = false;
    }
    if !exists {
        repo.change(|book| {
            let head = git(caller, &["rev-parse", "HEAD"], &path)?;
            find_mut(book, task.id())?["brought"] = json!([head]);
            Ok(())
        })?;
    }
    let new: &[&str] = if exists { &[] } else { &["-b"] };
    git(caller, &[&["checkout", "-q", "--ignore-other-worktrees"], new, &[&branch]].concat(), &path)?;
    git(caller, &["clean", "-qfd"], &path)?; // All work is saved. What is left was ignored for the task before, such as packages, and is not for this one.
    fresh_submodules(repo, &path, true)
}

/// Agents like to make branches. What they made there moves to the task's branch. What was not made for this task
/// never does: `done` refuses it (strict), and otherwise it is kept on a branch of its own.
/// With `strict` it may open the list itself, so then not inside `change`.
pub fn own_branch(repo: &Repo, task: &Value, path: &Path, strict: bool) -> Result<()> {
    let caller = repo.caller;
    let branch = format!("agent-work/{}", task.id());
    let showing = || git(caller, &["branch", "--show-current"], path);
    if !strict && showing()? != branch {
        // Else the half-made merge hides the branch that it is made on.
        undo_half(caller, path, &format!("task {}", task.id()), &branch)?;
    }
    let current = showing()?;
    let mut operation = unfinished(caller, path)?;
    let steps = git_file(caller, path, "sequencer/todo")?;
    if strict && (operation == "rebase" || operation == "bisect" || steps.exists()) {
        // Only some of the commits are there now.
        if operation.is_empty() {
            operation = if fs::read(&steps)?.starts_with(b"revert") { "revert".into() } else { "cherry-pick".into() };
        }
        let go_on = if operation == "bisect" {
            String::new()
        } else {
            format!(
                "Solve what is in conflict, then: {0} add -A && {0} -c core.editor=true {operation} --continue\nRepeat that until it is finished. Or ",
                git_in(path)
            )
        };
        return stop(format!(
            "A {operation} is half done in your copy, so part of your work is missing there.\n{go_on}undo it: {} {operation} {}\nThen run the same `done` again.",
            git_in(path),
            if operation == "bisect" { "reset" } else { "--abort" }
        ));
    }
    if !operation.is_empty() || current == branch && !strict {
        return Ok(());
    }
    let exists = git_ok(caller, &["rev-parse", "-q", "--verify", &format!("refs/heads/{branch}")], path)?;
    let behind = exists && !git_ok(caller, &["merge-base", "--is-ancestor", &branch, "HEAD"], path)?;
    let not_main = format!("^{}", repo.main);
    let not_origin = format!("^{}", origin(caller, task, path, &repo.main)?);
    let not_branch = format!("^{branch}");
    let mut log = vec!["log", "--format=%ct", "HEAD", &not_main, &not_origin];
    if exists && !strict {
        log.push(&not_branch);
    }
    let made: Vec<i64> = git(caller, &log, path)?.split_whitespace().filter_map(|when| when.parse().ok()).collect();
    let began = task.list("tries").first().map_or(0.0, |first| first.num("at")) as i64;
    let foreign = made.iter().any(|&when| when < began) && !task.is("mixed");
    if !behind && !foreign {
        if current != branch {
            git(caller, &["checkout", "-q", "--ignore-other-worktrees", "-B", &branch], path)?;
        }
    } else if strict {
        if behind {
            return stop(format!(
                "Your copy has {} checked out, which lacks work that you saved on {branch}.\nGo back: {1} checkout {branch}\nThen run the same `done` again. Need something from the other place? {1} cherry-pick COMMIT",
                if current.is_empty() { "an older commit" } else { &current },
                git_in(path)
            ));
        }
        repo.change(|book| {
            find_mut(book, task.id())?["mixed"] = true.into();
            Ok(())
        })?;
        return stop(format!(
            "Your copy holds commits from before this task, so someone else's: {0} log {1}..HEAD\nLeave them out: {0} checkout -B {branch} {1}, then {0} cherry-pick only your own commits, then run the same `done` again.\nDid the user ask for exactly those commits? Then only run `done` again. The judge is told.",
            git_in(path),
            repo.main
        ));
    } else if foreign || !dirty(caller, path, &[])?.is_empty() || !made.is_empty() {
        let free = unused(caller, &format!("{branch}-other"), path)?;
        git(caller, &["checkout", "-q", "-b", &free], path)?;
    }
    Ok(())
}

/// Free the copy. The unfinished work stays on the task's branch.
pub fn release(repo: &Repo, task: &mut Value) -> Result<()> {
    let caller = repo.caller;
    let path = task.is("slot").then(|| repo.slot(task.text("slot")));
    let number = task.text("slot");
    task["slot"] = Value::Null;
    let Some(path) = path else { return Ok(()) };
    remove(&repo.scratch(number));
    if !path.join(".git").exists() {
        return Ok(());
    }
    let saved = (|| {
        tidy(caller, &path)?;
        own_branch(repo, task, &path, false)?;
        let mut made = Vec::new();
        for name in task.strs("made") {
            if names(caller, &["ls-files", "--", name], &path)?.is_empty() {
                made.push(name.to_string());
            }
        }
        set_apart(repo, task, &path, &made)?;
        save_leftovers(caller, &path, &format!("task {}", task.id()), &format!("agent-work/{}", task.id()))?;
        git(caller, &["checkout", "-q", "--detach"], &path)?;
        Ok(())
    })();
    match saved {
        Err(Error::Stop(_)) => task["kept"] = set_aside(caller, &path)?.into(),
        done => return done,
    }
    Ok(())
}

/// Finished work that cannot land yet. It is not a failed try. Never takes a copy from someone who began anew.
/// `more` is an object with the task's other new fields.
pub fn put_back(repo: &Repo, book: &mut Value, was: &Value, state: &str, needs: Option<i64>, more: Value) -> Result<()> {
    if moved_on(book, was)? {
        let task = find(book, was.id())?;
        return stop(format!("Task {} is {} now. Report that and stop.", task.id(), task.str("state")));
    }
    let task = find_mut(book, was.id())?;
    release(repo, task)?;
    task["state"] = state.into();
    if let Value::Object(more) = more {
        for (key, value) in more {
            task[key.as_str()] = value;
        }
    }
    if let Some(needs) = needs.filter(|&needs| needs != 0) {
        let list = task.list_mut("needs");
        if !list.iter().any(|each| each.as_i64() == Some(needs)) {
            list.push(needs.into());
        }
    }
    Ok(())
}

/// When this task last showed life: a command, a running check or proof, or an edit in its copy or the live folders.
pub fn last_sign(repo: &Repo, task: &Value) -> Result<f64> {
    let (seen, path) = (task.num("seen"), repo.slot(task.text("slot")));
    let running = format!("running-{}-", task.id());
    let mut files: Vec<PathBuf> = fs::read_dir(repo.home.join("logs"))
        .map(|logs| logs.flatten().filter(|log| log.file_name().as_bytes().starts_with(running.as_bytes())).map(|log| log.path()).collect())
        .unwrap_or_default();
    match dirty(repo.caller, &path, &[]) {
        Ok(found) => files.extend(found.iter().map(|name| path.join(named(name)))),
        Err(Error::Stop(_) | Error::Fault(_)) => {}
        Err(other) => return Err(other),
    }
    let direct = repo.config().direct.clone();
    if let Some(checkout) = repo.checkout() {
        // Others edit there too, so not for ever.
        if !direct.is_empty() && now() - seen < DAY / 3.0 {
            let folders: Vec<&str> = direct.iter().map(String::as_str).collect();
            files.extend(dirty(repo.caller, &checkout, &folders)?.iter().map(|name| checkout.join(named(name))));
        }
    }
    Ok(files.iter().filter_map(|file| fs::metadata(file).ok()).map(|about| about.mtime() as f64 + about.mtime_nsec() as f64 / 1e9).fold(seen, f64::max))
}

/// Files that still hold both versions of a conflict.
pub fn marked(path: &Path, files: &[String]) -> Vec<String> {
    let (Ok(ours), Ok(theirs)) = (Regex::new("(?m)^<{7} "), Regex::new("(?m)^>{7} ")) else { return Vec::new() };
    files
        .iter()
        .filter(|name| {
            fs::read(path.join(named(name))).is_ok_and(|bytes| {
                let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n").replace('\r', "\n");
                ours.is_match(&text) && theirs.is_match(&text)
            })
        })
        .cloned()
        .collect()
}
