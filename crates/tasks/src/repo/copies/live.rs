//! The user's unsaved files, taken into a copy without going through a link.

use regex::Regex;
use std::ffi::CString;
use std::fs;
use std::io::{self};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};
use crate::repo::{git_file, os, path as named, text, Repo};
use crate::{stop, Error, Result};
use super::*;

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
pub(super) fn clear(path: &Path, files: &[String]) -> Result<()> {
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
pub(crate) fn copy_live(checkout: &Path, path: &Path, name: &str) -> Result<()> {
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
