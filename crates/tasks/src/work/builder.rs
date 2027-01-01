//! The build queue: workers hand in their work and stop. One builder in the background checks all that waits in one go.

use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::checks::{self, TIMED_OUT};
use super::repo::{self, Fields, Repo, CONFIG, DAY};
use super::start::after_verdict;
use super::{copies, landing, results, signal_fd, stop, stopped, workflows, Args, Caller, Error, Result};

/// The tasks in the queue, those that came first in front. None while the user wants all to stand still.
fn waiting(repo: &Repo) -> Result<Vec<Value>> {
    let book = repo.read()?;
    // On a machine that works on one task for another list, nothing lands.
    if book.is("paused") || crate::wrap::away::here(&book).is_some() {
        return Ok(Vec::new());
    }
    let outlines = crate::outline::Outlines::of(&book);
    let mut tasks: Vec<Value> = book.list("tasks").iter().filter(|task| task.str("state") == "building" || task.str("state") == "queued" && !outlines.held(task) && !task.is("measure_due")).cloned().collect();
    tasks.sort_by(|one, other| one.num("queued").total_cmp(&other.num("queued")));
    Ok(tasks)
}

fn keys(repo: &Repo) -> Result<Vec<i64>> {
    Ok(waiting(repo)?.iter().map(Fields::id).collect())
}

/// Conflicts are for the worker, who knows the work. All that takes long comes after they have gone.
pub fn hand_in(repo: &Repo, task: &mut Value, path: &Path, message: &str, left: &[String], live: &[String], look: bool) -> Result<bool> {
    let caller = repo.caller;
    let id = task.id();
    let base = repo::git(caller, &["rev-parse", &repo.main], path)?;
    landing::bring_in_main(repo, task, path, &base)?;
    if !live.is_empty() {
        landing::take_live(repo, task, path, message, live)?;
    }
    let files = landing::changed_files(repo, path, &base)?;
    // From the outline on, "it matches as it is" has to be seen too, with its comparisons.
    let compare = look && crate::outline::gated(task);
    let tip = repo::git(caller, &["rev-parse", "HEAD"], path)?;
    let branch = format!("agent-work/{id}");
    if !compare && files.is_empty() || files == [CONFIG] && !checks::rules_changed(repo, &base, &tip, &files)? {
        return Ok(false); // Nothing to build, so `done` can say at once what is wrong, or land it.
    }
    let mut more = json!({});
    // The program measures apart from the worker, who does not wait for it, and then the judge gets the numbers.
    // A worker on a machine of its own leaves it to the lead's machine.
    let measure = look && !crate::unjudged::off(&repo.read()?) && crate::measure::due(task) && task.is("measures") && crate::wrap::away::here(&repo.read()?).is_none();
    let state = if look && !measure { "judging" } else { "queued" };
    if look {
        // The judge first. It is built only once that one says yes.
        let seen: Vec<String> = files.iter().filter(|name| repo.people_see(name)).cloned().collect();
        let shown = if task.is("group") {
            crate::group::hand_in::proofs(repo, task, path, &BTreeSet::new())?
        } else if task.is("proof") && (!measure || !seen.is_empty()) {
            checks::take_proof(repo, task, path, "after", false, 0.0)?
        } else {
            json!({"code": 0, "text": "", "pictures": []})
        };
        let wrote = checks::rewritten(caller, path, &BTreeSet::new())?;
        if !wrote.is_empty() {
            copies::set_apart(repo, task, path, &wrote)?;
        }
        let failed = shown.is("code");
        if !failed && !files.is_empty() {
            if let Some(said) = checks::same_pictures(repo, task, &shown)? {
                return stop(said);
            }
        }
        if !failed && crate::outline::gated(task) && shown.is("unproven") {
            return stop(format!(
                "Each picture to be matched needs its view, made by one run of the proof, one model for all:\n{}\nIts output has for each: {}",
                shown.str("unproven"),
                crate::outline::LINE
            ));
        }
        if failed || !shown.is("pictures") && (!seen.is_empty() || !workflows::flow(task).stages.is_empty()) {
            let why = if failed {
                format!("The proof fails:\n{}", shown.str("text"))
            } else {
                let people = match seen.is_empty() {
                    true => String::new(),
                    false => format!(" People see {}, so nothing of it lands before a judge saw it.", repo::short(&seen.join(", "), 200)),
                };
                format!("The proof prints no path of a picture that it made, so the judge has nothing to look at.{people}")
            };
            return stop(format!("{why}\nThen `done` again. Another proof: agent task proof {} \"COMMAND\"", task.text("called")));
        }
        // The user sees the first picture of a new screen at once, while the judge and the work go on.
        let outline = crate::outline::at(task) == Some(task.int("stage") as usize) && workflows::kind(task) == "screen";
        let first = shown.strs("pictures").first().map(|picture| picture.to_string());
        let new = outline && !task.is("first_look") && (task.is("new_screen") || !crate::people::added(repo, path)?.is_empty());
        let rules: BTreeSet<String> = checks::checking_files(repo, &files)?.into_iter().collect();
        more = json!({"see": format!("git diff {}...{branch}", repo.main), "after": shown, "message": message, "empty": false,
                      "saw": landing::blobs(caller, path, &seen)?, "check_changed": rules,
                      // Where it was handed in from, to see later whether the worker went on there.
                      "copy": [task.text("slot"), tip, super::claim::last_try(task)["at"]], "measure": null, "measure_due": measure,
                      "split": null, "keep": null, "trade": null, "stayed": null});
        if let Some(first) = first.filter(|_| new) {
            more["first_look"] = first.into();
        }
    }
    // What waited for a repair keeps the place it had.
    let place = task.get("place").and_then(Value::as_f64).unwrap_or_else(repo::now);
    let mut fields = json!({"finished": message, "left": &left[..left.len().min(20)], "queued": place, "sent_back": "", "place": null});
    if let (Some(fields), Some(more)) = (fields.as_object_mut(), more.as_object()) {
        fields.extend(more.clone());
    }
    let late = repo.change(|book| {
        copies::put_back(repo, book, task, state, None, fields)?;
        let found = tip_of(repo, id)?;
        let mut late = None;
        if found != tip {
            // Nobody looked at this part, such as for secrets.
            let name = copies::unused(caller, &format!("{branch}-late"), &repo.home)?;
            repo::git(caller, &["branch", "-m", &branch, &name], &repo.home)?;
            repo::git(caller, &["branch", &branch, &tip], &repo.home)?;
            late = Some((name, found));
        }
        if look {
            results::page(repo, book)?;
        }
        Ok(late)
    })?;
    if let Some((name, found)) = late {
        let changed = repo::names(caller, &["diff", "--name-only", &tip, &found], &repo.home)?;
        caller.say(format!(
            "NOT handed in: files that changed while `done` was running. They are on branch {name}. Say so in your report: {}",
            repo::short(&changed.join(", "), 300)
        ));
    }
    if state == "queued" {
        start_builder(repo)?;
    }
    Ok(true)
}

/// Start one if work waits and none is there. It outlives the agent that started it. Returns what the last one said
/// if that was cut off.
pub fn start_builder(repo: &Repo) -> Result<String> {
    // What waits for numbers has its own process, so that no landing waits for a measurement.
    if crate::wrap::away::here(&repo.read()?).is_none() {
        crate::measure::start(repo)?;
    }
    let log = repo.home.join("logs").join("builder.log");
    if waiting(repo)?.is_empty() || !repo.is_free("builder") {
        return Ok(String::new());
    }
    let said = fs::read(&log).map_or(String::new(), |text| copies::tail(&String::from_utf8_lossy(&text), 3));
    if !said.is_empty() {
        let _ = super::problems::builder_stopped(repo.caller, &repo.home, &log);
    }
    in_background(repo, "build", &log)?;
    Ok(said)
}

fn in_background(repo: &Repo, name: &str, log: &Path) -> Result<()> {
    fs::create_dir_all(repo.home.join("logs"))?;
    let folder = repo.checkout().unwrap_or_else(|| repo.here.clone());
    apart(repo, name == "build", None, &[name.into()], &folder, File::create(log)?)?;
    Ok(())
}

/// The path that leads to this program also after an update: a link stays a link.
pub fn program(caller: &Caller) -> PathBuf {
    let called = std::env::args_os().next().map(PathBuf::from);
    called.filter(|path| path.is_absolute() && path.is_file()).unwrap_or_else(|| caller.program.clone())
}

/// Starts `agent task WORDS` as a process that goes on when this one, the caller or the daemon is gone. Its number.
pub fn apart(repo: &Repo, first: bool, code: Option<&Path>, words: &[OsString], folder: &Path, out: File) -> Result<i32> {
    let caller = repo.caller;
    let mut all: Vec<OsString> = of_its_own(caller, first).into_iter().map(OsString::from).collect();
    let newer = newer().filter(|_| words.first().is_some_and(|word| word == "build"));
    all.extend([newer.unwrap_or_else(|| program(caller)).into_os_string(), "__alone".into()]);
    if let Some(code) = code {
        all.extend(["--code".into(), code.into()]);
    }
    all.extend_from_slice(words);
    let mut command = caller.command(&all[0]);
    command.args(&all[1..]).current_dir(folder).stdin(Stdio::null()).stdout(out.try_clone()?).stderr(out);
    // It goes on after the task, whose temporary folder is then emptied.
    if Path::new(caller.var("TMPDIR")).starts_with(agent_base::tmp::folder()) {
        command.env_remove("TMPDIR");
    }
    if first {
        command.env("AGENT_BUILDER", "1"); // So that the project's own line for builds can let this one go first.
    }
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    Ok(command.spawn()?.id() as i32)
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

fn daily_due(repo: &Repo) -> Result<bool> {
    let book = repo.read()?;
    Ok(!repo.config().daily.is_empty()
        && !book.is("paused")
        && (!book.is("finish") || book["finish"].is("these")) // One goal can take days.
        && repo::now() - book.num("daily") > DAY
        && !book.list("tasks").iter().any(|task| task.str("fault") == "daily" && !matches!(task.str("state"), "accepted" | "dropped")))
}

pub fn start_daily(repo: &Repo) -> Result<()> {
    if daily_due(repo)? && repo.is_free("daily") {
        in_background(repo, "daily", &repo.home.join("logs").join("daily.log"))?;
    }
    Ok(())
}

/// `agent task daily`. The large check of main, once a day. It needs no agent, unless it finds something to repair.
pub fn daily(repo: &Repo, _args: &Args) -> Result<()> {
    let _held = repo.lock("daily", "", None)?;
    if !daily_due(repo)? {
        return Ok(());
    }
    let config = repo.config().clone();
    let path = repo.slot("daily");
    let command = &config.daily;
    let log = repo.home.join("logs").join("check-daily.log");
    copies::prepare(repo, &path, &repo.main, false)?;
    let base = repo::git(repo.caller, &["rev-parse", "HEAD"], &path)?;
    let mut seen = None;
    let minutes = config.timeout_minutes as f64;
    // Only in the build for tests: less than a minute, to try what a run that waits for a lock is given.
    #[cfg(feature = "for-tests")]
    let minutes = repo.caller.var("AGENT_TEST_MINUTES").parse().unwrap_or(minutes);
    let mut look = |pid| {
        seen = seen.take().or_else(|| checks::wasting(repo, &path, pid, false));
        None
    };
    let (code, text, _) = checks::run(repo.caller, command, &path, minutes, &log, "daily", Some(&mut look))?;
    if let Some(why) = seen {
        checks::repair_optimized(repo, &why)?;
    }
    let problems = checks::findings(&text, &path, config.style.as_ref());
    let code = checks::check_status(code, &text, &problems);
    let found = checks::firsts(&problems.problems).take(20).collect::<Vec<_>>().join("\n");
    repo.change(|book| {
        book["daily"] = repo::now().into();
        checks::note_daily(repo, book, &base, &path, &config, code, &text, &problems)?;
        if code != 0 {
            let how = match code {
                TIMED_OUT => format!("does not finish within {} minutes", config.timeout_minutes),
                _ => "fails".into(),
            };
            let said = if found.is_empty() { copies::tail(&checks::without_style(&text, config.style.as_ref()), 12) } else { found };
            let text = format!("`{command}` {how} on {}. It says:\n{}\nAll of it: {}", repo.main, repo::short(&said, 2000), log.display());
            repo::fault_task(book, "daily", &text);
        }
        Ok(())
    })
}

fn identity(file: &Path) -> Option<(u64, u64)> {
    fs::metadata(file).ok().map(|found| (found.dev(), found.ino()))
}

/// The installed `agent`, where that is another program than this one.
fn newer() -> Option<PathBuf> {
    let installed = agent_walls::hooks::folder().join("bin/agent");
    identity(&installed).filter(|&new| Some(new) != identity(Path::new("/proc/self/exe"))).map(|_| installed)
}

/// Whether the builder should make place for a newer `agent`. The path it was called by does not say that alone: one
/// that was started by the file itself, not by the link to it, ran a release of the morning all day.
fn updated() -> bool {
    let called = std::env::args_os().next().map(PathBuf::from).filter(|path| path.is_absolute());
    newer().is_some() || called.and_then(|path| identity(&path)).is_some_and(|new| Some(new) != identity(Path::new("/proc/self/exe")))
}

/// `agent task build`.
pub fn build(repo: &Repo, args: &Args) -> Result<()> {
    if repo.caller.var("AGENT_BUILDER") != "1" {
        // All that the builder runs sees that it is the builder.
        let from = repo.caller;
        let mut env = from.env.clone();
        env.retain(|(name, _)| name != "AGENT_BUILDER");
        env.push(("AGENT_BUILDER".into(), "1".into()));
        let caller = Caller {
            folder: from.folder.clone(),
            env,
            pid: from.pid,
            program: from.program.clone(),
            input: from.input.try_clone()?,
            output: from.output.try_clone()?,
            errors: from.errors.try_clone()?,
        };
        return build(&Repo::open(&caller)?, args);
    }
    // Look again after letting go of the lock: work may have come in at that moment.
    while !updated() && !waiting(repo)?.is_empty() {
        {
            let _held = repo.lock("builder", "", None)?;
            pick_up(repo)?;
            // The parts of a batch that did not work as a whole.
            let mut smaller: Vec<Vec<i64>> = Vec::new();
            let mut alone = BTreeSet::new();
            // What a batch already told about one task: it goes back without a check of its own.
            let mut verdicts = BTreeMap::new();
            while !updated() {
                let keys = keys(repo)?;
                if keys.is_empty() {
                    break;
                }
                for group in &mut smaller {
                    group.retain(|key| keys.contains(key));
                }
                smaller.retain(|group| !group.is_empty());
                // The repair of a failing main goes before all, as every check of the others pays for that, then any other
                // repair. Then work on the check itself: it may be what makes checking them quick, and they are checked by it later anyway.
                let book = repo.read()?;
                if book.is("joint_check_failed") && repo.change(crate::group::queue)? {
                    continue;
                }
                let first = |is: fn(&Value, &Value) -> bool| keys.iter().copied().find(|key| !alone.contains(key) && repo::find(&book, *key).is_ok_and(|task| is(&book, task)));
                let mut rules = first(repo::mends_main).or_else(|| first(repo::repairing))
                    .or_else(|| keys.iter().copied().find(|key| repo::find(&book, key).is_ok_and(|task| task.is("group"))));
                for &key in keys.iter().filter(|key| rules.is_none() && !alone.contains(*key)) {
                    if on_the_check(repo, key)? {
                        rules = Some(key);
                        break;
                    }
                }
                if let Some(key) = rules {
                    alone.insert(key);
                    together(repo, &[key], &mut verdicts)?;
                } else {
                    // All that waits is one batch. A check takes nearly as long for one as for ten.
                    let group = smaller.pop().unwrap_or(keys);
                    smaller.extend(together(repo, &group, &mut verdicts)?.into_iter().rev());
                }
                stopped()?;
            }
        }
        fs::write(repo.home.join("logs").join("builder.log"), "")?; // It ended well.
    }
    start_builder(repo)?; // With work always waiting, this one would never end, and the newer `agent` never build.
    Ok(())
}

/// Whether this changes how work is checked. Without a common start with main it is told apart later.
fn on_the_check(repo: &Repo, key: i64) -> Result<bool> {
    let range = format!("{}...refs/heads/agent-work/{key}", repo.main);
    let changed = repo::git_fine(repo.caller, &["diff", "-z", "--name-only", "--no-renames", &range], &repo.home)?;
    let changed: Vec<String> = String::from_utf8_lossy(&changed.stdout).split('\0').filter(|name| !name.is_empty()).map(String::from).collect();
    Ok(!checks::checking_files(repo, &changed)?.is_empty())
}

/// What a builder that was cut off left behind.
fn pick_up(repo: &Repo) -> Result<()> {
    let caller = repo.caller;
    for task in repo.read()?.list("tasks") {
        let id = task.id();
        let mut state = task.str("state").to_string();
        if state == "building" {
            // What a check left in the copy is not the work.
            copies::prepare(repo, &repo.slot("build"), &repo.main, false)?;
            repo::git(caller, &["branch", "-f", &format!("agent-work/{id}"), task.str("tip")], &repo.home)?;
            repo.change(|book| {
                let own = repo::find_mut(book, id)?;
                own["state"] = "queued".into();
                own["slot"] = Value::Null;
                Ok(())
            })?;
            state = "queued".into();
        }
        if state != "queued" {
            continue;
        }
        let since = task.list("tries").last().map(|each| each.num("at"));
        let before = task.strs("landed");
        if landing::landed(repo, task, since)?.iter().any(|commit| !before.contains(&commit.as_str())) {
            // It is on main already. Never again, as people may have undone it since.
            let tip = repo::git_fine(caller, &["rev-parse", "-q", "--verify", &format!("refs/heads/agent-work/{id}")], &repo.home)?;
            let now = repo::find(&repo.read()?, id)?.clone();
            landing::finish(repo, &now, &repo.slot("build"), task.str("finished"), &Value::Null, None, String::from_utf8_lossy(&tip.stdout).trim())?;
        }
    }
    Ok(())
}

/// The process that holds this lock, as the kernel lists them. None where it is free or cannot be told.
fn holder(file: &Path) -> Option<i32> {
    let inode = format!(":{}", fs::metadata(file).ok()?.ino());
    fs::read_to_string("/proc/locks").ok()?.lines().find_map(|line| {
        let fields: Vec<&str> = line.split_ascii_whitespace().collect();
        (fields.get(1) == Some(&"FLOCK") && fields.get(5)?.ends_with(&inode)).then(|| fields[4].parse().ok().filter(|&pid| pid > 0))?
    })
}

/// Readable once the list was replaced. Set up before the first look, so that nothing is missed.
pub(super) fn list_watch(repo: &Repo) -> Result<File> {
    let watch = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
    if watch < 0 {
        return Err(io::Error::last_os_error().into());
    }
    let events = unsafe { File::from_raw_fd(watch) };
    crate::sys::check(unsafe { libc::inotify_add_watch(watch, crate::sys::path(&repo.home).as_ptr(), libc::IN_MOVED_TO) })?;
    Ok(events)
}

/// How often `wait` looks at origin while tasks are on other machines.
fn look_every(repo: &Repo) -> Duration {
    // Only in the build for tests: a test cannot wait a minute.
    #[cfg(feature = "for-tests")]
    if let Ok(minutes) = repo.caller.var("AGENT_TEST_MINUTES").parse::<f64>() {
        return Duration::from_secs_f64(minutes * 60.0);
    }
    Duration::from_secs(60)
}

/// `agent task wait`. For a manager with nobody at work: ends when the builder has something for it, or when another
/// one is manager. With an id, for the worker that handed in a stage.
pub fn wait(repo: &Repo, args: &Args) -> Result<()> {
    if !args.id.is_empty() {
        return after_verdict(repo, args);
    }
    let others = || -> Result<(Value, Vec<(i64, String)>)> {
        let book = repo.read()?;
        // A new wish asks nothing of the one who waits.
        let rest = book.list("tasks").iter().filter(|task| !matches!(task.str("state"), "queued" | "building") && !(task.str("state") == "open" && task.list("tries").is_empty()));
        Ok((book["manager"].clone(), rest.map(|task| (task.id(), task.str("state").to_string())).collect()))
    };
    // A second one would only pile up. The lock goes with its process, so a killed one holds nothing.
    let Ok(_one) = repo.lock("wait", "held", None) else {
        repo.caller.say("Another `agent task wait` already waits for this list. End your turn.");
        return Ok(());
    };
    let mut events = list_watch(repo)?;
    let (manager, before) = others()?;
    let lock = repo.home.join("builder.lock");
    let mut now = others()?;
    let mut looked = None;
    let every = look_every(repo);
    let away = || -> Result<bool> { Ok(!crate::wrap::away::gone(&repo.read()?).is_empty()) };
    while now.0 == manager && now.1 == before && (!waiting(repo)?.is_empty() || crate::measure::next(repo)?.is_some() || away()?) {
        start_builder(repo)?;
        // Origin, about once a minute: the program looks, never an agent.
        if away()? && looked.is_none_or(|at: Instant| at.elapsed() >= every) {
            looked = Some(Instant::now());
            if let Err(Error::Stop(why)) = crate::wrap::away::take_back(repo) {
                repo.caller.warn(format!("agent task: {why}"));
            }
            now = others()?;
            continue;
        }
        // Its end wakes this too. One that was just started may not hold the lock yet.
        let builder = holder(&lock).and_then(checks::pidfd);
        let asker = agent_walls::room::ASKER.load(Ordering::Relaxed);
        let mut waits = vec![asker, events.as_raw_fd(), signal_fd()];
        waits.extend(builder.as_ref().map(|builder| builder.as_raw_fd()));
        let minute = Duration::from_secs(60);
        let mut longest = if builder.is_some() || waiting(repo)?.is_empty() { minute } else { Duration::from_secs(2) };
        if let Some(at) = looked.filter(|_| away().unwrap_or(false)) {
            longest = longest.min(every.saturating_sub(at.elapsed()) + Duration::from_millis(10));
        }
        let ready = checks::poll(&waits, longest.as_millis() as i32);
        stopped()?;
        if ready[0] {
            return Ok(()); // Nobody is there to be told: behind a daemon, only this process can know.
        }
        let mut part = [0; 4096];
        while matches!(events.read(&mut part), Ok(1..)) {}
        now = others()?;
    }
    repo.caller.say(if now.0 == manager { "Now run: agent task" } else { "Another manager has taken over, so there is nothing to do here. End your turn." });
    Ok(())
}

/// A new problem of a batch in a file that only one of its tasks changed.
struct Verdict {
    tip: String,
    base: String,
    files: Vec<String>,
    why: String,
}

/// Check these as one and put each on main as its own commit. Returns the smaller groups to try next, when that did not work.
fn together(repo: &Repo, keys: &[i64], verdicts: &mut BTreeMap<i64, Verdict>) -> Result<Vec<Vec<i64>>> {
    let caller = repo.caller;
    repo.set_config(repo.settings()?); // What landed since may have changed them.
    let book = repo.read()?; // The user may have dropped one, or said more about it.
    let mut queued = Vec::new();
    for &key in keys {
        if repo::find(&book, key)?.str("state") == "queued" {
            queued.push(key);
        }
    }
    let keys = queued;
    if keys.len() < 2 {
        for key in keys {
            by_itself(repo, key, verdicts.remove(&key))?;
        }
        return Ok(Vec::new());
    }
    let singly = |keys: &[i64]| keys.iter().map(|&key| vec![key]).collect::<Vec<_>>();
    let path = repo.slot("build");
    let _landing = repo.lock("landing", "", None)?;
    let _live = repo.lock("landing-live", "", None)?;
    let base = repo::git(caller, &["rev-parse", &repo.main], &repo.home)?;
    let (mut joined, apart) = join(repo, &path, &keys, &base)?;
    if joined.len() < 2 {
        return Ok(singly(&keys));
    }
    let ids: Vec<i64> = joined.iter().map(|each| each.task.id()).collect();
    let files: Vec<String> = joined.iter().flat_map(|each| each.files.iter().cloned()).collect::<BTreeSet<_>>().into_iter().collect();
    let mut places = Vec::new();
    let broken = match checks::check(repo, &joined[0].task, &files, &path, &base, &mut places) {
        Err(Error::Later(why)) => {
            for each in &joined {
                match checks::wait_for_repair(repo, &each.task, &why.fault, &why.text) {
                    Err(Error::Stop(_)) => {}
                    other => other?,
                }
            }
            return Ok(singly(&apart));
        }
        other => other?,
    };
    if broken.is_some() || !checks::rewritten(caller, &path, &BTreeSet::new())?.is_empty() {
        // Whose is it? Those whose files it names, or else one of the halves.
        if repo.change(|book| {
            book["joint_check_failed"] = json!(ids);
            crate::group::queue(book)
        })? {
            return Ok(Vec::new());
        }
        let broken = broken.unwrap_or_default();
        let mut told = Vec::new();
        for (at, each) in joined.iter().enumerate() {
            let others: Vec<String> = joined.iter().enumerate().filter(|(other, _)| *other != at).flat_map(|(_, other)| other.files.clone()).collect();
            let own: Vec<String> = each.files.iter().filter(|name| !others.contains(name)).cloned().collect();
            let lines: Vec<String> = places
                .iter()
                .filter(|line| checks::names_any(line, &own, &path) && !checks::names_any(line, &others, &path))
                .take(20)
                .map(|line| format!("  {}", line.chars().take(220).collect::<String>()))
                .collect();
            if lines.is_empty() {
                continue;
            }
            let key = each.task.id();
            let log = repo.home.join("logs").join(format!("check-{key}.log"));
            let batch = repo.home.join("logs").join(format!("check-{}.log", ids[0]));
            if batch != log {
                fs::copy(batch, &log)?;
            }
            let why = format!("The change breaks something that works on {}:\n{}\nEverything: {}\nFix it, then run the same `done` again.", repo.main, lines.join("\n"), log.display());
            verdicts.insert(key, Verdict { tip: each.task.str("tip").to_string(), base: base.clone(), files: own, why });
            told.push(key);
        }
        let mut named: Vec<i64> = joined.iter().filter(|each| told.contains(&each.task.id()) || each.files.iter().any(|name| broken.contains(name.as_str()))).map(|each| each.task.id()).collect();
        if named.len() >= ids.len() {
            named = told;
        }
        if named.is_empty() {
            named = ids[ids.len() / 2..].to_vec();
        }
        let rest = ids.iter().copied().filter(|key| !named.contains(key)).collect();
        return Ok([vec![rest, named], singly(&apart)].concat());
    }
    if book.is("joint_check_failed") {
        repo.change(|book| {
            book["joint_check_failed"] = false.into();
            Ok(())
        })?;
    }
    let mut shown = Vec::new();
    for each in &joined {
        clean(repo, &path)?; // No proof may lean on what the check or another proof wrote.
        shown.push(match landing::judged(&each.task) {
            Some(seen) => seen.clone(),
            None if each.task.is("proof") => checks::take_proof(repo, &each.task, &path, "after", true, 0.0)?,
            None => Value::Null,
        });
    }
    let failed: Vec<i64> = ids.iter().zip(&shown).filter(|(_, shown)| shown.is("code")).map(|(&key, _)| key).collect();
    if !failed.is_empty() {
        let rest = ids.iter().copied().filter(|key| !failed.contains(key)).collect();
        return Ok([vec![rest], singly(&failed), singly(&apart)].concat());
    }
    let _main = repo.lock("main", "", None)?;
    let tip = repo::git(caller, &["rev-parse", &repo.main], &repo.home)?;
    if tip != base {
        // Content landed meanwhile, or people committed.
        let built: Vec<String> = joined.iter().map(|each| each.task.str("tip").to_string()).collect();
        joined = match landing::still_checked(repo, &path, &json!([base, null, true, {}]), &tip, &files, &json!({}))? {
            true => join(repo, &path, &ids, &tip)?.0,
            false => Vec::new(),
        };
        if joined.iter().map(|each| each.task.str("tip")).ne(built.iter().map(String::as_str)) {
            return Ok(vec![keys]);
        }
    }
    repo.set_checkout(repo.main_folder()?);
    enum Held {
        Changed,
        InTheWay,
        Done,
    }
    let held = repo.change(|book| {
        for each in &joined {
            if changed(repo, book, &each.task)? {
                return Ok(Held::Changed); // What was checked together lands together, or not at all.
            }
        }
        if !advance(repo, &path, &joined, &tip)? {
            return Ok(Held::InTheWay); // Someone's edits are in the way. By itself each finds out.
        }
        let about = repo::find(book, ids[0])?.str("unchecked").to_string();
        for &key in &ids {
            repo::find_mut(book, key)?["unchecked"] = about.clone().into();
        }
        Ok(Held::Done)
    })?;
    match held {
        Held::Changed => return Ok(vec![keys]),
        Held::InTheWay => return Ok(singly(&keys)),
        Held::Done => {}
    }
    for (each, shown) in joined.iter().zip(&shown) {
        landing::finish(repo, &each.task, &path, each.task.str("finished"), shown, None, each.task.str("tip"))?;
    }
    Ok(singly(&apart))
}

/// One task merged into the build: as it was then (with the `tip` of its branch), its commit and its files.
struct Joined {
    task: Value,
    commit: String,
    files: Vec<String>,
}

/// Merge these on top of main, and those that must go by themselves, where a person is told why.
fn join(repo: &Repo, path: &Path, keys: &[i64], base: &str) -> Result<(Vec<Joined>, Vec<i64>)> {
    let caller = repo.caller;
    copies::prepare(repo, path, base, false)?;
    let (mut joined, mut apart) = (Vec::new(), Vec::new());
    for &key in keys {
        let book = repo.read()?;
        let mut task = repo::find(&book, key)?.clone();
        let repair = repo::repairing(&book, &task);
        let before = repo::git(caller, &["rev-parse", "HEAD"], path)?;
        let tip = tip_of(repo, key)?;
        task["tip"] = tip.clone().into();
        let begun = task.strs("brought").last().copied().unwrap_or_default();
        // None if main was taken back since.
        let files = match !begun.is_empty() && copies::within(caller, begun, base, path)? {
            true => repo::names(caller, &["diff", "--name-only", begun, &tip], path)?,
            false => Vec::new(),
        };
        let mut alone = repair || task.is("split") || files.is_empty() || !checks::checking_files(repo, &files)?.is_empty() || !copies::submodules(caller, path)?.is_empty();
        if !alone {
            let handed = &task["handed"];
            let others: Vec<String> = files.iter().filter(|name| handed.get(name.as_str()).is_none()).cloned().collect();
            let (waits, busy) = landing::in_the_way(repo, &others)?;
            alone = !waits.is_empty() || !busy.is_empty();
        }
        if alone {
            apart.push(key);
        } else if !repo::git_fine(caller, &["merge", "-q", "--no-edit", "--no-autostash", &tip], path)?.status.success() {
            repo::git_fine(caller, &["merge", "--abort"], path)?;
            apart.push(key);
        } else {
            let commit = repo::git(caller, &["rev-parse", "HEAD"], path)?;
            let files = repo::names(caller, &["diff", "--name-only", &before, "HEAD"], path)?;
            joined.push(Joined { task, commit, files });
        }
    }
    Ok((joined, apart))
}

/// Whether this is no longer the work that was checked: dropped, corrected, or handed in anew.
fn changed(repo: &Repo, book: &Value, task: &Value) -> Result<bool> {
    Ok(repo::moved_on(book, task)? || task.str("tip") != tip_of(repo, task.id())?)
}

fn tip_of(repo: &Repo, key: i64) -> Result<String> {
    repo::git(repo.caller, &["rev-parse", &format!("refs/heads/agent-work/{key}")], &repo.home)
}

/// Put all on main in one step, each as its own commit. Git refuses when main is no longer at `base`.
fn advance(repo: &Repo, path: &Path, joined: &[Joined], base: &str) -> Result<bool> {
    let caller = repo.caller;
    let mut new = base.to_string();
    for each in joined {
        let tree = format!("{}^{{tree}}", each.commit);
        let message = format!("{}\n\nTask: {}", each.task.str("finished"), each.task.id());
        new = landing::with_earlier(repo, &each.task, path, &new, Default::default())?;
        new = repo::git(caller, &["commit-tree", &tree, "-p", &new, "-m", &message], path)?;
    }
    let handed: BTreeSet<&String> = joined.iter().filter_map(|each| each.task["handed"].as_object()).flat_map(|handed| handed.keys()).collect();
    let ready: Vec<String> = match repo.checkout() {
        Some(checkout) if !handed.is_empty() => repo::dirty(caller, &checkout, &[])?.into_iter().filter(|name| handed.contains(name)).collect(),
        _ => Vec::new(),
    };
    Ok(landing::forward(repo, path, &new, base, &ready)?.status.success())
}

/// As it was committed, in the builder's own copy. Ignored files such as build caches stay.
fn clean(repo: &Repo, path: &Path) -> Result<()> {
    repo::git(repo.caller, &["reset", "-q", "--hard"], path)?;
    repo::git(repo.caller, &["clean", "-qfd"], path)?;
    Ok(())
}

const NONE: &str = "No fault that passed holds alone on main, with its proof failing there before and succeeding after.";

/// As when a worker lands its own work. What a worker would have to solve goes back to one.
fn by_itself(repo: &Repo, key: i64, verdict: Option<Verdict>) -> Result<()> {
    let caller = repo.caller;
    let path = repo.slot("build");
    copies::prepare(repo, &path, &repo.main, false)?;
    let tip = tip_of(repo, key)?;
    let task = repo.change(|book| {
        let task = repo::find_mut(book, key)?;
        if task.str("state") != "queued" {
            return Ok(None);
        }
        task["state"] = "building".into();
        task["slot"] = "build".into();
        task["seen"] = repo::now().into();
        task["tip"] = tip.into();
        Ok(Some(task.clone()))
    })?;
    let Some(mut task) = task else { return Ok(()) };
    let landed = (|| {
        if task.is("split") && !crate::faults::pick(repo, &mut task, &path)? {
            return stop(NONE);
        }
        copies::settle(repo, &task, false, false)?;
        repo::git(caller, &["checkout", "-q", "--detach"], &path)?; // The branch may get a new worker meanwhile.
        let message = task.str("finished").to_string();
        // Handed in anew since, or people changed those files: then it is checked as usual.
        if let Some(told) = verdict.filter(|told| told.tip == task.str("tip")) {
            let since = repo::names(caller, &["diff", "--name-only", &told.base, &repo.main], &repo.home)?;
            if !since.iter().any(|name| told.files.contains(name)) {
                return stop(told.why);
            }
        }
        let shown = landing::land(repo, &mut task, &path, &message, &[])?;
        landing::finish(repo, &task, &path, &message, &shown, None, "")
    })();
    let why = match landed {
        Err(Error::Stop(why)) => why,
        other => return other,
    };
    if !copies::unfinished(caller, &path)?.is_empty() {
        // A conflict. The next worker gets it in their own copy.
        repo::git(caller, &["merge", "--abort"], &path)?;
    }
    repo.change(|book| {
        if repo::moved_on(book, &task)? {
            return Ok(()); // It waits for people or a repair, or the user said more.
        }
        let split = task.is("split");
        if split {
            // The next worker gets all the work again, with what the judge said of it.
            repo::git(caller, &["checkout", "-q", "--detach"], &path)?;
            repo::git(caller, &["branch", "-f", &format!("agent-work/{key}"), task.str("tip")], &repo.home)?;
        }
        copies::put_back(repo, book, &task, "open", None, json!({"finished": "", "sent": 0, "sent_back": why, "split": null, "keep": null, "trade": null, "stayed": null}))?;
        if split {
            repo::find_mut(book, key)?["passed"] = false.into();
        }
        let own = repo::find_mut(book, key)?;
        if own.is("enough_left") {
            crate::parts::refuse_enough(own);
        }
        if why == NONE {
            own["sent_back"] = "".into();
            let said = own.list("issues").last().and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join("; ");
            if let Some(last) = own.list_mut("tries").last_mut() {
                last["failed"] = format!("the judge said: {said}. {NONE}").into();
            }
            repo::first_in_line(book, key);
            return Ok(());
        }
        let sent_back = own.str("sent_back").replace(&*path.to_string_lossy(), "the copy");
        let tries = own.list_mut("tries");
        let count = tries.len();
        if task.is("group") && count > 0 || count > 1 && tries[count - 2].is("sent_back") {
            tries[count - 1]["failed"] = sent_back.into(); // Twice in a row is a failed try.
        }
        if let Some(last) = tries.last_mut() {
            last["sent_back"] = true.into();
        }
        repo::event(book, "sent back", json!({"task": key}));
        crate::group::failed(book, key)?;
        repo::first_in_line(book, key);
        Ok(())
    })
}
