//! Proofs that go on without the worker. An app ends what an agent left running as soon as the agent stops,
//! and many stop too early.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use super::repo::{self, Fields, Repo};
use super::{builder, checks, signal_fd, stop, stopped, Args, Caller, Error, Result};

/// What the run said, its exit code, its process and the one that waits for it.
fn files(repo: &Repo, key: i64) -> [PathBuf; 4] {
    ["said", "code", "run", "waiter"].map(|end| repo.home.join("logs").join(format!("proof-{key}.{end}")))
}

/// Whether the process named in this file is still the same one, and if so its number.
fn here(file: &Path) -> Option<i32> {
    let text = fs::read_to_string(file).ok()?;
    let (pid, when) = text.split_once(' ')?;
    let pid = pid.parse().ok()?;
    (!when.is_empty() && repo::started(pid) == when).then_some(pid)
}

/// Whether a run goes on, or ended with nobody there to read it.
pub fn pending(repo: &Repo, key: i64) -> bool {
    let [_, code, run, _] = files(repo, key);
    code.exists() || here(&run).is_some()
}

/// True when the proof is done here. A failed one ends with `Error::Exit`.
/// Starts the proof apart from this process, or joins the one that runs, and shows what it said.
pub fn attend(repo: &Repo, args: &Args) -> Result<bool> {
    let caller = repo.caller;
    let book = repo.read()?;
    let task = repo::find(&book, &args.id)?;
    let me = repo::me(caller, &book);
    let worker = task.list("tries").last().map_or("", |each| each.str("who"));
    if task.str("state") != "running" || !me.is_empty() && !worker.is_empty() && worker != me {
        return Ok(false);
    }
    let key = task.id();
    let command = args.command.as_deref().filter(|command| !command.is_empty());
    let wanted = command.unwrap_or(task.str("proof"));
    let [said, code, run, waiter] = files(repo, key);
    let asked = format!("[{}, {}, {}]", serde_json::to_string(&args.id)?, serde_json::to_string(wanted)?, task.list("tries").len());
    let asked_in = said.with_extension("asked");
    fs::create_dir_all(repo.home.join("logs"))?;
    let same = said.exists() && fs::read_to_string(&asked_in).is_ok_and(|held| held == asked);
    let running = here(&run).is_some();
    if running && !same {
        return stop(format!("Another proof of task {key} still runs. Run that one again to see its result, and then this one."));
    }
    if same && (running || code.exists()) {
        caller.say(if code.exists() {
            "From the run you started before. Changed something since? Then run it once more."
        } else {
            "Joined the run you started before."
        });
    } else {
        let _ = fs::remove_file(&code);
        fs::write(&asked_in, &asked)?;
        let mut words: Vec<OsString> = vec!["proof".into(), args.id.clone().into()];
        words.extend(command.map(OsString::from));
        words.push("--here".into());
        let out = File::create(&said)?;
        let child = builder::apart(repo, false, Some(&code), &words, &caller.folder, out)?;
        fs::write(&run, format!("{child} {}", repo::started(child)))?;
    }
    let own = std::process::id() as i32;
    fs::write(&waiter, format!("{own} {}", repo::started(own)))?;
    while !code.exists() {
        // Held before the look, so that the number cannot go to another process in between.
        let held = here(&run).and_then(|pid| checks::pidfd(pid).filter(|_| here(&run) == Some(pid)));
        let Some(held) = held else { break };
        checks::poll(&[held.as_raw_fd(), signal_fd()], -1);
        stopped()?;
    }
    let result = fs::read_to_string(&code).ok().and_then(|text| text.trim().parse().ok()).unwrap_or(1);
    let _ = (&caller.output).write_all(&fs::read(&said).unwrap_or_default());
    for file in [code, run, waiter] {
        let _ = fs::remove_file(file);
    }
    if result != 0 {
        return Err(Error::Exit(result));
    }
    Ok(true)
}

/// Stop a proof that nobody waits for any more.
pub fn leave(repo: &Repo, key: i64) -> Result<()> {
    let [_, _, run, waiter] = files(repo, key);
    if here(&run).is_some() && here(&waiter).is_none() {
        checks::stop_running(repo, key);
    }
    Ok(())
}

/// `agent __alone [--code FILE] WORDS...`: `agent task WORDS` in this very process, never through the daemon, which
/// it outlives. With FILE, the exit code is written there.
pub fn alone(args: &[Vec<u8>]) -> i32 {
    let (file, words) = match args {
        [flag, file, words @ ..] if flag == b"--code" => (Some(PathBuf::from(OsString::from_vec(file.clone()))), words),
        _ => (None, args),
    };
    let code = match Caller::own() {
        Ok(caller) => super::main(&caller, words),
        Err(why) => {
            eprintln!("agent task: {why}");
            1
        }
    };
    if let Some(file) = file {
        let fresh = file.with_extension("code.new");
        if let Err(why) = fs::write(&fresh, format!("{code}\n")).and_then(|()| fs::rename(&fresh, &file)) {
            eprintln!("agent task: {why}");
        }
    }
    code
}
