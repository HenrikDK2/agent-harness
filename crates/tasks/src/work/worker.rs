//! The commands of a worker.

use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::builder::hand_in;
use super::checks::{keep_pictures, last_proof, rewritten, same_again, stop_orphan, take_proof, tell_made, usual_seconds, long, TIMED_OUT};
use super::copies::{ignored, last_sign, origin, own_branch, prepare, release, set_apart, settle, tidy, with_live_files};
use super::landing::{blobs, bring_in_main, commit_copy, finish, heard, land, landed, live_edits, live_files, unnamed};
use super::real::{not_to_match, shown as pictures_of};
use super::repo::{ago, beside, dearest, dirty, event, failures, find, find_mut, follow, research_first, git, git_file, git_in, me, model, names, new_task, now, quote, short, unopened, waits_for, words_from, Fields, Repo, PAGE};
use super::repo::{path as named, text};
use super::manager::same_wish;
use super::problems::talked;
use super::workflows::{flow, kind, thin};
use super::{outlive, stop, usage, Args, Error, Result};

/// Seconds. A worker without any sign of life for this long has lost its task.
pub const SILENT: f64 = 2.0 * 3600.0;
const QUIET: &str = "Write nothing but your commands: what has to be said, such as what you did not test or are unsure about, goes into `done`, `stuck` or `ask`, \
and your last message is one short line at most.";
/// Nobody has really tried before that. Those who gave up earlier all had an excuse.
const TOO_SOON: f64 = 10.0 * 60.0;

fn in_use(key: i64) -> String {
    format!("A command is already running for task {key}. Wait until that one finishes.")
}

/// The last `count` of a list.
fn last<T>(list: &[T], count: usize) -> &[T] {
    &list[list.len().saturating_sub(count)..]
}

/// The last try of a task, {} if none.
fn last_try(task: &Value) -> Value {
    task.list("tries").last().cloned().unwrap_or_else(|| json!({}))
}

fn set_last_try(task: &mut Value, key: &str, value: Value) {
    if let Some(it) = task.list_mut("tries").last_mut() {
        it[key] = value;
    }
}

/// Put a changed task back where it is in the list.
fn keep(book: &mut Value, task: &Value) -> Result<()> {
    *find_mut(book, task.id())? = task.clone();
    Ok(())
}

pub fn brief(repo: &Repo, book: &Value, task: &Value) -> Result<String> {
    let caller = repo.caller;
    let id = task.id();
    let path = repo.slot(task.text("slot"));
    let failed = failures(task);
    let tries = task.list("tries").len();
    // Tells this worker's commands from those of the one before.
    let key = if tries > 1 { format!("{id}.{tries}") } else { id.to_string() };
    let quoted = quote(&text(&path));
    let mut lines = vec![format!("TASK {id}"), QUIET.into(), String::new(), "The user said:".into()];
    lines.extend(task.strs("words").iter().map(|words| format!("  {}", words.replace('\n', "\n  "))));
    if task.is("brief") {
        lines.push("What the manager found out for you. It says how far this goes, and the user's words count above it. Is something in it not so? Do what is right, and say it in `done`:".into());
        lines.push(format!("  {}", task.str("brief").replace('\n', "\n  ")));
    }
    lines.extend(wishes(book));
    if path.join(PAGE).is_file() {
        let none = if repo.config().check.is_empty() { " There is no check yet: build its skeleton and its check first." } else { "" };
        lines.push(format!("Read {PAGE} first and keep to it. {}{none}", follow()));
    }
    if task.is("built_on") {
        lines.push("Its parts, or what it waited for. What the user said there counts here too. Do only what is still missing:".into());
        lines.extend(task.strs("built_on").iter().map(|part| format!("  {part}")));
    }
    if task.is("reference") {
        lines.push(format!("What it should look like. Open it first: {}", task.strs("reference").join(" ")));
    }
    lines.extend(pictures_of(task));
    let how = flow(task);
    let staged = !how.stages.is_empty();
    if staged {
        let others = beside(book, task);
        if !others.is_empty() {
            lines.push(format!("What the judges accepted here last. Yours has to look as if the same hand made it for the same place, so open these too: {}", others.join(" ")));
        }
    }
    if !how.work.is_empty() {
        lines.push(String::new());
        lines.push(format!("How to do this, as it is {} work:", how.name));
        lines.extend(how.work.iter().map(|each| format!("  - {each}")));
    }
    if how.name == "plan" {
        let line = |each: &Value| format!("  {}: {}", each.id(), short(each.strs("words").first().copied().unwrap_or(""), 90));
        let all = book.list("tasks");
        let ours = |each: &Value| each.get("planned_by").and_then(Value::as_i64) == Some(task.id());
        let listed: Vec<String> = all.iter().filter(|each| each.id() != task.id() && !ours(each) && !matches!(each.str("state"), "accepted" | "dropped")).map(line).collect();
        let own: Vec<String> = all.iter().filter(|each| ours(each) && each.str("state") == "open").map(line).collect();
        if !own.is_empty() {
            lines.push("Added by an earlier try of this plan. They are yours to keep, order, rewrite, or take back: agent task drop ID \"WHY\"".into());
            lines.extend(own);
        }
        lines.push("Add your tasks yourself before `done`. One that uses what another makes, or edits the same files, waits for it: agent task after ID OTHER... --needs \"WHAT\". A brief of yours you may rewrite: agent task brief ID.".into());
        if !listed.is_empty() {
            lines.push("On the list already. None of it again, and one of yours that edits the same files waits for it:".into());
            lines.extend_from_slice(last(&listed, 100));
        }
    }
    if staged {
        let stage = &how.stages.get(task.int("stage") as usize).ok_or_else(|| Error::Fault(format!("Task {id} is at a stage that its kind does not have")))?.0;
        lines.push("It is made in stages, from large to small:".into());
        lines.extend(how.stages.iter().map(|(name, what)| format!("  {name}: {what}")));
        lines.push(format!(
            "  NOW: {}. Leave what belongs to a later stage alone, as it would be made on something that still changes. Hand in as soon as this stage is right. \
             The judge says what comes next, and sends it back if you did more than this stage.",
            stage.to_uppercase()
        ));
    }
    let config = repo.config().clone();
    let checkout = repo.checkout();
    let direct: Vec<&str> = config
        .direct
        .iter()
        .map(String::as_str)
        .filter(|folder| checkout.as_ref().is_some_and(|checkout| !named(folder).ancestors().any(|each| each.file_name().is_some() && checkout.join(each).join(".git").exists())))
        .collect();
    let live: Vec<String> = match &checkout {
        Some(checkout) if !direct.is_empty() => vec![format!("   Except {}: edit those in {}", direct.join(", "), text(checkout))],
        _ => Vec::new(),
    };
    let end = [
        String::new(),
        format!("Blocked, or cannot solve it: agent task stuck {key} \"WHY\".  Must someone else decide? agent task ask {key} \"QUESTION\"."),
        format!("Do not start agents, commit to {}, use `git stash` (the user shares it), or wait for the judge. Lost? Run `agent task` in your copy.", repo.main),
    ];
    if task.is("finished") {
        let words = task.strs("words");
        let from = if task.get("done_for").is_some() { task.int("done_for") as usize } else { words.len() };
        let since = words.get(from..).unwrap_or_default();
        lines.push(String::new());
        lines.push("The work is finished. It only could not reach main at the time.".into());
        if !since.is_empty() {
            lines.push(format!("But since then the user said this, so do it first, in {}:", text(&path)));
            lines.extend(since.iter().map(|words| format!("  {}", words.replace('\n', "\n  "))));
            let also: String = task.strs("files").iter().map(|name| format!("   and {}", text(&checkout.clone().unwrap_or_default().join(named(name))))).collect();
            lines.push(format!("What the work changed: {} diff {}...{also}", git_in(&path), repo.main));
        }
        lines.extend(live);
        lines.push("Then run this and fix what it says:".into());
        lines.push(format!("  cd {quoted} && agent task done {key}"));
        lines.extend(end);
        return Ok(lines.join("\n"));
    }
    if !failed.is_empty() {
        lines.push(String::new());
        lines.push("Earlier tries failed. Do not repeat them:".into());
        lines.extend(last(&failed, 3).iter().map(|why| format!("  {}", short(why, 400))));
    }
    if task.is("sent_back") {
        let why = task.str("sent_back").replace(&text(&repo.slot("build")), &text(&path));
        let again = Regex::new(&format!(r"(agent task \w+ ){id}(\.\d+)?\b")).map_err(|why| Error::Fault(why.to_string()))?;
        let why = again.replace_all(&why, format!("${{1}}{key}")).into_owned();
        lines.push("The work was handed in, but it could not land. Your copy has all of it. Solve this:".into());
        lines.push(format!("  {}", why.replace('\n', "\n  ")));
    }
    let issues: Vec<&str> = match task.list("issues").last() {
        Some(latest) => latest.as_array().map_or(&[][..], Vec::as_slice).iter().filter_map(Value::as_str).collect(),
        None => task.strs("still"),
    };
    if task.is("issues") || task.is("still") {
        lines.push(if staged { "The judge named what is most wrong now. Fix these, the first one first, and nothing smaller:" } else { "The judge listed these. Fix every one:" }.into());
        lines.extend(issues.iter().enumerate().map(|(number, issue)| format!("  {}. {issue}", number + 1)));
    }
    let copy = path.join(".git").exists();
    let merging = copy && git_file(caller, &path, "MERGE_HEAD")?.exists();
    if merging {
        lines.push(format!("A merge of {} is half done in your copy. All that it brought belongs to others: keep it. Edit the files in conflict into one, then run `done`.", repo.main));
    }
    let begun = match (merging, copy) {
        (true, _) => "MERGE_HEAD".to_string(),
        (false, true) => origin(caller, task, &path, &repo.main)?.chars().take(12).collect(),
        _ => String::new(),
    };
    if !begun.is_empty() {
        let mut earlier: BTreeSet<String> = names(caller, &["diff", "--name-only", &begun], &path)?.into_iter().collect();
        earlier.extend(names(caller, &["ls-files", "--others", "--exclude-standard"], &path)?);
        if !earlier.is_empty() {
            lines.push(format!("Already changed in your copy, by you or by an earlier worker: {}", short(&earlier.into_iter().collect::<Vec<_>>().join(", "), 300)));
            lines.push(format!("  Look at it: {} diff {begun}   and new files: {} status. Keep only what is right and undo the rest there, as `done` takes all of it.", git_in(&path), git_in(&path)));
        }
    }
    let left_out = repo.home.join("left-out").join(id.to_string());
    let apart: Vec<&str> = task.strs("made").into_iter().filter(|name| left_out.join(named(name)).exists()).collect();
    if !apart.is_empty() {
        lines.push(format!("Written by the check or proof, so moved to {}: {}", text(&left_out), short(&apart.join(", "), 300)));
        lines.push(format!("  Part of the work? Move them back and add them: {} add FILE", git_in(&path)));
    }
    if tries > 1 {
        let changed = unnamed(repo, task, &[])?;
        if !changed.is_empty() {
            let folder = checkout.as_ref().map_or_else(|| "None".into(), |folder| text(folder));
            lines.push(format!("Changed in {folder} since this task began, by an earlier worker or by someone else: {}", short(&changed.join(", "), 300)));
        }
    }
    let saved = git(caller, &["for-each-ref", "--format=%(refname:short)", &format!("refs/heads/agent-work/{id}-*")], &repo.home)?;
    let saved: Vec<&str> = saved.split_whitespace().collect();
    if !saved.is_empty() {
        lines.push(format!("Other work saved for this task: {}", last(&saved, 6).join(" ")));
    }
    if task.is("kept") {
        lines.push(format!("Files of an earlier try that git could not save: {}", task.text("kept")));
    }
    let now_try = last_try(task);
    if now_try.is("why") {
        lines.push(format!("The new approach: {}", now_try.str("why")));
    }
    lines.push(String::new());
    lines.push(format!("1. Work in your own copy: cd {quoted}"));
    lines.extend(live.iter().map(|each| {
        format!("{each}. The proof includes them.\n   Name each one: agent task done {key} \"WHAT CHANGED\" FILE...   Did others change some there too? Add --others. Edits from before your task stay out by themselves.")
    }));
    lines.push(format!(
        "   Scratch files, such as a before and after: only in {}. It is deleted when you hand in or stop. Never copy the whole project or its builds, as that fills the disk.",
        text(&repo.scratch(task.text("slot")))
    ));
    lines.push("   Test only what you changed. Never run the check or tests of the whole project, or a measurement that keeps others from building: all of them would wait for you.".into());
    if task.is("proof") {
        lines.push(format!("2. See the problem first: agent task proof {key}      ({})", short(task.str("proof"), 120)));
        if task.is("issues") || task.is("still") {
            lines.push(format!("   Does it not show what the judge listed? Then give one that does: agent task proof {key} \"COMMAND\""));
        }
    } else {
        let pictures = if staged || !config.seen.is_empty() { ", and prints the paths of the pictures it makes:" } else { ":" };
        lines.push(format!("2. Choose a command that shows the result where the user would see it{pictures}"));
        lines.push(format!("   agent task proof {key} \"COMMAND\""));
    }
    let usual = usual_seconds(repo)?;
    let limit = if config.check.is_empty() { 0.0 } else { 60.0 * config.timeout_minutes as f64 };
    let minutes = if usual != 0.0 { usual } else { limit } / 60.0;
    let how_far = if staged {
        "Run the proof again after each change."
    } else {
        "Get the complete list of what is wrong from ONE run. Then repair all of it, each thing tried alone with the smallest command that shows it. The whole runs once more at the end, not after each repair."
    };
    lines.push(format!("3. Do all of what the user asked for, in depth, and nothing else. {how_far}"));
    if !staged {
        lines.push("   Before `done`, hold the result against every sentence above, as the judge will. One thing missing or not shown sends all of it back.".into());
    }
    let goes = if look_first(task) {
        "hands it in. The judge looks before anything is built".to_string()
    } else if config.queue {
        format!("hands it in. A builder checks it and puts it on {}", repo.main)
    } else {
        format!("runs the checks and puts it on {}", repo.main)
    };
    lines.push(format!("4. agent task done {key} \"WHAT CHANGED\"      {goes}"));
    if minutes > 1.5 && !config.queue && !look_first(task) {
        let takes = if usual != 0.0 { "takes about" } else { "may take up to" };
        lines.push(format!("   It {takes} {minutes:.0} min, and several times that while others are landing. Never stop it. Run it in the background if you can."));
    }
    lines.extend(end);
    Ok(lines.join("\n"))
}

/// How the user wants everything done. Whoever does the work or judges it has to see that, not only the manager.
fn wishes(book: &Value) -> Vec<String> {
    if !book.is("always") {
        return Vec::new();
    }
    let first = "The user wants this in ALL work here. It counts above every document of the project. What is only about managers, models or reports is not for you:";
    std::iter::once(first.to_string()).chain(book.strs("always").iter().map(|each| format!("  - {each}"))).collect()
}

/// Whether the judge sees it before it is built. A look costs a minute, and a build that is then rejected costs everyone.
/// What repairs the check is shown right by the check itself, and all others wait for it.
fn look_first(task: &Value) -> bool {
    flow(task).look == "first" && !task.is("passed") && !task.is("fault")
}

/// Whether a `done` was cut off after its work was on main. Writes to the task with this id in `book`.
pub fn landed_unseen(repo: &Repo, book: &mut Value, id: i64) -> Result<bool> {
    let mut task = find(book, id)?.clone();
    if landed(repo, &task, Some(last_try(&task).num("at")))?.is_empty() {
        return Ok(false);
    }
    release(repo, &mut task)?;
    let commits = landed(repo, &task, None)?;
    let message = task.get("said").cloned().unwrap_or_else(|| "".into());
    task["state"] = "judging".into();
    task["landed"] = commits.into();
    task["message"] = message;
    task["after"] = Value::Null;
    task["finished"] = "".into();
    task["seen"] = now().into();
    keep(book, &task)?;
    Ok(true)
}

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
    task["proven"] = proven.into();
    task["read"] = task.list("words").len().into();
    task["shaky"] = shaky.into();
    let who = me(repo.caller, book);
    let used = model(repo.caller);
    task.list_mut("tries").push(json!({"who": who, "at": now(), "why": args.why.as_deref().unwrap_or(""), "model": used}));
    let mut built_on = Vec::new();
    let needs = task.list("needs");
    for need in last(needs, 20) {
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
            format!("(DROPPED by the user, so leave it out: {})", short(part.str("dropped"), 200))
        } else if !commits.is_empty() {
            format!("(git show {})", last(&commits, 10).join(" "))
        } else {
            "(no files changed)".into()
        };
        built_on.push(format!("{}: {} {done}", part.id(), said.join(" / ")));
    }
    task["built_on"] = built_on.into();
    event(book, "start", json!({"task": task.id()}));
    Ok(())
}

fn may_start(repo: &Repo, book: &Value, task: &Value, failed: &[String], args: &Args) -> Result<()> {
    let key = task.id();
    if book.is("paused") {
        return stop(format!("Paused: {}. Report that and stop.", book.text("paused")));
    }
    if task.str("state") != "open" {
        return stop(format!("Task {key} is {}. Report that and stop.", task.str("state")));
    }
    let waits = waits_for(book, task)?;
    if !waits.is_empty() {
        let research = research_first(book, task)?.is_some_and(|id| waits.contains(&id));
        let why = if research { ": the research on how this project is built" } else { "" };
        return stop(format!("Task {key} needs {} first{why}.", waits.iter().map(i64::to_string).collect::<Vec<_>>().join(", ")));
    }
    if kind(task).is_empty() {
        return stop(format!("Nobody chose yet how task {key} is worked on. The manager does that: agent task as"));
    }
    if thin(task) {
        return stop(format!("Task {key} has no brief yet, so a worker would have to guess. The manager writes it first: agent task brief {key}"));
    }
    if too_dear(repo, book, task) {
        return stop(format!(
            "You are {}, and no middle model tried task {key} for real yet. Do not work on it. Report exactly this and stop: \
             start task {key} again with a middle model (Sonnet, Terra, Sol, Neon), or a small one (Haiku, Luna, Helium) if it is simple.",
            model(repo.caller)
        ));
    }
    if failed.len() < 2 || task.is("finished") {
        return Ok(());
    }
    let listed = failed.iter().map(|why| format!("  {}", short(why, 300))).collect::<Vec<_>>().join("\n");
    let times = failed.len();
    if locked(book, task)? {
        return stop(format!(
            "Task {key} failed {times} times:\n{listed}\nTrying again will not help. Find what is missing and add it as \
             smaller tasks: agent task add \"PART\" --as KIND --before {key}\nOnly the manager can say what is wanted? agent task ask {key} \"...\""
        ));
    }
    if !args.why.as_deref().unwrap_or("").chars().any(|c| c.is_alphanumeric() || c == '_') {
        return stop(format!("Task {key} failed {times} times:\n{listed}\nSay why, and what will be different: agent task start {key} --why \"...\""));
    }
    Ok(())
}

/// Managers start their own kind, whatever they are told. Who had the task before may go on, as another would read everything again.
fn right_provider(repo: &Repo, book: &Value, task: &Value, known: &Value) -> Result<()> {
    let caller = repo.caller;
    let mine = usage::provider(&model(caller));
    let right = usage::best(caller, known, &[]);
    let rests = known.get(mine).is_some_and(|it| !it["hours"].is_null() && it.num("hours") < usage::RESTS as f64);
    let who = me(caller, book);
    if mine.is_empty() || mine == right || right.is_empty() || who.is_empty() || manages(book, &who) {
        return Ok(());
    }
    let had = task.list("tries").iter().any(|each| each.str("who") == who);
    if !rests && (had || known.get(mine).is_some() && known[right.as_str()].num("week") - known[mine].num("week") < 2.0) {
        return Ok(());
    }
    stop(format!("You run on {mine}, and {right} has the most left ({}). Do not work on it. Report exactly this and stop: start task {} again on {right}.", usage::told(known), task.id()))
}

/// Whether this agent is the manager, or there is none yet.
fn manages(book: &Value, who: &str) -> bool {
    book.get("manager").is_none_or(|manager| manager.as_str() == Some(who))
}

/// Managers take the strongest model for everything, whatever they are told. It gets a task only after a middle one was turned down, or gave up twice.
/// Someone who works alone, or whose app gives no names, is not held up.
fn too_dear(repo: &Repo, book: &Value, task: &Value) -> bool {
    let who = me(repo.caller, book);
    if !dearest(&model(repo.caller)) || who.is_empty() || manages(book, &who) {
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

/// Every fourth failure stops the task, until the user has said something or a missing part is there.
pub fn locked(book: &Value, task: &Value) -> Result<bool> {
    let failed = failures(task).len();
    if failed == 0 || failed % 4 != 0 || task.is("finished") {
        return Ok(false);
    }
    let mut latest = task.num("helped");
    for need in task.list("needs") {
        latest = latest.max(find(book, need)?.num("closed"));
    }
    Ok(latest <= last_try(task).num("at"))
}

/// Whether someone else has the task now, by the agent's ID, or else by the try it names.
fn not_yours(repo: &Repo, book: &Value, task: &Value, key: &str) -> Result<bool> {
    let tries = task.list("tries");
    let owner = tries.last().map_or("", |each| each.str("who"));
    let number = key.split_once('.').map_or("", |(_, number)| number);
    if !number.is_empty() {
        return Ok(number != tries.len().to_string());
    }
    let who = me(repo.caller, book);
    if !owner.is_empty() && !who.is_empty() {
        return Ok(owner != who);
    }
    if tries.len() > 1 {
        let id = task.id();
        return stop(format!("Task {id} was started again. Use the number in your own instructions, behind `agent task done`. Is it {id} there too? Then stop."));
    }
    Ok(false)
}

/// The caller's running task, marked as alive.
fn mine(repo: &Repo, book: &mut Value, key: &str) -> Result<Value> {
    let task = find(book, key)?;
    let (id, state) = (task.id(), task.str("state"));
    if state != "running" {
        let next = if state == "open" { format!("Start it first: agent task start {id}") } else { "Report that and stop.".into() };
        return stop(format!("Task {id} is {state}, not running. {next}"));
    }
    if not_yours(repo, book, task, key)? {
        return stop(format!("Another worker has task {id} now. Stop here. Your work is on branch agent-work/{id}."));
    }
    let slot = repo.slot(task.text("slot"));
    if !slot.join(".git").exists() {
        return stop(format!("Your copy {} is gone. Make it again: agent task start {id}", text(&slot)));
    }
    let task = find_mut(book, key)?;
    task["seen"] = now().into();
    Ok(task.clone())
}

pub fn start(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    let known = usage::left(caller);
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
        if !who.is_empty() && !manages(book, &who) && caller.var("AGENT_DOOR").is_empty() {
            // Its commands run open.
            let fix = if caller.var("CODEX_THREAD_ID").is_empty() { "The user runs `agent harness hooks` and starts the app again." } else { "The user opens Codex once and trusts its hook with /hooks." };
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
            may_start(repo, book, &task, &failed, args)?;
            right_provider(repo, book, &task, &known)?;
            let used: HashSet<i64> = book.list("tasks").iter().filter_map(|each| each["slot"].as_i64()).collect();
            let places = repo.config().workers + book.list("tasks").iter().filter(|each| repo.finishing(each)).count() as i64;
            // A dropped task may still run its check there.
            let free = (1..=places).find(|number| !used.contains(number) && repo.is_free(&format!("done-{number}")));
            let Some(free) = free else {
                return stop(format!("All {places} places are in use. Wait until one finishes: end your turn."));
            };
            task["slot"] = free.into();
            begin(repo, book, &mut task, args)?;
        }
        // Twice wrong: start over.
        let clean = failed.len() >= 2 && failed.len() as i64 > task.int("restarted") && !task.is("finished");
        let edits = live_edits(repo)?;
        if task.get("live").is_none() {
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
    if clean {
        book = repo.change(|book| {
            find_mut(book, key)?["restarted"] = failed.len().into();
            Ok(book.clone())
        })?;
    }
    caller.say(brief(repo, &book, &task)?);
    // The room of this command was made before the copy was given out.
    if !caller.var("AGENT_DOOR").is_empty() {
        caller.say("\nYour copy can be written from your next command on, not in the one that ran `start`.");
    }
    Ok(())
}

/// A long run gives the whole list at the start, and shows at the end that all of it is right. For what lies between it is a waste, and no worker keeps to that by itself.
fn once(repo: &Repo, args: &Args) -> Result<bool> {
    let task = repo.change(|book| {
        let task = find(book, &args.id)?.clone();
        let other = args.command.as_deref().is_some_and(|command| command != task.str("proof"));
        if task.str("state") != "running" || !task.is("proof") || other || outlive::pending(repo, task.id()) {
            return Ok(None);
        }
        mine(repo, book, &args.id)?;
        Ok(Some(find(book, &args.id)?.clone()))
    })?;
    let Some(task) = task else { return Ok(false) };
    let last = last_proof(repo, &task);
    let path = repo.slot(task.text("slot"));
    if !task["before"].is_null() {
        let same = same_again(repo, &task, &path)?;
        if same.as_object().is_some_and(|same| !same.is_empty()) {
            repo.caller.say(format!(
                "Nothing changed since the last run, so it was not run again. It took {:.0} s and said:\nexit {}\n{}",
                same.num("seconds"),
                same["shown"].text("code"),
                same["shown"].str("text")
            ));
            return Ok(true);
        }
    }
    if last.num("seconds") >= long() && had_its_one(&task) {
        return stop(format!("Not run. The whole run takes {:.0} min, and this try had its one. {}", last.num("seconds") / 60.0, work_through(repo, &task, args)));
    }
    Ok(false)
}

/// A try gets one long run, however the command is written.
fn had_its_one(task: &Value) -> bool {
    last_try(task).is("full") && flow(task).stages.is_empty()
}

fn work_through(repo: &Repo, task: &Value, args: &Args) -> String {
    format!(
        "Work through ALL that it listed first, each thing tried alone with the smallest command that shows it (one test, one crate, one page). \
         Its list is still here: {}-now.log and -before.log. All of it right? Then agent task done {} \"WHAT CHANGED\", which runs the whole once more by itself.",
        text(&repo.home.join("logs").join(task.id().to_string())),
        args.id
    )
}

pub fn proof(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    if !args.here && (once(repo, args)? || outlive::attend(repo, args)?) {
        return Ok(());
    }
    let command = args.command.as_deref().unwrap_or("");
    let (task, running, first, cut) = repo.change(|book| {
        let running = find(book, &args.id)?.str("state") == "running";
        if running {
            mine(repo, book, &args.id)?;
        }
        not_to_match(book, command)?;
        let task = find_mut(book, &args.id)?;
        if !command.is_empty() && command != task.str("proof") {
            if matches!(task.str("state"), "judging" | "accepted") {
                return stop(format!("Task {} is {}. Its proof cannot change now.", task.id(), task.str("state")));
            }
            let old = task["proof"].clone();
            if task.is("proof") && task.is("tries") && !task.list("changed_proof").contains(&old) {
                task.list_mut("changed_proof").push(old);
            }
            task["proof"] = command.into();
            task["before"] = Value::Null;
            task["shaky"] = false.into();
            task["proof_failed"] = "".into();
        }
        if !task.is("proof") {
            return stop(format!("Say how to see it: agent task proof {} \"COMMAND\"", task.id()));
        }
        let first = task["before"].is_null() && matches!(task.str("state"), "running" | "open");
        let cut = if running && had_its_one(task) { long() } else { 0.0 };
        Ok((task.clone(), running, first, cut))
    })?;
    // Never where people work, as a proof may write files. A worker's runs in its copy with the live edits on top, as it will be on main.
    let mut late = first && task.is("landed");
    let mut live = Vec::new();
    let folder = if running { repo.slot(task.text("slot")) } else { repo.slots.join("base") };
    let name = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
    if running {
        if repo.is_free(&format!("done-{name}")) {
            tidy(caller, &folder)?;
        }
        let mine_now = dirty(caller, &folder, &[])?;
        if !late && first {
            late = !mine_now.is_empty() || !names(caller, &["diff", "--name-only", &format!("{}...HEAD", repo.main)], &folder)?.is_empty();
        }
        live = unnamed(repo, &task, &[])?.into_iter().filter(|name| !mine_now.contains(name)).collect();
    }
    let shown = {
        let _held = if running { repo.lock(&format!("done-{name}"), &in_use(task.id()), None)? } else { repo.lock("base", "", None)? };
        if !running {
            prepare(repo, &folder, &repo.main, false)?;
        }
        with_live_files(repo, &folder, &live, || {
            let before: BTreeSet<String> = dirty(caller, &folder, &[])?.into_iter().collect();
            let mut shown = take_proof(repo, &task, &folder, if first { "before" } else { "now" }, true, cut)?;
            shown["late"] = late.into();
            shown["live"] = if first { live[..live.len().min(10)].to_vec().into() } else { json!([]) };
            if running {
                let wrote = rewritten(caller, &folder, &before)?;
                if !wrote.is_empty() {
                    let apart = set_apart(repo, &task, &folder, &wrote)?;
                    caller.say(format!("The proof rewrote {}. Your files are as before, the new versions are in {}", wrote[..wrote.len().min(20)].join(", "), text(&apart)));
                }
            }
            Ok(shown)
        })?
    };
    let code = shown.int("code") as i32;
    if cut != 0.0 && code == TIMED_OUT {
        caller.say(format!("{}\nStopped: this try had its one long run. {}", shown.str("text"), work_through(repo, &task, args)));
        return Err(Error::Exit(TIMED_OUT));
    }
    repo.change(|book| {
        if running && last_proof(repo, &task).num("seconds") >= long() {
            set_last_try(find_mut(book, &args.id)?, "full", true.into());
        }
        let own = find_mut(book, &args.id)?;
        own["proven"] = (code == 0).into();
        own["shown"] = json!({"pictures": shown["pictures"], "at": now()});
        if first {
            own["before"] = shown.clone();
        }
        Ok(())
    })?;
    let made = if running { tell_made(repo, &task)? } else { String::new() };
    caller.say(format!("{}  exit {code}  in {}\n{}{made}", if first { "BEFORE" } else { "NOW" }, text(&folder), shown.str("text")));
    if shown.is("pictures") {
        let mut open = shown.strs("pictures");
        open.extend(task.strs("reference"));
        caller.say(format!("Open: {}", open.join(" ")));
    }
    if late {
        caller.say("You had already changed something, so this does not show how it was. The judge is told.");
    } else if shown.is("live") {
        caller.say(format!("Live files had already changed, by you or someone else: {}. The judge is told.", shown.strs("live").join(", ")));
    } else if first && code == 0 && !shown.is("pictures") {
        caller.say("It already succeeds, so it proves little. Prefer a command that fails until the task is done.");
    }
    Ok(())
}

fn quoted(names: &[String]) -> String {
    names.iter().map(|name| quote(name)).collect::<Vec<_>>().join(" ")
}

pub fn done(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    let checkout = repo.checkout();
    let (mut said, mut files, mut others) = (args.text().to_string(), args.files.clone(), args.others);
    let task = repo.read()?;
    let task = find(&task, &args.id)?;
    let resumed = said.is_empty() && task.is("finished");
    if resumed {
        // Everything was said the first time.
        said = task.text("finished");
        files = task.strs("files").iter().map(|name| checkout.as_ref().map_or_else(|| name.to_string(), |folder| text(&folder.join(named(name))))).collect();
        others = true;
    }
    let trailer = Regex::new(r"(?im)^\s*co-authored-by:.*\n?").map_err(|why| Error::Fault(why.to_string()))?;
    let mut message = trailer.replace_all(&words_from(caller, &said)?, "").trim().to_string();
    if message.is_empty() {
        return stop("Say what changed.");
    }
    let mut task = repo.change(|book| mine(repo, book, &args.id))?;
    let new = heard(repo, &task)?;
    if !new.is_empty() {
        return stop(new);
    }
    // It takes out of the copy what was changed while it ran, and only what it said tells that.
    if outlive::pending(repo, task.id()) {
        return stop(format!("Your proof still runs, or you have not read what it said. This waits for it and shows it: agent task proof {}   Then `done` again.", args.id));
    }
    let key = task.id();
    let path = repo.slot(task.text("slot"));
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    task["called"] = args.id.as_str().into();
    if kind(&task) == "plan" {
        let book = repo.read()?;
        let there: Vec<&str> = book.list("tasks").iter().filter(|each| each.str("state") != "dropped").filter_map(|each| each.strs("words").first().copied()).collect();
        let named = Regex::new("agent task add +\"([^\"]+)\"").map_err(|why| Error::Fault(why.to_string()))?;
        let missing: Vec<String> = named
            .captures_iter(&message)
            .filter(|found| !there.iter().any(|each| same_wish(&found[1], each)))
            .take(10)
            .map(|found| format!("  {}", short(&found[1], 100)))
            .collect();
        if !missing.is_empty() {
            return stop(format!("These tasks are only written down, not added. Run their lines, then `done` again:\n{}", missing.join("\n")));
        }
    }
    // The judge could not run it.
    let scratch = Regex::new(&format!(r"\bscratch-{}\b", task.text("slot"))).map_err(|why| Error::Fault(why.to_string()))?;
    if flow(&task).result == "words" && scratch.is_match(task.str("proof")) {
        return stop(format!(
            "Your proof reads your scratch folder, which is deleted when you hand in. Write what it needs into the command itself, or put it in your copy. Then: agent task proof {} \"COMMAND\", and `done` again.",
            args.id
        ));
    }
    let staged = !flow(&task).stages.is_empty();
    if look_first(&task) && staged && !task.is("proof") {
        return stop(format!("The judge has to see it. Give a command that makes pictures of it and prints their paths: agent task proof {} \"COMMAND\"", args.id));
    }
    let queue = repo.config().queue;
    // It would stop the others in the same build.
    if (queue && !look_first(&task) || staged && look_first(&task)) && task.is("proof") && !task.is("proven") {
        return stop(format!("The proof has not succeeded in your copy yet. Run it, then `done` again: agent task proof {}", args.id));
    }
    let shown = if task.is("shown") { task["shown"].clone() } else { json!({"pictures": [], "at": 0}) };
    let reference: Vec<String> = last(&task.strs("reference"), 6).iter().map(|each| each.to_string()).collect();
    let ours: Vec<String> = shown.strs("pictures").iter().map(|each| each.to_string()).collect();
    let mut unseen = unopened(caller, &reference, 0.0).unwrap_or_default();
    unseen.extend(unopened(caller, &ours, shown.num("at")).unwrap_or_default());
    if !unseen.is_empty() {
        return stop(format!(
            "You did not look at these. Open each one, then hold yours against the picture and the user's words. Not right yet? Go on with it. Right? Run the same `done` again:\n  {}",
            unseen.join("\n  ")
        ));
    }
    let _done = repo.lock(&format!("done-{name}"), &in_use(key), None)?;
    let _finish = repo.lock(&format!("finish-{name}"), "", None)?;
    tidy(caller, &path)?;
    lost_stashes(repo, &task)?;
    let live = live_files(repo, &mut task, &files, resumed)?;
    if resumed {
        let edits = live_edits(repo)?;
        if !edits.is_empty() {
            let new: Vec<String> = unnamed(repo, &task, &live)?.into_iter().filter(|name| edits.get(name) != task["live_now"].get(name)).collect();
            if !new.is_empty() {
                let listed: Vec<String> = new.iter().take(40).map(|name| quote(name)).collect();
                let all: Vec<String> = live.iter().chain(&new).cloned().collect();
                return stop(format!(
                    "These live files changed since this work was finished:\n  {}\nYours? agent task done {id} \"WHAT CHANGED\" {} --others\nSomeone else's? agent task done {id} \"WHAT CHANGED\" {} --others",
                    listed.join("\n  "),
                    quoted(&all),
                    quoted(&live),
                    id = args.id
                ));
            }
        }
    }
    let left = unnamed(repo, &task, &live)?;
    if !left.is_empty() && !others {
        let listed: Vec<String> = left.iter().take(40).map(|name| quote(name)).collect();
        return stop(format!(
            "These live files changed since you began, and you did not name them:\n  {}\nYours? Name them behind the message. All of them someone else's? Add --others.",
            listed.join("\n  ")
        ));
    }
    let kept = match &checkout {
        Some(folder) if !live.is_empty() => blobs(caller, folder, &live)?,
        _ => Map::new(),
    };
    // In case it has to wait.
    repo.change(|book| {
        let own = find_mut(book, key)?;
        own["said"] = message.as_str().into();
        own["files"] = live.clone().into();
        own["blobs"] = kept.into();
        own["waited"] = now().into();
        Ok(())
    })?;
    if task.is("by_people") {
        message.push_str(&format!(" ({}: already committed by the user or another task)", task.strs("by_people").join(", ")));
    }
    own_branch(repo, &task, &path, true)?;
    not_ignored(repo, &task, &path)?;
    commit_copy(repo, &mut task, &path, &message)?;
    talked(repo, &task);
    let changed: Vec<String> = names(caller, &["diff", "--name-only", &format!("{}...HEAD", repo.main)], &path)?.into_iter().filter(|name| repo.people_see(name)).collect();
    let seen = blobs(caller, &path, &changed)?;
    // Changed after the judges said yes.
    if task.is("passed") && task.get("saw").is_some_and(|saw| saw.as_object() != Some(&seen)) {
        repo.change(|book| {
            find_mut(book, key)?["passed"] = false.into();
            Ok(())
        })?;
        task["passed"] = false.into();
    }
    // No kind is a way around the judge for what people see.
    let look = look_first(&task) || !task.is("passed") && (!seen.is_empty() || live.iter().any(|name| repo.people_see(name)));
    if look && hand_in(repo, &mut task, &path, &message, &left, &live, true)? {
        caller.say(format!(
            "Task {key} is handed in, and the judge looks at it next. Stop, but stay available: you may get the next stage, as you know the work."
        ));
        return Ok(());
    }
    if queue && hand_in(repo, &mut task, &path, &message, &left, &live, false)? {
        caller.say(format!(
            "Task {key} is handed in. A builder checks it together with other work and puts it on {}. Stop, and do not wait for it.",
            repo.main
        ));
        return Ok(());
    }
    let result = land(repo, &mut task, &path, &message, &live)?;
    finish(repo, &task, &path, &message, &result, Some(&left), "")?;
    caller.say("Stop.");
    Ok(())
}

/// Python's `Path.suffix`.
fn suffix(path: &Path) -> Option<&OsStr> {
    path.extension().filter(|end| !end.is_empty())
}

/// Whether a file of this sort is the folder itself or under it, among the first 2000 found there.
fn holds(folder: &Path, sorts: &HashSet<OsString>) -> bool {
    let fits = |path: &Path| suffix(path).is_some_and(|end| sorts.contains(end));
    let mut open: Vec<PathBuf> = vec![folder.to_path_buf()];
    let mut left = 2000;
    if fits(folder) {
        return true;
    }
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(next).into_iter().flatten().flatten() {
            if left == 0 {
                return false;
            }
            left -= 1;
            if fits(&entry.path()) {
                return true;
            }
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                open.push(entry.path());
            }
        }
    }
    false
}

/// A new file that git ignores works in the copy, but never reaches main. Say so once.
fn not_ignored(repo: &Repo, task: &Value, path: &Path) -> Result<()> {
    let caller = repo.caller;
    let mut known: HashSet<String> = task.strs("ignored").into_iter().map(String::from).collect();
    if let Some(checkout) = repo.checkout() {
        known.extend(ignored(caller, &checkout)?);
    }
    let kinds: HashSet<OsString> = known.iter().filter_map(|name| named(name).file_name().map(OsStr::to_os_string)).collect();
    let sources: HashSet<OsString> = names(caller, &["ls-files"], path)?.iter().filter_map(|name| suffix(&named(name)).map(OsStr::to_os_string)).collect();
    // Another `target` or `__pycache__` is no news. A folder `build` with source files in it is.
    let cache = |name: &str| {
        let folder = path.join(named(name));
        let own = folder.file_name().unwrap_or_default();
        own == "__pycache__"
            || named(name).file_name().is_some_and(|last| kinds.contains(last)) &&(own == "node_modules" || folder.join("CACHEDIR.TAG").exists() || !holds(&folder, &sources))
    };
    let new: Vec<String> = ignored(caller, path)?.into_iter().filter(|name| !known.contains(name) && !cache(name)).collect();
    if new.is_empty() {
        return Ok(());
    }
    repo.change(|book| {
        let own = find_mut(book, task.id())?;
        for key in ["ignored", "skipped"] {
            own.list_mut(key).extend(new.iter().map(|name| Value::from(name.as_str())));
        }
        Ok(())
    })?;
    stop(format!("Git ignores these new files, so they will not land: {}\nPart of the work? {} add -f FILE. Either way, run the same `done` again.", short(&new.join(", "), 600), git_in(path)))
}

/// All copies share the user's stash, so `git stash pop` in one of them takes it.
fn lost_stashes(repo: &Repo, task: &Value) -> Result<()> {
    let listed = git(repo.caller, &["stash", "list", "--format=%H"], &repo.here)?;
    let left: Vec<&str> = listed.split_whitespace().collect();
    let gone: Vec<&str> = task.strs("stashes").into_iter().filter(|each| !left.contains(each)).collect();
    if gone.is_empty() {
        return Ok(());
    }
    repo.change(|book| {
        find_mut(book, task.id())?["stashes"] = left.clone().into();
        Ok(())
    })?;
    let back: Vec<String> = gone.iter().map(|each| format!("  git stash store -m 'given back' {each}")).collect();
    stop(format!(
        "Something the user stashed is gone since you began. Did you run `git stash pop` or `drop`? Then take those edits out of your copy, and give it back:\n{}\nThen, or if it was not you, run the same `done` again.",
        back.join("\n")
    ))
}

pub fn still_unsaved(repo: &Repo, live: &[String]) -> String {
    let folder = repo.checkout().map_or_else(|| "None".into(), |folder| text(&folder));
    format!("Not saved, and still in {folder}, from this task or from someone else: {}. Say so in your report. Undo only what you surely changed yourself.", short(&live.join(", "), 600))
}

pub fn stuck(repo: &Repo, args: &Args) -> Result<()> {
    if args.ended {
        ended(repo, args)
    } else {
        give_back(repo, args, "open")
    }
}

/// The manager frees a task whose worker is gone. That is not a failed try.
fn ended(repo: &Repo, args: &Args) -> Result<()> {
    let over = repo.change(|book| {
        let task = find(book, &args.id)?;
        let id = task.id();
        if task.str("state") != "running" || repo.worker_slot().is_some_and(|slot| slot != 0) {
            return stop(format!("Task {id} is {}. Only the manager frees a running task, and not from a worker's copy.", task.str("state")));
        }
        outlive::leave(repo, id)?;
        let begins = format!("running-{id}-");
        let notes: Vec<PathBuf> =
            fs::read_dir(repo.home.join("logs")).into_iter().flatten().flatten().filter(|entry| entry.file_name().to_string_lossy().starts_with(&begins)).map(|entry| entry.path()).collect();
        for note in &notes {
            stop_orphan(note);
        }
        let alive = |note: &PathBuf| {
            fs::metadata(note).is_ok_and(|seen| {
                let changed = seen.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map_or(0.0, |since| since.as_secs_f64());
                seen.len() > 0 || now() - changed < 10.0
            })
        };
        if notes.iter().any(alive) {
            return stop(format!("Task {id} still runs a check or proof, so its worker is there."));
        }
        let over = landed_unseen(repo, book, id)?;
        if !over {
            let mut task = find(book, id)?.clone();
            release(repo, &mut task)?;
            set_last_try(&mut task, "ended", args.text().into());
            task["state"] = "open".into();
            task["sent"] = 0.into();
            keep(book, &task)?;
            event(book, "silent", json!({"task": id}));
        }
        Ok(over)
    })?;
    let what = if over { format!("Its work is already on {} and waits for the judge.", repo.main) } else { "Freed. Its work is kept for the next worker.".into() };
    repo.caller.say(format!("{what} Now run: agent task"));
    Ok(())
}

pub fn ask(repo: &Repo, args: &Args) -> Result<()> {
    if args.only == "wish" && repo.worker_slot().is_some_and(|slot| slot != 0) {
        return stop("The manager knows what the user wants. Ask without --only.");
    }
    give_back(repo, args, "asking")
}

fn tool_missing(words: &str) -> bool {
    Regex::new(r"(?i)^\W*tool missing\b").is_ok_and(|begins| begins.is_match(words))
}

fn give_back(repo: &Repo, args: &Args, state: &str) -> Result<()> {
    let caller = repo.caller;
    let words = words_from(caller, args.text())?;
    // Looked at before the list is held, as it reads the list itself.
    let book = repo.read()?;
    let unsaved = match find(&book, &args.id) {
        Ok(task) if task.str("state") == "running" => unnamed(repo, task, &[])?,
        _ => Vec::new(),
    };
    let (ran, saved, task) = repo.change(|book| {
        let mut task = find(book, &args.id)?.clone();
        let id = task.id();
        let now_state = task.str("state").to_string();
        if !(matches!(now_state.as_str(), "running" | "open") || now_state == "asking" && state == "asking" && !args.only.is_empty()) {
            return stop(format!("Task {id} is {now_state}."));
        }
        let elsewhere = repo.worker_slot().is_some_and(|slot| slot != 0 && task["slot"].as_i64() != Some(slot));
        if elsewhere || now_state == "running" && not_yours(repo, book, &task, &args.id)? {
            return stop(format!("Task {id} is not yours."));
        }
        let ran = now_state == "running";
        let who = me(caller, book);
        let managed = !book["manager"].is_null() && book.str("manager") != who && book["manager"] != "";
        if state == "open" && ran && !tool_missing(&words) && managed {
            let tried = now() - last_try(&task).num("at");
            if tried < TOO_SOON {
                return stop(format!(
                    "Not accepted. You had task {id} for {:.0} min, and nobody has really tried before {}. Go on with it now:\n\
                     \x20 Something is slow or was cut off? Run it with `agent task proof`. It goes on without you, and the same command again shows the result.\n\
                     \x20 Others build or measure? Do the parts that need no quiet computer first.\n\
                     \x20 A document asks for the Editor, a window or a live connection? Leave that out, and say so in `done`.\n\
                     \x20 Too large? Do the most important part completely, hand it in, and say what is left.\n\
                     \x20 The project's tools cannot do it: `stuck` with \"TOOL MISSING: ...\". Someone else must decide: agent task ask",
                    tried / 60.0,
                    (TOO_SOON / 60.0) as i64
                ));
            }
        }
        task["kept"] = "".into();
        release(repo, &mut task)?;
        let saved = if task.is("kept") { task.text("kept") } else { format!("branch agent-work/{id}") };
        task["state"] = state.into();
        task["finished"] = "".into();
        if state == "asking" {
            let shown = keep_pictures(repo, &words, &repo.here, &format!("{id}-question"), &|_| true)?;
            let open = if shown.is_empty() { String::new() } else { format!("  Open: {}", shown.join(" ")) };
            task["question"] = format!("{words}{open}").into();
            task["only"] = args.only.as_str().into();
            task["put"] = 0.into();
            keep(book, &task)?;
        } else if tool_missing(&words) {
            // No failed try: the tool comes first, and then this goes on.
            keep(book, &task)?;
            let wish = format!("Task {id} cannot be made well with what the project has. Make the tool for it, or improve the closest one, so that it is good and cheap for all work of this sort. {words}");
            let tool = new_task(book, &wish, "", false, json!({"kind": "feature", "asked_by": id})).id();
            let tasks = book.list_mut("tasks");
            if let Some(at) = tasks.iter().position(|each| each.id() == tool) {
                let made = tasks.remove(at);
                let before = tasks.iter().position(|each| each.id() == id).unwrap_or(tasks.len());
                tasks.insert(before, made);
            }
            let task = find_mut(book, id)?;
            task.list_mut("needs").push(tool.into());
            set_last_try(task, "ended", format!("Waits for the tool of task {tool}.").into());
            event(book, "tool missing", json!({"task": id}));
        } else {
            if !task.is("tries") {
                task.list_mut("tries").push(json!({"who": who, "at": now(), "why": ""}));
            }
            let before = last_try(&task).text("failed");
            let failed = [before.as_str(), words.as_str()].iter().filter(|each| !each.is_empty()).copied().collect::<Vec<_>>().join("; ");
            set_last_try(&mut task, "failed", failed.into());
            keep(book, &task)?;
            event(book, "stuck", json!({"task": id}));
        }
        Ok((ran, saved, task))
    })?;
    if ran && !unsaved.is_empty() {
        caller.say(still_unsaved(repo, &unsaved));
    }
    if !ran {
        caller.say("Saved. Were you told to start this task? Then stop. The manager runs: agent task");
        return Ok(());
    }
    talked(repo, &task);
    let next = if state == "asking" { "Others continue while that is decided." } else { "Someone will take a new approach." };
    caller.say(format!("Saved. The work so far is in {saved}. {next} Stop."));
    Ok(())
}
