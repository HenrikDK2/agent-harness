//! Where a command that the harness starts runs: under the limits of who asked.

use std::fs;
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::process::Stdio;

use crate::{checks, Caller};

/// The path that leads to this program also after an update: a link stays a link.
pub fn program(caller: &Caller) -> PathBuf {
    let called = std::env::args_os().next().map(PathBuf::from);
    called.filter(|path| path.is_absolute() && path.is_file()).unwrap_or_else(|| caller.program.clone())
}

/// The control group of a process, as systemd names it.
pub fn cgroup(pid: i32) -> String {
    let all = fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap_or_default();
    all.trim().rsplit_once(':').map_or("", |(_, group)| group).to_string()
}

/// The words to put before a command so that it lives on when the caller's app closes: closing a thread ends all that
/// systemd counts to it, and a new session does not change that. So it gets a scope of its own, under the same limits.
/// The one builder goes first: finished work waits for it, while ten workers each build something too.
pub fn of_its_own(caller: &Caller, first: bool) -> Vec<String> {
    let group = cgroup(caller.pid);
    let groups: Vec<&str> = group.split('/').collect();
    let mut scope: Vec<String> = ["systemd-run", "--user", "--scope", "--quiet", "--collect"].map(String::from).to_vec();
    let user = format!("user@{}.service", crate::sys::uid());
    match groups.iter().rev().find(|name| name.ends_with(".slice")) {
        Some(inside) if groups.contains(&user.as_str()) => scope.push(format!("--slice={inside}")),
        // Under no limits that could be kept. Still it may not die with the daemon's unit.
        _ if cgroup(std::process::id() as i32).contains("/agent-harness-") => {}
        _ => return Vec::new(),
    }
    if first {
        scope.extend(["-p", "CPUWeight=500"].map(String::from));
    }
    let mut probe = caller.command(&scope[0]);
    probe.args(&scope[1..]).arg("true").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let Ok(mut child) = probe.spawn() else { return Vec::new() };
    if let Some(ended) = checks::pidfd(child.id() as i32) {
        if !checks::poll(&[ended.as_raw_fd()], 10_000)[0] {
            let _ = child.kill();
        }
    }
    match child.wait() {
        Ok(status) if status.success() => scope,
        _ => Vec::new(),
    }
}
