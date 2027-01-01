//! The manager's screen.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

const TELL_EVERY: f64 = 20.0 * 60.0;
const WAKE: f64 = TELL_EVERY;

use super::builder::{start_builder, start_daily};
use super::copies::last_sign;
use super::landing::in_the_way;
use super::problems;
use super::stuck;
use super::repo::{ago, find, find_mut, first_in_line, me, now, short, Fields, Repo, CONFIG, DAY};
use super::setup::protect;
use super::usage;
use super::workflows::{flow, kind_names};
use super::{Args, Result};
use super::steps::{drawn, next_steps, overloaded, unfinished};
use super::kept;
use super::repair::improve;
use super::read::{finished, joined, tasks, same};
use super::brief::brief;
use super::wishes::labelled;
use super::printed;
use super::titles;
use super::slim;
use super::control::left;

// ---------------------------------------------------------------- the manager's screen

/// The lead's text, whole. A lead that still has it gets two lines.
const HELP: &str = concat!(
    "Told to start or judge? Run only that. Otherwise YOU ARE THE MANAGER: turn user wishes into tasks and doubt every result. ",
    "Use a scout for code and web. Never edit, build or test.\n\n",
    "Did the user write? Save their words, then run `agent task`:\n",
    "  new:  agent task add \"...\" \"...\" --as KIND  (one per result. KIND: agent task as)\n",
    "  must not wait: add it alone, with --top\n",
    "  Five open tasks? Related files form groups.\n",
    "  about a task, an answer, \"still wrong\":  agent task tell ID \"...\"\n",
    "  no longer wanted:  agent task drop ID \"...\"\n",
    "  stop all running work:  agent task pause \"...\"   finish it, start no other:  add --finish\n",
    "  the end goal, or /goal:  agent task goal \"...\"   how they always want it:  agent task always \"...\"\n",
    "  a picture for the feel:  agent task feel PICTURE\n",
    "  \"you are the manager\":  save nothing, just begin\n",
    "  \"open the editor\":  agent task open \"THEIR WORDS\" -- COMMAND\n",
    "  Words with $, quotes or backticks: agent task tell ID - <<'EOF'   or: agent task add - --as KIND <<'EOF'"
);
const HELP_AGAIN: &str = "YOU ARE THE MANAGER (told to start or judge a task? Run only that): never edit, build or test, doubt every result, save the user's words first. All of it again: agent task help";
/// Printed once to each lead, as the whole text is.
const CLOSING: &str = "end your turn. Never poll or wait. Write no text between tool calls. Nothing to tell the user, and they wrote nothing? Then reply only `Working`. Run `agent task` again when a worker, the judge or the user writes.";

/// The standing wishes as the manager sees them, all of them, each with its mark.
fn standing_wishes(book: &Value) -> Option<(String, String)> {
    let always: Vec<String> = book.strs("always").iter().map(|each| format!("  - {}", labelled(book, each))).collect();
    let marked = book.get("always_for").and_then(Value::as_object).is_some_and(|marks| !marks.is_empty());
    let whom = if marked { "for you, and for everyone you start unless a mark says otherwise" } else { "for you and everyone you start" };
    (!always.is_empty()).then(|| (standing_name(&always), format!("ALWAYS, {whom}:\n{}", always.join("\n"))))
}

/// The name under which the list of standing wishes is noted as printed: another list is another text.
fn standing_name(always: &[String]) -> String {
    let mut sum = DefaultHasher::new();
    always.hash(&mut sum);
    format!("always {:x}", sum.finish())
}

/// Where the manager's own files go, as a worker's brief says it.
fn kept_rule(repo: &Repo) -> String {
    let folder = kept::folder(repo);
    let short = folder.strip_prefix(repo.caller.home()).map(|rest| Path::new("~").join(rest));
    format!("  Keep files in {}/ID/, not beside the project.", short.as_deref().unwrap_or(&folder).display())
}

/// `agent task help`: all the lead was told once.
pub fn help(repo: &Repo, _args: &Args) -> Result<()> {
    let caller = repo.caller;
    let wishes = repo.change(|book| {
        printed::had(caller, book, "lead");
        Ok(standing_wishes(book).map(|(name, list)| {
            printed::had(caller, book, &name);
            list
        }))
    })?;
    caller.say(HELP);
    // Not on the first screen: the start texts grow no longer.
    caller.say("  The user says an app does not work or is not to be used: agent usage off NAME");
    caller.say(kept_rule(repo));
    caller.say(format!("\nDo all steps now, then {CLOSING}"));
    if let Some(list) = wishes {
        caller.say(format!("\n{list}"));
    }
    Ok(())
}

/// Whether somebody else started this agent for a part of their work: a subagent of any app, or a thread of T3 below another.
fn helps(caller: &crate::Caller, book: &Value, who: &str) -> bool {
    let led = !matches!(book.str("manager"), "") && book.str("manager") != who;
    !caller.var("AGENT_ID").is_empty() || led && who.starts_with(agent_base::DELEGATED)
}

pub fn manage(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    if let Some(from) = crate::wrap::away::here(&repo.read()?) {
        let id = from.text("task");
        caller.say(format!("This machine does task {id} of another list, and nothing else. About it: agent task show {id}. Hand it in with done, stuck or ask."));
        return Ok(());
    }
    protect(repo)?;
    let known = usage::left(caller);
    let mut said = Vec::new();
    let mut lead = String::new();
    let mut settle = None;
    crate::refactor::advance(repo)?;
    let screen = repo.change(|book| {
        let who = me(caller, book);
        let slot = repo.worker_slot();
        let own = tasks(book)
            .iter()
            .find(|task| {
                task.str("state") == "running"
                    && match slot {
                        Some(slot) => task.get("slot").is_some_and(|it| same(it, slot)),
                        None => !who.is_empty() && task.list("tries").last().is_some_and(|last| last.str("who") == who),
                    }
            })
            .map(|task| (task.id(), task.list("tries").last().map_or(String::new(), |last| last.str("who").to_string())));
        if let Some((id, by)) = &own {
            if !who.is_empty() && !by.is_empty() && *by != who {
                said.push(format!("Another worker has task {id} now. Stop here, and change nothing more in this folder."));
                return Ok(None);
            }
            let task = find_mut(book, id)?;
            task["read"] = task.list("words").len().into();
        }
        if own.is_some() || slot.is_some() {
            match &own {
                Some((id, _)) => {
                    said.push(brief(repo, book, find(book, id)?)?);
                    if let Some(mine) = usage::switched(caller) {
                        said.push(format!("\n{mine} is switched off by the user. Hand in what you have, then stop. The next one runs on {}.", usage::instead(caller, &[])));
                    }
                }
                None => said.push("Your task is finished or was given back. Stop.".into()),
            }
            if own.is_some() && slot.is_none() {
                said.push("\nYou did not start this task, but a helper of yours did? Then all of you share one ID. Say so once: agent task init --shared".into());
            }
            return Ok(None);
        }
        // The shared rules send everyone here. A helper that became the lead would lock out the one the user talks to.
        if helps(caller, book, &who) {
            said.push("You are a helper, and no task here is yours. Do only what you were told, and leave this list alone.".into());
            return Ok(None);
        }
        lead = who.split(':').next().unwrap_or("").to_string();
        book["manager"] = who.into();
        // The hooks know it by these.
        book["sessions"] = json!(crate::repo::sessions(caller).into_iter().map(|(_, key)| key).collect::<Vec<_>>());
        if repo.known.get() {
            improve(repo, book)?;
        }
        crate::wrap::tidy_later(repo, book)?;
        kept::later(repo, book)?;
        settle = titles::put_away(caller, book);
        slim::add(caller);
        let (mut open, mut groups) = (0, 0);
        let held: Vec<i64> = tasks(book).iter().filter_map(|task| match task.str("state") {
            "held" => Some(task.id()),
            "open" => {
                if crate::group::editable(task) {
                    groups += 1;
                } else {
                    open += 1;
                }
                None
            }
            _ => None,
        }).collect();
        for id in held {
            let waits: Vec<String> = find(book, id)?.strs("waits").iter().map(|name| name.to_string()).collect();
            let (unsaved, busy) = in_the_way(repo, &waits)?;
            if unsaved.is_empty() && busy.is_empty() {
                let task = find_mut(book, id)?;
                let queue = repo.config().queue && !task.is("files"); // Then it needs no worker any more.
                open += usize::from(!queue);
                task["state"] = if queue { "queued" } else { "open" }.into();
                task["sent"] = 0.into();
                task["queued"] = now().into();
                first_in_line(book, id);
            }
        }
        let put: Vec<String> = tasks(book)
            .iter()
            .filter(|task| task.str("state") == "asking" && task.is("only") && now() - task.num("put") < DAY)
            .map(|task| format!("  {}: {}{}", task.text("id"), short(&task.text("question"), 200), crate::steps::choices(task)))
            .collect();
        if open >= crate::group::MIN || open > 0 && groups > 0 {
            crate::group::automatic(repo, book)?;
        }
        let (mut steps, locked) = next_steps(repo, book, &known)?;
        if repo.config().style.is_some() {
            let count = crate::checks::style_count(&repo.known(book));
            if count > 0 {
                steps.push(format!("Style faults on {}: {count}.", repo.main));
            }
        }
        steps.extend(crate::refactor::steps(repo, book)?);
        steps.extend(stay_awake(repo, book));
        steps.extend(kept::step(book));
        let again = locked || printed::had(caller, book, "lead");
        let always = match standing_wishes(book) {
            Some((name, list)) if !printed::had(caller, book, &name) => list,
            Some(_) => "ALWAYS: your standing wishes from the first screen still count (agent task help shows them).".into(),
            None => String::new(),
        };
        let mut running = Vec::new();
        for task in tasks(book).iter().filter(|task| task.str("state") == "running") {
            let how = if crate::wrap::away::is_away(task) {
                format!("on another machine for {}", ago(task["away"].num("at")))
            } else if repo.finishing(task) {
                "in its last check".into()
            } else {
                format!("active {} ago", ago(last_sign(repo, task)?))
            };
            running.push(format!("{} ({how})", task.text("id")));
        }
        said.extend(crate::wrap::away::late(book));
        let away = !crate::wrap::away::gone(book).is_empty();
        let states: Vec<String> = tasks(book).iter().filter(|task| !task.is("told") && !task.is("grouped")).map(|task| task.str("state").to_string()).collect();
        Ok(Some(Screen {
            away,
            steps,
            running,
            states,
            put,
            any: !tasks(book).is_empty(),
            goal: if book.is("goal") { book.text("goal") } else { String::new() },
            always,
            again,
            paused: book.text("paused"),
            unjudged: book.text("unjudged"),
            finishing: book.is("finish").then(|| (book["finish"].text("words"), left(book))),
            unfinished: unfinished(book)?,
        }))
    })?;
    if let Some(job) = settle {
        titles::apart(job);
    }
    if screen.is_some() && caller.var("AGENT_ID").is_empty() {
        stuck::note(repo);
    }
    if let Some(text) = stuck::said(repo) {
        caller.say(text);
    }
    for line in said {
        caller.say(line);
    }
    let Some(Screen { away, mut steps, running, states, put, any, goal, always, again, paused, unjudged, finishing, unfinished }) = screen else { return Ok(()) };
    caller.say(if again { HELP_AGAIN } else { HELP });
    if !again {
        caller.say(kept_rule(repo));
    }
    start_daily(repo)?;
    let cut_off = start_builder(repo)?;
    if !cut_off.is_empty() {
        steps.push(format!("The builder stopped in the middle, and was started again. It said:\n{cut_off}"));
    }
    let has = |state: &str| states.iter().any(|each| each == state);
    if away && steps.is_empty() {
        steps.push("Your one step: run `agent task wait` in the background, then end your turn.".into());
    } else if running.is_empty() && steps.is_empty() && (has("queued") || has("building")) {
        steps.push("Nobody works now, but the builder does. Run this in the background, as it ends when there is something for you: agent task wait".into());
    }
    // No work stops because of it.
    if caller.var_os("AGENT_ID").is_none_or(|id| id.is_empty()) {
        match problems::step(repo, &lead) {
            Ok(step) => steps.extend(step),
            // Also the note of it may fail, as on a full disk.
            Err(why) => {
                let _ = problems::crashed(caller, "agent task", &["problems.rs".into(), format!("{:?}", why.kind())]);
            }
        }
    }
    let counts: Vec<String> = ["running", "queued", "building", "judging", "open", "asking", "held", "accepted"]
        .iter()
        .filter(|state| has(state))
        .map(|state| format!("{} {state}", states.iter().filter(|each| each == state).count()))
        .collect();
    if states.iter().all(|state| state == "accepted" || state == "dropped") {
        caller.say(format!(
            "\nKINDS: {} (what each is for: agent task as). Simple? `small`. Too large or vague? `plan`. Nobody knows if it can work? `answer`.",
            kind_names()
        ));
    }
    let counts = counts.join(", ");
    if let Some(line) = crate::refactor::save(repo, false)? {
        caller.say(format!("\n{line}"));
    }
    caller.say(format!("\nNow: {}", if !counts.is_empty() { &counts } else if any { "nothing open" } else { "no tasks yet" }));
    if let Some(line) = unfinished {
        caller.say(line);
    }
    if !goal.is_empty() {
        caller.say(format!("GOAL: {goal}"));
    }
    if !always.is_empty() {
        caller.say(always);
    }
    if repo.unsaved.get() {
        caller.say(format!("{CONFIG} has edits that are not on {}, so they do not count yet. Ask the user to commit them.", repo.main));
    }
    if !paused.is_empty() {
        caller.say(if paused.contains("init --main") {
            "PAUSED until step 1 is done. Start no workers.".into()
        } else {
            format!("PAUSED: {paused}\nStart no workers. Finish the steps below, then stop. They want to go on? agent task resume")
        });
    } else if let Some((words, left)) = finishing {
        let left = match left.len() {
            0 => "none left".to_string(),
            count => format!("{count} left: {}", joined(&left)),
        };
        caller.say(format!("ONLY FINISHING: {words} ({left}). Nothing else starts until the user says: agent task resume"));
    }
    if !unjudged.is_empty() {
        caller.say(format!("NO JUDGES: {unjudged}. Start none. What passes the check counts."));
    }
    if !put.is_empty() {
        caller.say(format!("The user was asked this already, so do not repeat it. All else goes on without the answer. When it comes: agent task tell ID \"ANSWER\"\n{}", put.join("\n")));
    }
    if !running.is_empty() {
        if let Some(why) = overloaded(repo.caller, running.len()) {
            // Once: that nothing new is offered says it from then on.
            if !repo.change(|book| Ok(printed::had(repo.caller, book, why)))? {
                caller.say(format!("{why}, so no new workers now. Those that run finish sooner."));
            }
        }
        caller.say(format!(
            "Running: {}\n  One stopped without `done`, `stuck` or `ask`? Tell it to run one. Is it gone? agent task stuck ID \"WHY\" --ended",
            running.join(", ")
        ));
    }
    for (number, step) in steps.iter().enumerate() {
        caller.say(format!("\n{}. {step}", number + 1));
    }
    if !again {
        let so = if steps.is_empty() { "Nothing for you to do. So" } else { "Do all steps now, then" };
        caller.say(format!("\n{so} {CLOSING}"));
    } else if steps.is_empty() {
        caller.say("\nNothing for you to do: end your turn.");
    } else {
        caller.say("\nThen end your turn.");
    }
    Ok(())
}

/// What the manager's screen shows of the list.
struct Screen {
    /// Whether tasks are on other machines.
    away: bool,
    steps: Vec<String>,
    running: Vec<String>,
    /// Of all the user was not told about.
    states: Vec<String>,
    put: Vec<String>,
    any: bool,
    goal: String,
    always: String,
    again: bool,
    paused: String,
    /// The user's words for `judges off`.
    unjudged: String,
    /// The user's words for `pause --finish`, and the tasks still left of it.
    finishing: Option<(String, Vec<i64>)>,
    unfinished: Option<String>,
}

pub(crate) fn first_words(task: &Value, limit: usize) -> String {
    short(task.strs("words").first().copied().unwrap_or(""), limit)
}

/// A line of the summary, as the manager can pass it on: no task number.
fn passed_on(task: &Value, now_so: &str, pictures: &[String]) -> String {
    let words = task.strs("words");
    let mut line = format!("- {}", first_words(task, 80));
    // What was asked and decided on the way is no news to them.
    if let Some(later) = words.iter().skip(1).rev().find(|each| !each.starts_with("Asked: ")) {
        line += &format!(" (and later: {})", short(later, 80));
    }
    if !now_so.is_empty() {
        line += &format!(": {now_so}");
    }
    for each in pictures {
        line += &format!(" ![]({each})");
    }
    line
}

/// What changed since the user last heard of it, also work on its way: (lines, accepted tasks). Nothing when it is too early or nothing changed.
pub(crate) fn summary(repo: &Repo, book: &Value) -> Result<Option<(Vec<String>, Vec<i64>)>> {
    let all = tasks(book);
    let reported = if book.is("reported") { book.num("reported") } else { all.iter().map(|task| task.num("added")).min_by(f64::total_cmp).unwrap_or(0.0) };
    let since = reported.max(now() - DAY);
    let ready: Vec<&Value> = all.iter().filter(|task| task.str("state") == "accepted" && !task.is("told") && flow(task).result != "words").collect();
    let works = all.iter().any(|task| matches!(task.str("state"), "running" | "queued" | "building" | "judging"));
    if works && now() - since < TELL_EVERY {
        return Ok(None);
    }
    let made: Vec<&Value> = all.iter().filter(|task| matches!(task.str("state"), "queued" | "building" | "judging") && task.num("queued") > since).collect();
    let back: HashSet<String> = book.list("events").iter().filter(|each| each.str("kind") == "judged" && !each.is("yes") && each.num("at") > since).map(|each| each.text("task")).collect();
    let mut names: Vec<String> = fs::read_dir(repo.home.join("pictures")).map_or(Vec::new(), |found| found.flatten().map(|each| each.file_name().to_string_lossy().into_owned()).collect());
    names.sort();
    let mut lines = Vec::new();
    let mut shown = 0;
    let proven = |task: &Value| task.get("after").map_or(Vec::new(), |after| after.strs("pictures").iter().map(|each| each.to_string()).collect());
    let mut add = |title: &str, some: &[&Value], says: &dyn Fn(&Value) -> String, pictures: &dyn Fn(&Value) -> Vec<String>| {
        if !some.is_empty() {
            lines.push(format!("{title}:"));
        }
        for task in some.iter().take(10) {
            let mut mine = pictures(task);
            mine.truncate(if shown < 8 { 2 } else { 0 });
            shown += mine.len();
            lines.push(passed_on(task, &says(task), &mine));
        }
    };
    let message = |task: &Value| {
        let unreached = if task.is("unreached") { format!("WISH NOT REACHED, say so plainly ({}). ", short(task.str("unreached"), 120)) } else { String::new() };
        unreached + &short(&task.text("message"), 200)
    };
    add("Ready, the judge accepted it", &ready, &message, &proven);
    add("Made, and still being checked", &made, &|task| short(&if task.is("finished") { task.text("finished") } else { task.text("message") }, 200), &proven);
    let sent_back: Vec<&Value> = all.iter().filter(|task| back.contains(&task.text("id")) && task.is("issues") && matches!(task.str("state"), "open" | "running")).collect();
    let issues = |task: &Value| {
        let last = task.list("issues").last().and_then(Value::as_array);
        short(&last.map_or(String::new(), |some| some.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("; ")), 300)
    };
    add("Sent back by the judge", &sent_back, &issues, &proven);
    let working: Vec<&Value> = all.iter().filter(|task| task.str("state") == "running" && !back.contains(&task.text("id")) && !drawn(repo, &names, task, since).is_empty()).collect();
    add("Being worked on", &working, &|_| "not finished".into(), &|task| drawn(repo, &names, task, since));
    Ok((!lines.is_empty()).then(|| (lines, ready.iter().take(10).map(|task| task.id()).collect())))
}

/// The user may be away for hours, and an app tells an agent only of its own workers. So the app writes to the manager now and then.
fn stay_awake(repo: &Repo, book: &Value) -> Option<String> {
    let who = me(repo.caller, book);
    let mine = who.split(':').next().unwrap_or(""); // The app wakes a thread.
    let empty = json!({});
    let has = if book.is("awake") { &book["awake"] } else { &empty };
    let idle = tasks(book).iter().all(finished) && !book.is("goal") || book.is("finish") && left(book).is_empty();
    if idle && has.is("id") {
        return Some(format!("All is done, so stop what wakes you: call the tool `delete_scheduled_task` with {}, then: agent task awake off", has.text("id")));
    }
    if idle || mine.is_empty() || book.is("paused") || has.get("who").and_then(Value::as_str) == Some(mine) {
        return None;
    }
    let before = if has.is("id") { format!("\n     and `delete_scheduled_task` with {}, which woke the manager before you", has.text("id")) } else { String::new() };
    Some(format!(
        "The user may be away for many hours, and the work goes on all that time. So let the app wake you. Once, call the tool `schedule_task` with {{\"title\": \"Go on\", \"prompt\": \"agent task\", \"bindToCurrentThread\": true, \"sendMode\": \"queue\", \"schedule\": {{\"type\": \"interval\", \"everyMs\": {}}}}}{before}\n     Then: agent task awake THE_ID_IT_GAVE   (no such tool? agent task awake none)",
        (WAKE * 1000.0) as i64
    ))
}

pub fn awake(repo: &Repo, args: &Args) -> Result<()> {
    repo.change(|book| {
        let who = me(repo.caller, book);
        let who = who.split(':').next().unwrap_or("");
        book["awake"] = if args.key == "off" { Value::Null } else { json!({"who": who, "id": if args.key == "none" { "" } else { &args.key }}) };
        Ok(())
    })?;
    repo.caller.say("Noted. Now run: agent task");
    Ok(())
}
