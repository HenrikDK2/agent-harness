//! The door for `agent task`: from inside a room to the one who runs it outside.

use crate::client::{self, Said};
use crate::{daemon, sys};
use std::fs::{self, File};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};
use super::places::{caches, checkout_of, path_of, real, set, slots, text, words_of};
use super::runner::{exit_code, mask};
use super::who::outside_env;

/// The git folder that git would find from here, without running it on what a room wrote.
fn git_common(folder: &Path) -> Option<PathBuf> {
    for at in folder.ancestors() {
        let dot = at.join(".git");
        let gitdir = if dot.is_dir() {
            dot
        } else if dot.is_file() {
            at.join(text(&dot).trim().strip_prefix("gitdir: ")?)
        } else {
            continue;
        };
        let common = text(gitdir.join("commondir"));
        return fs::canonicalize(if common.is_empty() { gitdir.clone() } else { gitdir.join(common.trim()) }).ok();
    }
    None
}

/// Where `agent task` runs for a room: the connection to who asked. They say nothing more, so it is readable only once
/// their command is gone. -1 elsewhere.
pub static ASKER: AtomicI32 = AtomicI32::new(-1);

/// In a process forked for it, outside: one `agent task` of a room. It takes the caller's place (files and folder) with
/// the room's environment, and answers. For another project than the room's the caller runs it itself.
pub fn serve_task(stream: &UnixStream, room: i32, args: &[Vec<u8>], files: &[File]) -> ! {
    unsafe {
        libc::setpgid(0, 0);
        for number in [libc::SIGCHLD, libc::SIGTERM, libc::SIGPIPE, libc::SIGINT, libc::SIGHUP] {
            libc::signal(number, libc::SIG_DFL);
        }
        mask(libc::SIG_UNBLOCK);
    }
    let _ = stream.set_nonblocking(false);
    let gitdir = words_of(format!("/proc/{room}/cmdline")).get(3).map(|word| path_of(word)).unwrap_or_default();
    let env = outside_env(room);
    let env_of = |wanted: &str| env.iter().find(|(name, value)| name == wanted && !value.is_empty()).map(|(_, value)| value.clone());
    // Only the path counts: the open folder itself is the room's view of it.
    let folder = files.get(3).and_then(|here| fs::read_link(format!("/proc/self/fd/{}", here.as_raw_fd())).ok()).map(|path| real(&path)).unwrap_or_default();
    let tops = [checkout_of(&gitdir).unwrap_or(&gitdir).to_path_buf(), slots(&gitdir, &caches(env_of("XDG_CACHE_HOME"), env_of("HOME")))];
    let ours = tops.iter().any(|top| folder.starts_with(top)) && git_common(&folder).as_deref() == Some(gitdir.as_path());
    if files.len() < 4 || !ours {
        daemon::yourself(stream);
        unsafe { libc::_exit(0) };
    }
    for (to, file) in files[..3].iter().enumerate() {
        unsafe { libc::dup2(file.as_raw_fd(), to as i32) };
    }
    if std::env::set_current_dir(&folder).is_err() {
        unsafe { libc::_exit(1) };
    }
    for (name, _) in std::env::vars_os().collect::<Vec<_>>() {
        std::env::remove_var(name);
    }
    for (name, value) in env {
        std::env::set_var(name, value);
    }
    std::env::set_var("PWD", &folder);
    // In a process of its own: what runs there may replace itself with another program, and the answer is still due.
    let child = unsafe { libc::fork() };
    if child == 0 {
        // Here, and not by way of the daemon: whoever serves this has chosen where it runs, and without walls a daemon may
        // stand outside what shuts the caller in.
        ASKER.store(stream.as_raw_fd(), Ordering::Relaxed);
        std::process::exit(crate::task::run(args, std::process::id() as i32));
    }
    let mut status = 0;
    let waited = sys::again(|| unsafe { libc::waitpid(child, &mut status, 0) as isize });
    let code = if child < 0 || waited.is_err() { 1 } else { exit_code(status) };
    daemon::answer(stream, &Default::default(), code);
    unsafe { libc::_exit(0) }
}

/// `agent task` in a room: hand it to the one outside. For another project than the room's, or none, it runs here, in the
/// room, which opens nothing: the daemon would take a caller in a room that it does not watch for what one left behind.
/// Nothing outside a room.
pub fn door(args: &[Vec<u8>]) -> Option<i32> {
    let room = set("AGENT_ROOM")?;
    let paths = set("AGENT_ROOM_PATHS").unwrap_or_default();
    let here = std::env::current_dir().ok()?;
    if paths.as_bytes().split(|&c| c == b':').any(|top| !top.is_empty() && here.starts_with(path_of(top))) {
        let stream = match room == "daemon" {
            true => client::folder().and_then(|folder| client::connect(&folder)),
            false => UnixStream::connect(room).ok(),
        };
        match stream.map_or(Said::Gone, |stream| client::ask(&stream, args)) {
            Said::Done(code) => return Some(code),
            Said::Yourself => {}
            Said::Gone => {
                eprintln!("{GONE}");
                return Some(1);
            }
        }
    }
    Some(crate::task::run(args, std::process::id() as i32))
}

pub const GONE: &str = "agent task: the command that could run this has ended. Run it as a command of its own.";
