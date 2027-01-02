//! The command runner: `agent room run` and `agent room only`, and the keeper that runs the shell.

use crate::client::{self};
use crate::sys;
use agent_base::{tmp, turn};
use std::ffi::{CString, OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use super::left;
use super::mounts::failed;
use super::places::{begins_in, own_caches, own_upper, path_of, slots, temporary_of, words_of};
use super::processes::{kill_below, stat};
use super::supervisor::{Room, own_door, register};
use super::walls::{Screen, cover, no_screen, or_refuse, remove_own, seal, tell_lost, walls};

pub(super) fn exit_code(status: libc::c_int) -> i32 {
    if libc::WIFSIGNALED(status) {
        128 + libc::WTERMSIG(status)
    } else {
        libc::WEXITSTATUS(status)
    }
}

const HEARD: [libc::c_int; 4] = [libc::SIGCHLD, libc::SIGTERM, libc::SIGHUP, libc::SIGINT];

pub(super) fn mask(how: libc::c_int) -> libc::sigset_t {
    unsafe {
        let mut signals: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut signals);
        for number in HEARD {
            libc::sigaddset(&mut signals, number);
        }
        libc::sigprocmask(how, &signals, std::ptr::null_mut());
        signals
    }
}

static STOPPED: AtomicBool = AtomicBool::new(false);

extern "C" fn stop(_: libc::c_int) {
    STOPPED.store(true, Ordering::Relaxed);
}

/// What `run` was asked for.
struct Asked<'a> {
    gitdir: &'a Path,
    agent: &'a str,
    command: &'a [u8],
    shell: (OsString, OsString),
    /// Where what it writes to the user's settings stays. Nothing: its writes arrive (`guard::settings_go`).
    own: Option<PathBuf>,
}

/// The shell that wrote the command, when it is one that can run it here, and its `$0`.
fn shell() -> (OsString, OsString) {
    let parent = unsafe { libc::getppid() };
    if let Ok(found) = fs::read_link(format!("/proc/{parent}/exe")) {
        if found.file_name().is_some_and(|name| name == "bash" || name == "zsh") {
            let called = words_of(format!("/proc/{parent}/cmdline")).into_iter().next().filter(|word| !word.is_empty()).map(OsString::from_vec);
            return (found.clone().into(), called.unwrap_or_else(|| found.into()));
        }
    }
    ("bash".into(), "bash".into())
}

/// A worker's temporary files go into a folder of its copy, which is emptied with its task. All else of this project,
/// such as a lead's or a judge's, goes into one whose old entries are removed.
fn own_temporary(slots: &Path, asked: &Asked) {
    let mut here = begins_in(slots, asked.command);
    if !here.starts_with(slots) {
        // Each command of a worker has the same folder, wherever its app starts it.
        let copy = fs::read_to_string(super::copy_note(asked.gitdir, &std::env::var("T3CODE_THREAD_ID").unwrap_or_default(), asked.agent)).unwrap_or_default();
        if !copy.trim().is_empty() {
            here = slots.join(copy.trim());
        }
    }
    let folder = temporary_of(slots, &here);
    if tmp::make(&folder) {
        std::env::set_var("TMPDIR", folder);
    }
}

/// The process between `run` and the shell. It dies with `run`, and all below it with itself.
fn keep(asked: &Asked, outside: i32, walls: bool, covered: bool, screen: &Screen, door: &OsStr, slots: &Path, mut leaves: io::PipeWriter) -> ! {
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = stop as *const () as usize;
        libc::sigaction(libc::SIGTERM, &action, std::ptr::null_mut());
        libc::signal(libc::SIGINT, libc::SIG_DFL);
        libc::signal(libc::SIGHUP, libc::SIG_DFL);
        libc::signal(libc::SIGXFSZ, libc::SIG_DFL);
        // What loses its parent stays below this one.
        libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0);
    }
    if walls {
        if !covered {
            or_refuse(cover(asked.gitdir, asked.agent, screen, asked.own.as_deref()));
        }
        or_refuse(seal());
    }
    // Told only now, as a new user namespace forgets it.
    unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM, 0, 0, 0) };
    if unsafe { libc::getppid() } != outside {
        unsafe { libc::_exit(128) };
    }
    mask(libc::SIG_UNBLOCK);
    let checkout = asked.gitdir.parent().unwrap_or(asked.gitdir);
    let mut paths = checkout.as_os_str().to_os_string();
    paths.push(":");
    paths.push(own_caches().join("agent-harness"));
    std::env::set_var("AGENT_ROOM", door);
    std::env::set_var("AGENT_ROOM_PATHS", paths);
    own_temporary(slots, asked);
    // The names that the app's shell has (file 3), then the command, then the folder where it ended. That goes through a
    // pipe of this process, so that nothing the command leaves running holds the app's end of it (file 4).
    let script = "[ -n \"$BASH_VERSION\" ] && shopt -s expand_aliases; . /dev/fd/3 2>/dev/null; exec 3<&-; eval \"set --; $1\" 4>&-\n\
                  __code=$?; printf '%s\\n' \"$PWD\" >&4; exit $__code";
    let Ok((mut ended_in, says)) = io::pipe() else {
        eprintln!("agent: no pipe for the room");
        unsafe { libc::_exit(127) };
    };
    let (shell, called) = asked.shell.clone();
    let mut command = Command::new(&shell);
    command.arg0(called).arg("-c").arg(script).arg(&shell).arg(OsStr::from_bytes(asked.command));
    let to = says.as_raw_fd();
    unsafe { command.pre_exec(move || sys::check(libc::dup2(to, 4)).map(drop)) };
    let child = command.spawn();
    drop(says);
    let child = match child {
        Ok(child) => child.id() as i32,
        Err(why) => {
            eprintln!("agent: {}: {why}", shell.to_string_lossy());
            unsafe { libc::_exit(127) };
        }
    };
    loop {
        if STOPPED.load(Ordering::Relaxed) {
            kill_below(std::process::id() as i32);
            unsafe { libc::_exit(128 + libc::SIGTERM) };
        }
        let mut status = 0;
        let ended = unsafe { libc::waitpid(-1, &mut status, 0) };
        if ended == child {
            let mut folder = [0; 1 << 16];
            unsafe {
                libc::fcntl(ended_in.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK);
                libc::signal(libc::SIGPIPE, libc::SIG_IGN);
            }
            if let Ok(size) = ended_in.read(&mut folder) {
                unsafe { libc::write(4, folder.as_ptr().cast(), size) };
            }
            let end = folder.iter().position(|&c| c == b'\n').unwrap_or(0);
            left::say(&mut leaves, slots, Path::new(OsStr::from_bytes(&folder[..end])));
            unsafe { libc::_exit(exit_code(status)) };
        }
    }
}

/// What a command that gave up its wait ends with: EX_TEMPFAIL.
const LATER: i32 = 75;

/// Whether the command runs in the copy of a worker, or begins with going there.
fn in_a_copy(slots: &Path, here: &Path, command: &[u8]) -> bool {
    let numbered = |rest: &[u8]| rest.strip_prefix(b"/").is_some_and(|rest| rest.first().is_some_and(u8::is_ascii_digit));
    let slots = slots.as_os_str().as_bytes();
    here.as_os_str().as_bytes().strip_prefix(slots).is_some_and(numbered) || memchr::memmem::find_iter(command, slots).any(|at| numbered(&command[at + slots.len()..]))
}

/// The turn of a command that builds or tests, or nothing for all others. Err: so many are ahead.
fn own_turn(gitdir: &Path, command: &[u8]) -> Result<Option<File>, usize> {
    if std::env::var_os(turn::HAS).is_some() {
        return Ok(None);
    }
    let caches = own_caches();
    let slots = slots(gitdir, &caches);
    let here = begins_in(&slots, command);
    let said = std::str::from_utf8(command).unwrap_or_default();
    if crate::guard::for_the_builder(said) && in_a_copy(&slots, &here, command) {
        let asked = String::from_utf8_lossy(command);
        eprintln!("Not run: one builder builds and tests for all workers. From your copy: agent task build '{}'", asked.replace('\'', "'\\''"));
        eprintln!("It takes your copy as it is now, edits that are not saved too. Start it in the background and go on writing.");
        unsafe { libc::_exit(2) };
    }
    if !crate::guard::heavy(said) {
        return Ok(None);
    }
    let place = temporary_of(&slots, &here);
    let taken = turn::take(&caches.join("agent-harness/builds"), &place.file_name().unwrap_or_default().to_string_lossy(), Some(turn::PATIENCE))?;
    std::env::set_var(turn::HAS, "1");
    Ok(taken)
}

fn run(args: &[Vec<u8>]) -> i32 {
    let [gitdir, agent, command] = args else {
        eprintln!("usage: agent room run GITDIR AGENT COMMAND");
        return 2;
    };
    let gitdir = &path_of(gitdir);
    // Files 3 and 4 are the guard's. Where there are none, nothing opened from here on may get one of these numbers.
    for fd in 3..5 {
        if unsafe { libc::fcntl(fd, libc::F_GETFD) } < 0 {
            unsafe { libc::open(c"/dev/null".as_ptr(), libc::O_RDWR) };
        }
    }
    // Nothing that this process starts holds the app's end of file 4.
    unsafe { libc::fcntl(4, libc::F_SETFD, libc::FD_CLOEXEC) };
    // Before signals are held back, so that who is stopped while waiting just ends.
    let turn = match own_turn(gitdir, command) {
        Ok(turn) => turn,
        Err(ahead) => {
            eprintln!("Not run yet: {ahead} other builds or tests of this computer come first. Nothing is broken. Go on writing code, then run the same again: your place in the line is kept. Nothing left to write? Run it again now.");
            return LATER;
        }
    };
    let mut asked = Asked { gitdir, agent: &String::from_utf8_lossy(agent), command, shell: shell(), own: None };
    let blocked = mask(libc::SIG_BLOCK);
    let signals = unsafe { libc::signalfd(-1, &blocked, libc::SFD_CLOEXEC) };
    if signals < 0 {
        or_refuse(Err(failed("signalfd")));
    }
    let signals = unsafe { File::from_raw_fd(signals) };
    let walls = walls();
    let screen = no_screen();
    let pid = std::process::id() as i32;

    // Opened before the mounts are made: from in the room this folder cannot be written any more.
    let logs = gitdir.join("agent/logs");
    let _ = fs::create_dir_all(&logs);
    let logs = OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY).open(logs).ok();
    let note = CString::new(format!("room-{pid}")).unwrap_or_default();
    if let Some(folder) = &logs {
        let fd = unsafe { libc::openat(folder.as_raw_fd(), note.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC | libc::O_CLOEXEC, 0o644) };
        if fd >= 0 {
            let thread = std::env::var("T3CODE_THREAD_ID").unwrap_or_default();
            let agent = String::from_utf8_lossy(agent);
            let who = if agent.is_empty() { thread } else { format!("{thread}:{agent}") };
            let _ = writeln!(unsafe { File::from_raw_fd(fd) }, "{} {who}", stat(pid).get(19).map_or("", String::as_str));
        }
    }

    let slots = slots(gitdir, &own_caches());
    let here = std::env::current_dir().unwrap_or_default();
    if walls && crate::guard::settings_go(gitdir, &slots, asked.agent, &here) {
        // The temporary folders are made first: its parts go in there.
        asked.own = tmp::make(&temporary_of(&slots, &here)).then(|| own_upper(&slots, pid));
    }
    // Without walls the daemon may stand outside what shuts the caller in, so the room serves its command itself.
    let daemon = walls.then(client::reach).flatten().and_then(|stream| register(gitdir, &slots, stream));
    let inside = daemon.is_some();
    let door = if inside { None } else { own_door() };
    let mut room = Room {
        pid,
        keeper: 0,
        logs,
        note,
        paused: slots.join("paused"),
        slots: slots.clone(),
        seeks: None,
        daemon,
        inside,
        door,
        served: Vec::new(),
    };
    if inside {
        unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) };
        if walls {
            or_refuse(cover(gitdir, asked.agent, &screen, asked.own.as_deref()));
        }
    }
    let door = room.door.as_ref().map_or_else(|| OsString::from("daemon"), |(_, path)| path.into());
    let Ok((mut leaves, says)) = io::pipe() else {
        or_refuse(Err(failed("pipe")));
        return 126;
    };
    room.keeper = unsafe { libc::fork() };
    if room.keeper == 0 {
        drop(leaves);
        // Nothing that reaches outside stays open for the commands to take.
        room.logs = None;
        room.daemon = None;
        room.door = None;
        drop(signals);
        keep(&asked, pid, walls, inside, &screen, &door, &slots, says);
    }
    if room.keeper < 0 {
        or_refuse(Err(failed("fork")));
    }
    drop(says);
    let code = room.wait(&signals, gitdir);
    drop(turn);
    // The keeper has ended, so what it said is all there. Nothing else holds the other end.
    let mut said = String::new();
    unsafe { libc::fcntl(leaves.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
    let _ = leaves.read_to_string(&mut said);
    if let Some(logs) = &room.logs {
        left::keep(logs.as_raw_fd(), &said);
    }
    if let Some(own) = &asked.own {
        tell_lost(own, asked.command);
    }
    // What still runs there sees these mounts: then it stays, and goes with the task.
    if let Some(own) = asked.own.as_deref().filter(|_| said.is_empty()) {
        remove_own(own);
    }
    code
}

/// A proof or a check: in the same room, without a door.
fn only(args: &[Vec<u8>]) -> i32 {
    let [gitdir, command] = args else {
        eprintln!("usage: agent room only GITDIR COMMAND");
        return 2;
    };
    let gitdir = path_of(gitdir);
    let walls = walls();
    let screen = no_screen();
    if walls {
        // No proof or check is the lead. Who waits for it removes what it wrote (`forget`).
        let slots = slots(&gitdir, &own_caches());
        let here = std::env::current_dir().unwrap_or_default();
        let own = tmp::make(&temporary_of(&slots, &here)).then(|| own_upper(&slots, std::process::id() as i32));
        or_refuse(cover(&gitdir, "", &screen, own.as_deref()).and_then(|()| seal()));
    }
    // Or the tests of a project that uses the harness take these for theirs.
    for name in ["AGENT_ID", "AGENT_ROOM_PID", "AGENT_ROOM_PATHS", "AGENT_BUILDER"] {
        std::env::remove_var(name);
    }
    if std::env::var_os("AGENT_DOOR").is_some() {
        std::env::set_var("AGENT_DOOR", "check"); // No proof or check is the lead.
    }
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
        libc::signal(libc::SIGXFSZ, libc::SIG_DFL);
    }
    let why = Command::new("/bin/sh").arg0("sh").arg("-c").arg(OsStr::from_bytes(command)).exec();
    eprintln!("agent: sh: {why}");
    127
}

/// What the proof or check that ran as `pid` wrote to the user's settings goes, now that it has ended.
pub fn forget(pid: i32) {
    for folder in fs::read_dir(tmp::folder()).into_iter().flatten().flatten() {
        remove_own(&folder.path().join(format!(".own-{pid}")));
    }
}

pub fn main(args: &[Vec<u8>]) -> i32 {
    match args.first().map(Vec::as_slice) {
        Some(b"run") => run(&args[1..]),
        Some(b"only") => only(&args[1..]),
        // The old script asks again after `door` below said to run it here.
        Some(b"door") => 125,
        _ => {
            eprintln!("usage: agent room run|only ...");
            2
        }
    }
}
