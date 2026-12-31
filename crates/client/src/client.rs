//! `agent` as agents run it: it hands its words, folder and open files to the daemon and returns the exit code.
//! Where there is no daemon, or the daemon may not work for this caller, it returns nothing and the caller does the work itself.

use crate::{lookup, sys};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

// What the daemon answers: frames of a tag, a length and that many bytes. Tags 1 and 2 are the two streams.
/// Do the work yourself.
pub const YOURSELF: u8 = b'L';
/// The last frame: the exit code.
pub const DONE: u8 = b'C';

/// The folder of this user's daemon: beside the harness's other files, or where no cache can be had, a folder of their own.
pub fn folder() -> Option<PathBuf> {
    let env = |name| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let cache = env("XDG_CACHE_HOME").or_else(|| env("HOME").map(|home| home.join(".cache")));
    if let Some(folder) = cache.map(|cache| cache.join("agent-harness")) {
        if usable(&folder) {
            return Some(folder);
        }
    }
    let folder = PathBuf::from(format!("/tmp/agent-harness-{}", sys::uid()));
    usable(&folder).then_some(folder)
}

/// Made if it is missing. It must be the caller's own, so that nobody else can stand in for the daemon.
fn usable(folder: &Path) -> bool {
    let _ = fs::DirBuilder::new().recursive(true).mode(0o700).create(folder);
    let Ok(found) = fs::symlink_metadata(folder) else { return false };
    if found.uid() != sys::uid() || found.mode() & 0o022 != 0 {
        return false;
    }
    // Writable, or one that a daemon already listens in.
    unsafe { libc::access(sys::path(folder).as_ptr(), libc::W_OK) == 0 || folder.join("daemon.sock").exists() }
}

/// A name of the socket that fits in the 107 bytes that the kernel takes.
pub fn short(folder: &Path, name: &str) -> io::Result<(PathBuf, Option<File>)> {
    let full = folder.join(name);
    if full.as_os_str().len() < 100 {
        return Ok((full, None));
    }
    let open = OpenOptions::new().read(true).custom_flags(libc::O_PATH | libc::O_DIRECTORY).open(folder)?;
    Ok((PathBuf::from(format!("/proc/self/fd/{}/{name}", open.as_raw_fd())), Some(open)))
}

pub fn connect(folder: &Path) -> Option<UnixStream> {
    let (socket, _open) = short(folder, "daemon.sock").ok()?;
    let stream = UnixStream::connect(socket).ok()?;
    genuine(&stream).then_some(stream)
}

/// Whether the one that listens is this user's daemon and not a process in a room that put a socket of its own there,
/// which would be told what agents do and could answer for it. Where this process may look at it, it must be
/// in the same user namespace; where it may not, it is outside of a room that this process is in.
fn genuine(stream: &UnixStream) -> bool {
    let Some((pid, uid)) = sys::peer(stream) else { return false };
    // Alive for as long as it is looked at, so that its number is not another's by then. Older kernels cannot say.
    let held = sys::peer_process(stream).ok().flatten();
    let same = match fs::read_link(format!("/proc/{pid}/ns/user")) {
        Ok(theirs) => fs::read_link("/proc/self/ns/user").is_ok_and(|own| own == theirs),
        Err(why) => why.kind() == io::ErrorKind::PermissionDenied,
    };
    uid == sys::uid() && same && held.is_none_or(|held| sys::alive(&held))
}

/// The daemon of this user, started if none runs.
pub fn reach() -> Option<UnixStream> {
    let folder = folder()?;
    connect(&folder).or_else(|| start(&folder))
}

/// The path that this program was called by. A link stays a link, so that the daemon sees when it leads to a new version.
fn called_as() -> Option<PathBuf> {
    let word = PathBuf::from(std::env::args_os().next()?);
    let found = if word.as_os_str().as_bytes().contains(&b'/') {
        word
    } else {
        std::env::split_paths(&std::env::var_os("PATH")?).map(|folder| folder.join(&word)).find(|file| file.is_file())?
    };
    std::path::absolute(found).ok().filter(|file| file.is_file()).or_else(|| std::env::current_exe().ok())
}

/// Starts the daemon and returns once it listens. Only one client at a time does this; the others sleep on the lock.
fn start(folder: &Path) -> Option<UnixStream> {
    // In a closed room nothing can be written: a daemon born in there would be of no use to anyone.
    if std::env::var_os("AGENT_ROOM").is_some() {
        return None;
    }
    let _lock = sys::lock_file(&folder.join("start.lock"), true)?;
    if let Some(stream) = connect(folder) {
        return Some(stream);
    }
    let program = called_as()?;
    if !unit(&program, folder) && !session(&program, folder) {
        return None;
    }
    connect(folder)
}

/// A unit of its own, where systemd runs for the user: it outlives the app that asked first.
fn unit(program: &Path, folder: &Path) -> bool {
    let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") else { return false };
    if !Path::new(&runtime).join("systemd/private").exists() {
        return false;
    }
    let mut name = 0xcbf29ce484222325u64;
    for &byte in folder.as_os_str().as_bytes() {
        name = (name ^ byte as u64).wrapping_mul(0x100000001b3);
    }
    // A name for each start: what a daemon leaves running (checks, windows for the user) keeps its unit, and the next
    // one must still get one of its own.
    let started = std::time::SystemTime::UNIX_EPOCH.elapsed().map_or(0, |time| time.as_nanos());
    // What an app's agents may take together holds for this too, where the app gave them a slice with limits.
    let groups = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    let slice = groups.trim().split('/').find(|name| name.ends_with("-agents.slice")).map(|name| format!("--slice={name}"));
    Command::new("systemd-run")
        // Whatever it does, it never takes the computer's memory. Ended for that, the next lookup starts it anew,
        // and a command in it that is ended does not end the rest.
        .args(["--property=MemoryMax=2G", "--property=MemorySwapMax=0", "--property=OOMPolicy=continue"])
        .args(slice)
        .args(["--user", "--quiet", "--collect", "--property=Type=notify", "--property=KillMode=process", &format!("--unit=agent-harness-{name:016x}-{started:x}"), "--"])
        .arg(program)
        .arg("__daemon")
        .arg(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Without systemd: a process of its own session. It says through a pipe that it listens.
fn session(program: &Path, folder: &Path) -> bool {
    let mut ends = [0; 2];
    if unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) } < 0 {
        return false;
    }
    let (mut read, write) = unsafe { (File::from_raw_fd(ends[0]), File::from_raw_fd(ends[1])) };
    let ready = write.as_raw_fd();
    let mut command = Command::new(program);
    command.arg("__daemon").arg(folder).arg("--ready").arg(ready.to_string()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    unsafe {
        command.pre_exec(move || {
            libc::setsid();
            sys::keep_over_exec(ready);
            Ok(())
        });
    }
    if command.spawn().is_err() {
        return false;
    }
    drop(write);
    let mut said = [0];
    matches!(read.read(&mut said), Ok(1))
}

/// A list of words, each after its length.
pub fn pack<'a>(into: &mut Vec<u8>, words: impl ExactSizeIterator<Item = &'a [u8]>) {
    into.extend_from_slice(&(words.len() as u32).to_le_bytes());
    for word in words {
        into.extend_from_slice(&(word.len() as u32).to_le_bytes());
        into.extend_from_slice(word);
    }
}

/// Sends words without any file.
pub fn tell(stream: &UnixStream, args: &[Vec<u8>]) -> io::Result<()> {
    sys::send(stream, &message(b"/", args, &[], &proof(stream)), &[])
}

/// What only a process that may open all that the daemon may can know: numbers that the kernel gave the daemon when it
/// started. From outside nobody can tell whether Landlock holds a process, but one that it holds any further than the
/// daemon cannot read this, nor can one in a sandbox of its own.
pub fn proof_of(pid: &str) -> Vec<u8> {
    fs::read(format!("/proc/{pid}/auxv")).unwrap_or_default()
}

fn proof(stream: &UnixStream) -> Vec<u8> {
    sys::peer(stream).map(|(pid, _)| proof_of(&pid.to_string())).unwrap_or_default()
}

fn message(at: &[u8], args: &[Vec<u8>], env: &[Vec<u8>], proof: &[u8]) -> Vec<u8> {
    let mut message = vec![0; 4];
    pack(&mut message, [at].into_iter());
    pack(&mut message, args.iter().map(Vec::as_slice));
    pack(&mut message, env.iter().map(Vec::as_slice));
    pack(&mut message, [proof].into_iter());
    let size = (message.len() - 4) as u32;
    message[..4].copy_from_slice(&size.to_le_bytes());
    message
}

/// What came of asking.
pub enum Said {
    Done(i32),
    Yourself,
    /// No answer: it ended, or could not be asked.
    Gone,
}

/// The exit code, or nothing when the work is still to be done.
pub fn through_daemon(args: &[Vec<u8>]) -> Option<i32> {
    match ask(&reach()?, args) {
        Said::Done(code) => Some(code),
        _ => None,
    }
}

/// Hands over words, folder, environment and open files. Nothing is printed before the answer is whole, so that doing
/// it again after a daemon that was killed says nothing twice.
pub fn ask(stream: &UnixStream, args: &[Vec<u8>]) -> Said {
    let open = |path| OpenOptions::new().read(true).custom_flags(libc::O_PATH | libc::O_DIRECTORY).open(path).ok();
    let (Some(here), Some(root), Ok(at)) = (open("."), open("/"), std::env::current_dir()) else { return Said::Yourself };
    // A lookup reads a few variables: the others are not worth copying and sending every time.
    let few = args.first().is_some_and(|cmd| lookup::is_lookup(cmd));
    let env: Vec<Vec<u8>> = std::env::vars_os()
        .filter(|(name, _)| !few || lookup::ENV.iter().any(|wanted| name == wanted))
        .map(|(name, value)| {
            let mut pair = name.into_vec();
            pair.push(b'=');
            pair.extend_from_slice(value.as_bytes());
            pair
        })
        .collect();
    let message = message(at.as_os_str().as_bytes(), args, &env, &proof(stream));
    if sys::send(stream, &message, &[0, 1, 2, here.as_raw_fd(), root.as_raw_fd()]).is_err() {
        return Said::Gone;
    }
    let mut answer = Vec::new();
    let mut part = [0; 4096];
    let mut parsed = 0;
    let mut said: Vec<(u8, Vec<u8>)> = Vec::new();
    loop {
        while let Some(head) = answer.get(parsed..parsed + 5) {
            let (tag, size) = (head[0], u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize);
            let Some(body) = answer.get(parsed + 5..parsed + 5 + size) else { break };
            match tag {
                YOURSELF => return Said::Yourself,
                DONE => {
                    for (stream, text) in said {
                        crate::io::print_to(stream, &text);
                    }
                    return body.try_into().map_or(Said::Gone, |code| Said::Done(i32::from_le_bytes(code)));
                }
                _ => said.push((tag, body.to_vec())),
            }
            parsed += 5 + size;
        }
        match (&*stream).read(&mut part) {
            Ok(0) | Err(_) => return Said::Gone,
            Ok(read) => answer.extend_from_slice(&part[..read]),
        }
    }
}
