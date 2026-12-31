//! The process that the app started, while its command runs: it watches, serves and ends it.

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
use super::watch::{LOOK, Watched};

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
    /// Its own look, while no daemon looks for it.
    pub(super) watched: Watched,
    pub(super) own_watch: bool,
    pub(super) daemon: Option<UnixStream>,
    /// Whether this process is in the room itself: then all below it belongs to the room.
    pub(super) inside: bool,
    pub(super) door: Option<(UnixListener, PathBuf)>,
    pub(super) served: Vec<Served>,
}

/// Tells the daemon to watch this process's room.
pub(super) fn register(watched: &Watched, gitdir: &Path, stream: UnixStream) -> Option<UnixStream> {
    let args = [b"room".to_vec(), b"watch".to_vec(), gitdir.as_os_str().as_bytes().to_vec(), watched.slots.as_os_str().as_bytes().to_vec()];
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

    /// What the daemon said of this room. Its end alone means that it is gone: then this process looks itself.
    fn hear_daemon(&mut self) {
        let Some(mut daemon) = self.daemon.as_ref() else { return };
        let mut why = Vec::new();
        let _ = daemon.set_nonblocking(true);
        let ended = daemon.read_to_end(&mut why);
        if !why.is_empty() {
            let why = String::from_utf8_lossy(&why).into_owned();
            self.end(&why, 2);
        }
        if ended.is_ok() || ended.is_err_and(|error| error.kind() != io::ErrorKind::WouldBlock) {
            self.daemon = None;
            self.own_watch = true;
            self.watched.at = Instant::now() + LOOK;
        }
    }

    fn look(&mut self, gitdir: &Path) {
        self.watched.at = Instant::now() + LOOK;
        if let Some(why) = self.watched.whole_check() {
            self.end(&why, 2);
        }
        // A new daemon may be there by now: started by whoever asked next, as nothing born in a room is one.
        if self.door.is_none() {
            let again = client::folder().and_then(|folder| client::connect(&folder));
            self.daemon = again.and_then(|stream| register(&self.watched, gitdir, stream));
            self.own_watch = self.daemon.is_none();
        }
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
            let left = if self.own_watch { self.watched.at.saturating_duration_since(Instant::now()).as_millis() as i32 + 1 } else { -1 };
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
                        // The daemon says why before it kills, so that is read first.
                        self.hear_daemon();
                        // Killed from inside the room: what it ran must not go on unwatched.
                        if libc::WIFSIGNALED(status) && self.inside {
                            kill_below(self.pid);
                        }
                        self.clean();
                        return exit_code(status);
                    }
                }
            }
            if self.own_watch && Instant::now() >= self.watched.at {
                self.look(gitdir);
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
