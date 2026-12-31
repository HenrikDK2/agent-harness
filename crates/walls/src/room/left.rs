//! What a command leaves running, such as a server for the next look. It may live, but it does not pile up: of the same
//! command line each copy keeps the newest two, and all of a copy end with its task.
//!
//! The keeper says what is left as the shell ends; `run` writes it down where no room can write. A note per copy, and
//! one for all that ran elsewhere.

use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::path::{Path, PathBuf};
use super::processes::{kill_below, signal, stat};

/// How many of one command line stay: a server, and one that was just built anew.
const KEPT: usize = 2;

/// Its start time, so that a number that went to another process is left alone.
fn since(pid: i32) -> Option<String> {
    let said = stat(pid);
    said.first().filter(|state| *state != "Z")?;
    said.get(19).cloned()
}

fn words(pid: i32) -> Vec<u8> {
    fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default()
}

fn children(pid: i32) -> Vec<i32> {
    let each = fs::read_dir(format!("/proc/{pid}/task")).into_iter().flatten().flatten();
    each.flat_map(|thread| super::places::text(thread.path().join("children")).split_whitespace().filter_map(|word| word.parse().ok()).collect::<Vec<_>>()).collect()
}

/// The keeper's word as the shell has ended: "COPY PID SINCE" for each process that now hangs on it. COPY is the number
/// of the copy that the command ended in, or that the process is in or from, else "-".
pub(super) fn say(to: &mut impl Write, slots: &Path, ended: &Path) {
    let copy = |path: &Path| {
        let first = path.strip_prefix(slots).ok()?.components().next()?.as_os_str().to_str()?;
        (!first.is_empty() && first.bytes().all(|c| c.is_ascii_digit())).then(|| first.to_string())
    };
    let mut said = String::new();
    for pid in children(std::process::id() as i32) {
        let Some(since) = since(pid) else { continue };
        let program = words(pid).split(|&c| c == 0).next().map(|word| PathBuf::from(String::from_utf8_lossy(word).into_owned()));
        let folder = fs::read_link(format!("/proc/{pid}/cwd")).ok();
        let of = program.as_deref().and_then(copy).or_else(|| folder.as_deref().and_then(copy)).or_else(|| copy(ended));
        said.push_str(&format!("{} {pid} {since}\n", of.as_deref().unwrap_or("-")));
    }
    let _ = to.write_all(said.as_bytes());
}

fn note(logs: RawFd, copy: &str) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{logs}/left-{copy}"))
}

fn end(pid: i32) {
    kill_below(pid);
    signal(pid, libc::SIGKILL);
}

/// Adds what the keeper said to the notes, and ends the oldest of a command line that is there more than twice.
pub(super) fn keep(logs: RawFd, said: &str) {
    let mut copies: Vec<&str> = said.lines().filter_map(|line| line.split(' ').next()).collect();
    copies.sort_unstable();
    copies.dedup();
    for copy in copies {
        let Ok(mut file) = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(note(logs, copy)) else { continue };
        unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        let mut known = String::new();
        let _ = file.read_to_string(&mut known);
        let new = said.lines().filter_map(|line| line.strip_prefix(copy)?.strip_prefix(' '));
        let mut alive: Vec<(i32, u64)> = known.lines().chain(new).filter_map(|line| {
            let (pid, when) = line.split_once(' ')?;
            let pid = pid.parse().ok()?;
            (since(pid).as_deref() == Some(when)).then(|| Some((pid, when.parse().ok()?)))?
        }).collect();
        // The newest first.
        alive.sort_by_key(|&(pid, when)| std::cmp::Reverse((when, pid)));
        alive.dedup();
        let mut seen = std::collections::HashMap::new();
        let mut ended = Vec::new();
        alive.retain(|&(pid, _)| {
            let line = words(pid);
            let name = String::from_utf8_lossy(line.split(|&c| c == 0).next().unwrap_or_default()).into_owned();
            let count = seen.entry(line).or_insert(0);
            *count += 1;
            let stays = *count <= KEPT;
            if !stays {
                ended.push(name);
                end(pid);
            }
            stays
        });
        if let Some(name) = ended.first() {
            // Told, so that nobody looks for a server that is gone.
            eprintln!("agent: ended {} older `{name}` that commands had left running. The newest {KEPT} of one command line stay.", ended.len());
        }
        let text: String = alive.iter().map(|(pid, when)| format!("{pid} {when}\n")).collect();
        let _ = file.rewind().and_then(|()| file.set_len(0)).and_then(|()| file.write_all(text.as_bytes()));
    }
}

/// Ends all that commands left of this copy: its task is handed in or given back.
pub fn end_left(logs: &Path, copy: &str) {
    let file = logs.join(format!("left-{copy}"));
    for line in fs::read_to_string(&file).unwrap_or_default().lines() {
        let Some((pid, when)) = line.split_once(' ') else { continue };
        let Ok(pid) = pid.parse() else { continue };
        if since(pid).as_deref() == Some(when) {
            end(pid);
        }
    }
    let _ = fs::remove_file(&file);
}
