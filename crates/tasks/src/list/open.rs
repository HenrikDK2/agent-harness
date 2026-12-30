//! `agent task open`: what the user asked the manager to open.

use serde_json::{json, Value};
use std::fs;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant, UNIX_EPOCH};

use super::copies::tail;
use super::repo::{event, me, quote, words_from, Repo};
use super::{signal_fd, stop, stopped, Args, Result};

/// Readable once this process has ended.
pub(crate) fn pidfd(pid: i32) -> Option<OwnedFd> {
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd as i32) })
}

/// Sleeps until all of these can be read, or the time is over. False when it is over. A signal ends it with an error.
pub(crate) fn wait_for(fds: &[i32], limit: Duration) -> Result<bool> {
    let end = Instant::now() + limit;
    let mut left: Vec<libc::pollfd> = fds.iter().chain([&signal_fd()]).map(|&fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }).collect();
    while left.len() > 1 {
        let rest = end.saturating_duration_since(Instant::now());
        if rest.is_zero() {
            return Ok(false);
        }
        unsafe { libc::poll(left.as_mut_ptr(), left.len() as libc::nfds_t, rest.as_millis() as libc::c_int + 1) };
        stopped()?;
        left.retain(|each| each.revents == 0);
    }
    Ok(true)
}

/// The exit code, as Python gives it, or nothing when it still runs after this time.
pub(crate) fn ended(child: &mut Child, limit: Duration) -> Result<Option<i32>> {
    if let Some(end) = pidfd(child.id() as i32) {
        if !wait_for(&[end.as_raw_fd()], limit)? {
            return Ok(None);
        }
    }
    let status = child.wait()?;
    Ok(Some(status.code().unwrap_or_else(|| -status.signal().unwrap_or(0))))
}

/// What a program printed and its exit code. Nothing when it cannot start or takes longer than ten seconds.
fn asked(repo: &Repo, program: &str, args: &[&str]) -> Result<Option<(i32, String)>> {
    let mut printed = temporary()?;
    let mut command = repo.caller.command(program);
    command.args(args).stdin(Stdio::null()).stdout(printed.try_clone()?).stderr(Stdio::null());
    let Ok(mut child) = command.spawn() else { return Ok(None) };
    let Some(code) = ended(&mut child, Duration::from_secs(10))? else {
        let _ = child.kill();
        let _ = child.wait();
        return Ok(None);
    };
    let mut text = Vec::new();
    std::io::Seek::rewind(&mut printed)?;
    std::io::Read::read_to_end(&mut printed, &mut text)?;
    Ok(Some((code, String::from_utf8_lossy(&text).into_owned())))
}

/// A file without a name, in memory.
pub(crate) fn temporary() -> Result<fs::File> {
    let fd = unsafe { libc::memfd_create(c"agent".as_ptr(), libc::MFD_CLOEXEC) };
    crate::sys::check(fd)?;
    Ok(unsafe { fs::File::from_raw_fd(fd) })
}

/// What the user asked the lead to open. It runs outside the walls as a program of theirs: in main, with the screen and systemd, and stays when all agents are gone.
pub fn open_for_user(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    let refused = "Not opened: only the lead itself opens things, for the user, in a command that the harness's hook saw.";
    // The broker says from outside who asks. A worker's copy and a subagent have their own marks, and a proof or check says "check".
    if repo.worker_slot().is_some() || !caller.var("AGENT_ID").is_empty() || caller.var("AGENT_DOOR") != "1" {
        return stop(refused);
    }
    let words = words_from(caller, args.text())?;
    if args.run.is_empty() {
        return stop("Open what? agent task open \"THEIR WORDS\" -- COMMAND...");
    }
    // What marks it as an agent's stays, so git still keeps it off main. The screen is the one of the user's session.
    let mut env: Vec<_> = caller.env.iter().filter(|(name, _)| !name.as_encoded_bytes().starts_with(b"AGENT_")).cloned().collect();
    let mut set = |name: &str, value: &str| {
        env.retain(|(known, _)| known != name);
        env.push((name.into(), value.into()));
    };
    if caller.var("T3CODE_THREAD_ID").is_empty() {
        set("CLAUDECODE", "1");
    }
    if let Some((_, session)) = asked(repo, "systemctl", &["--user", "show-environment"])? {
        for (name, value) in session.lines().filter_map(|line| line.split_once('=')) {
            if matches!(name, "DISPLAY" | "WAYLAND_DISPLAY") {
                set(name, value);
            }
        }
    }
    if !env.iter().any(|(name, value)| (name == "DISPLAY" || name == "WAYLAND_DISPLAY") && !value.is_empty()) {
        return stop("Not opened: this computer has no screen to show it on.");
    }
    repo.change(|book| {
        if book.get("manager").and_then(Value::as_str) != Some(&me(caller, book)) {
            return stop(refused);
        }
        let command = args.run.iter().map(|word| quote(word)).collect::<Vec<_>>().join(" ");
        event(book, "opened", json!({"words": words, "command": command}));
        Ok(())
    })?;
    const SCOPE: [&str; 5] = ["systemd-run", "--user", "--scope", "--quiet", "--collect"];
    let mut run: Vec<&str> = args.run.iter().map(String::as_str).collect();
    // Closing the app's thread ends all that systemd counts to it.
    if asked(repo, SCOPE[0], &[&SCOPE[1..], &["true"]].concat())?.is_some_and(|(code, _)| code == 0) {
        run.splice(0..0, SCOPE);
    }
    let logs = repo.home.join("logs");
    fs::create_dir_all(&logs)?;
    let log = logs.join(format!("open-{}.log", UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos()));
    let out = fs::File::create(&log)?;
    let mut command = caller.command(run[0]);
    command.args(&run[1..]).env_clear().envs(env.iter().map(|(name, value)| (name, value))).current_dir(repo.checkout().unwrap_or_else(|| repo.here.clone()));
    command.stdin(Stdio::null()).stdout(out.try_clone()?).stderr(out);
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            // Nothing else of this command goes along, or whoever waits for its output to end would wait for this program.
            libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 4u32); // CLOSE_RANGE_CLOEXEC
            Ok(())
        });
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(why) => {
            let text = why.to_string();
            let text = text.split(" (os error").next().unwrap_or_default();
            return stop(format!("Not opened: [Errno {}] {text}: '{}'", why.raw_os_error().unwrap_or(0), run[0]));
        }
    };
    let code = ended(&mut child, Duration::from_secs(3))?; // A program that cannot start says so at once.
    if let Some(code) = code.filter(|&code| code != 0) {
        let text = String::from_utf8_lossy(&fs::read(&log)?).into_owned();
        return stop(format!("It ended with exit {code}. The end of its output, all of it in {}:\n{}", log.display(), tail(&text, 12)));
    }
    let how = if code == Some(0) { "It ran and ended." } else { "Opened, and it stays until the user closes it." };
    caller.say(format!("{how} Its output: {}", log.display()));
    Ok(())
}
