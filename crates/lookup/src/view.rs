//! The files as the caller sees them. The daemon opens nothing by its own names: relative paths start at the caller's
//! folder, and where the caller lives in mounts of its own, every path is resolved inside the caller's root.

use crate::sys;
use memchr::{memmem, memrchr};
use std::ffi::{CString, OsStr};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

/// The kernel's list of the mounts that this process lives in. It is read again only when the kernel says that it changed.
pub struct Mounts {
    list: File,
    text: Arc<Vec<u8>>,
}

impl Mounts {
    pub fn own() -> Option<Mounts> {
        let list = File::open("/proc/self/mountinfo").ok()?;
        let text = mounts(&list)?.into();
        Some(Mounts { list, text })
    }

    /// To keep, so that nobody waits for this one while the list is looked through.
    pub fn text(&mut self) -> Option<Arc<Vec<u8>>> {
        let mut look = libc::pollfd { fd: self.list.as_raw_fd(), events: libc::POLLPRI, revents: 0 };
        if unsafe { libc::poll(&mut look, 1, 0) } < 0 || look.revents & (libc::POLLPRI | libc::POLLERR) != 0 {
            self.text = mounts(&self.list).unwrap_or_default().into();
        }
        (!self.text.is_empty()).then(|| self.text.clone())
    }
}

/// The mounts of a caller that lives in others than ours, as in a room.
pub struct Theirs {
    list: File,
    space: File,
}

impl Theirs {
    pub fn of(pid: i32) -> Option<Theirs> {
        let open = |name| File::open(format!("/proc/{pid}/{name}")).ok();
        Some(Theirs { list: open("mountinfo")?, space: open("ns/mnt")? })
    }

    /// The number of the namespace that these are of.
    pub fn number(&self) -> Option<u64> {
        self.space.metadata().ok().map(|found| found.ino())
    }

    pub fn text(&self) -> Option<Vec<u8>> {
        mounts(&self.list)
    }

    /// Never the same for two rooms, nor after a mount came or went: the id of the namespace, how many mounts it has, and
    /// the id of the newest. The kernel gives these ids only once, but the number of a namespace again and again. To ask
    /// takes a thirtieth of the time to read the list. Nothing on a kernel before 6.12, which does not say it.
    pub fn state(&self) -> Option<[u64; 3]> {
        const NS_MNT_GET_INFO: u64 = 2 << 30 | 16 << 16 | 0xb7 << 8 | 10;
        const LISTMOUNT: libc::c_long = 458;
        const NEWEST_FIRST: u32 = 1;
        // Its size and the number of mounts, each half of the first, and the id.
        let mut said = 16u32.to_ne_bytes().into_iter().chain([0; 12]).collect::<Vec<u8>>();
        sys::check(unsafe { libc::ioctl(self.space.as_raw_fd(), NS_MNT_GET_INFO as _, said.as_mut_ptr()) }).ok()?;
        let count = u32::from_ne_bytes(said[4..8].try_into().ok()?);
        let id = u64::from_ne_bytes(said[8..].try_into().ok()?);
        // The size, all mounts from the root on, from the first on, and in which namespace.
        let asked = [u64::from_ne_bytes([32u32.to_ne_bytes(), [0; 4]].concat().try_into().ok()?), u64::MAX, 0, id];
        let mut newest = 0u64;
        let got = unsafe { libc::syscall(LISTMOUNT, asked.as_ptr(), &mut newest, 1usize, NEWEST_FIRST) };
        (got == 1).then_some([id, count.into(), newest])
    }
}

/// The whole list, with a line break before the first line too.
fn mounts(mut list: &File) -> Option<Vec<u8>> {
    let mut text = vec![b'\n'];
    list.seek(SeekFrom::Start(0)).and_then(|_| list.read_to_end(&mut text)).ok()?;
    (text.len() > 1).then_some(text)
}

/// Whether below this folder each mount in the caller's list shows only what lies there anyway. The room lays many of that
/// kind, to make folders read-only. Then the names there are the same for every caller that sees the same folder.
/// The list has the real paths, so the way to the folder must have no links.
pub fn plain(top: &[u8], text: &[u8]) -> bool {
    // Some characters are written as numbers there.
    let mut top: Vec<u8> = top.iter().flat_map(|&c| if b" \t\n\\".contains(&c) { format!("\\{c:03o}").into_bytes() } else { vec![c] }).collect();
    if top != b"/" {
        top.push(b'/');
    }
    // The mount that one lies on, the device, the folder of it that shows, and where.
    let parts = |start: usize| -> Option<[&[u8]; 4]> {
        let mut words = text[start..].splitn(6, |&c| c == b' ').skip(1);
        Some([words.next()?, words.next()?, words.next()?, words.next()?])
    };
    let plain = |start: usize| -> Option<bool> {
        let [on, device, shows, at] = parts(start)?;
        if !at.starts_with(&top) {
            return Some(true);
        }
        let [_, under, from, base] = parts(memmem::find(text, &[b"\n", on, b" "].concat())? + 1)?;
        let rest = |path: &[u8], folder: &[u8]| path.strip_prefix(folder.strip_suffix(b"/").unwrap_or(folder)).map(<[u8]>::to_vec);
        Some(device == under && rest(shows, from)? == rest(at, base)?)
    };
    // A room has hundreds of mounts, and few are in the project.
    memmem::find_iter(text, &top).all(|found| plain(memrchr(b'\n', &text[..found]).map_or(0, |end| end + 1)) == Some(true))
}

pub struct View {
    cwd: Option<File>,
    /// Set when the caller's mounts differ from ours.
    root: Option<File>,
    /// The caller's folder, as the caller names it.
    pub at: Vec<u8>,
    /// Whether something was asked for that is another in every process: then only the caller itself can look.
    refused: AtomicBool,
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
    /// When it was last written, which can be set back at will.
    pub mtime: (i64, i64),
    /// When anything of it last changed, its times too. The kernel alone sets this one.
    pub ctime: (i64, i64),
}

/// What a file is known by: as long as it stays the same, so does the file.
pub type Stamp = (u64, u64, u64, (i64, i64), (i64, i64));

impl Meta {
    /// Everything kept that hangs on a file is kept under this, so that none forgets a part of it.
    pub fn stamp(&self) -> Stamp {
        (self.dev, self.ino, self.size, self.mtime, self.ctime)
    }
}

fn meta(found: &libc::stat) -> Meta {
    let kind = match found.st_mode & libc::S_IFMT {
        libc::S_IFREG => Kind::File,
        libc::S_IFDIR => Kind::Folder,
        libc::S_IFLNK => Kind::Link,
        _ => Kind::Other,
    };
    Meta { kind, dev: found.st_dev as u64, ino: found.st_ino as u64, size: found.st_size as u64, mtime: (found.st_mtime as i64, found.st_mtime_nsec as i64), ctime: (found.st_ctime as i64, found.st_ctime_nsec as i64) }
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
        View { cwd: None, root: None, at, refused: AtomicBool::new(false) }
    }

    pub fn of(cwd: File, root: Option<File>, at: Vec<u8>) -> View {
        View { cwd: Some(cwd), root, at, refused: AtomicBool::new(false) }
    }

    fn base(&self) -> RawFd {
        self.cwd.as_ref().map_or(libc::AT_FDCWD, AsRawFd::as_raw_fd)
    }

    pub fn open_as(&self, path: &[u8], flags: i32) -> io::Result<File> {
        let flags = flags | libc::O_CLOEXEC;
        let name = |path: &[u8]| CString::new(path).map_err(|_| io::Error::from_raw_os_error(libc::ENOENT));
        if self.cwd.is_none() {
            let path = name(path)?;
            let fd = sys::again(|| unsafe { libc::openat(self.base(), path.as_ptr(), flags) as isize })?;
            return Ok(unsafe { File::from_raw_fd(fd as RawFd) });
        }
        if path.is_empty() {
            return Err(io::Error::from_raw_os_error(libc::ENOENT));
        }
        // The links in `/proc` that lead to what a process has open would lead to what this one has.
        let found = match &self.root {
            None => resolve(self.base(), &name(path)?, flags, libc::RESOLVE_NO_MAGICLINKS),
            Some(root) => resolve(root.as_raw_fd(), &name(&join(&self.at, path))?, flags, libc::RESOLVE_IN_ROOT | libc::RESOLVE_NO_MAGICLINKS),
        };
        let mine = match &found {
            Ok(file) => told_by_the_kernel(file),
            Err(why) => matches!(why.raw_os_error(), Some(libc::ELOOP | libc::ENOSYS)),
        };
        if mine {
            return Err(self.refuse());
        }
        found
    }

    fn refuse(&self) -> io::Error {
        self.refused.store(true, Ordering::Relaxed);
        io::Error::from_raw_os_error(libc::EACCES)
    }

    /// Whether anything was refused so far. What was found is then not to be used, nor kept.
    pub fn refused(&self) -> bool {
        self.refused.load(Ordering::Relaxed)
    }

    /// Whether this word names what only the caller itself can look at. Of a path that is not there, the part that is.
    pub fn refuses(&self, word: &[u8]) -> bool {
        let mut path = word;
        while !path.is_empty() {
            if self.open_as(path, libc::O_PATH).is_ok() {
                return false;
            }
            // A link that leads nowhere for this process may lead somewhere for the caller.
            if self.refused() || self.open_as(path, libc::O_PATH | libc::O_NOFOLLOW).is_ok() {
                self.refuse();
                return true;
            }
            let end = path.iter().rposition(|&c| c != b'/').map_or(0, |last| last + 1);
            path = match memrchr(b'/', &path[..end]) {
                Some(cut) => &path[..cut.max(1)],
                None => b"",
            };
        }
        false
    }

    /// Whether the caller's mounts are its own.
    pub fn apart(&self) -> bool {
        self.root.is_some()
    }

    /// Whether this full path is there and no part of it is a link.
    pub fn without_links(&self, path: &[u8]) -> bool {
        let Ok(path) = CString::new(path) else { return false };
        let (root, how) = self.root.as_ref().map_or((libc::AT_FDCWD, 0), |root| (root.as_raw_fd(), libc::RESOLVE_IN_ROOT));
        resolve(root, &path, libc::O_PATH | libc::O_CLOEXEC, how | libc::RESOLVE_NO_SYMLINKS).is_ok()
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
            if self.cwd.is_some() && kernels_own().contains(&(found.st_dev as u64)) {
                self.refuse();
                return None;
            }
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

/// The devices of `/proc`, `/sys` and `/dev`. By the last alone can a file of the kernel's in `/dev` be told from one in memory.
fn kernels_own() -> &'static [u64; 3] {
    static OWN: OnceLock<[u64; 3]> = OnceLock::new();
    let device = |path| std::fs::metadata(path).map_or(0, |found| found.dev());
    // Where one is not mounted, that is the disk's own.
    OWN.get_or_init(|| ["/proc", "/sys", "/dev/null"].map(|path| Some(device(path)).filter(|&own| own != device("/")).unwrap_or(0)))
}

/// Whether this file is no file on a disk, but what the kernel says to the process that asks: `/proc`, `/sys`, `/dev`, and
/// whatever of their kind is mounted elsewhere.
fn told_by_the_kernel(file: &File) -> bool {
    let mut found: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstatfs(file.as_raw_fd(), &mut found) } < 0 {
        return true;
    }
    match found.f_type as u32 {
        // proc, sysfs, cgroup and cgroup2, devpts, securityfs, debugfs, tracefs, selinuxfs, bpf, nsfs, pidfs, binfmt_misc.
        0x9fa0 | 0x6265_6572 | 0x27_e0eb | 0x6367_7270 | 0x1cd1 | 0x7363_6673 | 0x6462_6720 | 0x7472_6163 | 0xf97c_ff8c | 0xcafe_4a11 | 0x6e73_6673 | 0x5049_4446 | 0x4249_4e4d => true,
        // tmpfs and ramfs, which devtmpfs calls itself too.
        0x0102_1994 | 0x8584_58f6 => file.metadata().map_or(true, |found| found.dev() == kernels_own()[2]),
        _ => false,
    }
}

fn resolve(from: RawFd, path: &CString, flags: i32, resolve: u64) -> io::Result<File> {
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = flags as u64;
    how.resolve = resolve;
    let fd = sys::again(|| unsafe { libc::syscall(libc::SYS_openat2, from, path.as_ptr(), &how, std::mem::size_of::<libc::open_how>()) as isize })?;
    Ok(unsafe { File::from_raw_fd(fd as RawFd) })
}

/// The rest of an open file. Its size is not asked first, as the library does: for a small file that takes as long as reading.
/// False for one of more than `most` bytes: then the rest of it was not read.
pub fn read_all(file: &File, into: &mut Vec<u8>, most: usize) -> io::Result<bool> {
    loop {
        if into.len() > most {
            return Ok(false);
        }
        // A buffer of 128 KB or more is asked of the kernel each time, and the threads wait for each other there.
        if into.capacity() - into.len() < 4 << 10 {
            into.reserve(16 << 10);
        }
        let room = into.spare_capacity_mut();
        let got = sys::again(|| unsafe { libc::read(file.as_raw_fd(), room.as_mut_ptr().cast(), room.len()) as isize })?;
        if got == 0 {
            return Ok(true);
        }
        // The kernel has written so many bytes there.
        unsafe { into.set_len(into.len() + got) };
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
