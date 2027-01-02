//! The one builder. Workers only write code and ask, and what they ask for is a file on disk. One process of its own, which
//! no command, app or closed thread takes with it, does all of it:
//!
//!   tries   a worker's build or test: the copies of all who ask are merged in one copy that stays warm, which compiles
//!           once for all. What breaks there is left out, and each hears only of its own errors.
//!   jobs    a finished bundle is checked, in the same warm copy, and put on main.
//!
//! There is one warm copy, and a second one only so that what is short goes past what is long. Whoever asked can be stopped
//! at any time: the answer stays until somebody heard it.

use agent_base::{tmp, turn};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::{check, known, review, worker, Words};
use crate::checks::{findings, firsts, poll, run as run_one, stop_running};
use crate::copies::{git_ok, prepare};
use crate::repo::{git, git_file, git_with, names, now, quote, started, text, Fields, Lock, Repo};
use crate::{command, group, signal_fd, stop, stopped, Error, Result};

/// Set for all that the builder runs, so that it does not ask itself.
const INSIDE: &str = "AGENT_BUILDER";
/// Each round and each check has one of these copies. The second is for what goes past a long one.
const PLACES: [&str; 2] = ["together", "beside"];
/// So many tries are merged at most.
const MOST: usize = 8;
/// So many commands run at once in a round, after the first one compiled.
const SIDE: usize = 4;
/// Seconds: what is expected to take no longer goes past a round that runs longer than the other.
const SHORT: f64 = 120.0;
const SLOW: f64 = 30.0;
/// Seconds that a measurement lets all others go first. Then nothing new begins until it had its time.
const PATIENT: f64 = 600.0;
/// Seconds after which the builder of another project, where one waits, has its turn.
const SHARED: u64 = 600;
/// Seconds that a command is expected to take that never ran.
const UNKNOWN: f64 = 60.0;
/// So often a try or a job is begun again after the builder was ended in it.
const AGAIN: i64 = 3;
/// Seconds that an answer nobody heard is kept.
const KEPT: f64 = 14.0 * 86_400.0;
/// The key under which a try runs, where a check has the number of its bundle.
const TRY: i64 = 0;
const TICK: i32 = 50;
/// So often it is started for one question.
const STARTS: i32 = 10;

pub(super) fn inside(repo: &Repo) -> bool {
    repo.caller.var_os(INSIDE).is_some()
}

// ---------------------------------------------------------------- what was asked

fn file(repo: &Repo, id: &str, end: &str) -> PathBuf {
    repo.home.join("builds").join(format!("{id}.{end}"))
}

/// Whole or not at all, also when the computer stops in the middle.
fn write(path: &Path, said: &str) -> Result<()> {
    use std::io::Write;
    let beside = path.with_extension(format!("new{}", std::process::id()));
    let mut out = File::create(&beside)?;
    out.write_all(said.as_bytes())?;
    out.sync_all()?;
    Ok(fs::rename(beside, path)?)
}

fn load(repo: &Repo, id: &str) -> Option<Value> {
    serde_json::from_slice(&fs::read(file(repo, id, "ask")).ok()?).ok()
}

/// All that was asked, oldest first.
fn asks(repo: &Repo) -> Vec<Value> {
    let mut ids: Vec<String> = fs::read_dir(repo.home.join("builds")).into_iter().flatten().flatten().filter_map(|entry| entry.file_name().to_str()?.strip_suffix(".ask").map(String::from)).collect();
    ids.sort();
    ids.iter().filter_map(|id| load(repo, id)).collect()
}

fn ended(repo: &Repo, id: &str) -> bool {
    file(repo, id, "end").exists()
}

fn open(repo: &Repo) -> Vec<Value> {
    asks(repo).into_iter().filter(|ask| !ended(repo, ask.str("id"))).collect()
}

/// Also while a round has it: what is no longer asked is passed over there.
fn forget(repo: &Repo, id: &str) {
    for end in ["ask", "end", "said", "run", "told"] {
        let _ = fs::remove_file(file(repo, id, end));
    }
}

fn is_asked(repo: &Repo, ask: &Value) -> bool {
    let id = ask.str("id");
    file(repo, id, "ask").exists() && !ended(repo, id)
}

/// Whether somebody got this answer. Then the same question is a new one.
fn told(repo: &Repo, id: &str) -> bool {
    file(repo, id, "told").exists()
}

fn is_job(ask: &Value, bundle: i64, what: &str) -> bool {
    ask.str("kind") == "job" && ask["words"][0] == what && ask["words"][1].as_str() == Some(&bundle.to_string())
}

/// What a bundle and the copy that it gives back still wait for. Not what the builder itself is doing for it right now.
pub(super) fn left(repo: &Repo, slot: &str, bundle: i64) {
    let own = |ask: &Value| if ask.str("kind") == "try" { ask.str("slot") == slot } else { !inside(repo) && is_job(ask, bundle, "hand-in") };
    for ask in asks(repo).iter().filter(|ask| own(ask)) {
        forget(repo, ask.str("id"));
    }
}

/// Joins what was asked already, or asks anew. `same` finds it, and `over` what this one takes the place of. An answer that
/// nobody heard yet counts too, but not with `anew`.
fn request(repo: &Repo, mut what: Value, anew: bool, same: impl Fn(&Value) -> bool, over: impl Fn(&Value) -> bool) -> Result<String> {
    fs::create_dir_all(repo.home.join("builds"))?;
    let _one = repo.lock("builds", "", None)?;
    for old in asks(repo).iter().rev() {
        let id = old.str("id");
        if told(repo, id) {
            continue;
        }
        if same(old) && !(anew && ended(repo, id)) {
            return Ok(id.to_string());
        }
        if over(old) {
            forget(repo, id);
        }
    }
    let id = format!("{:014}-{:07}", (now() * 1000.0) as i64, std::process::id());
    what["id"] = id.as_str().into();
    what["at"] = now().into();
    write(&file(repo, &id, "ask"), &what.to_string())?;
    Ok(id)
}

fn paused(repo: &Repo) -> bool {
    repo.slots.join("paused").exists()
}

/// Until it is answered: the code and what was said. Who stops waiting loses nothing.
fn wait(repo: &Repo, id: &str) -> Result<(i32, Vec<u8>)> {
    let asker = agent_walls::room::ASKER.load(Ordering::Relaxed);
    let mut looked: Option<Instant> = None;
    let mut starts = 0;
    loop {
        if let Ok(end) = fs::read_to_string(file(repo, id, "end")) {
            return Ok((end.trim().parse().unwrap_or(1), fs::read(file(repo, id, "said")).unwrap_or_default()));
        }
        if !file(repo, id, "ask").exists() {
            return stop("Not built: a later one of the same took its place, or the copy was given back.");
        }
        if paused(repo) {
            return stop("Paused. End your turn.");
        }
        if looked.is_none_or(|at| at.elapsed() > Duration::from_secs(2)) {
            starts += i32::from(start(repo)?);
            if starts > STARTS {
                return stop(format!("The builder ends again and again. What you asked for is kept. Tell the user, with the end of its log: {}", text(&repo.home.join("logs/builder.log"))));
            }
            looked = Some(Instant::now());
        }
        let ready = poll(&[signal_fd(), asker], TICK);
        stopped()?;
        if ready[1] {
            return Err(Error::Exit(1)); // Nobody is there any more to be told.
        }
    }
}

/// Waits for the answer and says it. From then on it was heard.
pub(super) fn hear(repo: &Repo, id: &str) -> Result<()> {
    use std::io::Write;
    let old = ended(repo, id);
    let (code, said) = wait(repo, id)?;
    if old {
        let asked = load(repo, id).map_or(0.0, |ask| (now() - ask.num("at")) / 60.0);
        repo.caller.say(format!("The answer to what you asked {asked:.0} minutes ago, which nobody heard yet. The same again makes it anew:"));
    }
    let _ = (&repo.caller.output).write_all(&said);
    let _ = fs::write(file(repo, id, "told"), "");
    if code == 0 { Ok(()) } else { Err(Error::Exit(code)) }
}

/// The answer to this job for the bundle, where it came after whoever asked was stopped.
pub(super) fn unheard(repo: &Repo, bundle: i64, what: &str) -> Option<String> {
    let found = asks(repo).into_iter().rev().find(|ask| is_job(ask, bundle, what) && !told(repo, ask.str("id")))?;
    ended(repo, found.str("id")).then(|| found.text("id"))
}

/// The words of that answer, which then is over.
pub(super) fn take(repo: &Repo, bundle: i64, what: &str) -> Option<String> {
    let id = unheard(repo, bundle, what)?;
    let said = fs::read_to_string(file(repo, &id, "said")).ok();
    forget(repo, &id);
    said
}

// ---------------------------------------------------------------- asking

/// `agent task build`: what a worker wants to have built or tested, with its copy as it is now.
pub(super) fn build(repo: &Repo, words: &Words) -> Result<()> {
    let caller = repo.caller;
    let Some(slot) = repo.worker_slot() else {
        return stop("The builder takes the copy that you stand in. Go into the copy of your bundle first.");
    };
    let path = repo.slot(slot);
    let command = if let [one] = &words.given[..] { one.clone() } else { words.given.iter().map(|word| quote(word)).collect::<Vec<_>>().join(" ") };
    let folder = caller.folder.strip_prefix(&path).map(text).unwrap_or_default();
    if let Some(why) = agent_walls::guard::wasteful(&command, &caller.folder, &path, repo.home.parent().unwrap_or(&repo.home)) {
        return stop(format!("Not run: {why}"));
    }
    let inner = names(caller, &["diff", "--name-only", "--ignore-submodules=untracked", "--diff-filter=M"], &path)?;
    let modules = crate::copies::submodules(caller, &path)?;
    let unsaved: Vec<&String> = inner.iter().filter(|name| modules.contains(name)).filter(|name| crate::repo::dirty(caller, &path.join(name.as_str()), &[]).is_ok_and(|all| !all.is_empty())).collect();
    if !unsaved.is_empty() {
        return stop(format!("Not built: the builder cannot see what is not committed inside submodule {}. Commit it there, then ask again.", unsaved.into_iter().cloned().collect::<Vec<_>>().join(", ")));
    }
    let (commit, tree) = snapshot(repo, &path)?;
    let scratch = tmp::of(&repo.slots, &slot.to_string());
    let alone = words.has("--alone");
    let slot = slot.to_string();
    let same = |old: &Value| old.str("kind") == "try" && old.str("slot") == slot && old.str("command") == command && old.str("folder") == folder;
    let what = json!({"kind": "try", "slot": slot, "commit": commit, "tree": tree, "folder": folder, "command": command, "alone": alone, "scratch": text(&scratch)});
    let id = request(repo, what, words.has("--again"), |old| same(old) && old.str("tree") == tree && old.is("alone") == alone, same)?;
    hear(repo, &id)
}

/// All that is in the copy now, unsaved and new files too, as a commit that no branch has. The worker writes on meanwhile.
fn snapshot(repo: &Repo, path: &Path) -> Result<(String, String)> {
    let caller = repo.caller;
    fs::create_dir_all(repo.home.join("builds"))?;
    let index = repo.home.join("builds").join(format!("{}.index", std::process::id()));
    let own = git_file(caller, path, "index")?;
    if own.exists() {
        fs::copy(&own, &index)?;
    }
    let made = (|| {
        let said = |args: &[&str]| -> Result<String> {
            let run = git_with(caller, args, path, &[("GIT_INDEX_FILE", &text(&index))], None)?;
            if !run.status.success() {
                return stop(format!("git {} failed: {}", args[0], String::from_utf8_lossy(&run.stderr).trim()));
            }
            Ok(String::from_utf8_lossy(&run.stdout).trim().to_string())
        };
        said(&["add", "-A", "--sparse"])?;
        let tree = said(&["write-tree"])?;
        Ok((said(&["commit-tree", &tree, "-p", "HEAD", "-m", "To be built"])?, tree))
    })();
    let _ = fs::remove_file(&index);
    made
}

/// Has the builder do this for a bundle, and says what came of it. Whoever asks the same again meanwhile joins, and a worker who
/// was stopped gets the answer that came since. What a reviewer or the lead asks for is looked at anew.
pub(super) fn job(repo: &Repo, words: &[&str]) -> Result<()> {
    let words = json!(words);
    let id = request(repo, json!({"kind": "job", "words": words}), words[0] != "hand-in", |old| old.str("kind") == "job" && old["words"] == words, |old| old["words"][0] == words[0] && old["words"][1] == words[1] && ended(repo, old.str("id")))?;
    hear(repo, &id)
}

/// Whether the builder has this to do for the bundle.
pub(super) fn has_job(repo: &Repo, id: i64, what: &str) -> bool {
    open(repo).iter().any(|ask| is_job(ask, id, what))
}

/// What the builder was asked for before all was stopped goes on with the next command of anybody.
pub(super) fn wake(repo: &Repo) -> Result<()> {
    if inside(repo) || open(repo).is_empty() {
        return Ok(());
    }
    start(repo).map(drop)
}

/// The words for a part of the builder, as a process of its own. Never by way of the daemon, which ends its own with itself.
fn part(repo: &Repo, before: Vec<String>, words: &[&str]) -> std::process::Command {
    let caller = repo.caller;
    let mut all: Vec<std::ffi::OsString> = before.into_iter().map(Into::into).collect();
    all.extend([group::program(caller).into_os_string(), "__alone".into()]);
    all.extend(words.iter().map(Into::into));
    let mut command = caller.command(&all[0]);
    command.args(&all[1..]).current_dir(repo.checkout().unwrap_or_else(|| repo.here.clone())).stdin(Stdio::null());
    command.env(INSIDE, "1").env_remove("TMPDIR");
    for name in ["AGENT_ROOM", "AGENT_ROOM_PATHS", "AGENT_ROOM_PID", "AGENT_ID"] {
        command.env_remove(name);
    }
    command
}

/// Starts it where it does not run. Whether that was needed.
fn start(repo: &Repo) -> Result<bool> {
    if inside(repo) || paused(repo) || !repo.is_free("builder") {
        return Ok(false);
    }
    let Ok(_gate) = repo.lock("builder-start", "Someone starts it.", None) else { return Ok(false) };
    // It may be on its way and not have its lock yet.
    let note = repo.home.join("builds").join("started");
    let there = fs::read_to_string(&note).ok().and_then(|said| said.split_once(' ').map(|(pid, when)| (pid.parse::<i32>().unwrap_or(0), when.to_string())));
    if there.is_some_and(|(pid, when)| !when.is_empty() && started(pid) == when) {
        return Ok(false);
    }
    fs::create_dir_all(repo.home.join("logs"))?;
    let log = File::options().create(true).append(true).open(repo.home.join("logs").join("builder.log"))?;
    // Finished work and all tries wait for it, so it goes before what each worker does besides.
    let mut command = part(repo, group::of_its_own(repo.caller, true), &["__builder"]);
    command.stdout(log.try_clone()?).stderr(log);
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let pid = command.spawn()?.id() as i32;
    write(&note, &format!("{pid} {}", started(pid)))?;
    Ok(true)
}

// ---------------------------------------------------------------- the builder itself

struct Round {
    child: Child,
    ids: Vec<String>,
    alone: bool,
    long: bool,
    began: Instant,
}

/// One of the warm copies, for as long as it is needed.
pub(super) fn place(repo: &Repo) -> Result<(PathBuf, Lock)> {
    loop {
        if let Some(found) = PLACES.iter().find_map(|name| Some((repo.slot(*name), repo.lock(name, "in use", None).ok()?))) {
            return Ok(found);
        }
        poll(&[signal_fd()], TICK);
        stopped()?;
    }
}

fn only_inside(repo: &Repo) -> Result<()> {
    if inside(repo) { Ok(()) } else { stop("Only the builder itself runs this.") }
}

/// Runs until nothing is left to do. There is only ever one of it.
pub(super) fn run(repo: &Repo, _: &Words) -> Result<()> {
    only_inside(repo)?;
    let _one = repo.lock("builder", "", None)?;
    // Heard ones stay a little, as two may wait for the same.
    let age = |id: &str| fs::metadata(file(repo, id, "told")).ok().and_then(|about| about.modified().ok()?.elapsed().ok()).map_or(0, |age| age.as_secs());
    for ask in asks(repo).iter().filter(|ask| ended(repo, ask.str("id")) && (now() - ask.num("at") > KEPT || age(ask.str("id")) > 60)) {
        forget(repo, ask.str("id"));
    }
    let mut jobs: Vec<(Child, String)> = Vec::new();
    let mut rounds: Vec<Round> = Vec::new();
    let result = (|| loop {
        stopped()?;
        jobs.retain_mut(|(child, _)| matches!(child.try_wait(), Ok(None)));
        rounds.retain_mut(|round| matches!(round.child.try_wait(), Ok(None)));
        let busy: BTreeSet<&str> = jobs.iter().map(|(_, id)| id.as_str()).chain(rounds.iter().flat_map(|round| round.ids.iter().map(String::as_str))).collect();
        if paused(repo) {
            return Ok(());
        }
        let all: Vec<Value> = open(repo).into_iter().filter(|ask| !busy.contains(ask.str("id"))).collect();
        if busy.is_empty() {
            if all.is_empty() {
                return Ok(());
            }
            if others_first(repo) {
                TURN.set(None);
            }
        } else if others_first(repo) {
            poll(&[signal_fd()], TICK);
            continue;
        }
        // One turn among the projects of this computer for all that it does.
        if !all.is_empty() && !has_turn(repo) {
            if !check::long(repo)? {
                for ask in all.iter().filter(|ask| ask.str("kind") == "job") {
                    jobs.extend(begin(repo, ask, &["__job"])?.map(|child| (child, ask.str("id").to_string())));
                }
            }
            take_turn(repo);
            if !has_turn(repo) {
                poll(&[signal_fd()], TICK);
                continue;
            }
            continue;
        }
        // A measurement has the builder for itself: no check and no other build of it runs meanwhile.
        let overdue = all.iter().any(|ask| ask.is("alone") && now() - ask.num("at") > PATIENT);
        if !overdue && rounds.iter().all(|round| !round.alone) {
            for ask in all.iter().filter(|ask| ask.str("kind") == "job") {
                jobs.extend(begin(repo, ask, &["__job"])?.map(|child| (child, ask.str("id").to_string())));
            }
        }
        if let Some((chosen, long)) = next(repo, &all, &rounds, !jobs.is_empty(), overdue) {
            let ids: Vec<String> = chosen.iter().filter_map(|ask| again(repo, ask).ok()?.then(|| ask.str("id").to_string())).collect();
            if !ids.is_empty() {
                let words: Vec<&str> = ["__round"].into_iter().chain(ids.iter().map(String::as_str)).collect();
                let child = part(repo, Vec::new(), &words).env(turn::HAS, "1").spawn()?;
                rounds.push(Round { child, alone: chosen[0].is("alone"), long, ids, began: Instant::now() });
            }
        }
        poll(&[signal_fd()], TICK);
    })();
    for child in jobs.iter_mut().map(|(child, _)| child).chain(rounds.iter_mut().map(|round| &mut round.child)) {
        end(child);
    }
    // Who was ended by a pause or with the computer did not fail.
    for mut ask in open(repo) {
        ask["tries"] = 0.into();
        write(&file(repo, ask.str("id"), "ask"), &ask.to_string())?;
    }
    result
}

/// Since when, and what holds it where there is a line.
type Turn = (Instant, Option<File>);

thread_local! {
    static TURN: std::cell::RefCell<Option<Turn>> = const { std::cell::RefCell::new(None) };
}

fn line(repo: &Repo) -> Option<PathBuf> {
    Some(repo.slots.parent()?.join("builds"))
}

/// Whether this project had its turn long enough, and another one waits.
fn others_first(repo: &Repo) -> bool {
    TURN.with_borrow(|turn| turn.as_ref().is_some_and(|(since, _)| since.elapsed().as_secs() > SHARED)) && line(repo).is_some_and(|line| turn::others_wait(&line))
}

fn has_turn(repo: &Repo) -> bool {
    repo.caller.var_os(turn::HAS).is_some() || TURN.with_borrow(Option::is_some)
}

fn take_turn(repo: &Repo) {
    // It stands in the line for a moment each time, so that the one who has the turn sees it.
    let taken = line(repo).map_or(Ok(None), |line| turn::take(&line, "", Some(Duration::from_secs(1))));
    if let Ok(turn) = taken {
        TURN.set(Some((Instant::now(), turn)));
    }
}

/// Ends it, and what it runs, which it cleans up itself.
fn end(child: &mut Child) {
    if matches!(child.try_wait(), Ok(None)) {
        unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
        let _ = child.wait();
    }
}

/// Counts that this is begun. False when it was begun too often, which is then its answer.
fn again(repo: &Repo, ask: &Value) -> Result<bool> {
    let id = ask.str("id");
    let Some(mut ask) = load(repo, id) else { return Ok(false) };
    let tries = ask.int("tries") + 1;
    if tries > AGAIN {
        write(&file(repo, id, "said"), &format!("The builder was ended {AGAIN} times in the middle of this. Its log: {}\n", text(&repo.home.join("logs/builder.log"))))?;
        write(&file(repo, id, "end"), "1")?;
        if ask["words"][0] == "hand-in" {
            came_back(repo, &ask)?;
        }
        return Ok(false);
    }
    ask["tries"] = tries.into();
    write(&file(repo, id, "ask"), &ask.to_string())?;
    Ok(true)
}

fn begin(repo: &Repo, ask: &Value, words: &[&str]) -> Result<Option<Child>> {
    if !again(repo, ask)? {
        return Ok(None);
    }
    let said = File::create(file(repo, ask.str("id"), "said"))?;
    let words: Vec<&str> = words.iter().copied().chain([ask.str("id")]).collect();
    let mut command = part(repo, Vec::new(), &words);
    if has_turn(repo) {
        command.env(turn::HAS, "1");
    }
    Ok(Some(command.stdout(said.try_clone()?).stderr(said).spawn()?))
}

/// What goes next, and whether that takes long: short before long, while who waits moves up. None: nothing can now.
fn next<'a>(repo: &Repo, all: &'a [Value], rounds: &[Round], jobs: bool, overdue: bool) -> Option<(Vec<&'a Value>, bool)> {
    let (alone, mut tries): (Vec<&Value>, Vec<&Value>) = all.iter().filter(|ask| ask.str("kind") == "try").partition(|ask| ask.is("alone"));
    let checks = jobs || !repo.is_free("check");
    // What is short goes on while the last check before a measurement ends: nobody waits for that.
    if overdue && !checks || tries.is_empty() {
        let idle = rounds.is_empty() && !checks;
        return alone.first().filter(|_| idle).map(|one| (vec![*one], true));
    }
    // A check has a copy of its own, or waits for the next one that is free.
    if rounds.iter().any(|round| round.alone) || rounds.len() + usize::from(!repo.is_free("check")) >= PLACES.len() {
        return None;
    }
    let took = took(repo);
    let long = |ask: &Value| took.get(ask.str("command")).copied().unwrap_or(UNKNOWN);
    if let Some(other) = rounds.first() {
        // What the other one compiles now is soon there for these too.
        if !other.long && other.began.elapsed().as_secs_f64() < SLOW || !turn::room_for_two() {
            return None;
        }
        tries.retain(|ask| long(ask) <= SHORT);
    }
    if overdue {
        tries.retain(|ask| long(ask) <= SHORT);
    }
    let moment = now();
    tries.sort_by(|a, b| (long(a) - moment + a.num("at")).total_cmp(&(long(b) - moment + b.num("at"))));
    let first = *tries.first()?;
    // One with which the builder was ended goes by itself, so that no other suffers from it.
    if first.int("tries") > 0 {
        return Some((vec![first], long(first) > SHORT));
    }
    let mut chosen: Vec<&Value> = Vec::new();
    for ask in tries.into_iter().filter(|ask| ask.int("tries") == 0) {
        // Of one worker only one state of its copy at a time.
        let other = chosen.iter().any(|one| one.str("slot") == ask.str("slot") && one.str("tree") != ask.str("tree"));
        if chosen.len() < MOST && !other {
            chosen.push(ask);
        }
    }
    let slow = chosen.iter().any(|ask| long(ask) > SHORT);
    Some((chosen, slow))
}

/// How many seconds each command took last.
fn took(repo: &Repo) -> HashMap<String, f64> {
    fs::read(repo.home.join("builds/times.json")).ok().and_then(|said| serde_json::from_slice(&said).ok()).unwrap_or_default()
}

fn note_time(repo: &Repo, command: &str, seconds: f64) -> Result<()> {
    let _one = repo.lock("times", "", None)?;
    let mut all = took(repo);
    if all.len() >= 500 {
        all.clear(); // Old ones are of no use, and which are old nobody knows.
    }
    all.insert(command.into(), seconds);
    write(&repo.home.join("builds/times.json"), &json!(all).to_string())
}

// ---------------------------------------------------------------- jobs

/// One job. Its answer is written here, so that it is there also when the builder is gone.
pub(super) fn one_job(repo: &Repo, words: &Words) -> Result<()> {
    only_inside(repo)?;
    let id = words.at(0);
    let _one = repo.lock(&format!("job-{id}"), "", None)?;
    let Some(ask) = load(repo, id).filter(|_| !ended(repo, id)) else { return Ok(()) };
    let given = ask.strs("words");
    let (what, rest) = (given.first().copied().unwrap_or_default(), &given[1.min(given.len())..]);
    let bundle: i64 = rest.first().and_then(|word| word.parse().ok()).unwrap_or(0);
    let result = match what {
        "hand-in" => worker::hand_in(repo, bundle),
        "settle" => review::settle(repo, bundle),
        "fail" => review::failed(repo, bundle, &rest[1..]),
        _ => stop(format!("The builder does not know {what}.")),
    };
    let halted = matches!(result, Err(Error::Stopped(_))) || result.is_err() && paused(repo);
    let code = command::report(repo.caller, result);
    if halted {
        return Err(Error::Exit(code)); // The builder was ended, not the work: the next one begins it again.
    }
    write(&file(repo, id, "end"), &code.to_string())?;
    let _ = fs::remove_file(repo.home.join(format!("job-{id}.lock")));
    super::together::heard(repo, bundle)?;
    if what == "hand-in" && code != 0 {
        came_back(repo, &ask)?;
    }
    Ok(())
}

/// A hand-in that is not through, for a worker who may be gone.
fn came_back(repo: &Repo, ask: &Value) -> Result<()> {
    let id = ask.str("id");
    let said = fs::read_to_string(file(repo, id, "said")).unwrap_or_default();
    let bundle = ask["words"][1].as_str().and_then(|word| word.parse().ok()).unwrap_or(0);
    if worker::came_back(repo, bundle, &said, (now() - ask.num("at")) / 60.0)? {
        forget(repo, id);
    }
    Ok(())
}

// ---------------------------------------------------------------- tries

/// One command of a round and all who asked for just that.
struct Wanted<'a> {
    asks: Vec<&'a Value>,
}

/// Merges these, runs what they want, and answers each.
pub(super) fn round(repo: &Repo, words: &Words) -> Result<()> {
    only_inside(repo)?;
    let (copy, _one) = place(repo)?;
    let asks: Vec<Value> = words.given.iter().filter_map(|id| load(repo, id)).collect();
    // The last is next.
    let mut todo: Vec<Vec<Value>> = vec![asks];
    while let Some(mut asks) = todo.pop() {
        asks.retain(|ask| is_asked(repo, ask));
        if !asks.is_empty() {
            todo.extend(together(repo, &copy, asks)?);
        }
    }
    Ok(())
}

/// Answers all it can, and returns the groups that have to be built anew, each smaller than this one.
fn together(repo: &Repo, copy: &Path, asks: Vec<Value>) -> Result<Vec<Vec<Value>>> {
    let caller = repo.caller;
    prepare(repo, copy, asks[0].str("commit"), false)?;
    let mut joined: Vec<&str> = vec![asks[0].str("commit")];
    let (mut here, mut apart) = (vec![&asks[0]], Vec::new());
    for ask in &asks[1..] {
        let commit = ask.str("commit");
        if joined.contains(&commit) {
            here.push(ask);
        } else if git_ok(caller, &["merge", "-q", "--no-edit", "--no-verify", commit], copy)? {
            joined.push(commit);
            here.push(ask);
        } else {
            // It changed the same places as another one here, so it is built after them.
            if git_file(caller, copy, "MERGE_HEAD")?.exists() {
                git(caller, &["merge", "--abort"], copy)?;
            }
            apart.push(ask.clone());
        }
    }
    if joined.len() > 1 {
        let all = git(caller, &["rev-parse", "HEAD"], copy)?;
        prepare(repo, copy, &all, false)?; // With the submodules as all together want them.
    }
    live(repo, copy)?;
    let mut wanted: Vec<Wanted> = Vec::new();
    for ask in &here {
        // One that reads what its worker put there is only for that one.
        let own = ask.str("command").contains("TMPDIR");
        let same = |one: &&mut Wanted| one.asks[0].str("command") == ask.str("command") && one.asks[0].str("folder") == ask.str("folder") && (!own || one.asks[0].str("slot") == ask.str("slot"));
        match wanted.iter_mut().find(same) {
            Some(one) => one.asks.push(ask),
            None => wanted.push(Wanted { asks: vec![ask] }),
        }
    }
    let took = took(repo);
    let long = |one: &Wanted| took.get(one.asks[0].str("command")).copied().unwrap_or(UNKNOWN);
    wanted.sort_by(|a, b| long(a).total_cmp(&long(b)));
    let single = joined.len() == 1;
    let mut broken: Vec<(Vec<&Value>, String)> = Vec::new();
    run_all(repo, copy, &wanted, |one, code, said, seconds| {
        if code == 0 {
            note_time(repo, one.asks[0].str("command"), seconds)?;
        }
        if code == 0 || single || all_known(repo, &said, copy)? {
            for ask in &one.asks {
                answer(repo, ask, copy, code, &said, seconds, joined.len() - 1)?;
            }
        } else {
            broken.push((one.asks.clone(), said));
        }
        Ok(())
    })?;
    let mut next = vec![apart];
    if !broken.is_empty() {
        next.extend(split(repo, copy, &joined, &broken)?);
    }
    Ok(next)
}

/// Content that is edited in the main checkout itself, to be watched live, is as it is there. Not where somebody here changed
/// the same file in a copy.
fn live(repo: &Repo, copy: &Path) -> Result<()> {
    let direct = &repo.config().direct;
    let Some(checkout) = repo.checkout().filter(|_| !direct.is_empty()) else { return Ok(()) };
    let only: Vec<&str> = direct.iter().map(String::as_str).collect();
    let edited = crate::repo::dirty(repo.caller, &checkout, &only)?;
    if edited.is_empty() {
        return Ok(());
    }
    let changed: BTreeSet<String> = names(repo.caller, &["diff", "--name-only", &format!("{}...HEAD", repo.main)], copy)?.into_iter().collect();
    let book = repo.read()?;
    let handed: BTreeSet<&str> = book.list("tasks").iter().flat_map(|task| task.list("items")).flat_map(|item| item.strs("live")).collect();
    for name in edited.iter().filter(|name| !changed.contains(*name) || handed.contains(name.as_str())) {
        // One that goes while this looks is not there for the next one either.
        if let Err(why) = worker::put_live(repo, &checkout, copy, name) {
            repo.caller.warn(format!("agent task: {name} is built as it is on {}: {why:?}", repo.main));
        }
    }
    Ok(())
}

/// Runs each in turn, the shortest first. The first one compiles for all. What cargo runs can then go side by side, as cargo
/// itself lets only one at a time compile.
fn run_all<'a>(repo: &Repo, copy: &Path, wanted: &[Wanted<'a>], mut then: impl FnMut(&Wanted<'a>, i32, String, f64) -> Result<()>) -> Result<()> {
    let side = if wanted.iter().all(|one| one.asks[0].str("command").contains("cargo")) { SIDE } else { 1 };
    let mut running: Vec<(usize, String, Child)> = Vec::new();
    let (mut at, mut over) = (0, 0);
    let result = (|| {
        while over < wanted.len() {
            while at < wanted.len() && running.len() < if over == 0 { 1 } else { side } {
                // Who asked something newer meanwhile, or gave the copy back, needs no answer.
                let ids: Vec<&str> = wanted[at].asks.iter().filter(|ask| is_asked(repo, ask)).map(|ask| ask.str("id")).collect();
                if ids.is_empty() {
                    over += 1;
                } else {
                    let place = text(copy);
                    let words: Vec<&str> = ["__one", &place].into_iter().chain(ids.iter().copied()).collect();
                    running.push((at, ids[0].to_string(), part(repo, Vec::new(), &words).env(turn::HAS, "1").spawn()?));
                }
                at += 1;
            }
            poll(&[signal_fd()], TICK);
            stopped()?;
            let mut still = Vec::new();
            for (which, id, mut child) in std::mem::take(&mut running) {
                let Some(status) = child.try_wait()? else {
                    still.push((which, id, child));
                    continue;
                };
                over += 1;
                let run: Value = fs::read(file(repo, &id, "run")).ok().and_then(|said| serde_json::from_slice(&said).ok()).unwrap_or_default();
                let _ = fs::remove_file(file(repo, &id, "run"));
                if run.is_null() {
                    // The others go on. This one stays asked, and goes by itself the next time.
                    repo.caller.warn(format!("what ran {id} ended without an answer (code {:?}, signal {:?})", status.code(), status.signal()));
                    continue;
                }
                let log = repo.home.join("logs").join(format!("build-{id}.log"));
                let mut said = String::from_utf8_lossy(&fs::read(&log).unwrap_or_default()).into_owned();
                let _ = fs::remove_file(&log);
                if run.is("made") {
                    said = swap(&said, Path::new(run.str("made")), Path::new("$TMPDIR"));
                }
                then(&wanted[which], run.int("code") as i32, said, run.num("seconds"))?;
            }
            running = still;
        }
        Ok(())
    })();
    for (_, _, child) in &mut running {
        end(child);
    }
    result
}

/// One command of a round, in a process of its own, as each ends all that its command left behind. What it writes for its
/// worker is there for all who asked for the same.
pub(super) fn one(repo: &Repo, words: &Words) -> Result<()> {
    only_inside(repo)?;
    let (copy, id) = (PathBuf::from(words.at(0)), words.at(1));
    let all: Vec<Value> = words.given[1..].iter().filter_map(|id| load(repo, id)).collect();
    let Some(ask) = all.iter().find(|ask| ask.str("id") == id) else { return Ok(()) };
    let scratches: BTreeSet<&str> = all.iter().map(|ask| ask.str("scratch")).collect();
    let shared = tmp::of(&repo.slots, &format!("c{}", std::process::id()));
    let scratch = if scratches.len() > 1 { shared.as_path() } else { Path::new(ask.str("scratch")) };
    tmp::make(scratch);
    let wanted = swap(ask.str("command"), &repo.slot(ask.str("slot")), &copy);
    let wanted = quote(&wanted);
    // A pipe fails with what fails in it, or an error that ends in `| tail` would look like a success.
    let command = format!("export TMPDIR={}; command -v bash >/dev/null && exec bash -o pipefail -c {wanted}; exec sh -c {wanted}", quote(&text(scratch)));
    let folder = Some(copy.join(ask.str("folder"))).filter(|folder| folder.is_dir()).unwrap_or(copy);
    let log = repo.home.join("logs").join(format!("build-{id}.log"));
    let (code, _, seconds) = run_one(repo.caller, &command, &folder, repo.config().timeout_minutes as f64, &log, TRY, None)?;
    let mut run = json!({"code": code, "seconds": seconds});
    if scratches.len() > 1 {
        run["made"] = text(scratch).into();
        for to in &scratches {
            crate::copies::disk::copy_all(scratch, Path::new(to));
        }
        crate::copies::remove(scratch);
    }
    write(&file(repo, id, "run"), &run.to_string())
}

/// The same words, with one folder's name for the other's.
fn swap(said: &str, from: &Path, to: &Path) -> String {
    let (from, to) = (text(from), text(to));
    let mut parts = said.split(&from);
    let mut all = parts.next().unwrap_or_default().to_string();
    for rest in parts {
        // Copy 1 is not copy 12.
        let longer = rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        all += if longer { &from } else { &to };
        all += rest;
    }
    all
}

/// Whether all that fails here is known to fail on main as it is now. Then it is nobody's, and no reason to look further.
fn all_known(repo: &Repo, said: &str, copy: &Path) -> Result<bool> {
    let main = known::Main::read(repo, &git(repo.caller, &["rev-parse", &repo.main], copy)?)?;
    let found = findings(said, copy, repo.config().style.as_ref());
    let old = main.faults();
    let mut lines = firsts(&found.problems).map(|line| known::plain(line, copy)).peekable();
    Ok(lines.peek().is_some() && lines.all(|line| old.iter().any(|old| known::alike(old, &line))))
}

/// What failed together is built again in smaller groups. Who is surely to blame goes apart, and else each half.
/// Who got an answer is out of it, and so are their changes.
fn split(repo: &Repo, copy: &Path, joined: &[&str], broken: &[(Vec<&Value>, String)]) -> Result<Vec<Vec<Value>>> {
    let mut asks: Vec<&Value> = Vec::new();
    for ask in broken.iter().flat_map(|(asks, _)| asks) {
        if !asks.iter().any(|one| one.str("id") == ask.str("id")) {
            asks.push(ask);
        }
    }
    let mut commits: Vec<&str> = Vec::new();
    for ask in &asks {
        if !commits.contains(&ask.str("commit")) {
            commits.push(ask.str("commit"));
        }
    }
    let of = |these: &[&str]| -> Vec<Value> { asks.iter().filter(|ask| these.contains(&ask.str("commit"))).map(|ask| (*ask).clone()).collect() };
    let blamed = blame(repo, copy, joined, broken)?;
    let (ours, rest): (Vec<&str>, Vec<&str>) = commits.iter().partition(|commit| blamed.contains(**commit));
    // With the one to blame gone, which needed no answer itself, the others are fewer than before.
    if commits.len() < joined.len() && ours.is_empty() {
        return Ok(vec![of(&commits)]);
    }
    if !ours.is_empty() && !rest.is_empty() {
        // The many first, then each that broke something.
        let mut groups: Vec<Vec<Value>> = ours.iter().map(|commit| of(&[*commit])).collect();
        groups.push(of(&rest));
        return Ok(groups);
    }
    if commits.len() == 1 {
        return Ok(vec![of(&commits)]);
    }
    let (one, other) = commits.split_at(commits.len() / 2);
    Ok(vec![of(other), of(one)])
}

/// The commits whose own files the errors name.
fn blame<'a>(repo: &Repo, copy: &Path, joined: &[&'a str], broken: &[(Vec<&Value>, String)]) -> Result<BTreeSet<&'a str>> {
    let caller = repo.caller;
    let mut owners: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for commit in joined {
        let base = git(caller, &["merge-base", &repo.main, commit], copy)?;
        for name in names(caller, &["diff", "--name-only", &base, commit], copy)? {
            owners.entry(name).or_default().push(commit);
        }
    }
    let mut blamed = BTreeSet::new();
    for (_, said) in broken {
        for line in errors(said) {
            for (name, by) in &owners {
                if let ([one], true) = (&by[..], line.contains(name.as_str())) {
                    blamed.insert(*one);
                }
            }
        }
    }
    Ok(blamed)
}

/// The lines that belong to an error, not to a warning.
fn errors(said: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut inside = false;
    for line in said.lines() {
        let plain = line.trim_start();
        if plain.starts_with("error") {
            inside = true;
        } else if plain.starts_with("warning") || plain.is_empty() {
            inside = false;
        }
        if inside || ["error:", "panicked at", "FAILED", "Error:"].iter().any(|word| line.contains(word)) {
            found.push(line);
        }
    }
    found
}

/// So many lines are shown from the first error on, and at the end. All of it is in a file.
const HEAD: usize = 60;
const TAIL: usize = 60;

fn cut(said: &str) -> String {
    let lines: Vec<&str> = said.lines().map(|line| line.rsplit('\r').find(|part| !part.is_empty()).unwrap_or_default()).collect();
    if lines.len() <= HEAD + TAIL {
        return lines.join("\n");
    }
    let last = lines.len() - TAIL;
    let first = lines.iter().position(|line| line.trim_start().starts_with("error") || line.contains("panicked at") || line.contains("FAILED")).unwrap_or(last).min(last);
    let head = (first + HEAD).min(last);
    let gap = |much: usize| if much > 0 { format!("... {much} lines left out\n") } else { String::new() };
    format!("{}{}\n{}{}", gap(first), lines[first..head].join("\n"), gap(last - head), lines[last..].join("\n"))
}

fn answer(repo: &Repo, ask: &Value, copy: &Path, code: i32, said: &str, seconds: f64, others: usize) -> Result<()> {
    let id = ask.str("id");
    if !is_asked(repo, ask) {
        return Ok(()); // Taken back meanwhile.
    }
    let own = repo.slot(ask.str("slot"));
    let said = swap(said, copy, &own);
    let whole = Path::new(ask.str("scratch")).join(format!("build-{}.txt", id.get(6..14).unwrap_or(id)));
    let kept = tmp::make(Path::new(ask.str("scratch"))) && fs::write(&whole, &said).is_ok();
    let mut shown = cut(&said);
    shown += &format!("\n[{}, {seconds:.0} s{}{}]", if code == 0 { "passed".into() } else { format!("failed: code {code}") }, if others > 0 { format!(", built together with the changes of {others} more: does yours need one of theirs, then it fails at the end without it") } else { String::new() }, if kept { format!(". All of it: {}", text(&whole)) } else { String::new() });
    if code != 0 {
        let faults = known::Main::read(repo, &git(repo.caller, &["rev-parse", &repo.main], copy)?)?.faults();
        let found = findings(&said, &own, repo.config().style.as_ref());
        let old: Vec<String> = firsts(&found.problems).map(|line| known::plain(line, &own)).filter(|line| faults.iter().any(|old| known::alike(old, line))).collect();
        if !old.is_empty() {
            shown += &format!("\nNot yours, {} fails with it too:\n  {}", repo.main, old.join("\n  "));
        }
    }
    let waited = now() - ask.num("at");
    use std::io::Write;
    if let Ok(mut log) = File::options().create(true).append(true).open(repo.home.join("logs/builds.log")) {
        let _ = writeln!(log, "{}", json!({"at": now(), "slot": ask.str("slot"), "command": ask.str("command"), "code": code, "seconds": seconds.round(), "waited": waited.round(), "with": others}));
    }
    write(&file(repo, id, "said"), &(shown + "\n"))?;
    write(&file(repo, id, "end"), &code.to_string())
}

/// All that the builder tries out is stopped. What was asked stays.
pub(super) fn halt(repo: &Repo) {
    stop_running(repo, TRY);
    // It sees the pause by itself, and ends what it has begun.
    let began = Instant::now();
    while !repo.is_free("builder") && began.elapsed() < Duration::from_secs(20) {
        poll(&[signal_fd()], TICK);
    }
}
