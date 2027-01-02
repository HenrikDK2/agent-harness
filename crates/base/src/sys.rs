//! The few calls of the kernel that the standard library does not give.

use std::ffi::CString;
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::Path;

pub fn check(done: libc::c_int) -> io::Result<libc::c_int> {
    if done < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(done)
    }
}

/// Again after a signal came in between.
pub fn again(mut call: impl FnMut() -> isize) -> io::Result<usize> {
    loop {
        let done = call();
        if done >= 0 {
            return Ok(done as usize);
        }
        let why = io::Error::last_os_error();
        if why.kind() != io::ErrorKind::Interrupted {
            return Err(why);
        }
    }
}

/// 0, 1 and 2 are open from here on: a file opened later must not get one of these numbers.
pub fn standard_files() {
    unsafe {
        for fd in 0..3 {
            if libc::fcntl(fd, libc::F_GETFD) < 0 {
                libc::open(c"/dev/null".as_ptr(), libc::O_RDWR);
            }
        }
    }
}

/// Rust ignores SIGPIPE. A command whose output goes to `head` ends like any other.
pub fn default_sigpipe() {
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

pub fn path(path: &Path) -> CString {
    CString::new(path.as_os_str().as_bytes()).unwrap_or_default()
}

pub fn uid() -> u32 {
    unsafe { libc::getuid() }
}

/// True when the lock is held. Without `wait` it is false where another process holds it.
pub fn lock(file: &File, wait: bool) -> bool {
    let how = libc::LOCK_EX | if wait { 0 } else { libc::LOCK_NB };
    again(|| unsafe { libc::flock(file.as_raw_fd(), how) as isize }).is_ok()
}

/// Opens and locks the lock file of this name. A daemon that ends removes its lock files, so what is locked must still
/// be what the name leads to.
pub fn lock_file(path: &Path, wait: bool) -> Option<File> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    loop {
        let file = std::fs::OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).open(path).ok()?;
        if !lock(&file, wait) {
            return None;
        }
        let now = std::fs::metadata(path).ok().map(|found| found.ino());
        if now == file.metadata().ok().map(|found| found.ino()) {
            return Some(file);
        }
    }
}

pub fn keep_over_exec(fd: RawFd) {
    over_exec(fd, true);
}

/// Whether the next program of this process, and all that it starts, has this file too.
pub fn over_exec(fd: RawFd, keep: bool) {
    unsafe {
        libc::fcntl(fd, libc::F_SETFD, if keep { 0 } else { libc::FD_CLOEXEC });
    }
}

/// The process on the other side, as the kernel says it: its pid and user.
pub fn peer(stream: &UnixStream) -> Option<(i32, u32)> {
    let mut who: libc::ucred = unsafe { std::mem::zeroed() };
    let mut size = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    check(unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut who).cast(), &mut size) }).ok()?;
    Some((who.pid, who.uid))
}

const MOST_FILES: usize = 5;

#[repr(C, align(8))]
struct Room([u8; 64]);

/// Sends the bytes, and with the first of them these open files.
pub fn send(stream: &UnixStream, data: &[u8], files: &[RawFd]) -> io::Result<()> {
    let mut sent = 0;
    while sent < data.len() {
        let mut part = libc::iovec { iov_base: data[sent..].as_ptr() as *mut _, iov_len: data.len() - sent };
        let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
        message.msg_iov = &mut part;
        message.msg_iovlen = 1;
        let mut room = Room([0; 64]);
        if sent == 0 && !files.is_empty() {
            let bytes = std::mem::size_of_val(files) as u32;
            message.msg_control = room.0.as_mut_ptr().cast();
            message.msg_controllen = unsafe { libc::CMSG_SPACE(bytes) } as _;
            unsafe {
                let head = libc::CMSG_FIRSTHDR(&message);
                (*head).cmsg_level = libc::SOL_SOCKET;
                (*head).cmsg_type = libc::SCM_RIGHTS;
                (*head).cmsg_len = libc::CMSG_LEN(bytes) as _;
                std::ptr::copy_nonoverlapping(files.as_ptr().cast::<u8>(), libc::CMSG_DATA(head), bytes as usize);
            }
        }
        sent += again(|| unsafe { libc::sendmsg(stream.as_raw_fd(), &message, libc::MSG_NOSIGNAL) })?;
    }
    Ok(())
}

/// Reads what is there. Open files that came along are added to `files`.
pub fn receive(stream: &UnixStream, into: &mut [u8], files: &mut Vec<File>) -> io::Result<usize> {
    let mut part = libc::iovec { iov_base: into.as_mut_ptr().cast(), iov_len: into.len() };
    let mut room = Room([0; 64]);
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    message.msg_iov = &mut part;
    message.msg_iovlen = 1;
    message.msg_control = room.0.as_mut_ptr().cast();
    message.msg_controllen = unsafe { libc::CMSG_SPACE((MOST_FILES * 4) as u32) } as _;
    let read = again(|| unsafe { libc::recvmsg(stream.as_raw_fd(), &mut message, libc::MSG_CMSG_CLOEXEC) })?;
    unsafe {
        let mut head = libc::CMSG_FIRSTHDR(&message);
        while !head.is_null() {
            if (*head).cmsg_level == libc::SOL_SOCKET && (*head).cmsg_type == libc::SCM_RIGHTS {
                let count = ((*head).cmsg_len as usize - libc::CMSG_LEN(0) as usize) / 4;
                for at in 0..count {
                    let fd = std::ptr::read_unaligned(libc::CMSG_DATA(head).cast::<RawFd>().add(at));
                    files.push(File::from_raw_fd(fd));
                }
            }
            head = libc::CMSG_NXTHDR(&message, head);
        }
    }
    Ok(read)
}

/// The process on the other side, held by a file that says when it is gone. Nothing on a kernel that cannot say it, and an
/// error where it has gone already.
pub fn peer_process(stream: &UnixStream) -> io::Result<Option<File>> {
    let mut fd: libc::c_int = -1;
    let mut size = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
    // SO_PEERPIDFD, Linux 6.5.
    match check(unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, 77, (&raw mut fd).cast(), &mut size) }) {
        Ok(_) => Ok(Some(unsafe { File::from_raw_fd(fd) })),
        Err(why) if why.raw_os_error() == Some(libc::ENOPROTOOPT) => Ok(None),
        Err(why) => Err(why),
    }
}

pub fn alive(process: &File) -> bool {
    unsafe { libc::syscall(libc::SYS_pidfd_send_signal, process.as_raw_fd(), 0, 0, 0) == 0 }
}
