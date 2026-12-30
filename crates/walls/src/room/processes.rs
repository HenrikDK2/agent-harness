//! The processes below a room, and ending them.

use std::collections::HashSet;
use std::fs::{self};
use super::places::text;

pub(super) fn below(pid: i32, found: &mut Vec<i32>) {
    for thread in fs::read_dir(format!("/proc/{pid}/task")).into_iter().flatten().flatten() {
        for child in text(thread.path().join("children")).split_whitespace().filter_map(|each| each.parse().ok()) {
            found.push(child);
            below(child, found);
        }
    }
}

pub fn all_below(pid: i32) -> Vec<i32> {
    let mut found = Vec::new();
    below(pid, &mut found);
    found
}

pub(super) fn signal(pid: i32, number: libc::c_int) {
    unsafe { libc::kill(pid, number) };
}

pub(super) fn kill_below(pid: i32) {
    let mut stopped = HashSet::new();
    loop {
        // Stopped first, so that none starts another meanwhile.
        let found: Vec<i32> = all_below(pid).into_iter().filter(|each| !stopped.contains(each)).collect();
        if found.is_empty() {
            break;
        }
        found.iter().for_each(|&each| signal(each, libc::SIGSTOP));
        stopped.extend(found);
    }
    stopped.iter().for_each(|&each| signal(each, libc::SIGKILL));
}

/// What `/proc/PID/stat` says after the name, from the state on.
pub(super) fn stat(pid: i32) -> Vec<String> {
    let said = text(format!("/proc/{pid}/stat"));
    said.rsplit_once(')').map(|(_, rest)| rest.split_whitespace().map(str::to_string).collect()).unwrap_or_default()
}
