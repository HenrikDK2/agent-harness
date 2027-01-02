//! The closed rooms in which the commands of agents run, each known by a note of its process and of whose it is.

use std::fs;
use std::os::fd::AsRawFd;

use crate::checks::{pidfd, poll};
use crate::repo::Repo;
use crate::Result;

/// When this process began, as the kernel counts it and as the room notes it.
fn born(pid: i32) -> Option<String> {
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    text.rsplit_once(')')?.1.split_whitespace().nth(19).map(str::to_string)
}

/// End each command that runs in a room of this project, but those of these, and wait until it is gone.
pub(super) fn stop(repo: &Repo, spare: &[String]) -> Result<()> {
    let (asking, mut ending) = (repo.caller.var("AGENT_ROOM_PID"), Vec::new());
    for note in fs::read_dir(repo.home.join("logs")).into_iter().flatten().flatten() {
        let Some(pid) = note.file_name().to_str().and_then(|name| name.strip_prefix("room-")?.parse::<i32>().ok()) else { continue };
        let Ok(text) = fs::read_to_string(note.path()) else { continue };
        let (when, who) = text.trim().split_once(' ').unwrap_or((text.trim(), ""));
        // Taken first, so that the number cannot go to another process in between.
        let Some(end) = pidfd(pid) else { continue };
        if born(pid).as_deref() != Some(when) {
            let _ = fs::remove_file(note.path());
        } else if pid.to_string() != asking && !spare.iter().any(|each| each == who) {
            unsafe { libc::kill(pid, libc::SIGTERM) };
            ending.push(end);
        }
    }
    for end in ending {
        poll(&[end.as_raw_fd()], 15_000);
    }
    Ok(())
}
