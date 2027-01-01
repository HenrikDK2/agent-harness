//! The brief: all a worker reads before it starts.

use regex::Regex;
use serde_json::Value;
use std::collections::BTreeSet;

use super::checks::usual_seconds;
use super::copies::origin;
use super::landing::unnamed;
use super::real::{matched, shown as pictures_of};
use super::repo::{beside, failures, follow, git, git_file, git_in, names, quote, short, Fields, Repo, PAGE};
use super::repo::{path as named, text};
use super::judge::{came_back, carried, later, part_now, place, to_fix};
use super::workflows::{by_look, of_stage, pictured, ORDER};
use super::workflows::{always, flow, moves, names as names_of, research};
use super::wishes::{for_task, unsorted};
use super::{Caller, Error, Result};
use super::claim::{last_try, last};

const WAITING: &str = "Long command? Wait in the call (10 min); background it only if longer or you have other work.";
const QUIET: &str = "Commands only, no status notes or closing thoughts; forced to speak, `Working.` Blockers go into `stuck` or `ask`, the report (untested and unsure too) into `done`; then one short line at most.";
pub(crate) const LOOK_ORDER: &str = "Judged by its look, so work from large to small:";
/// What is judged by its look is not measured while the look is wrong.
pub(crate) const SPEED_LAST: &str = "Measure speed and memory only once the look passed; before, one quick check that nothing is wildly slower. Under 5 % against main never counts.";
/// What a brief need not repeat.
pub(crate) const TOLD_ALL: [&str; 5] = [WAITING, QUIET, SCOUT, SPEED_LAST, LOOK_ORDER];
/// Looking around is most of a worker's calls, and a small model does it for a twentieth of the price. T3 Code tells every
/// worker to use no helpers unless its task says so.
const SCOUT: &str = "Find out (code, online) or read several files: by one `scout`, all questions at once.";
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
        lines.push(if crate::workflows::numbered_good(task) {
            "Good is the finish line. Check every line here. Commands run at hand-in. The user's words and any picture to match come first.".into()
        } else {
            "What the manager found out. It says how far this goes; the user's words count above it. Not so somewhere? Do what is right, and say it in `done`:".into()
        });
        lines.push(format!("  {}", of_stage(task).replace('\n', "\n  ")));
    }
    lines.extend(wishes(book, task));
    if path.join(PAGE).is_file() {
        let none = if repo.config().check.is_empty() { " There is no check yet: build its skeleton and its check first." } else { "" };
        lines.push(format!("Read {PAGE} first and keep to it. {}{none}", follow()));
    }
    if task.is("built_on") {
        lines.push("Its parts, or what it waited for. What the user said there counts here too. Do only what is still missing:".into());
        lines.extend(task.strs("built_on").iter().map(|part| format!("  {part}")));
    }
    let matched = matched(task);
    if !matched.is_empty() {
        lines.push(format!("What it should look like, small details too. Open it first: {}", matched.join(" ")));
        if let Some(at) = crate::outline::at(task) {
            let from = &flow(task).stages[at].0;
            lines.push(format!("From `{from}` on, your proof prints for each: {}", crate::outline::LINE));
        }
    }
    lines.extend(pictures_of(task));
    let how = flow(task);
    let staged = !how.stages.is_empty();
    if staged {
        let others = beside(book, task);
        if !others.is_empty() {
            lines.push(format!("What the judges accepted here last. Yours must look made by the same hand for the same place; it does not show how real. Open these too: {}", others.join(" ")));
        }
    }
    if !how.work.is_empty() {
        lines.push(String::new());
        lines.push(format!("How to do {} work:", how.name));
        // What builds nothing needs no word on building it well.
        let every = if moves(task) { Vec::new() } else { always(&how.name) };
        lines.extend(how.work.iter().map(String::as_str).chain(every).map(|each| format!("  - {each}")));
    }
    lines.extend(crate::doubles::already(repo, task));
    lines.extend(crate::refactor::brief(book, task, &key));
    if let Some(text) = research(task, &key).filter(|_| !task.is("finished") && !task.is("scope")) {
        lines.push(String::new());
        lines.push(text);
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
        lines.push("One that uses what another makes, or edits the same files, waits for it: agent task after ID OTHER... --needs \"WHAT\". A brief of yours you may rewrite: agent task brief ID.".into());
        if !listed.is_empty() {
            lines.push("On the list already. None of it again, and one of yours that edits the same files waits for it:".into());
            lines.extend_from_slice(last(&listed, 100));
        }
    }
    if staged {
        let stage = &how.stages.get(task.int("stage") as usize).ok_or_else(|| Error::Fault(format!("Task {id} is at a stage that its kind does not have")))?.0;
        let names: Vec<&str> = how.stages.iter().map(|(name, _)| name.as_str()).collect();
        lines.push(format!("It is made in stages, from large to small: {}.", names.join(", ")));
        lines.push(format!(
            "  NOW: {}. Leave later stages alone: they would be made on something that still changes. Hand in as soon as this stage is right; \
             the judge says what comes next, and sends back more than this stage.",
            stage.to_uppercase()
        ));
        lines.push(format!("  {}", how.stages[task.int("stage") as usize].1));
        lines.extend(part_now(task).map(|part| format!("  {part}")));
        lines.extend(carried(task).iter().map(|each| format!("  Named before for this stage, repair it: {each}")));
        // The numbers of the ways that were tried, so that none is timed again.
        if stage == "tool" && tries > 1 && task.is("message") {
            let kept = task.list("report").iter().filter_map(|each| Some((each[0].as_str()?, each[1].as_str()?)));
            let last = kept.fold(task.str("message").to_string(), |said, (name, kept)| said.replace(name, kept));
            lines.push(format!("The last report: {}", short(&last, 900)));
        }
        if task.is("named") {
            lines.push(format!("The judge passed the last stage and named: {}", task.str("named")));
        }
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
    let judge = if how.look == "none" || wakes(caller, book).is_some() { "" } else { " or wait for the judge" };
    let end = [
        String::new(),
        format!("Stuck: agent task stuck {key} \"WHY\". Someone else must decide: agent task ask {key} \"QUESTION\"."),
        SCOUT.into(),
        format!("No other agents, commit to {}, `git stash` (the user's){judge}. Lost? `agent task` in your copy.", repo.main),
        WAITING.into(),
    ];
    // A refactor's files have their own line about the scout.
    let end: Vec<String> = end.into_iter().filter(|line| !(task.is("scope") && line == SCOUT)).collect();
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
    // What the judge said last is listed below, to be fixed.
    let listed = judged(task).map(|issues| format!("the judge said: {}", issues.join("; ")));
    let failed: Vec<String> = failed.into_iter().filter(|why| Some(*why) != listed.as_deref()).map(|why| of_now(task, why)).filter(|why| !why.is_empty()).collect();
    if !failed.is_empty() {
        lines.push(String::new());
        lines.push("Earlier tries failed. Do not repeat them:".into());
        lines.extend(last(&failed, 3).iter().map(|why| format!("  {}", short(why, 400))));
        let better = task.list("tries").iter().rev().find(|each| !each.str("failed").is_empty()).filter(|each| !of_now(task, each.str("failed")).is_empty()).map_or("", |each| each.str("closer"));
        if !better.is_empty() {
            lines.push(format!("The judge found the last one nearer. Keep this: {}", short(better, 400)));
        }
    }
    let parts = crate::parts::start(task);
    if !parts.is_empty() {
        lines.push(String::new());
        lines.extend(parts);
    }
    if task.is("sent_back") {
        let why = task.str("sent_back").replace(&text(&repo.slot("build")), &text(&path));
        let again = Regex::new(&format!(r"(agent task \w+ ){id}(\.\d+)?\b")).map_err(|why| Error::Fault(why.to_string()))?;
        let why = again.replace_all(&why, format!("${{1}}{key}")).into_owned();
        lines.push("The work was handed in, but it could not land. Your copy has all of it. Solve this:".into());
        lines.push(format!("  {}", why.replace('\n', "\n  ")));
    }
    let issues = to_fix(task);
    if crate::judge::only_proof(task) {
        lines.push("The work itself is right. Repair only the proof, change no product file.".into());
    }
    if !issues.is_empty() {
        lines.push(if staged { "The judge named what is most wrong now. Fix these, the first one first, and nothing smaller:" } else { "The judge listed these. Fix every one:" }.into());
        if task.is("enough") {
            lines.pop();
            lines.push("The judge listed these. Fix only what breaks something (see above):".into());
        }
        let listed = crate::faults::listed(task); // By its fault's number, which its commit repeats.
        lines.extend(issues.iter().enumerate().map(|(number, issue)| if listed { format!("  {issue}") } else { format!("  {}. {issue}", number + 1) }));
    }
    let back = came_back(task);
    if !back.is_empty() {
        let new: Vec<String> = back.iter().map(|number| format!("\"New {number}: ...\"")).collect();
        lines.push(format!(
            "Named twice in a row: {}. Not with other settings of the same way: a wholly different method, or `stuck` \"TOOL MISSING: ...\". `done` wants a line each on what is different: {}.",
            back.iter().map(usize::to_string).collect::<Vec<_>>().join(", "),
            new.join(", ")
        ));
    }
    if pictured(task) {
        lines.push(format!("{LOOK_ORDER} {ORDER}."));
    }
    if by_look(task) {
        lines.push(SPEED_LAST.into());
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
    if task.is("claimed") {
        let given: Vec<String> = task["claimed"].as_object().into_iter().flatten().map(|(name, _)| name.clone()).collect();
        lines.push(format!("The manager gave this task {} live files as they stand, and `done` takes them by itself: {}", given.len(), short(&given.join(", "), 300)));
        lines.push("  You change one of them? Then name that one in `done`.".into());
    }
    let saved = git(caller, &["for-each-ref", "--format=%(refname:short)", &format!("refs/heads/agent-work/{id}-*")], &repo.home)?;
    let saved: Vec<&str> = saved.split_whitespace().collect();
    if !saved.is_empty() {
        lines.push(format!("Other work saved for this task: {}", last(&saved, 6).join(" ")));
    }
    if task.is("kept") {
        lines.push(format!("Files of an earlier try that git could not save: {}", task.text("kept")));
    }
    if let Some(words) = said_of_gone(task) {
        lines.push(format!("The manager, when an earlier worker was gone: {words}"));
    }
    let earlier = repo.scratch(task.text("slot")).join("earlier");
    if earlier.exists() {
        lines.push(format!("Scratch files of the worker before: {}", text(&earlier)));
    }
    let now_try = last_try(task);
    if now_try.is("why") {
        lines.push(format!("The new approach: {}", now_try.str("why")));
    }
    lines.push(String::new());
    lines.push(format!("1. Your own copy: cd {quoted}"));
    // A result in words changes no files.
    lines.extend(live.iter().filter(|_| how.result != "words").map(|each| {
        format!("{each}. The proof has them.\n   Name each: agent task done {key} \"WHAT CHANGED\" FILE...   Others changed some there too: --others.")
    }));
    let kept = crate::kept::hand_out(repo, task.id());
    lines.push(format!("   Scratch only in {}, files to keep in {}/. Never copy the project or its builds.", text(&repo.scratch(task.text("slot"))), text(&kept)));
    // Speed is shown by the whole, before and after. An optimized build or all tests of a long project the guard refuses.
    let tested = if how.name == "speed" { "Measure the whole once before your changes, then only what you changed," } else { "Test only what you changed," };
    // A result in words builds nothing.
    if how.result != "words" {
        lines.push(format!("   {tested} quick builds; nothing that keeps others from building."));
    }
    // Where `done` shows the result itself, a run after the last change is one too many.
    let again = if staged { "" } else { "; `done` runs it again" };
    if task.is("proof") {
        lines.push(format!("2. See the problem first: agent task proof {key}      ({}){again}", short(task.str("proof"), 120)));
        if !issues.is_empty() {
            lines.push(format!("   Does it not show what the judge listed? Then give one that does: agent task proof {key} \"COMMAND\""));
        }
    } else {
        // How work in stages is done says itself that the proof prints them.
        let pictures = if !staged && !config.seen.is_empty() { ", and prints the paths of the pictures it makes:" } else { ":" };
        lines.push(format!("2. Choose a command that shows the result where the user would see it{pictures}"));
        lines.push(format!("   agent task proof {key} \"COMMAND\"{again}"));
    }
    let usual = usual_seconds(repo)?;
    let limit = if config.check.is_empty() { 0.0 } else { 60.0 * config.timeout_minutes as f64 };
    let minutes = if usual != 0.0 { usual } else { limit } / 60.0;
    let words = how.result == "words";
    // Speed work says this itself, and a result in words has no faults to repair.
    let how_far = if staged {
        " Run the proof again after each round of changes."
    } else if words || how.name == "speed" || matches!(how.name.as_str(), "small" | "text") || moves(task) {
        ""
    } else {
        " One run gets every fault: repair all, try each alone with the smallest command, then run the whole once."
    };
    let all = if staged { "Do all the user asked that belongs to this stage" } else { "Do all the user asked" };
    lines.push(format!("3. {all}, in depth, and nothing else.{how_far}"));
    // Where nobody looks, nothing is sent back.
    if crate::unjudged::off(book) {
        lines.push("   NO JUDGE looks, as the user wants it: one plain version that works, then `done`. No rounds of polish. Faults you know of go in your words, on a line `Left: ...`.".into());
    } else if !staged && how.look != "none" {
        lines.push("   Before `done`, check every sentence above: one missing or not shown sends it all back.".into());
    }
    let goes = if look_first(task) && !crate::unjudged::off(book) {
        "hands it in; the judge looks before any build".to_string()
    } else if config.queue {
        format!("hands it in. A builder checks it and puts it on {}", repo.main)
    } else {
        format!("runs the checks and puts it on {}", repo.main)
    };
    let what = if words { "THE RESULT" } else { "WHAT CHANGED" };
    lines.push(format!("4. agent task done {key} \"{what}\"      {goes}"));
    if minutes > 1.5 && !config.queue && !look_first(task) {
        let takes = if usual != 0.0 { "takes about" } else { "may take up to" };
        lines.push(format!("   It {takes} {minutes:.0} min, and several times that while others are landing. Never stop it."));
    }
    lines.extend(end);
    Ok(lines.join("\n"))
}

/// Why a try failed, without what the judge said of stages after the one it is at now.
fn of_now(task: &Value, why: &str) -> String {
    const SAID: &str = "the judge said: ";
    let (stages, stage) = (names_of(task), task.int("stage") as usize);
    let Some(said) = why.strip_prefix(SAID).filter(|_| !stages.is_empty()) else { return why.into() };
    let mut past = false;
    let mut kept = Vec::new();
    for issue in said.split("; ") {
        // One that holds a `; ` itself goes on with the piece after it.
        if place(&stages, issue).is_some() || issue.starts_with("wish:") {
            past = later(&stages, stage, issue);
        }
        if !past {
            kept.push(issue);
        }
    }
    if kept.is_empty() { String::new() } else { format!("{SAID}{}", kept.join("; ")) }
}

/// The list of the judge's last no.
fn judged(task: &Value) -> Option<Vec<&str>> {
    task.list("issues").last().map(|latest| latest.as_array().map_or(&[][..], Vec::as_slice).iter().filter_map(Value::as_str).collect())
}

/// How the user wants everything done. Whoever does the work or judges it has to see that, not only the manager.
fn wishes(book: &Value, task: &Value) -> Vec<String> {
    let wished = for_task(book, task);
    if wished.is_empty() {
        return Vec::new();
    }
    let first = format!("The user always wants this, above every project document{}:", unsorted(book));
    std::iter::once(first).chain(wished.iter().map(|each| format!("  - {each}"))).collect()
}

/// Whether the judge sees it before it is built. A look costs a minute, and a build that is then rejected costs everyone.
/// What repairs the check is shown right by the check itself, and all others wait for it.
pub(crate) fn look_first(task: &Value) -> bool {
    flow(task).look == "first" && !task.is("passed") && !task.is("fault")
}

/// What the manager said when they freed the task, the last time they did.
pub(crate) fn said_of_gone(task: &Value) -> Option<&str> {
    task.list("tries").iter().rev().map(|each| each.str("manager")).find(|words| !words.is_empty())
}

/// The manager whom a worker can tell about a hand-in while waiting for the verdict.
pub(crate) fn wakes<'a>(caller: &Caller, book: &'a Value) -> Option<&'a str> {
    let (manager, mine) = (book.str("manager"), caller.var("T3CODE_THREAD_ID"));
    let another = !manager.is_empty() && !manager.starts_with(':') && manager != mine && !manager.starts_with(&format!("{mine}:"));
    (!book.is("shared") && !mine.is_empty() && another).then_some(manager)
}
