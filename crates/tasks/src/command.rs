//! Who asks, what goes wrong, and where a command of `agent task` and `agent usage` begins.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsFd, AsRawFd, IntoRawFd, RawFd};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};

use crate::{flow, repo, usage};

/// Whoever asks. Nothing else about them is read from this process: the daemon's own would be wrong.
pub struct Caller {
    pub folder: PathBuf,
    pub env: Vec<(OsString, OsString)>,
    /// Their process, for what depends on where it runs (its cgroup).
    pub pid: i32,
    /// `agent` itself, to start again.
    pub program: PathBuf,
    pub input: File,
    pub output: File,
    pub errors: File,
}

impl Caller {
    /// For a process that has taken the caller's place: without a daemon, or a forked child of it.
    pub fn own() -> io::Result<Caller> {
        let file = |fd: std::os::fd::BorrowedFd| fd.try_clone_to_owned().map(File::from);
        Ok(Caller {
            folder: std::env::current_dir()?,
            env: std::env::vars_os().collect(),
            pid: std::process::id() as i32,
            program: std::env::current_exe()?,
            input: file(io::stdin().as_fd())?,
            output: file(io::stdout().as_fd())?,
            errors: file(io::stderr().as_fd())?,
        })
    }

    /// The same caller, as if it stood in this folder.
    pub(crate) fn in_folder(&self, folder: &std::path::Path) -> io::Result<Caller> {
        Ok(Caller {
            folder: folder.to_path_buf(),
            env: self.env.clone(),
            pid: self.pid,
            program: self.program.clone(),
            input: self.input.try_clone()?,
            output: self.output.try_clone()?,
            errors: self.errors.try_clone()?,
        })
    }

    pub fn var_os(&self, name: &str) -> Option<&OsStr> {
        self.env.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_os_str())
    }

    /// Empty when unset.
    pub fn var(&self, name: &str) -> &str {
        self.var_os(name).and_then(OsStr::to_str).unwrap_or("")
    }

    pub fn home(&self) -> PathBuf {
        PathBuf::from(self.var_os("HOME").unwrap_or_default())
    }

    /// A name as the caller means it.
    pub fn path(&self, name: impl AsRef<Path>) -> PathBuf {
        self.folder.join(name)
    }

    /// A program started as the caller would start it.
    pub fn command(&self, program: impl AsRef<OsStr>) -> std::process::Command {
        let mut command = std::process::Command::new(program);
        command.env_clear().envs(self.env.iter().map(|(name, value)| (name, value))).current_dir(&self.folder);
        command
    }

    /// `print`. A caller that has gone is no fault.
    pub fn say(&self, text: impl AsRef<str>) {
        let _ = (&self.output).write_all(format!("{}\n", repo::shown(text.as_ref())).as_bytes());
    }

    /// `print(..., file=sys.stderr)`.
    pub fn warn(&self, text: impl AsRef<str>) {
        let _ = (&self.errors).write_all(format!("{}\n", repo::shown(text.as_ref())).as_bytes());
    }
}

#[derive(Debug)]
pub enum Error {
    /// A refusal. The text says what to do instead.
    Stop(String),
    /// The computer refuses, or something unexpected.
    Fault(String),
    /// All is said: only end with this code (`sys.exit`).
    Exit(i32),
    /// Ended by this signal. See `stopped`.
    Stopped(i32),
}

pub type Result<T> = std::result::Result<T, Error>;

/// `raise Stop(text)` is `return stop(text)`.
pub fn stop<T>(text: impl Into<String>) -> Result<T> {
    Err(Error::Stop(text.into()))
}

impl From<io::Error> for Error {
    fn from(why: io::Error) -> Error {
        Error::Fault(why.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(why: serde_json::Error) -> Error {
        Error::Fault(why.to_string())
    }
}

/// What `agent task` says when a signal ended it. In the builder's log it says that the end was wanted.
pub const STOPPED: &str = "agent task: stopped from outside.";

/// The only place that turns a result into words and an exit code.
pub fn report(caller: &Caller, result: Result<()>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(Error::Stop(why)) => {
            caller.warn(format!("agent task: {why}"));
            1
        }
        Err(Error::Fault(why)) => {
            caller.warn(format!("agent task: {why}\nThe computer refuses this: no permission, or a full disk. Nothing you can fix with another command. Tell the user."));
            1
        }
        Err(Error::Exit(code)) => code,
        Err(Error::Stopped(number)) => {
            caller.warn(format!("{STOPPED} Your work is kept. Run `agent task` in your copy: it says whether the task is still yours."));
            128 + number
        }
    }
}

// Rust runs no cleanup when a signal ends the process. So SIGTERM and SIGHUP are only noted here, and
// whoever waits also polls `signal_fd`, then returns `stopped()?`, which cleans up on the way out. It says so
// once, like Python's exception: what cleans up runs git too, and must not be stopped by the same signal.
static SIGNAL: AtomicI32 = AtomicI32::new(0);
static SIGNAL_PIPE: [AtomicI32; 2] = [AtomicI32::new(-1), AtomicI32::new(-1)];

extern "C" fn signalled(number: libc::c_int) {
    SIGNAL.store(number, Ordering::SeqCst);
    unsafe { libc::write(SIGNAL_PIPE[1].load(Ordering::SeqCst), b"!".as_ptr().cast(), 1) };
}

fn catch_signals() -> io::Result<()> {
    let (read, write) = io::pipe()?;
    SIGNAL_PIPE[0].store(read.into_raw_fd(), Ordering::SeqCst);
    SIGNAL_PIPE[1].store(write.as_raw_fd(), Ordering::SeqCst);
    let _ = write.into_raw_fd();
    for number in [libc::SIGTERM, libc::SIGHUP] {
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = signalled as extern "C" fn(libc::c_int) as usize;
            libc::sigaction(number, &action, std::ptr::null_mut());
        }
    }
    Ok(())
}

/// Readable once a signal asked to stop. Poll it beside what you wait for.
pub fn signal_fd() -> RawFd {
    SIGNAL_PIPE[0].load(Ordering::SeqCst)
}

pub fn stopped() -> Result<()> {
    match SIGNAL.swap(0, Ordering::SeqCst) {
        0 => Ok(()),
        number => {
            let mut bytes = [0u8; 16];
            unsafe { libc::read(signal_fd(), bytes.as_mut_ptr().cast(), bytes.len()) };
            Err(Error::Stopped(number))
        }
    }
}

/// `agent task ...` or `agent usage`, in a process that has the caller's folder, environment and files.
/// `asker` is the caller's process, which is not this one behind a daemon.
pub fn run(args: &[Vec<u8>], asker: i32) -> i32 {
    let mut caller = match Caller::own() {
        Ok(caller) => caller,
        Err(why) => {
            eprintln!("agent {}: {why}", String::from_utf8_lossy(&args[0]));
            return 1;
        }
    };
    caller.pid = asker;
    if args[0] == b"usage" {
        usage::main(&caller, &args[1..].iter().map(|word| repo::decode(word)).collect::<Vec<_>>())
    } else {
        main(&caller, &args[1..])
    }
}

/// `agent task WORDS`, for this caller.
fn main(caller: &Caller, words: &[Vec<u8>]) -> i32 {
    let words: Vec<String> = words.iter().map(|word| repo::decode(word)).collect();
    report(caller, catch_signals().map_err(Error::from).and_then(|()| flow::run(caller, &words)).and_then(|()| stopped()))
}
