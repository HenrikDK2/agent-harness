//! Who asks, told from outside and never by what the caller says.

use std::ffi::OsString;
use std::fs::{self, File};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use super::places::{path_of, text, words_of};
use super::processes::stat;
use super::walls::NOTES;
use super::watch::Watched;

const NS_GET_PARENT: libc::c_ulong = 0xb702;

fn namespace(pid: &str) -> Option<u64> {
    fs::metadata(format!("/proc/{pid}/ns/user")).ok().map(|found| found.ino())
}

/// The process that made a room with walls, seen from outside: it is behind them, and its user namespace is a direct child
/// of this one's. Nothing inside a room can make such a namespace, as all there is two levels down. An app's own sandbox
/// is such a child too, with no walls: what starts there is not let in, or this process would run it outside the app's.
pub fn made_a_room(pid: i32) -> bool {
    let Ok(space) = File::open(format!("/proc/{pid}/ns/user")) else { return false };
    let parent = unsafe { libc::ioctl(space.as_raw_fd(), NS_GET_PARENT as _) };
    if parent < 0 {
        return false;
    }
    let parent = unsafe { File::from_raw_fd(parent) };
    let held = |of: &str| {
        let said = text(format!("/proc/{of}/status"));
        said.lines().filter(|line| line.starts_with("NoNewPrivs:") || line.starts_with("Seccomp")).map(str::to_string).collect::<Vec<_>>()
    };
    let words = words_of(format!("/proc/{pid}/cmdline"));
    parent.metadata().ok().map(|found| found.ino()) == namespace("self")
        && held(&pid.to_string()) == held("self")
        && words.get(1).is_some_and(|word| word == b"room")
        && words.get(2).is_some_and(|word| word == b"run")
        && walled(pid)
}

/// The room that this process is in: its outermost ancestor that registered, or that visibly made one. Never by what
/// the process says itself.
pub fn room_of(peer: i32, registered: &[i32]) -> Option<i32> {
    let (mut pid, mut found) = (peer, None);
    while pid > 1 {
        if pid != peer && (registered.contains(&pid) || made_a_room(pid)) {
            found = Some(pid);
        }
        pid = stat(pid).get(1).and_then(|parent| parent.parse().ok()).unwrap_or(0);
    }
    found
}

/// Whether a room's walls stand between this process and the daemon: they shut the folder of notes, so its mounts list
/// one more of those than the daemon's own do. An app's own sandbox, or a container, has none, and what is left of a
/// room keeps them: nothing in there can take a mount off.
pub fn walled(peer: i32) -> bool {
    notes_shut(&peer.to_string()) > notes_shut("self")
}

fn notes_shut(pid: &str) -> usize {
    let end = format!("/{NOTES}");
    // The fifth word of a line is where it is mounted.
    text(format!("/proc/{pid}/mountinfo")).lines().filter(|line| line.split(' ').nth(4).is_some_and(|point| point.ends_with(&end))).count()
}

/// Whether this process started this one. Nothing left over from a room of an app gets below the daemon.
pub fn below_this(mut pid: i32) -> bool {
    let own = std::process::id() as i32;
    while pid > 1 && pid != own {
        pid = stat(pid).get(1).and_then(|parent| parent.parse().ok()).unwrap_or(0);
    }
    pid == own
}

/// What the daemon keeps of a room that asks to be watched, read from the process itself.
pub fn registered(pid: i32, args: &[Vec<u8>]) -> Option<Watched> {
    let [_, _, gitdir, slots] = args else { return None };
    Some(Watched::new(pid, &path_of(gitdir), path_of(slots)))
}

/// The environment of an `agent task` from a room: that of the process that made the room, with its agent. Nobody
/// becomes another by setting a variable.
pub(super) fn outside_env(room: i32) -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = words_of(format!("/proc/{room}/environ"))
        .into_iter()
        .filter_map(|pair| {
            let at = pair.iter().skip(1).position(|&c| c == b'=')? + 1;
            Some((OsString::from_vec(pair[..at].to_vec()), OsString::from_vec(pair[at + 1..].to_vec())))
        })
        .filter(|(name, _)| !name.as_bytes().starts_with(b"AGENT_ID") && !name.as_bytes().starts_with(b"AGENT_ROOM"))
        .collect();
    env.push(("AGENT_DOOR".into(), "1".into()));
    env.push(("AGENT_ROOM_PID".into(), room.to_string().into()));
    if let Some(agent) = words_of(format!("/proc/{room}/cmdline")).get(4).filter(|agent| !agent.is_empty()) {
        env.push(("AGENT_ID".into(), OsString::from_vec(agent.clone())));
    }
    env
}
