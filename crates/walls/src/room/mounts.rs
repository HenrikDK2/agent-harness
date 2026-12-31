//! The mounts and namespaces that the walls are made of.

use crate::sys;
use std::collections::BTreeSet;
use std::ffi::CString;
use std::fs::{self, File};
use std::os::unix::ffi::OsStrExt;
use std::io::{self};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::path::{Component, Path, PathBuf};

pub(super) fn failed(what: impl std::fmt::Display) -> String {
    format!("{what}: {}", io::Error::last_os_error().to_string().split(" (os error").next().unwrap_or_default())
}

pub(super) fn sure(done: libc::c_long, what: impl std::fmt::Display) -> Result<libc::c_long, String> {
    if done < 0 {
        Err(failed(what))
    } else {
        Ok(done)
    }
}

pub(super) fn mount(source: Option<&Path>, target: &Path, flags: libc::c_ulong, kind: Option<&CString>) -> Result<(), String> {
    let source = source.map(sys::path);
    let pointer = |name: Option<&CString>| name.map_or(std::ptr::null(), |name| name.as_ptr());
    let done = unsafe { libc::mount(pointer(source.as_ref()), sys::path(target).as_ptr(), pointer(kind), flags, std::ptr::null()) };
    sure(done as _, format_args!("mount {}", target.display())).map(drop)
}

/// This path on itself. It can then neither be moved nor, when read-only, written.
pub(super) fn bind(path: &Path, read_only: bool) -> Result<(), String> {
    mount(Some(path), path, libc::MS_BIND | libc::MS_REC, None)?;
    let mut held: libc::statvfs = unsafe { std::mem::zeroed() };
    sure(unsafe { libc::statvfs(sys::path(path).as_ptr(), &mut held) } as _, format_args!("statvfs {}", path.display()))?;
    // What the folder is mounted with must be kept when it is mounted again: (as statvfs says it, as mount takes it).
    let kept = [(2, 2), (4, 4), (8, 8), (1024, 1024), (2048, 2048), (4096, 1 << 21)];
    let flags = kept.iter().filter(|(seen, _)| held.f_flag & seen != 0).fold(0, |flags, (_, flag)| flags | *flag as libc::c_ulong);
    let read_only = if read_only { libc::MS_RDONLY } else { 0 };
    mount(None, path, libc::MS_REMOUNT | libc::MS_BIND | read_only | flags, None)
}

/// `folder` as it is, with all that is written there kept in `up`.
pub(super) fn overlay(folder: &Path, up: &Path, work: &Path) -> Result<(), String> {
    // Or the kernel reads a name as more than one.
    if [folder, up, work].iter().any(|path| path.as_os_str().as_bytes().iter().any(|c| b",:\\".contains(c))) {
        return Err(format!("overlay {}: the name has a comma or colon", folder.display()));
    }
    let data = [&b"userxattr,lowerdir="[..], folder.as_os_str().as_bytes(), b",upperdir=", up.as_os_str().as_bytes(), b",workdir=", work.as_os_str().as_bytes()].concat();
    let data = CString::new(data).map_err(|why| why.to_string())?;
    let done = unsafe { libc::mount(c"overlay".as_ptr(), sys::path(folder).as_ptr(), c"overlay".as_ptr(), libc::MS_NOSUID | libc::MS_NODEV, data.as_ptr().cast()) };
    sure(done as _, format_args!("overlay {}", folder.display())).map(drop)
}

/// What is at `path`, as a mount of its own that is not yet anywhere. A link is taken as the link.
pub(super) fn tree(path: &Path, more: libc::c_int) -> Result<File, String> {
    let flags = 1 | libc::AT_SYMLINK_NOFOLLOW | libc::O_CLOEXEC | more;
    let tree = sure(unsafe { libc::syscall(libc::SYS_open_tree, libc::AT_FDCWD, sys::path(path).as_ptr(), flags) }, format_args!("open {}", path.display()))?;
    Ok(unsafe { File::from_raw_fd(tree as RawFd) })
}

pub(super) fn attach(tree: &File, path: &Path) -> Result<(), String> {
    let done = unsafe { libc::syscall(libc::SYS_move_mount, tree.as_raw_fd(), c"".as_ptr(), libc::AT_FDCWD, sys::path(path).as_ptr(), 4) };
    sure(done, format_args!("mount {}", path.display())).map(drop)
}

/// A user namespace in which the user is still themself.
pub(super) fn own_user(more: libc::c_int) -> Result<(), String> {
    let (uid, gid) = (sys::uid(), unsafe { libc::getgid() });
    sure(unsafe { libc::unshare(libc::CLONE_NEWUSER | more) } as _, "no user namespace")?;
    for (name, said) in [("setgroups", "deny".to_string()), ("uid_map", format!("{uid} {uid} 1")), ("gid_map", format!("{gid} {gid} 1"))] {
        fs::write(format!("/proc/self/{name}"), said).map_err(|why| format!("{name}: {why}"))?;
    }
    Ok(())
}

/// The version of Landlock that this kernel has.
pub(super) fn landlock() -> libc::c_long {
    unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, 0, 0, 1) }
}

/// `..` and `.` taken out by the letters, as after a link has been followed.
pub(super) fn lexical(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => drop(plain.pop()),
            other => plain.push(other),
        }
    }
    plain
}

#[derive(Default)]
struct Held {
    folders: BTreeSet<PathBuf>,
    links: BTreeSet<PathBuf>,
    files: BTreeSet<PathBuf>,
}

impl Held {
    fn walk(&mut self, path: &Path) {
        // Also links that go in a circle.
        if !path.exists() {
            return;
        }
        let parts: Vec<Component> = path.components().collect();
        let mut at = PathBuf::new();
        for (number, part) in parts.iter().enumerate() {
            let parent = at.clone();
            at.push(part);
            if number == 0 {
                continue;
            }
            let link = at.is_symlink();
            let movable = unsafe { libc::access(sys::path(&parent).as_ptr(), libc::W_OK) } == 0;
            if movable && (link || number + 1 < parts.len()) {
                if link { &mut self.links } else { &mut self.folders }.insert(at.clone());
            }
            if link {
                let Ok(to) = fs::read_link(&at) else { return };
                let mut next = parent.join(to);
                next.extend(&parts[number + 1..]);
                return self.walk(&lexical(&next));
            }
        }
        // Not a device, as /dev/null is where settings are switched off.
        if at.is_file() || at.is_dir() {
            self.files.insert(at);
        }
    }
}

/// A folder on the way to what is shut becomes a mount: written as before, but it cannot be moved away and another put
/// in its place.
pub(super) fn pin(folder: &Path) -> Result<(), String> {
    let mut now: libc::statvfs = unsafe { std::mem::zeroed() };
    sure(unsafe { libc::statvfs(sys::path(folder).as_ptr(), &mut now) } as _, format_args!("statvfs {}", folder.display()))?;
    bind(folder, now.f_flag & libc::ST_RDONLY != 0)
}

/// Read-only, with every folder and link on the way held in place. Whoever is outside can still replace such a file.
pub(super) fn hold(paths: &[PathBuf]) -> Result<(), String> {
    let mut held = Held::default();
    for path in paths {
        held.walk(&lexical(path));
    }
    // Each once and from the top, as a mount takes those below it along. A folder is written as before.
    held.folders.iter().try_for_each(|folder| pin(folder))?;
    // A mount on the link itself, which only the newer calls can make.
    for link in &held.links {
        attach(&tree(link, 0)?, link)?;
    }
    held.files.iter().try_for_each(|file| bind(file, true))
}
