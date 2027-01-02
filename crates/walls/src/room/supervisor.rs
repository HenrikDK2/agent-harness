//! The process that the app started, while its command runs: it serves and ends it.

use crate::client::{self};
use crate::{daemon, sys};
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use super::door::serve_task;
use super::processes::{all_below, kill_below, signal};
use super::runner::exit_code;

/// How long after a daemon has gone the next one is looked for, and again.
const SEEK: Duration = Duration::from_secs(1);

/// One `agent task` that `run` serves itself, where there is no daemon.
pub(super) struct Served {
    child: i32,
    conn: Option<UnixStream>,
}

/// The process that the app started, for as long as the command runs.
pub(super) struct Room {
    pub(super) pid: i32,
    pub(super) keeper: i32,
    /// Where `agent task pause` finds this room.
    pub(super) logs: Option<File>,
    pub(super) note: CString,
    pub(super) paused: PathBuf,
    pub(super) slots: PathBuf,
    /// When to look for the next daemon, once the one that knew this room has gone.
    pub(super) seeks: Option<Instant>,
    pub(super) daemon: Option<UnixStream>,
    /// Whether this process is in the room itself: then all below it belongs to the room.
    pub(super) inside: bool,
    pub(super) door: Option<(UnixListener, PathBuf)>,
    pub(super) served: Vec<Served>,
}

/// Tells the daemon of this process's room.
pub(super) fn register(gitdir: &Path, slots: &Path, stream: UnixStream) -> Option<UnixStream> {
    let args = [b"room".to_vec(), b"watch".to_vec(), gitdir.as_os_str().as_bytes().to_vec(), slots.as_os_str().as_bytes().to_vec()];
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    client::tell(&stream, &args).ok()?;
    let mut said = [0];
    ((&stream).read(&mut said).ok()? == 1 && said == *b"R").then_some(())?;
    stream.set_read_timeout(None).ok()?;
    Some(stream)
}

impl Room {
    fn clean(&mut self) {
        if let Some(logs) = &self.logs {
            unsafe { libc::unlinkat(logs.as_raw_fd(), self.note.as_ptr(), 0) };
        }
        if let Some((_, path)) = self.door.take() {
            let _ = fs::remove_file(&path);
            let _ = path.parent().map(fs::remove_dir);
        }
    }

    /// Stops all. `agent task` cleans up behind itself, so it is only asked to stop. What is in the room is killed.
    fn end(&mut self, why: &str, code: i32) -> ! {
        self.served.iter().for_each(|each| signal(-each.child, libc::SIGTERM));
        match self.inside {
            true => kill_below(self.pid),
            false => {
                kill_below(self.keeper);
                signal(self.keeper, libc::SIGKILL);
            }
        }
        // They get ten seconds, then this goes on without them.
        let until = Instant::now() + Duration::from_secs(10);
        while self.served.iter().any(|each| unsafe { libc::waitpid(each.child, std::ptr::null_mut(), libc::WNOHANG) } == 0) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        if !why.is_empty() {
            eprintln!("{why}");
        }
        self.clean();
        std::process::exit(code);
    }

    /// The daemon says nothing of a room: its end means that it is gone.
    fn hear_daemon(&mut self) {
        let Some(mut daemon) = self.daemon.as_ref() else { return };
        let _ = daemon.set_nonblocking(true);
        if !daemon.read(&mut [0; 64]).is_err_and(|error| error.kind() == io::ErrorKind::WouldBlock) {
            self.daemon = None;
            self.seeks = Some(Instant::now() + SEEK);
        }
    }

    /// A new daemon may be there by now: started by whoever asked next, as nothing born in a room is one.
    fn seek(&mut self, gitdir: &Path) {
        let again = client::folder().and_then(|folder| client::connect(&folder));
        self.daemon = again.and_then(|stream| register(gitdir, &self.slots, stream));
        self.seeks = self.daemon.is_none().then(|| Instant::now() + SEEK);
    }

    fn accept(&mut self) {
        let Some((listener, _)) = &self.door else { return };
        let Ok((stream, _)) = listener.accept() else { return };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let Some((args, files)) = daemon::read_request(&stream) else { return };
        let asker = sys::peer(&stream).map_or(0, |(pid, _)| pid);
        if !all_below(self.keeper).contains(&asker) || args.first().is_none_or(|word| word != b"task" && (word != b"usage" || args.len() < 2)) {
            daemon::yourself(&stream);
            return;
        }
        match unsafe { libc::fork() } {
            0 => serve_task(&stream, self.pid, &args, &files),
            child if child > 0 => {
                unsafe { libc::setpgid(child, child) };
                self.served.push(Served { child, conn: Some(stream) });
            }
            _ => {}
        }
    }

    /// Waits for the command to end, and returns its exit code.
    pub(super) fn wait(&mut self, signals: &File, gitdir: &Path) -> i32 {
        loop {
            let listener = self.door.as_ref().map_or(-1, |(listener, _)| listener.as_raw_fd());
            let daemon = self.daemon.as_ref().map_or(-1, |stream| stream.as_raw_fd());
            let asking = self.served.iter().map(|each| each.conn.as_ref().map_or(-1, |conn| conn.as_raw_fd()));
            let fds: Vec<RawFd> = [signals.as_raw_fd(), daemon, listener].into_iter().chain(asking).collect();
            let mut waits: Vec<libc::pollfd> = fds.into_iter().map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }).collect();
            let left = self.seeks.map_or(-1, |at| at.saturating_duration_since(Instant::now()).as_millis() as i32 + 1);
            unsafe { libc::poll(waits.as_mut_ptr(), waits.len() as _, left) };
            // It says nothing more: it has gone, so what it asked for stops too.
            for (each, wait) in self.served.iter_mut().zip(&waits[3..]) {
                if wait.revents != 0 {
                    signal(-each.child, libc::SIGTERM);
                    each.conn = None;
                }
            }
            if waits[1].revents != 0 {
                self.hear_daemon();
            }
            if waits[2].revents != 0 {
                self.accept();
            }
            if waits[0].revents != 0 {
                let mut said = [0u8; std::mem::size_of::<libc::signalfd_siginfo>()];
                let mut file = signals;
                if file.read(&mut said).is_ok() && u32::from_ne_bytes([said[0], said[1], said[2], said[3]]) != libc::SIGCHLD as u32 {
                    let why = if self.paused.exists() { "agent task: paused. Your work is kept. End your turn." } else { "" };
                    self.end(why, 128 + libc::SIGTERM);
                }
                loop {
                    let mut status = 0;
                    let ended = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
                    if ended <= 0 {
                        break;
                    }
                    self.served.retain(|each| each.child != ended);
                    if ended == self.keeper {
                        // Killed from inside the room: what it ran must not go on.
                        if libc::WIFSIGNALED(status) && self.inside {
                            kill_below(self.pid);
                        }
                        self.clean();
                        return exit_code(status);
                    }
                }
            }
            if self.seeks.is_some_and(|at| at <= Instant::now()) {
                self.seek(gitdir);
            }
        }
    }
}

/// A socket of this command's own, for where no daemon is.
pub(super) fn own_door() -> Option<(UnixListener, PathBuf)> {
    for _ in 0..100 {
        let mut random = [0u8; 8];
        File::open("/dev/urandom").ok()?.read_exact(&mut random).ok()?;
        let folder = PathBuf::from(format!("/tmp/agent-room-{}-{:016x}", std::process::id(), u64::from_ne_bytes(random)));
        if fs::DirBuilder::new().mode(0o700).create(&folder).is_ok() {
            let path = folder.join("door");
            let Ok(listener) = UnixListener::bind(&path) else {
                let _ = fs::remove_dir(&folder);
                return None;
            };
            return Some((listener, path));
        }
    }
    None
}
