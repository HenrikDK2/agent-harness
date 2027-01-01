//! `start`: whether a task may begin, and its copy.

use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use agent_base::provider::Provider;
use agent_walls::hooks;

use super::titles;
use super::copies::{ignored, last_sign, settle};
use super::landing::{bring_in_main, live_edits};
use super::repo::{ago, dearest, event, failures, find, find_mut, research_first, git, me, model, never, now, quote, short, waits_for, Fields, Repo};
use super::repo::text;
use super::workflows::{kind, thin};
use super::{checks, climb, signal_fd, stop, stopped, usage, Args, Caller, Error, Result};
use super::done::landed_unseen;
use super::claim::{last_try, keep, last, set_last_try, in_use, SILENT};
use super::brief::brief;
use super::builder::list_watch;
use super::control::not_begun;
use super::steps::begun_before;
use super::give_back::tool_for;

/// Words of a part without the line that each later answer begins.
fn answers_joined(words: &str) -> String {
    let mut pieces = vec![String::new()];
    for (at, line) in words.split('\n').enumerate() {
        if at > 0 && (line.starts_with("The user answered: ") || line.starts_with("The manager decided: ")) {
            pieces.push(String::new());
        } else if at > 0 {
            pieces.last_mut().into_iter().for_each(|piece| piece.push('\n'));
        }
        pieces.last_mut().into_iter().for_each(|piece| piece.push_str(line));
    }
    pieces.iter().map(|each| short(each, 200)).collect::<Vec<_>>().join(" ")
}

fn begin(repo: &Repo, book: &mut Value, task: &mut Value, args: &Args) -> Result<()> {
    let finished = task.is("finished");
    let (proven, shaky) = (finished && task.is("proven"), finished && task.is("shaky"));
    task["state"] = "running".into();
    task["seen"] = now().into();
    task["sent"] = 0.into();
    task["first"] = 0.into();
    task["proven"] = proven.into();
    task["read"] = task.list("words").len().into();
    task["verdict_waits"] = 0.into();
    task["shaky"] = shaky.into();
    let who = me(repo.caller, book);
    let (used, effort) = climb::ran_on(repo.caller);
    task.list_mut("tries").push(json!({"who": who, "at": now(), "why": args.why.as_deref().unwrap_or(""), "model": used, "effort": effort}));
    let mut built_on = Vec::new();
    let needs = task.list("needs");
    // A tool of the manager's that it was put behind.
    let tools: Vec<Value> = task.list("behind").iter().filter(|id| !needs.contains(id) && id.as_i64().and_then(|id| find(book, id).ok()).is_some_and(|other| tool_for(task, other))).cloned().collect();
    for need in last(needs, 20).iter().chain(&tools) {
        let part = find(book, need)?;
        if part.is("fault") {
            continue;
        }
        let words = part.strs("words");
        let first = words.first().copied().unwrap_or("");
        let later = last(words.get(1..).unwrap_or_default(), 4);
        let said: Vec<String> = std::iter::once(&first).chain(later).map(|words| answers_joined(words)).collect();
        let commits = part.strs("landed");
        let done = if part.str("state") == "dropped" {
            // A tool that is not made is no part that is left out.
            let what = if tool_for(task, part) { "NO TOOL is made for this" } else { "DROPPED by the user, so leave it out" };
            format!("({what}: {})", short(part.str("dropped"), 200))
        } else if !commits.is_empty() {
            format!("(git show {})", last(&commits, 10).join(" "))
        } else {
            "(no files changed)".into()
        };
        let mut said = said.join(" / ");
        if tool_for(task, part) && part.str("state") != "dropped" {
            let made = part.str("message");
            said = format!("the tool made for this, use it: {}", if made.is_empty() { said } else { short(made, 300) });
        }
        built_on.push(format!("{}: {said} {done}", part.id()));
    }
    task["built_on"] = built_on.into();
    crate::outline::begun(book, task);
    event(book, "start", json!({"task": task.id()}));
    Ok(())
}

pub(crate) fn may_start(repo: &Repo, book: &Value, task: &Value, failed: &[String], args: &Args, continuing: bool) -> Result<()> {
    let key = task.id();
    if book.is("paused") {
        return stop(format!("Paused: {}. Report that and stop.", book.text("paused")));
    }
    if task.is("grouped") {
        return stop(format!("Task {key} is in group {}. Start the group.", task.int("grouped")));
    }
    if task.str("state") != "open" {
        return stop(format!("Task {key} is {}. Report that and stop.", task.str("state")));
    }
    if not_begun(book, task) {
        let only = if book["finish"].is("these") { "one goal first, and this waits" } else { "only begun work finished" };
        return stop(format!("Task {key} is not started: the user wants {only}. They ask for it? agent task pause \"THEIR WORDS\" --finish {key}"));
    }
    let waits = waits_for(book, task)?;
    if !waits.is_empty() {
        let research = research_first(book, task)?.is_some_and(|id| waits.contains(&id));
        let why = if research { Some("the research on how this project is built".to_string()) } else { crate::real::lift(&crate::outline::Outlines::of(book), task, &waits)? };
        let outline = || (!crate::outline::waiting(book, task).is_empty()).then(|| "its outline is not approved yet (every outline of its pictures needs its yes), and this starts by itself once it is".to_string());
        let why = why.or_else(outline).map_or(String::new(), |why| format!(": {why}"));
        return stop(format!("Task {key} needs {} first{why}.", waits.iter().map(i64::to_string).collect::<Vec<_>>().join(", ")));
    }
    if kind(task).is_empty() {
        return stop(format!("Nobody chose yet how task {key} is worked on. The manager does that: agent task as"));
    }
    if let Some(why) = crate::outline::refused(book, task) {
        return stop(format!("{why}\nThe manager does that. Report this and stop."));
    }
    if thin(task) {
        return stop(format!("Task {key} has no brief yet, so a worker would have to guess. The manager writes it first: agent task brief {key}"));
    }
    if never(&model(repo.caller)) {
        return stop(format!(
            "You are {}, which the user wants never used. Do not work on it. Report exactly this and stop: start task {key} again on the model that `agent task` names.",
            model(repo.caller)
        ));
    }
    if too_dear(repo, book, task) {
        return stop(format!(
            "You are {}, and no middle model tried task {key} for real yet. Do not work on it. Report exactly this and stop: \
             start task {key} again with a middle model (Sonnet, Sol, Neon), or a small one (Haiku, Luna, Terra, Helium) if it is simple.",
            model(repo.caller)
        ));
    }
    if task.is("finished") {
        return Ok(());
    }
    let listed = failed.iter().map(|why| format!("  {}", short(why, 300))).collect::<Vec<_>>().join("\n");
    let times = failed.len();
    if locked(book, task)? {
        // A tool task can be at the end before anyone started it: the tools made before it took every step.
        let how = if times == 0 { "follows tools that fell short".to_string() } else { format!("failed {times} times:\n{listed}") };
        return stop(format!(
            "Task {key} {how}\nTrying again will not help. Find what is missing and add it as \
             smaller tasks: agent task add \"PART\" --as KIND --before {key}\nOnly the manager can say what is wanted? agent task ask {key} \"...\""
        ));
    }
    if continuing || times < 2 || climb::step(task).nearer {
        return Ok(());
    }
    if !args.why.as_deref().unwrap_or("").chars().any(|c| c.is_alphanumeric() || c == '_') {
        return stop(format!("Task {key} failed {times} times:\n{listed}\nSay why, and what will be different: agent task start {key} --why \"...\""));
    }
    Ok(())
}

/// Managers start their own kind, whatever they are told. Only the very worker who had the task before may go on: another
/// one reads everything again on any provider, also after a failure.
fn right_provider(repo: &Repo, book: &Value, task: &Value, known: &Value, continuing: bool) -> Result<()> {
    let caller = repo.caller;
    if let Some(mine) = usage::switched(caller) {
        return stop(format!("{mine} is switched off by the user. Do not work on it. Report exactly this and stop: start task {} again on {}.", task.id(), usage::instead(caller, &[])));
    }
    let used = if continuing { climb::ran_on(caller).0 } else { model(caller) };
    let mine = usage::provider(&used);
    let right = usage::best(caller, known, &[]);
    let right = if climb::big(book, task) && !right.is_empty() {
        usage::for_group(caller, known, &right).0.name().to_string()
    } else {
        right
    };
    let rests = known.get(mine).is_some_and(usage::rests);
    let who = me(caller, book);
    if continuing && rests {
        return stop(format!("{mine} is resting. Report that and stop."));
    }
    if mine.is_empty() || mine == right || right.is_empty() || who.is_empty() || manages(book, &who) {
        return Ok(());
    }
    let had = task.list("tries").iter().any(|each| each.str("who") == who);
    if !rests && (had || usage::near(known, mine, &right)) {
        return Ok(());
    }
    stop(format!("You run on {mine}, and {right} is next ({}). Do not work on it. Report exactly this and stop: start task {} again on {right}.", usage::told(known), task.id()))
}

/// Whether this agent is the manager, or there is none yet.
fn manages(book: &Value, who: &str) -> bool {
    book.get("manager").is_none_or(|manager| manager.as_str() == Some(who))
}

/// Managers take the strongest model for everything, whatever they are told. It gets a task only after a middle one was turned down, or gave up twice.
/// Someone who works alone, or whose app gives no names, is not held up.
fn too_dear(repo: &Repo, book: &Value, task: &Value) -> bool {
    let who = me(repo.caller, book);
    if climb::big(book, task) && task.is("dearest") || !dearest(&model(repo.caller)) || who.is_empty() || manages(book, &who) || climb::step(task).level >= climb::STRONGER {
        return false;
    }
    let weight: i32 = task
        .list("tries")
        .iter()
        .filter(|each| each.is("failed") && each.is("model") && !dearest(each.str("model")))
        .map(|each| if each.str("failed").starts_with("the judge said") || each.str("failed").starts_with("the user said") { 2 } else { 1 })
        .sum();
    weight < 2
}

/// The judge said no too often, or the strongest model gave up too: the task stops, until the user has said something or
/// a missing part is there.
pub fn locked(book: &Value, task: &Value) -> Result<bool> {
    if task.is("finished") || crate::unjudged::off(book) {
        return Ok(false);
    }
    let mut latest = task.num("helped").max(task.num("another_method")).max(climb::progress(task));
    for need in task.list("needs") {
        let need = find(book, need)?;
        if need.str("state") == "accepted" {
            latest = latest.max(need.get("first_closed").and_then(Value::as_f64).unwrap_or_else(|| need.num("closed")));
        }
    }
    if task.num("enough_stopped") > latest || climb::refused_out(task, latest) {
        return Ok(true);
    }
    let step = climb::step_since(task, task.num("another_method"));
    Ok(climb::circles(task, latest) || step.end && (latest == 0.0 || latest < last_try(task).num("at")))
}

/// A worker on the very model that was to be left is sent back at once, where its maker has a stronger one: once for each
/// step, as the user may not have it.
fn send_off(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    let why = repo.change(|book| {
        let task = find(book, &args.id)?;
        let (key, step, who) = (task.id(), climb::step(task), me(caller, book));
        let ready = task.str("state") == "open" && !task.is("finished") && !book.is("paused") && !not_begun(book, task) && waits_for(book, task)?.is_empty() && !locked(book, task)?;
        let worker = !who.is_empty() && !manages(book, &who);
        let asked = step.level >= climb::STRONGER && !step.nearer && !climb::top(&step.model) && task["sent_off"].as_u64() != Some(step.level as u64);
        if !(ready && worker && asked && !step.model.is_empty() && climb::ran_on(caller).0 == step.model && climb::certain(caller)) {
            return Ok(None);
        }
        find_mut(book, key)?["sent_off"] = step.level.into();
        let model = step.model;
        Ok(Some(format!("You are {model}, and task {key} failed on it. Do not work on it. Report exactly this and stop: start task {key} again on a stronger model than {model}, effort xhigh.")))
    })?;
    why.map_or(Ok(()), stop)
}

/// What helps an Antigravity agent of T3 Code, which has a settings folder of its own: the hooks are put into it here,
/// as T3 can make a new one at any time. None for any other agent.
fn in_t3_antigravity(caller: &Caller) -> Option<String> {
    let settings = PathBuf::from(caller.var_os(Provider::Google.folder_names().1)?);
    // An agent of another app that such an agent started has the variable too.
    let other = [Provider::Codex, Provider::Claude].iter().any(|app| !caller.var(app.session_var()).is_empty());
    if other || settings.parent() != Some(&hooks::t3_antigravity(&caller.home())) {
        return None;
    }
    let _ = hooks::link_t3(&caller.home(), &settings);
    let file = settings.join("config/hooks.json");
    Some(if std::fs::read_to_string(&file).is_ok_and(|said| said.contains("harness guard")) {
        "The hook is in place now. Start a new agent for this task.".into()
    } else {
        format!("{} does not have the harness's guard: the user runs `agent harness hooks`, then start a new agent for this task.", file.display())
    })
}

/// Held by the worker while it waits for a verdict. The kernel lets go of it when that worker is gone.
fn verdict_lock(id: i64) -> String {
    format!("verdict-{id}")
}

/// Whether the worker of this task waits for the judge and then goes on, so it is not for another one.
pub(crate) fn awaited(repo: &Repo, task: &Value) -> bool {
    let Some(last) = task.list("tries").last() else { return false };
    if !matches!(task.str("state"), "judging" | "open") {
        return false;
    }
    // Keep ownership while the worker issues the next wait command.
    let retrying = !last.is("verdict_interrupted") && task.int("verdict_waits") < VERDICT_WAITS as i64 && now() - last.num("verdict_at") < 30.0;
    retrying || !repo.is_free(&verdict_lock(task.id()))
}

fn before_verdict(task: &Value) -> bool {
    task.str("state") == "judging" || matches!(task.str("state"), "queued" | "building") && !task.is("passed")
}

/// How long one command of an app may take, less a little.
const VERDICT: Duration = Duration::from_secs(9 * 60);
const VERDICT_WAITS: u64 = 4;
const WARM: f64 = 55.0 * 60.0;

/// The last try that handed work in and can still use its context.
pub(crate) fn returning_try(task: &Value) -> Option<&Value> {
    let last = task.list("tries").last()?;
    let handed = task.num("waited").max(last.num("verdict_at")).max(last.num("at"));
    let sent_back = last.str("failed").starts_with("the judge said") || last.is("sent_back") || last.str("ended").starts_with("All before ");
    (task.str("state") == "open" && sent_back && !last.is("verdict_interrupted") && now() - handed < WARM).then_some(last)
}

/// `agent task wait ID` ends with the verdict, or asks the worker to wait again.
pub fn after_verdict(repo: &Repo, args: &Args) -> Result<()> {
    let book = repo.read()?;
    let task = find(&book, &args.id)?;
    let (key, who) = (task.id(), me(repo.caller, &book));
    if !who.is_empty() && last_try(task).str("who") != who {
        return stop(format!("Task {key} is not yours. Report that and stop."));
    }
    let _held = repo.lock(&verdict_lock(key), "Another command already waits for this verdict.", None)?;
    let tried = task.list("tries").len();
    #[cfg(feature = "for-tests")]
    let duration = repo.caller.var("AGENT_TEST_MINUTES").parse::<f64>().ok().map_or(VERDICT, |minutes| Duration::from_secs_f64(minutes * 60.0));
    #[cfg(not(feature = "for-tests"))]
    let duration = VERDICT;
    let end = Instant::now() + duration;
    let mut changed = list_watch(repo)?;
    // Through the door this runs outside the room, and it has to end when the worker's command does.
    let asker = agent_walls::room::ASKER.load(Ordering::Relaxed);
    let gone = || checks::poll(&[asker], 0)[0];
    let interrupted = || -> Result<bool> {
        let signal = stopped();
        if signal.is_err() || gone() {
            repo.change(|book| {
                let task = find_mut(book, key)?;
                if task.list("tries").len() == tried {
                    set_last_try(task, "verdict_interrupted", true.into());
                }
                Ok(())
            })?;
            signal?;
            return Ok(true);
        }
        Ok(false)
    };
    let task = loop {
        if interrupted()? {
            return Ok(());
        }
        let book = repo.read()?;
        let task = find(&book, &args.id)?;
        if book.is("paused") {
            return stop(format!("Paused: {}. Report that and stop.", book.text("paused")));
        }
        if task.list("tries").len() != tried || !before_verdict(task) {
            break task.clone();
        }
        if task["verdict_waits"].as_u64().unwrap_or_default() >= VERDICT_WAITS {
            return stop("No verdict after four waits. End your turn.");
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            let waits = repo.change(|book| {
                let task = find_mut(book, key)?;
                if task.list("tries").len() != tried || !before_verdict(task) {
                    return Ok(None);
                }
                let waits = task["verdict_waits"].as_u64().unwrap_or_default() + 1;
                task["verdict_waits"] = waits.into();
                set_last_try(task, "verdict_at", now().into());
                Ok(Some(waits))
            })?;
            match waits {
                None => continue,
                Some(waits) if waits < VERDICT_WAITS => return stop(format!("No verdict yet ({waits}/{VERDICT_WAITS}). Run again now: agent task wait {key}")),
                Some(_) => return stop("No verdict after four waits. End your turn."),
            }
        }
        checks::poll(&[changed.as_raw_fd(), signal_fd(), asker], left.as_millis() as i32 + 1);
        while matches!(changed.read(&mut [0; 4096]), Ok(1..)) {}
    };
    if interrupted()? {
        return Ok(());
    }
    if task.list("tries").len() == tried {
        match task.str("state") {
            "open" => return go_on(repo, &Args { id: args.id.clone(), ..Args::default() }, Some(tried)),
            "accepted" | "queued" | "building" => {
                let queued = if task.str("state") == "accepted" { "" } else { " and queued for the builder" };
                repo.caller.say(format!("Task {key} is accepted{queued}. End your turn."));
                return Ok(());
            }
            _ => {}
        }
    }
    stop(format!("Task {key} is {}. Report that and stop. Details: agent task show {key}", task.str("state")))
}

pub fn start(repo: &Repo, args: &Args) -> Result<()> {
    if find(&repo.read()?, &args.id).is_ok_and(|task| awaited(repo, task)) {
        return stop(format!("The worker of task {} waits for the judge and goes on by itself. Start it for nobody: end your turn.", args.id));
    }
    go_on(repo, args, None)
}

fn go_on(repo: &Repo, args: &Args, waited: Option<usize>) -> Result<()> {
    if waited.is_none() {
        send_off(repo, args)?;
    }
    let caller = repo.caller;
    let known = usage::known(caller); // The manager's `agent task` asks. Here the worker waits for its instructions.
    let over = repo.change(|book| {
        let task = find(book, &args.id)?.clone();
        let over = task.str("state") == "running" && now() - last_sign(repo, &task)? > SILENT && landed_unseen(repo, book, task.id())?;
        Ok(over.then(|| task.id()))
    })?;
    if let Some(id) = over {
        return stop(format!("The work of task {id} is already on {} and waits for the judge. Report that and stop.", repo.main));
    }
    let (mut task, key, failed, tries, same, clean) = repo.change(|book| {
        let mut task = find(book, &args.id)?.clone();
        let (key, tries) = (task.id(), task.list("tries").len());
        let failed: Vec<String> = failures(&task).into_iter().map(String::from).collect();
        let who = me(caller, book);
        if waited.is_none() && awaited(repo, &task) {
            return stop(format!("The worker of task {key} waits for the judge and goes on by itself. End your turn."));
        }
        if waited.is_some_and(|tried| tried != tries || task.str("state") != "open" || last_try(&task).str("who") != who) {
            return stop(format!("Task {key} moved on. End your turn."));
        }
        let continuing = waited.is_some() || who.starts_with("thread:") && returning_try(&task).is_some_and(|last| last.str("who") == who);
        if !who.is_empty() && !manages(book, &who) && caller.var("AGENT_DOOR").is_empty() {
            // Its commands run open.
            let fix = if caller.var(Provider::Codex.session_var()).is_empty() { "The user runs `agent harness hooks` and starts the app again." } else { "The user opens Codex once and trusts its hook with /hooks." };
            let fix = in_t3_antigravity(caller).unwrap_or_else(|| fix.into());
            return stop(format!("Not started: the harness's hook did not put this command into the closed room, so nothing would keep you out of main. {fix}"));
        }
        let other = book.list("tasks").iter().find(|each| each.str("state") == "running" && each.id() != key && !who.is_empty() && last_try(each).str("who") == who);
        if let Some(other) = other {
            return stop(format!(
                "Your ID already has task {}. Did you not start that one? Then all agents here share one ID. Say so once, and start again: \
                 agent task init --shared\nIs it yours? Finish it first: agent task",
                other.id()
            ));
        }
        if crate::wrap::away::is_away(&task) {
            return stop(format!("Task {key} runs on another machine, so it is not started here. Run this in the background and end your turn: agent task wait"));
        }
        let same = task.str("state") == "running";
        if same {
            let mut quiet = now() - last_sign(repo, &task)?;
            let slot = repo.slot(task.text("slot"));
            if !slot.join(".git").exists() && repo.is_free(&format!("done-{}", task.text("slot"))) {
                quiet = SILENT; // That start was cut off before there was a copy.
            }
            let owner = last_try(&task).text("who");
            if !(!who.is_empty() && owner == who || repo.worker_slot() == task["slot"].as_i64()) {
                if quiet < SILENT {
                    let here = if !who.is_empty() && !owner.is_empty() { String::new() } else { format!("\nIs that you? Then go on in your copy: cd {} && agent task", quote(&text(&slot))) };
                    return stop(format!("Another worker has task {key} (last sign of life {} ago). Report that and stop.{here}", ago(now() - quiet)));
                }
                if book.is("paused") {
                    return stop(format!("Paused: {}. Report that and stop.", book.text("paused")));
                }
                event(book, "silent", json!({"task": key}));
                set_last_try(&mut task, "ended", "went silent".into());
                begin(repo, book, &mut task, args)?;
            }
        } else {
            if crate::wrap::held(book, &task) {
                return stop(format!("Not begun: the project is wrapping up, and only known faults are worked on now. Is task {key} one? agent task as fix {key}. To stop wrapping up: agent task resume"));
            }
            may_start(repo, book, &task, &failed, args, continuing)?;
            if task.is("group") {
                let ids = crate::group::members(&task);
                let ordered = crate::group::order(book, &ids)?;
                if ordered.len() != ids.len() {
                    return stop(format!("Group {key} has members waiting on other tasks. See: agent task show {key}"));
                }
                task["group"] = json!(ordered);
                crate::group::mark_look(book, &mut task)?;
            }
            let before = begun_before(repo, book, &task)?;
            if !before.is_empty() {
                let before = before.iter().map(i64::to_string).collect::<Vec<_>>().join(", ");
                return stop(format!("Task {key} is new, and begun work waits for its place: {before}. Report that and stop.\nThe manager starts those first. The user wants {key} now? agent task tell {key} \"THEIR WORDS\""));
            }
            if continuing && !task.is("finished") && !task.is("group") {
                let step = climb::step(&task);
                let last = last_try(&task);
                if climb::stronger_due(&task, &step) && (step.model.is_empty() || step.model == last.str("model")) {
                    return stop(format!("Task {key} needs a stronger model. Report that and stop. Details: agent task show {key}"));
                }
            }
            right_provider(repo, book, &task, &known, continuing)?;
            let used: HashSet<i64> = book.list("tasks").iter().filter_map(|each| each["slot"].as_i64()).collect();
            // The first copy that nobody keeps. A dropped task may still run its check in one.
            // A worker still in its turn resumes even if another task took its place while the builder had the work.
            let free = (waited.is_some() || repo.free_places(book) > 0).then(|| (1..1000).find(|number| !used.contains(number) && repo.is_free(&format!("done-{number}")))).flatten();
            let Some(free) = free else {
                return stop(format!("All {} places are in use. Wait until one finishes: end your turn.", repo.config().workers));
            };
            task["slot"] = free.into();
            begin(repo, book, &mut task, args)?;
        }
        let clean = !task.is("group") && !continuing && failed.len() >= 2 && failed.len() as i64 > task.int("restarted") && !task.is("finished");
        let mut edits = live_edits(repo)?;
        if task.get("live").is_none() {
            // What an earlier try left unsaved and did not hand in may still be this task's.
            for (name, old) in task.get("waved").and_then(Value::as_object).into_iter().flatten().filter(|(name, _)| edits.contains_key(*name)).collect::<Vec<_>>() {
                if old.is_null() {
                    edits.shift_remove(name);
                } else {
                    edits.insert(name.clone(), old.clone());
                }
            }
            task["live"] = edits.into();
        }
        if !same {
            task["live_now"] = live_edits(repo)?.into();
        }
        let listed = git(caller, &["stash", "list", "--format=%H"], &repo.here)?;
        let stashes = match task.get("stashes") {
            Some(before) if same => before.clone(),
            _ => listed.split_whitespace().collect::<Vec<_>>().into(),
        };
        task["stashes"] = stashes;
        keep(book, &task)?;
        Ok((task, key, failed, tries, same, clean))
    })?;
    let copy = (|| -> Result<Value> {
        {
            let _done = repo.lock(&format!("done-{}", task.text("slot")), &in_use(key), None)?;
            settle(repo, &task, clean, same)?;
            if task.is("group") && (!same || task.get("group_merge").is_none()) {
                task["group_merge"] = crate::group::hand_in::merge(repo, &task)?;
            }
            // Main may be why, and then the conflict must be here to be solved.
            if task.is("sent_back") && !same {
                let base = git(caller, &["rev-parse", &repo.main], &repo.here)?;
                let slot = repo.slot(task.text("slot"));
                match bring_in_main(repo, &mut task, &slot, &base) {
                    Err(Error::Stop(_)) => {}
                    other => other?,
                }
            }
        }
        match fs::create_dir(repo.scratch(task.text("slot"))) {
            Err(why) if why.kind() != std::io::ErrorKind::AlreadyExists => return Err(why.into()),
            _ => {}
        }
        let before = ignored(caller, &repo.slot(task.text("slot")))?;
        repo.change(|book| {
            let own = find_mut(book, key)?;
            if task.is("group") {
                own["group_merge"] = task["group_merge"].clone();
            }
            own["ignored"] = match own.get("ignored") {
                Some(known) if same => known.clone(),
                _ => before.into(),
            };
            if own.str("state") != "running" {
                // Dropped meanwhile.
                return stop(format!("Task {key} is {}. Report that and stop.", own.str("state")));
            }
            Ok(book.clone())
        })
    })();
    let mut book = match copy {
        Ok(latest) => latest,
        Err(why) => {
            if task.list("tries").len() == tries {
                return Err(why); // The task was already this worker's, and still is.
            }
            repo.change(|book| {
                let task = find_mut(book, key)?;
                if task.str("state") != "running" {
                    return stop(format!("Task {key} is {}. Report that and stop.", task.str("state")));
                }
                task["state"] = "open".into();
                task["slot"] = Value::Null;
                task.list_mut("tries").truncate(tries);
                Ok(())
            })?;
            return Err(why);
        }
    };
    let kept = repo.scratch(format!("kept-{}", task.id()));
    if kept.exists() {
        let _ = std::fs::rename(kept, repo.scratch(task.text("slot")).join("earlier"));
    }
    if clean {
        book = repo.change(|book| {
            find_mut(book, key)?["restarted"] = failed.len().into();
            Ok(book.clone())
        })?;
    }
    if titles::listed(caller) {
        let job = repo.change(|book| {
            let task = find(book, key)?.clone();
            Ok(titles::take(caller, book, &[task.id()], titles::title(&task), false))
        })?;
        if let Some(job) = job {
            titles::apart(job);
        }
    }
    caller.say(brief(repo, &book, &task)?);
    // The room of this command was made before the copy was given out.
    if !caller.var("AGENT_DOOR").is_empty() {
        caller.say("\nYour copy is writable only from your next command on.");
    }
    Ok(())
}
