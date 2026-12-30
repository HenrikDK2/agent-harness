//! The files as the caller sees them. The daemon opens nothing by its own names: relative paths start at the caller's
//! folder, and where the caller lives in mounts of its own, every path is resolved inside the caller's root.

use crate::sys;
use std::ffi::{CString, OsStr};
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

pub struct View {
    cwd: Option<File>,
    /// Set when the caller's mounts differ from ours.
    root: Option<File>,
    /// The caller's folder, as the caller names it.
    pub at: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
    File,
    Folder,
    Link,
    Other,
}

pub struct Meta {
    pub kind: Kind,
    pub dev: u64,
    pub ino: u64,
    pub size: u64,
    pub mtime: (i64, i64),
}

fn meta(found: &libc::stat) -> Meta {
    let kind = match found.st_mode & libc::S_IFMT {
        libc::S_IFREG => Kind::File,
        libc::S_IFDIR => Kind::Folder,
        libc::S_IFLNK => Kind::Link,
        _ => Kind::Other,
    };
    Meta { kind, dev: found.st_dev as u64, ino: found.st_ino as u64, size: found.st_size as u64, mtime: (found.st_mtime as i64, found.st_mtime_nsec as i64) }
}

pub fn join(folder: &[u8], name: &[u8]) -> Vec<u8> {
    if folder.is_empty() || name.first() == Some(&b'/') {
        return name.to_vec();
    }
    let mut path = Vec::with_capacity(folder.len() + name.len() + 1);
    path.extend_from_slice(folder);
    if folder.last() != Some(&b'/') {
        path.push(b'/');
    }
    path.extend_from_slice(name);
    path
}

impl View {
    /// This process's own view.
    pub fn own() -> View {
        let at = std::env::current_dir().map(|at| at.into_os_string().as_bytes().to_vec()).unwrap_or_default();
        View { cwd: None, root: None, at }
    }

    pub fn of(cwd: File, root: Option<File>, at: Vec<u8>) -> View {
        View { cwd: Some(cwd), root, at }
    }

    fn base(&self) -> RawFd {
        self.cwd.as_ref().map_or(libc::AT_FDCWD, AsRawFd::as_raw_fd)
    }

    pub fn open_as(&self, path: &[u8], flags: i32) -> io::Result<File> {
        let flags = flags | libc::O_CLOEXEC;
        let name = |path: &[u8]| CString::new(path).map_err(|_| io::Error::from_raw_os_error(libc::ENOENT));
        let fd = match &self.root {
            None => {
                let path = name(path)?;
                sys::again(|| unsafe { libc::openat(self.base(), path.as_ptr(), flags) as isize })?
            }
            Some(root) => {
                if path.is_empty() {
                    return Err(io::Error::from_raw_os_error(libc::ENOENT));
                }
                let path = name(&join(&self.at, path))?;
                let mut how: libc::open_how = unsafe { std::mem::zeroed() };
                how.flags = flags as u64;
                how.resolve = libc::RESOLVE_IN_ROOT;
                sys::again(|| unsafe {
                    libc::syscall(libc::SYS_openat2, root.as_raw_fd(), path.as_ptr(), &how, std::mem::size_of::<libc::open_how>()) as isize
                })?
            }
        };
        Ok(unsafe { File::from_raw_fd(fd as RawFd) })
    }

    /// For reading. A pipe or a device does not make this wait.
    pub fn open(&self, path: &[u8]) -> io::Result<File> {
        self.open_as(path, libc::O_RDONLY | libc::O_NONBLOCK | libc::O_NOCTTY)
    }

    pub fn meta(&self, path: &[u8]) -> Option<Meta> {
        self.stat(path, 0)
    }

    /// Of a link itself.
    pub fn link_meta(&self, path: &[u8]) -> Option<Meta> {
        self.stat(path, libc::O_NOFOLLOW)
    }

    fn stat(&self, path: &[u8], more: i32) -> Option<Meta> {
        let mut found: libc::stat = unsafe { std::mem::zeroed() };
        if self.root.is_none() {
            let path = CString::new(path).ok()?;
            let flags = if more != 0 { libc::AT_SYMLINK_NOFOLLOW } else { 0 };
            sys::check(unsafe { libc::fstatat(self.base(), path.as_ptr(), &mut found, flags) }).ok()?;
        } else {
            let open = self.open_as(path, libc::O_PATH | more).ok()?;
            sys::check(unsafe { libc::fstat(open.as_raw_fd(), &mut found) }).ok()?;
        }
        Some(meta(&found))
    }

    pub fn exists(&self, path: &[u8]) -> bool {
        self.meta(path).is_some()
    }

    pub fn is_folder(&self, path: &[u8]) -> bool {
        self.meta(path).is_some_and(|found| found.kind == Kind::Folder)
    }

    /// A small file as a whole; nothing where it is missing or not a plain file.
    pub fn read(&self, path: &[u8]) -> Option<Vec<u8>> {
        let mut file = self.open(path).ok()?;
        if !file.metadata().ok()?.is_file() {
            return None;
        }
        let mut text = Vec::new();
        file.read_to_end(&mut text).ok()?;
        Some(text)
    }

    pub fn list(&self, path: &[u8]) -> io::Result<(File, Vec<(Vec<u8>, Kind)>)> {
        let folder = self.open_as(if path.is_empty() { b"." } else { path }, libc::O_RDONLY | libc::O_DIRECTORY)?;
        let names = entries(&folder)?;
        Ok((folder, names))
    }
}

/// The names in an open folder, without "." and "..".
pub fn entries(folder: &File) -> io::Result<Vec<(Vec<u8>, Kind)>> {
    let mut found = Vec::with_capacity(32);
    let mut room = [0u64; 1024];
    loop {
        let size = std::mem::size_of_val(&room);
        let got = sys::again(|| unsafe { libc::syscall(libc::SYS_getdents64, folder.as_raw_fd(), room.as_mut_ptr(), size) as isize })?;
        if got == 0 {
            return Ok(found);
        }
        let bytes = unsafe { std::slice::from_raw_parts(room.as_ptr().cast::<u8>(), got) };
        let mut at = 0;
        while at < got {
            let length = u16::from_ne_bytes([bytes[at + 16], bytes[at + 17]]) as usize;
            let kind = bytes[at + 18];
            let name = &bytes[at + 19..at + length];
            let name = &name[..memchr::memchr(0, name).unwrap_or(name.len())];
            at += length;
            if name == b"." || name == b".." {
                continue;
            }
            let kind = match kind {
                libc::DT_REG => Kind::File,
                libc::DT_DIR => Kind::Folder,
                libc::DT_LNK => Kind::Link,
                libc::DT_UNKNOWN => unknown(folder, name),
                _ => Kind::Other,
            };
            found.push((name.to_vec(), kind));
        }
    }
}

fn unknown(folder: &File, name: &[u8]) -> Kind {
    let mut found: libc::stat = unsafe { std::mem::zeroed() };
    let Ok(name) = CString::new(name) else { return Kind::Other };
    let done = unsafe { libc::fstatat(folder.as_raw_fd(), name.as_ptr(), &mut found, libc::AT_SYMLINK_NOFOLLOW) };
    if done < 0 {
        Kind::Other
    } else {
        meta(&found).kind
    }
}

pub fn os(path: &[u8]) -> PathBuf {
    PathBuf::from(OsStr::from_bytes(path))
}
