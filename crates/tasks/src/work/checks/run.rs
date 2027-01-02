//! Running a command with a limit, and ending what it left.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fmt::Display;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::Stdio;
use std::time::Instant;
use crate::repo::{self, Repo};
use crate::{group, signal_fd, stopped, Caller, Result};

/// What a shell says of a program that is not there or may not run.
pub(crate) const CANNOT_RUN: [i32; 2] = [126, 127];
/// So many bytes of words one command takes at most.
pub(crate) const WORDS: usize = 90_000;
pub const TIMED_OUT: i32 = 124;
/// Seconds. A run that takes this long is not for trying things out.
pub fn long() -> f64 {
    // Only the build that the tests run has this: they cannot wait that long. It only shortens.
    #[cfg(feature = "for-tests")]
    if let Some(short) = std::env::var("AGENT_TEST_LONG").ok().and_then(|said| said.parse::<f64>().ok()) {
        return short.min(120.0);
    }
    120.0
}

// ---------------------------------------------------------------- processes

pub fn pidfd(pid: i32) -> Option<OwnedFd> {
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd as RawFd) })
}

/// Sleeps until one of these is readable, at most `ms` (-1: as long as it takes). Which are, or none after a signal.
pub fn poll(fds: &[RawFd], ms: i32) -> Vec<bool> {
    let mut waits: Vec<libc::pollfd> = fds.iter().map(|&fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }).collect();
    let count = unsafe { libc::poll(waits.as_mut_ptr(), waits.len() as _, ms) };
    waits.iter().map(|wait| count > 0 && wait.revents != 0).collect()
}

/// (pid, parent, group, name) of every process.
fn processes() -> Vec<(i32, i32, i32, String)> {
    let Ok(all) = fs::read_dir("/proc") else { return Vec::new() };
    all.filter_map(|entry| {
        let pid: i32 = entry.ok()?.file_name().to_str()?.parse().ok()?;
        let stat = fs::read(format!("/proc/{pid}/stat")).ok()?;
        let stat = String::from_utf8_lossy(&stat);
        let (head, rest) = stat.rsplit_once(')')?;
        let mut fields = rest.split_ascii_whitespace().skip(1);
        Some((pid, fields.next()?.parse().ok()?, fields.next()?.parse().ok()?, head.split_once('(')?.1.to_string()))
    })
    .collect()
}

/// Whether it stands in line for a lock, such as one build at a time. That is not the check being slow.
fn waits_for_lock(group: i32) -> bool {
    let all = processes();
    // With a child, it has the lock and runs the command.
    let parents: HashSet<i32> = all.iter().map(|each| each.1).collect();
    all.iter().any(|(pid, _, of, name)| *of == group && name == "flock" && !parents.contains(pid))
}

fn kill_group(group: i32) {
    unsafe { libc::killpg(group, libc::SIGKILL) };
}

/// Ends what left the group of a command, such as a server that made a session of its own: it came back to this process,
/// which is its "subreaper". `before` are the children that were here already.
fn kill_adopted(before: &HashSet<i32>) {
    let own = std::process::id() as i32;
    let mut held = HashSet::new();
    loop {
        let all = processes();
        let mut found: Vec<i32> = all.iter().filter(|each| each.1 == own && !before.contains(&each.0)).map(|each| each.0).collect();
        let mut at = 0;
        while at < found.len() {
            let parent = found[at];
            found.extend(all.iter().filter(|each| each.1 == parent).map(|each| each.0));
            at += 1;
        }
        let fresh: Vec<i32> = found.iter().copied().filter(|pid| !held.contains(pid)).collect();
        if fresh.is_empty() {
            break;
        }
        for &pid in &fresh {
            // Stopped first, so that none starts another meanwhile.
            unsafe { libc::kill(pid, libc::SIGSTOP) };
        }
        held.extend(fresh);
    }
    for &pid in &held {
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
    for pid in held {
        unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) };
    }
}

/// `{minutes:g}`
fn general(number: f64) -> String {
    let digits = if number == 0.0 { 0 } else { (5 - number.abs().log10().floor() as i32).max(0) as usize };
    let text = format!("{number:.digits$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').into()
    } else {
        text
    }
}

/// Collects the dead among the children, but not `but`. What lost its parent comes to this process, its "subreaper".
fn reap(but: i32) {
    for thread in fs::read_dir("/proc/self/task").into_iter().flatten().flatten() {
        let children = fs::read_to_string(thread.path().join("children")).unwrap_or_default();
        for pid in children.split_ascii_whitespace().filter_map(|word| word.parse::<i32>().ok()).filter(|&pid| pid != but) {
            unsafe { libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) };
        }
    }
}

/// Exit code, output and seconds. It runs as `program room only GITDIR COMMAND`.
/// A command that hangs is stopped with everything it started.
/// `watch` looks at what runs below the command each second, and what it returns stops it too.
pub fn run(caller: &Caller, command: &str, cwd: &Path, minutes: f64, log: &Path, key: impl Display, mut watch: Option<&mut dyn FnMut(i32) -> Option<String>>) -> Result<(i32, String, f64)> {
    let logs = log.parent().unwrap_or(Path::new("."));
    let gitdir = logs.parent().and_then(Path::parent).unwrap_or(Path::new("."));
    fs::create_dir_all(logs)?;
    let began = Instant::now(); // This clock stands still while the computer sleeps.
    let own = std::process::id() as i32;
    let note = logs.join(format!("running-{key}-{own}"));
    for entry in fs::read_dir(logs)?.flatten() {
        if entry.file_name().as_bytes().starts_with(b"running-") {
            stop_orphan(&entry.path());
        }
    }
    let mut out = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(log)?;
    // Where this process is under other limits than the one who asked (the daemon's), the command goes under theirs.
    let mut words: Vec<OsString> = Vec::new();
    if group::cgroup(own) != group::cgroup(caller.pid) {
        words.extend(group::of_its_own(caller, false).into_iter().map(OsString::from));
    }
    words.extend([group::program(caller).into_os_string(), "room".into(), "only".into(), gitdir.into(), command.into()]);
    unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1) };
    reap(0);
    let before: HashSet<i32> = processes().into_iter().filter(|each| each.1 == own).map(|each| each.0).collect();
    let mut start = caller.command(&words[0]);
    start.args(&words[1..]).current_dir(cwd).stdin(Stdio::null()).stdout(out.try_clone()?).stderr(out.try_clone()?);
    // What a check writes to /tmp goes after it, also when that is after the task.
    if let Some(slots) = cwd.parent().filter(|slots| slots.parent().is_some_and(|above| above.ends_with("agent-harness"))) {
        let folder = agent_base::tmp::of(slots, &format!("c{own}"));
        if agent_base::tmp::make(&folder) {
            start.env("TMPDIR", folder);
        }
    }
    unsafe {
        start.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = start.spawn()?;
    let pid = child.id() as i32;
    let mut waited = 0.0;
    // Nothing: it ended. Otherwise the code and the last line of what was stopped.
    let mut wait = || -> Result<Option<(i32, String)>> {
        fs::write(&note, format!("{pid} {}\n{own} {}", repo::started(pid), repo::started(own)))?;
        let ended = pidfd(pid).ok_or_else(io::Error::last_os_error)?;
        let mut looked = began;
        loop {
            reap(pid);
            let step = (minutes * 60.0 + waited - began.elapsed().as_secs_f64()).clamp(0.0, if watch.is_some() { 1.0 } else { 5.0 });
            let ready = poll(&[ended.as_raw_fd(), signal_fd()], (step * 1000.0).ceil() as i32);
            stopped()?;
            if ready[0] {
                return Ok(None);
            }
            if let Some(why) = watch.as_mut().and_then(|watch| watch(pid)) {
                return Ok(Some((1, format!("stopped: {why}"))));
            }
            if looked.elapsed().as_secs_f64() + 0.001 < 60.0 && began.elapsed().as_secs_f64() + 0.001 < minutes * 60.0 + waited {
                continue;
            }
            let gap = looked.elapsed().as_secs_f64();
            looked = Instant::now();
            // A sign of life, so a long check does not look like a silent worker.
            touch(&note, true);
            if waited < 5.0 * minutes * 60.0 && waits_for_lock(pid) {
                waited += gap;
            } else if began.elapsed().as_secs_f64() - waited >= minutes * 60.0 {
                return Ok(Some((TIMED_OUT, format!("stopped after {} minutes", general(minutes)))));
            }
        }
    };
    let watched = wait();
    let late = !matches!(watched, Ok(None));
    if late {
        kill_group(pid);
    }
    let status = child.wait();
    kill_group(pid); // What it left running would answer the next run, such as an old server.
    if late {
        kill_adopted(&before); // Also what made a group of its own.
    }
    let _ = fs::remove_file(&note);
    agent_walls::room::forget(pid);
    let status = status?.into_raw();
    let code = match watched? {
        Some((code, line)) => {
            out.seek(SeekFrom::End(0))?;
            out.write_all(format!("\nerror: {line}\n").as_bytes())?;
            code
        }
        None if libc::WIFSIGNALED(status) => -libc::WTERMSIG(status),
        None => libc::WEXITSTATUS(status),
    };
    out.seek(SeekFrom::Start(0))?;
    let mut said = Vec::new();
    out.read_to_end(&mut said)?;
    Ok((code, String::from_utf8_lossy(&said).into_owned(), began.elapsed().as_secs_f64() - waited))
}

/// Sets the times of a file to now.
pub(super) fn touch(file: &Path, follow: bool) {
    let name = crate::sys::path(file);
    unsafe { libc::utimensat(libc::AT_FDCWD, name.as_ptr(), std::ptr::null(), if follow { 0 } else { libc::AT_SYMLINK_NOFOLLOW }) };
}

/// "PID WHEN" of a note, split.
fn process(line: &str) -> Option<(i32, &str)> {
    let (pid, when) = line.split_once(' ')?;
    Some((pid.parse().ok()?, when))
}

/// Stop what an `agent task` that was itself killed left running. Only if it is surely the same process.
pub fn stop_orphan(note: &Path) {
    let Ok(text) = fs::read_to_string(note) else { return };
    let [command, owner] = text.lines().collect::<Vec<_>>()[..] else { return };
    let (Some((pid, when)), Some((owner, since))) = (process(command), process(owner)) else { return };
    if repo::started(owner) == since {
        return;
    }
    if !when.is_empty() && repo::started(pid) == when {
        kill_group(pid);
    }
    let _ = fs::remove_file(note);
}

/// Stop the check or proof of a dropped task. `agent task` itself cleans up behind it.
pub fn stop_running(repo: &Repo, key: i64) {
    let Ok(logs) = fs::read_dir(repo.home.join("logs")) else { return };
    let start = format!("running-{key}-");
    for entry in logs.flatten().filter(|entry| entry.file_name().as_bytes().starts_with(start.as_bytes())) {
        let Ok(text) = fs::read_to_string(entry.path()) else { continue };
        let Some((owner, since)) = text.lines().nth(1).and_then(process) else { continue };
        // Held before the look, so that the number cannot go to another process in between.
        let held = pidfd(owner);
        if let Some(held) = held.filter(|_| repo::started(owner) == since) {
            unsafe { libc::kill(owner, libc::SIGTERM) };
            poll(&[held.as_raw_fd()], 10_000);
        }
    }
}
