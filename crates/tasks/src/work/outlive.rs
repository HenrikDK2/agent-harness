//! Proofs that go on without the worker. An app ends what an agent left running as soon as the agent stops,
//! and many stop too early.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use super::repo::{self, Fields, Repo};
use super::{builder, checks, signal_fd, stop, stopped, Args, Caller, Error, Result};

/// What the run said, its exit code, that code once it was read, and its process.
fn files(repo: &Repo, key: i64) -> [PathBuf; 4] {
    ["said", "code", "read", "run"].map(|end| repo.home.join("logs").join(format!("proof-{key}.{end}")))
}

/// Held by all who wait for a run, each beside the others, until they have read it. So a new run cannot take the files
/// from under them, and the kernel lets go for one who is gone.
fn readers(key: i64) -> String {
    format!("proof-{key}-readers")
}

/// The process that runs this command, to see when it is gone: an app can cut a command off and leave this one behind.
fn caller_of_this() -> Option<OwnedFd> {
    let parent = unsafe { libc::getppid() };
    checks::pidfd(parent).filter(|_| unsafe { libc::getppid() } == parent)
}

/// Ends when the run does, or with a signal to this process, or once nobody is there to be told. Then this one ends
/// too, so that it does not count as waiting. The run goes on.
fn wait_for(run: &Path, caller: Option<&OwnedFd>) -> Result<()> {
    let asker = agent_walls::room::ASKER.load(Ordering::Relaxed);
    // Held before the look, so that the number cannot go to another process in between.
    while let Some(held) = here(run).and_then(|pid| checks::pidfd(pid).filter(|_| here(run) == Some(pid))) {
        let ready = checks::poll(&[held.as_raw_fd(), signal_fd(), asker, caller.map_or(-1, AsRawFd::as_raw_fd)], -1);
        stopped()?;
        if ready[2] || ready[3] {
            return Err(Error::Exit(1));
        }
    }
    Ok(())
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
    let [_, code, _, run] = files(repo, key);
    code.exists() || here(&run).is_some()
}

/// True when the proof is done here. A failed one ends with `Error::Exit`.
/// Starts the proof apart from this process, or joins the one that runs, and shows what it said.
pub fn attend(repo: &Repo, args: &Args) -> Result<bool> {
    let caller = repo.caller;
    let command = args.command.as_deref().filter(|command| !command.is_empty());
    let mut wanted: Option<String> = None;
    let mut told = false;
    let above = caller_of_this();
    let (key, [said, code, read, run], reading) = loop {
        let book = repo.read()?;
        let task = repo::find(&book, &args.id)?;
        let me = repo::me(caller, &book);
        let worker = task.list("tries").last().map_or("", |each| each.str("who"));
        if task.str("state") != "running" || !me.is_empty() && !worker.is_empty() && worker != me {
            if told {
                return stop(format!("Task {} is not yours to prove any more. Report that and stop.", task.id()));
            }
            return Ok(false);
        }
        let key = task.id();
        let wanted = wanted.get_or_insert_with(|| command.unwrap_or(task.str("proof")).to_string());
        let tries = task.list("tries").len();
        let [said, code, read, run] = files(repo, key);
        let asked_in = said.with_extension("asked");
        fs::create_dir_all(repo.home.join("logs"))?;
        // One at a time decides whether to join or to start.
        let gate = repo.lock(&format!("proof-{key}"), "", None)?;
        let (held, held_tries, held_slot): (String, usize, i64) = fs::read(&asked_in).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
        let slot = task.int("slot");
        let same = said.exists() && held == *wanted && held_slot == slot;
        let running = here(&run).is_some();
        // Of an earlier worker or an earlier copy, and nobody waits for it: it holds up nothing.
        if running && !same && (held_tries != tries || held_slot != slot) && repo.is_free(&readers(key)) {
            end(repo, key);
            continue;
        }
        // A run that goes on is joined also by a later worker. What an earlier one ended with may be about other files.
        let ended = same && code.exists() && held_tries == tries;
        if running && !same {
            drop(gate);
            if !told {
                caller.say(format!("Another proof of task {key} runs now ({}). This one waits for it, and then runs.", repo::short(&held, 120)));
                told = true;
            }
            wait_for(&run, above.as_ref())?;
            continue;
        }
        let joins = running || ended;
        if !joins && !repo.is_free(&readers(key)) {
            drop(gate);
            drop(repo.lock(&readers(key), "", None)?); // Until those of the last run have read it.
            continue;
        }
        let reading = File::create(repo.home.join(format!("{}.lock", readers(key))))?;
        if unsafe { libc::flock(reading.as_raw_fd(), libc::LOCK_SH) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        if joins {
            caller.say(if running {
                "Joined the run you started before."
            } else {
                "From the run you started before. Changed something since? Then run it once more."
            });
        } else {
            for old in [&code, &read, &said] {
                let _ = fs::remove_file(old);
            }
            fs::write(&asked_in, serde_json::to_string(&(&*wanted, tries, slot))?)?;
            let mut words: Vec<OsString> = vec!["proof".into(), args.id.clone().into()];
            words.extend(command.map(OsString::from));
            words.push("--here".into());
            let out = File::create(&said)?;
            let child = builder::apart(repo, false, Some(&code), &words, &caller.folder, out)?;
            fs::write(&run, format!("{child} {}", repo::started(child)))?;
        }
        break (key, [said, code, read, run], reading);
    };
    // Held open, so that it stays this run's words whatever comes after.
    let mut said = File::open(said)?;
    while !code.exists() && !read.exists() && here(&run).is_some() {
        wait_for(&run, above.as_ref())?;
    }
    let gate = repo.lock(&format!("proof-{key}"), "", None)?;
    let result = fs::read_to_string(&code).or_else(|_| fs::read_to_string(&read)).ok().and_then(|text| text.trim().parse().ok()).unwrap_or(1);
    let mut words = Vec::new();
    said.read_to_end(&mut words)?;
    let _ = (&caller.output).write_all(&words);
    let _ = fs::rename(&code, &read);
    drop((reading, gate));
    if result != 0 {
        return Err(Error::Exit(result));
    }
    Ok(true)
}

/// Stop a proof that nobody waits for any more.
pub fn leave(repo: &Repo, key: i64) -> Result<()> {
    if repo.is_free(&readers(key)) {
        end(repo, key);
    }
    Ok(())
}

/// Stop the proof of a task that is given back, and forget what it said.
pub fn end(repo: &Repo, key: i64) {
    let [_, code, read, run] = files(repo, key);
    if here(&run).is_some() {
        checks::stop_running(repo, key);
        // One that still waits for its turn has no check to be stopped.
        if let Some(pid) = here(&run) {
            unsafe { libc::kill(pid, libc::SIGTERM) };
        }
    }
    let _ = fs::remove_file(code);
    let _ = fs::remove_file(read);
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
