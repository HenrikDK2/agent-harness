//! One process per user, started by the first request. Lookups run on a small number of threads; every other command
//! in a process forked from this one, with the caller's folder, environment and open files. No request holds up another.

use crate::apps::Apps;
use crate::client::{self, DONE, YOURSELF};
use crate::lookup::index::Index;
use crate::lookup::view::{Theirs, View};
use crate::lookup::{self, Ctx, Env, Out};
use crate::{room, sys};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixDatagram, UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const IDLE: Duration = Duration::from_secs(600);
/// How long it stays after the last app has ended and nothing runs.
const AFTER_APPS: Duration = Duration::from_secs(3);
const LARGEST: usize = 4 << 20;
/// Threads that answer lookups.
const THREADS: usize = 6;
/// The byte that a thread writes into the signal pipe when it has answered.
const ANSWERED: u8 = 0;

static SIGNAL_PIPE: AtomicI32 = AtomicI32::new(-1);

fn wake(byte: u8) {
    unsafe {
        libc::write(SIGNAL_PIPE.load(Ordering::Relaxed), (&raw const byte).cast(), 1);
    }
}

extern "C" fn signalled(number: libc::c_int) {
    unsafe {
        let errno = *libc::__errno_location();
        wake(number as u8);
        *libc::__errno_location() = errno;
    }
}

fn catch(number: libc::c_int, how: usize) {
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = how;
        action.sa_flags = libc::SA_RESTART | libc::SA_NOCLDSTOP;
        libc::sigaction(number, &action, std::ptr::null_mut());
    }
}

struct Options {
    folder: PathBuf,
    ready: Option<RawFd>,
    listener: Option<RawFd>,
    lock: Option<RawFd>,
    idle: Duration,
}

fn options(args: &[Vec<u8>]) -> Option<Options> {
    let mut words = args.iter();
    let folder = PathBuf::from(OsString::from_vec(words.next()?.clone()));
    let mut found = Options { folder, ready: None, listener: None, lock: None, idle: IDLE };
    while let (Some(name), Some(value)) = (words.next(), words.next()) {
        let number: i64 = std::str::from_utf8(value).ok()?.parse().ok()?;
        match name.as_slice() {
            b"--ready" => found.ready = Some(number as RawFd),
            b"--listen" => found.listener = Some(number as RawFd),
            b"--lock" => found.lock = Some(number as RawFd),
            b"--idle" => found.idle = Duration::from_secs(number as u64),
            _ => return None,
        }
    }
    Some(found)
}

/// Closes what the starting client had open: a pipe of the app held here would never end.
fn close_others(keep: &[RawFd]) {
    let Ok(open) = fs::read_dir("/proc/self/fd") else { return };
    let open: Vec<RawFd> = open.filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok()).collect();
    for fd in open {
        if fd > 2 && !keep.contains(&fd) {
            unsafe { libc::close(fd) };
        }
    }
}

/// Tells whoever started this that it listens: systemd through its socket, a client through its pipe.
fn ready(pipe: Option<RawFd>) {
    if let Some(socket) = std::env::var_os("NOTIFY_SOCKET") {
        if let Ok(sender) = UnixDatagram::unbound() {
            let _ = match socket.as_bytes().strip_prefix(b"@") {
                Some(name) => {
                    use std::os::linux::net::SocketAddrExt;
                    std::os::unix::net::SocketAddr::from_abstract_name(name).and_then(|to| sender.send_to_addr(b"READY=1", &to))
                }
                None => sender.send_to(b"READY=1", &socket),
            };
        }
    }
    if let Some(fd) = pipe {
        let mut pipe = unsafe { File::from_raw_fd(fd) };
        let _ = pipe.write_all(b"1");
    }
}

struct Daemon {
    folder: PathBuf,
    listener: UnixListener,
    lock: File,
    idle: Duration,
    /// The socket as this daemon made it: when it is gone or another, this daemon ends.
    socket: (u64, u64),
    /// The path that this daemon was started by, and the file it led to then. When it leads to another one, a new
    /// version was installed.
    program: PathBuf,
    started: Option<(u64, u64)>,
    /// Where the program is installed, for the daemon of the user's own folder, which all apps share.
    installed: Option<PathBuf>,
    own: Identity,
    proof: Vec<u8>,
    conns: Vec<Conn>,
    jobs: Arc<Jobs>,
    /// Lookups that a thread has not answered yet.
    busy: Arc<AtomicUsize>,
    /// The program that is to take over, once no request runs here.
    next: Option<PathBuf>,
    apps: Apps,
    /// Set when the last app has ended; a request takes it away.
    deserted: bool,
    /// What waits to be done in T3, each with its asker's environment, and the process that does the ones before.
    titles: Vec<Titles>,
    titling: Option<i32>,
    /// When the noted leads are looked at next, with whose folders, and the process that looks now.
    due: Option<Instant>,
    leads: Vec<Vec<u8>>,
    looking: Option<i32>,
}

struct Titles {
    env: Vec<Vec<u8>>,
    job: Vec<Vec<u8>>,
}

struct Conn {
    stream: UnixStream,
    state: State,
}

enum State {
    Reading { bytes: Vec<u8>, files: Vec<File> },
    /// `waits` is an `agent task wait`: it only waits, for minutes, and ends itself when its caller does.
    Running { child: i32, gone: bool, waits: bool },
    /// A closed room, watched for the whole check until its process ends.
    Room(room::Watched),
}

struct Job {
    stream: UnixStream,
    view: View,
    env: Env,
    args: Vec<Vec<u8>>,
    /// The caller's mounts, when they are not the daemon's.
    mounts: Option<Theirs>,
}

pub fn main(args: &[Vec<u8>]) -> ! {
    let code = match options(args).map(Daemon::new) {
        Some(Ok(Some(mut daemon))) => {
            daemon.serve();
            0
        }
        Some(Ok(None)) => 0,
        Some(Err(why)) => {
            eprintln!("agent: {why}");
            1
        }
        None => 2,
    };
    std::process::exit(code);
}

fn identity(file: &Path) -> Option<(u64, u64)> {
    fs::metadata(file).ok().map(|found| (found.dev(), found.ino()))
}

/// What a process may do and see, as the kernel tells it.
#[derive(Default)]
struct Identity {
    /// Users, groups, capabilities, the seccomp filters and the security label: these decide what it may open.
    rights: String,
    /// Whether it can get no more rights by a program than it has.
    bound: String,
    /// The namespaces: a command that runs for it must be in the same.
    place: String,
    root: Option<(u64, u64)>,
    mounts: u64,
    users: u64,
}

/// Who asks. Its number is looked at more than once, and another process may have got it by then: what was found counts
/// only if `still` says so afterwards.
struct Caller {
    pid: i32,
    /// Nothing on a kernel that cannot hold it.
    held: Option<File>,
    is: Identity,
    /// Whether it may open all that this process may, and no Landlock holds it any further.
    equal: bool,
}

impl Caller {
    fn still(&self) -> bool {
        self.held.as_ref().is_none_or(sys::alive)
    }

    /// Whether it is where this process is, and may do all that this one may.
    fn like(&self, own: &Identity) -> bool {
        self.equal && self.is.rights == own.rights && self.is.bound == own.bound && self.is.place == own.place
    }
}

fn identify(pid: i32) -> Option<Identity> {
    let base = format!("/proc/{pid}");
    let status = fs::read_to_string(format!("{base}/status")).ok()?;
    let lines = |names: &[&str]| status.lines().filter(|line| names.iter().any(|name| line.starts_with(name))).collect::<String>();
    let mut rights = lines(&["Uid:", "Gid:", "Groups:", "Seccomp:", "Seccomp_filters:", "CapEff:"]);
    rights.push_str(&fs::read_to_string(format!("{base}/attr/current")).unwrap_or_default());
    let bound = lines(&["NoNewPrivs:"]);
    let mut place = String::new();
    for space in ["mnt", "user"] {
        place.push_str(fs::read_link(format!("{base}/ns/{space}")).ok()?.to_str()?);
    }
    let number = |space: &str| fs::metadata(format!("{base}/ns/{space}")).ok().map(|found| found.ino());
    Some(Identity { rights, bound, place, root: identity(Path::new(&format!("{base}/root"))), mounts: number("mnt")?, users: number("user")? })
}

fn open_identity(file: &File) -> Option<(u64, u64)> {
    file.metadata().ok().map(|found| (found.dev(), found.ino()))
}

/// One frame of an answer.
fn frame(into: &mut Vec<u8>, tag: u8, body: &[u8]) {
    into.push(tag);
    into.extend_from_slice(&(body.len() as u32).to_le_bytes());
    into.extend_from_slice(body);
}

pub fn answer(mut stream: &UnixStream, out: &Out, code: i32) {
    let mut said = Vec::new();
    for (tag, text) in &out.parts {
        frame(&mut said, *tag, text);
    }
    frame(&mut said, DONE, &code.to_le_bytes());
    let _ = stream.set_nonblocking(false);
    let _ = stream.write_all(&said);
}

pub fn yourself(mut stream: &UnixStream) {
    let mut said = Vec::new();
    frame(&mut said, YOURSELF, &[]);
    let _ = stream.write_all(&said);
}

/// The lookups that wait for a thread. One that is added wakes one thread and no other.
#[derive(Default)]
struct Jobs {
    waiting: Mutex<VecDeque<Job>>,
    added: Condvar,
}

fn work(jobs: Arc<Jobs>, spare: Arc<AtomicUsize>, busy: Arc<AtomicUsize>, index: Arc<Index>) {
    loop {
        let Ok(waiting) = jobs.waiting.lock() else { return };
        let Ok(mut waiting) = jobs.added.wait_while(waiting, |waiting| waiting.is_empty()) else { return };
        let Some(job) = waiting.pop_front() else { continue };
        drop(waiting);
        // A thread at work is one fewer that may help another.
        let took = spare.try_update(Ordering::Relaxed, Ordering::Relaxed, |free| free.checked_sub(1)).is_ok();
        let mut ctx = Ctx { view: job.view, env: job.env, out: Out::default(), index: Some((&index, job.mounts.as_ref())), spare: &spare };
        let code = match job.args[1..].iter().any(|word| ctx.view.refuses(word)) {
            true => 0,
            false => lookup::run(&mut ctx, &job.args),
        };
        match ctx.view.refused() {
            true => yourself(&job.stream),
            false => answer(&job.stream, &ctx.out, code),
        }
        if took {
            spare.fetch_add(1, Ordering::Relaxed);
        }
        busy.fetch_sub(1, Ordering::Relaxed);
        wake(ANSWERED);
    }
}

impl Daemon {
    fn new(options: Options) -> io::Result<Option<Daemon>> {
        let keep: Vec<RawFd> = [options.ready, options.listener, options.lock].into_iter().flatten().collect();
        close_others(&keep);
        unsafe { libc::umask(0o077) };
        std::env::set_current_dir("/")?;
        let program = std::env::args_os().next().map(PathBuf::from).unwrap_or_default();
        let started = identity(&program);
        let user = std::env::var_os("HOME").map(|home| Path::new(&home).join(".cache/agent-harness"));
        let installed = (user.as_ref() == Some(&options.folder)).then(|| crate::hooks::folder().join("bin/agent"));
        let (socket, _open) = client::short(&options.folder, "daemon.sock")?;
        let (lock, listener) = match (options.lock, options.listener) {
            (Some(lock), Some(listener)) => unsafe { (File::from_raw_fd(lock), UnixListener::from_raw_fd(listener)) },
            _ => {
                let path = options.folder.join("daemon.lock");
                let mut lock = sys::lock_file(&path, false);
                if lock.is_none() {
                    if UnixStream::connect(&socket).is_ok() {
                        ready(options.ready);
                        return Ok(None);
                    }
                    // The one that holds it is ending.
                    lock = sys::lock_file(&path, true);
                }
                let lock = lock.ok_or_else(|| io::Error::other("no lock"))?;
                let _ = fs::remove_file(&socket);
                (lock, UnixListener::bind(&socket)?)
            }
        };
        for fd in [listener.as_raw_fd(), lock.as_raw_fd()] {
            unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
        }
        listener.set_nonblocking(true)?;
        let found = identity(&socket).ok_or_else(|| io::Error::other("no socket"))?;
        let own = identify(std::process::id() as i32).unwrap_or_default();
        ready(options.ready);
        std::env::remove_var("NOTIFY_SOCKET");
        let jobs = Arc::new(Jobs::default());
        let busy = Arc::new(AtomicUsize::new(0));
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let threads = cores.min(THREADS);
        let spare = Arc::new(AtomicUsize::new(cores.min(8)));
        let index = Arc::new(Index::new());
        for _ in 0..threads {
            let (jobs, spare, busy, index) = (jobs.clone(), spare.clone(), busy.clone(), index.clone());
            std::thread::Builder::new().stack_size(1 << 20).spawn(move || work(jobs, spare, busy, index))?;
        }
        Ok(Some(Daemon { folder: options.folder, listener, lock, idle: options.idle, socket: found, program, started, installed, own, proof: client::proof_of("self"), conns: Vec::new(), jobs, busy, next: None, apps: Apps::default(), deserted: false, titles: Vec::new(), titling: None, due: crate::task::stuck::any().then(|| Instant::now() + crate::task::stuck::every()), leads: Vec::new(), looking: None }))
    }

    fn nothing_runs(&self) -> bool {
        self.conns.is_empty() && self.titling.is_none() && self.looking.is_none() && self.busy.load(Ordering::Relaxed) == 0
    }

    /// Whether no request is under way. Rooms that are watched do not count: they look after themselves until they
    /// find the next daemon, and with many agents there is always one. Nor do waits: what runs goes on when another
    /// program takes this one's place, and answers by itself.
    fn free(&self) -> bool {
        self.titling.is_none() && self.looking.is_none() && self.busy.load(Ordering::Relaxed) == 0 && self.conns.iter().all(|conn| matches!(conn.state, State::Room(_) | State::Running { waits: true, .. }))
    }

    /// The program that is to serve from now on, or nothing while this one is it. The user's own daemon is the installed
    /// program, whoever started it and from wherever (a build of a copy, a release's check that is gone by now), and
    /// every daemon follows the path that it was started by.
    fn successor(&self) -> Option<PathBuf> {
        let running = identity(Path::new("/proc/self/exe"));
        let installed = self.installed.as_ref().filter(|&file| *file != self.program && file.is_file() && identity(file) != running);
        installed.or_else(|| (identity(&self.program) != self.started).then_some(&self.program)).cloned()
    }

    fn serve(&mut self) {
        let mut ends = [0; 2];
        if unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } < 0 {
            return;
        }
        let mut signals = unsafe { File::from_raw_fd(ends[0]) };
        SIGNAL_PIPE.store(ends[1], Ordering::Relaxed);
        catch(libc::SIGCHLD, signalled as *const () as usize);
        catch(libc::SIGTERM, signalled as *const () as usize);
        catch(libc::SIGPIPE, libc::SIG_IGN);
        catch(libc::SIGINT, libc::SIG_IGN);
        catch(libc::SIGHUP, libc::SIG_IGN);
        // Wakes when the socket is taken away, so that no daemon stays behind a folder that is gone.
        let watch = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        if watch >= 0 {
            let what = libc::IN_DELETE | libc::IN_MOVED_FROM | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF | libc::IN_ATTRIB;
            unsafe { libc::inotify_add_watch(watch, sys::path(&self.folder).as_ptr(), what) };
        }
        let mut last = Instant::now();
        loop {
            // The time counts from the end of the last thing that ran.
            let open = self.conns.len();
            self.look();
            if self.conns.len() < open {
                last = Instant::now();
            }
            let mut waits = vec![self.listener.as_raw_fd(), signals.as_raw_fd(), watch];
            waits.extend(self.apps.waits());
            let base = waits.len();
            waits.extend(self.conns.iter().map(|conn| match conn.state {
                State::Running { gone: true, .. } => -1,
                _ => conn.stream.as_raw_fd(),
            }));
            let mut waits: Vec<libc::pollfd> = waits.into_iter().map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }).collect();
            // It ends when nothing runs and nothing has come for a while: a short one when every app has ended.
            let stays = if self.deserted { AFTER_APPS.min(self.idle) } else { self.idle };
            let left = if self.nothing_runs() { stays.saturating_sub(last.elapsed()).as_millis() as i32 + 1 } else { -1 };
            // While a lead is noted and an app is there, it stays to look.
            let watching = self.due.is_some() && !self.deserted;
            let left = if watching && self.nothing_runs() { -1 } else { left };
            // Only rooms are looked at again and again.
            let looks = self.conns.iter().filter_map(|conn| match &conn.state {
                State::Room(room) => Some(room.at),
                _ => None,
            });
            let left = looks.min().map_or(left, |at| at.saturating_duration_since(Instant::now()).as_millis() as i32 + 1);
            let next = self.due.map(|due| due.saturating_duration_since(Instant::now()).as_millis() as i32 + 1);
            let left = next.map_or(left, |next| if left < 0 { next } else { left.min(next) });
            let count = unsafe { libc::poll(waits.as_mut_ptr(), waits.len() as _, left) };
            if count == 0 && self.nothing_runs() && !watching && last.elapsed() >= stays {
                break;
            }
            if self.due.is_some_and(|due| due <= Instant::now()) {
                self.look_at_leads();
            }
            if count <= 0 {
                continue;
            }
            if self.apps.ended(&waits[3..base]) {
                self.deserted = true;
                last = Instant::now();
            }
            if waits[2].revents != 0 {
                let mut events = [0u8; 4096];
                unsafe { libc::read(watch, events.as_mut_ptr().cast(), events.len()) };
                if identity(&self.folder.join("daemon.sock")) != Some(self.socket) {
                    return;
                }
            }
            // From the last, so that the places of the others stay.
            let open = self.conns.len();
            for at in (0..open).rev() {
                if waits[base + at].revents != 0 {
                    self.hear(at);
                }
            }
            if self.conns.len() < open {
                last = Instant::now();
            }
            if waits[1].revents != 0 {
                let mut numbers = [0u8; 64];
                while let Ok(read @ 1..) = signals.read(&mut numbers) {
                    if numbers[..read].contains(&(libc::SIGTERM as u8)) {
                        self.leave();
                        return;
                    }
                }
                self.reap();
            }
            if waits[0].revents != 0 {
                self.next = self.successor();
                // Before it is taken in: what waits at the socket is for the next one to answer.
                if self.free() && !self.replace() {
                    break;
                }
                while let Ok((stream, _)) = self.listener.accept() {
                    if stream.set_nonblocking(true).is_ok() {
                        self.conns.push(Conn { stream, state: State::Reading { bytes: Vec::new(), files: Vec::new() } });
                        self.hear(self.conns.len() - 1);
                    }
                }
                last = Instant::now();
            }
            // A thread or a command that is done: the time counts from there.
            if waits[1].revents != 0 {
                last = Instant::now();
            }
            if self.free() && !self.replace() {
                break;
            }
        }
        self.leave();
    }

    /// Nothing is left behind. The socket goes before the lock does, so that the next one starts cleanly.
    fn leave(&self) {
        let socket = self.folder.join("daemon.sock");
        if identity(&socket) == Some(self.socket) {
            let _ = fs::remove_file(socket);
            // While a client starts a daemon it holds this one, and then it stays.
            if let Some(_held) = sys::lock_file(&self.folder.join("start.lock"), false) {
                let _ = fs::remove_file(self.folder.join("start.lock"));
            }
            let _ = fs::remove_file(self.folder.join("daemon.lock"));
        }
    }

    /// The next program takes over with the same socket and lock: nobody who asks meanwhile is turned away. False when
    /// it cannot and this one's own file is gone, so that it could start nothing any more: then it ends.
    fn replace(&mut self) -> bool {
        let Some(program) = self.next.take() else { return true };
        let (listener, lock) = (self.listener.as_raw_fd(), self.lock.as_raw_fd());
        sys::keep_over_exec(listener);
        sys::keep_over_exec(lock);
        let _ = Command::new(&program)
            .arg0(&program)
            .arg("__daemon")
            .arg(&self.folder)
            .args(["--listen", &listener.to_string(), "--lock", &lock.to_string()])
            .exec();
        identity(&self.program).is_some()
    }

    /// Looks at each room that is due. One whose command this ended is taken out.
    fn look(&mut self) {
        for at in (0..self.conns.len()).rev() {
            let Conn { stream, state: State::Room(room) } = &mut self.conns[at] else { continue };
            if Instant::now() >= room.at && room.look(stream) {
                self.conns.swap_remove(at);
            }
        }
    }

    fn hear(&mut self, at: usize) {
        let conn = &mut self.conns[at];
        match &mut conn.state {
            // It says nothing: its command is over.
            State::Room(_) => {
                self.conns.swap_remove(at);
            }
            State::Running { child, gone, .. } => {
                // It says nothing more: it has gone, so what it asked for stops too.
                unsafe { libc::kill(-*child, libc::SIGTERM) };
                *gone = true;
            }
            State::Reading { bytes, files } => {
                let mut part = [0u8; 16 << 10];
                loop {
                    match sys::receive(&conn.stream, &mut part, files) {
                        Ok(read @ 1..) => bytes.extend_from_slice(&part[..read]),
                        Err(why) if why.kind() == io::ErrorKind::WouldBlock => break,
                        _ => {
                            self.conns.swap_remove(at);
                            return;
                        }
                    }
                    if bytes.len() > LARGEST {
                        break;
                    }
                }
                let size = bytes.get(..4).map(|head| u32::from_le_bytes(head.try_into().unwrap_or_default()) as usize + 4);
                match size {
                    Some(size) if size > LARGEST => {
                        self.conns.swap_remove(at);
                    }
                    Some(size) if bytes.len() >= size => self.begin(at),
                    _ => {}
                }
            }
        }
    }

    /// The process on the other side, if it is this user's.
    fn caller(&self, stream: &UnixStream, proof: &[u8]) -> Option<Caller> {
        let held = sys::peer_process(stream).ok()?;
        let (pid, _) = sys::peer(stream).filter(|&(_, uid)| uid == sys::uid())?;
        let caller = Caller { pid, held, is: identify(pid)?, equal: !proof.is_empty() && proof == self.proof };
        caller.still().then_some(caller)
    }

    fn begin(&mut self, at: usize) {
        let State::Reading { bytes, files } = &mut self.conns[at].state else { return };
        let (bytes, files) = (std::mem::take(bytes), std::mem::take(files));
        // Who asks, so that the daemon knows when the last app has ended.
        if let Some((pid, _)) = sys::peer(&self.conns[at].stream).filter(|&(_, uid)| uid == sys::uid()) {
            self.apps.saw(pid);
            self.deserted = self.deserted && !self.apps.any();
        }
        let request = unpack(&bytes[4..]);
        let caller = request.as_ref().and_then(|request| self.caller(&self.conns[at].stream, &request.proof));
        if let (Some(request), Some(caller)) = (&request, &caller) {
            if self.door(at, request, caller, &files) {
                return;
            }
        }
        let (Some(request), Some(caller), Ok(files)) = (request, caller, <[File; 5]>::try_from(files)) else {
            yourself(&self.conns[at].stream);
            self.conns.swap_remove(at);
            return;
        };
        if request.args.first().is_some_and(|cmd| lookup::is_lookup(cmd)) {
            let conn = self.conns.swap_remove(at);
            match self.view_of(&caller, &request, files) {
                Some((view, mounts)) => {
                    let env = Env(request.env.iter().filter_map(|pair| split(pair)).filter(|(name, _)| lookup::ENV.iter().any(|wanted| wanted.as_bytes() == name)).collect());
                    self.busy.fetch_add(1, Ordering::Relaxed);
                    if let Ok(mut waiting) = self.jobs.waiting.lock() {
                        waiting.push_back(Job { stream: conn.stream, view, env, args: request.args, mounts });
                    }
                    self.jobs.added.notify_one();
                }
                None => yourself(&conn.stream),
            }
            return;
        }
        // Any other command runs only for a caller that is where this process is.
        let same = caller.like(&self.own) && caller.is.root == self.own.root && caller.still();
        if request.args.first().is_some_and(|cmd| cmd == b"__leads") {
            // A lead noted itself. Its folders are taken only from one that is where this process is.
            let conn = self.conns.swap_remove(at);
            if same {
                self.leads = request.env;
                self.due.get_or_insert_with(|| Instant::now() + crate::task::stuck::every());
                answer(&conn.stream, &Out::default(), 0);
            } else {
                yourself(&conn.stream);
            }
            return;
        }
        if request.args.first().is_some_and(|cmd| cmd == b"__titles") {
            // It starts programs outside all walls, as the caller's folders say: only for one that is where this process is.
            let conn = self.conns.swap_remove(at);
            if same {
                self.titles.push(Titles { env: request.env, job: request.args[1..].to_vec() });
                answer(&conn.stream, &Out::default(), 0);
                self.name_threads();
            } else {
                yourself(&conn.stream);
            }
            return;
        }
        let child = match same {
            true => match unsafe { libc::fork() } {
                0 => stand_in(&self.conns[at].stream, request, files, caller.pid),
                child => child,
            },
            false => -1,
        };
        if child < 0 {
            yourself(&self.conns[at].stream);
            self.conns.swap_remove(at);
        } else {
            unsafe { libc::setpgid(child, child) };
            self.conns[at].state = State::Running { child, gone: false, waits: false };
        }
    }

    /// One look at the noted leads, in a process of its own: it may wait for T3.
    fn look_at_leads(&mut self) {
        if self.looking.is_some() {
            self.due = Some(Instant::now() + crate::task::stuck::every());
            return;
        }
        self.due = None;
        match unsafe { libc::fork() } {
            0 => {
                unsafe {
                    libc::setpgid(0, 0);
                    for number in [libc::SIGCHLD, libc::SIGTERM, libc::SIGPIPE, libc::SIGINT, libc::SIGHUP] {
                        catch(number, libc::SIG_DFL);
                    }
                    libc::close(self.listener.as_raw_fd());
                    libc::close(self.lock.as_raw_fd());
                }
                // With no lead heard of yet, as just after a start, its own folders serve.
                if !self.leads.is_empty() {
                    take_environment(&self.leads);
                }
                let stays = crate::task::Caller::own().is_ok_and(|caller| crate::task::stuck::look(&caller));
                unsafe { libc::_exit(if stays { 3 } else { 0 }) }
            }
            child if child > 0 => self.looking = Some(child),
            _ => {}
        }
    }

    /// All that waits for T3 goes to one process, so one sign-in does for all of it. The next one starts when it ends.
    fn name_threads(&mut self) {
        if self.titling.is_some() || self.titles.is_empty() {
            return;
        }
        let waiting = std::mem::take(&mut self.titles);
        match unsafe { libc::fork() } {
            0 => {
                unsafe {
                    libc::setpgid(0, 0);
                    for number in [libc::SIGCHLD, libc::SIGTERM, libc::SIGPIPE, libc::SIGINT, libc::SIGHUP] {
                        catch(number, libc::SIG_DFL);
                    }
                    // A daemon that ends before this is done leaves its place free.
                    libc::close(self.listener.as_raw_fd());
                    libc::close(self.lock.as_raw_fd());
                }
                take_environment(waiting.first().map_or(&[][..], |first| &first.env));
                crate::task::titles::run(&waiting.into_iter().map(|each| each.job).collect::<Vec<_>>());
                unsafe { libc::_exit(0) }
            }
            child if child > 0 => self.titling = Some(child),
            _ => {}
        }
    }

    /// What concerns closed rooms: one asks to be watched, or `agent task` comes out of one. False for anything else.
    fn door(&mut self, at: usize, request: &Request, caller: &Caller, files: &[File]) -> bool {
        let watch = request.args.first().is_some_and(|word| word == b"room") && request.args.get(1).is_some_and(|word| word == b"watch");
        if !watch && request.args.first().is_none_or(|word| word != b"task" && (word != b"usage" || request.args.len() < 2)) {
            return false;
        }
        let pid = caller.pid;
        if watch {
            // From before it went into its room, or again from in there.
            match room::registered(pid, &request.args).filter(|_| (caller.like(&self.own) || room::made_a_room(pid)) && caller.still()) {
                Some(found) if (&self.conns[at].stream).write_all(b"R").is_ok() => self.conns[at].state = State::Room(found),
                _ => {
                    yourself(&self.conns[at].stream);
                    self.conns.swap_remove(at);
                }
            }
            return true;
        }
        let rooms: Vec<i32> = self.conns.iter().filter_map(|conn| match &conn.state {
            State::Room(room) => Some(room.pid),
            _ => None,
        }).collect();
        let child = match room::room_of(pid, &rooms).filter(|_| caller.still()) {
            Some(found) => match unsafe { libc::fork() } {
                0 => room::serve_task(&self.conns[at].stream, found, &request.args, files),
                child => child,
            },
            None => -1,
        };
        if child > 0 {
            unsafe { libc::setpgid(child, child) };
            self.conns[at].state = State::Running { child, gone: false, waits: request.args.get(1).is_some_and(|word| word == b"wait") };
            return true;
        }
        // A proof or a check of a task that runs here is behind walls too, has no door, and runs it itself. So does a
        // caller in an app's own sandbox: what runs for it may open no more than it can.
        if room::walled(pid) && !room::below_this(pid) {
            // Left over in a room whose command has ended: nothing is known of who it is.
            let mut out = Out::default();
            out.parts.push((2, format!("{}\n", room::GONE).into_bytes()));
            answer(&self.conns[at].stream, &out, 1);
        } else {
            yourself(&self.conns[at].stream);
        }
        self.conns.swap_remove(at);
        true
    }

    /// The caller's files for a lookup, or nothing where this process could open more than the caller: then the caller
    /// looks itself. Mounts of the caller's own are kept to, as every path is resolved inside the caller's root.
    fn view_of(&self, caller: &Caller, request: &Request, files: [File; 5]) -> Option<(View, Option<Theirs>)> {
        let [_, _, _, here, root] = files;
        let is = &caller.is;
        // An app's own sandbox, or a room, has users and mounts of its own: what is not to be read there is not mounted
        // there. Nobody in there can give the proof, so a Landlock that was put on in there is not seen.
        let sandbox = is.mounts != self.own.mounts && is.users != self.own.users;
        let matches = is.rights == self.own.rights
            && (sandbox || caller.equal && is.bound == self.own.bound)
            && open_identity(&here) == identity(Path::new(&format!("/proc/{}/cwd", caller.pid)))
            && open_identity(&root) == is.root
            && !lookup::far(here.as_raw_fd())
            && !request.cwd.is_empty();
        if !matches {
            return None;
        }
        let apart = is.mounts != self.own.mounts || is.root != self.own.root;
        let view = View::of(here, apart.then_some(root), request.cwd.clone());
        // The kernel may be too old to resolve inside another root, or the folder is one that the daemon does not look at.
        view.open_as(b".", libc::O_PATH).ok()?;
        let mounts = view.apart().then(|| Theirs::of(caller.pid)).flatten();
        let theirs = mounts.as_ref().is_none_or(|mounts| mounts.number() == Some(is.mounts));
        Some((view, mounts)).filter(|_| theirs && caller.still())
    }

    fn reap(&mut self) {
        loop {
            let mut status = 0;
            let ended = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
            if ended <= 0 {
                return;
            }
            if self.titling == Some(ended) {
                self.titling = None;
                self.name_threads();
                continue;
            }
            if self.looking == Some(ended) {
                self.looking = None;
                if libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 3 && self.due.is_none() {
                    self.due = Some(Instant::now() + crate::task::stuck::every());
                }
                continue;
            }
            let Some(at) = self.conns.iter().position(|conn| matches!(conn.state, State::Running { child, .. } if child == ended)) else { continue };
            // One that ended by itself has given its answer. One that was ended by a signal could not.
            if libc::WIFSIGNALED(status) {
                answer(&self.conns[at].stream, &Out::default(), 128 + libc::WTERMSIG(status));
            }
            self.conns.swap_remove(at);
        }
    }
}

/// One whole request, for a process that answers without being the daemon.
pub fn read_request(stream: &UnixStream) -> Option<(Vec<Vec<u8>>, Vec<File>)> {
    let (mut bytes, mut files, mut part) = (Vec::new(), Vec::new(), [0u8; 16 << 10]);
    loop {
        match sys::receive(stream, &mut part, &mut files) {
            Ok(read @ 1..) => bytes.extend_from_slice(&part[..read]),
            _ => return None,
        }
        let size = bytes.get(..4).map(|head| u32::from_le_bytes(head.try_into().unwrap_or_default()) as usize + 4);
        match size {
            _ if bytes.len() > LARGEST => return None,
            Some(size) if bytes.len() >= size => return Some((unpack(&bytes[4..])?.args, files)),
            _ => {}
        }
    }
}

struct Request {
    cwd: Vec<u8>,
    args: Vec<Vec<u8>>,
    env: Vec<Vec<u8>>,
    /// See `client::proof_of`.
    proof: Vec<u8>,
}

fn unpack(mut bytes: &[u8]) -> Option<Request> {
    fn number(bytes: &mut &[u8]) -> Option<usize> {
        let (head, rest) = bytes.split_at_checked(4)?;
        *bytes = rest;
        Some(u32::from_le_bytes(head.try_into().ok()?) as usize)
    }
    fn list(bytes: &mut &[u8]) -> Option<Vec<Vec<u8>>> {
        let count = number(bytes)?;
        let mut words = Vec::new();
        for _ in 0..count {
            let size = number(bytes)?;
            let (word, rest) = bytes.split_at_checked(size)?;
            *bytes = rest;
            words.push(word.to_vec());
        }
        Some(words)
    }
    let cwd = list(&mut bytes)?.pop()?;
    let (args, env) = (list(&mut bytes)?, list(&mut bytes)?);
    Some(Request { cwd, args, env, proof: list(&mut bytes).and_then(|mut proof| proof.pop()).unwrap_or_default() })
}

fn split(pair: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let equals = pair.iter().skip(1).position(|&c| c == b'=')? + 1;
    Some((pair[..equals].to_vec(), pair[equals + 1..].to_vec()))
}

/// In the forked process: it takes the caller's place (files, folder, environment), works, answers and ends.
fn stand_in(stream: &UnixStream, request: Request, files: [File; 5], asker: i32) -> ! {
    unsafe {
        libc::setpgid(0, 0);
        for number in [libc::SIGCHLD, libc::SIGTERM, libc::SIGPIPE, libc::SIGINT, libc::SIGHUP] {
            catch(number, libc::SIG_DFL);
        }
        for (to, file) in files[..3].iter().enumerate() {
            libc::dup2(file.as_raw_fd(), to as i32);
        }
        if libc::fchdir(files[3].as_raw_fd()) != 0 {
            libc::_exit(1);
        }
    }
    drop(files);
    take_environment(&request.env);
    // What a client sends here is not sent on again.
    let code = match request.args.first().map(Vec::as_slice) {
        Some(b"task" | b"usage") => crate::task::run(&request.args, asker),
        _ => crate::command(&request.args),
    };
    let _ = io::stdout().flush();
    answer(stream, &Out::default(), code);
    unsafe { libc::_exit(0) }
}

/// This process gets the asker's environment in place of the daemon's.
fn take_environment(env: &[Vec<u8>]) {
    let old: Vec<OsString> = std::env::vars_os().map(|(name, _)| name).collect();
    for name in old {
        std::env::remove_var(name);
    }
    for (name, value) in env.iter().filter_map(|pair| split(pair)) {
        std::env::set_var(OsStr::from_bytes(&name), OsStr::from_bytes(&value));
    }
}
