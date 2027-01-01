//! `done`: what is handed in, and what must not be left behind.

use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};

use super::builder::hand_in;
use super::checks::{check_good, checking_files, keep_pictures, quick, IMAGE};
use super::checks::check;
use super::copies::{ignored, own_branch, put_back, release, tidy, with_live_files};
use super::landing::{blobs, bring_in_main, changed_files, commit_copy, finish, heard, land, landed, live_edits, live_files, unnamed};
use super::repo::{dirty, event, find, find_mut, git, git_in, names, now, quote, short, unopened, words_from, Fields, Repo};
use super::results::page;
use super::repo::{path as named, text};
use super::problems::talked;
use super::workflows::{flow, kind, untraced};
use super::{outlive, stop, Args, Error, Result};
use super::claim::{last_try, set_last_try, last, mine, keep, in_use, not_yours};
use super::brief::{look_first, wakes};
use super::judge::EACH;
use super::add::same_wish;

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
    if task.is("group") {
        crate::group::hand_in::landed(book, &task, &commits)?;
        if flow(&task).look == "none" && !task.is("see") {
            task["state"] = "accepted".into();
            crate::repo::closed(&mut task);
        }
    }
    task["landed"] = commits.into();
    task["message"] = message;
    task["after"] = Value::Null;
    task["finished"] = "".into();
    task["seen"] = now().into();
    keep(book, &task)?;
    Ok(true)
}

fn quoted(names: &[String]) -> String {
    names.iter().map(|name| quote(name)).collect::<Vec<_>>().join(" ")
}

pub fn done(repo: &Repo, args: &Args) -> Result<()> {
    // Handed in on a machine of its own, but origin did not get it yet.
    if crate::wrap::away::unsent(repo, &args.id)? {
        return crate::wrap::away::hand_back(repo);
    }
    let mut kept = false;
    match take(repo, args, &mut kept) {
        Err(Error::Stop(why)) if kept => stop(format!(
            "{why}\nYour words are kept for this try, so leave them out: agent task done {id} [--others]   With files: agent task done {id} \"\" FILE... [--others]",
            id = args.id
        )),
        other => other,
    }
}

/// On a machine of its own the worker's checks all run here, and nothing lands: the lead's machine takes it from there.
fn away_done(repo: &Repo, task: &mut Value, path: &Path, message: &str, left: &[String], live: &[String], look: bool) -> Result<()> {
    let base = git(repo.caller, &["rev-parse", &repo.main], path)?;
    bring_in_main(repo, task, path, &base)?;
    let files = changed_files(repo, path, &base)?;
    if files.is_empty() && live.is_empty() && !task.is("proof") && !task.is("by_people") && flow(task).result != "words" && !task.is("unchanged") {
        return stop(format!("Nothing changed in {}. Did you edit somewhere else? Make the change there, then `done` again.", text(path)));
    }
    if !files.is_empty() {
        if let Some(broken) = check(repo, task, &files, path, &base, &mut Vec::new())?.filter(|broken| !broken.is_empty()) {
            return stop(format!("The change breaks something that works on {}:\n{broken}\nFix it, then run the same `done` again.", repo.main));
        }
    }
    let handed = (look || !files.is_empty() || !live.is_empty()) && hand_in(repo, task, path, message, left, live, look)?;
    if !handed {
        let state = if files.is_empty() && live.is_empty() { "accepted" } else { "queued" };
        repo.change(|book| put_back(repo, book, task, state, None, json!({"finished": message, "left": left})))?;
    }
    crate::wrap::away::hand_back(repo)
}

/// An answer without the few lines for the user is refused once: the user gets them as they stand.
fn short_first(repo: &Repo, task: &Value, message: &str) -> Result<()> {
    match crate::answer::lacking(message).filter(|_| kind(task) == "answer") {
        Some(why) if crate::people::once(repo, &format!("answer {}", task.id()))? => stop(why),
        _ => Ok(()),
    }
}

/// While the judge has not answered, who handed it in may say it better.
fn reword(repo: &Repo, args: &Args, words: &str) -> Result<()> {
    let caller = repo.caller;
    let id = repo.change(|book| {
        let task = find(book, &args.id)?;
        let id = task.id();
        if task.str("state") != "judging" {
            return stop(format!("Task {id} is {} now. Report that and stop.", task.str("state")));
        }
        if not_yours(repo, book, task, &args.id)? {
            return stop(format!("Another worker has task {id} now. Stop here."));
        }
        let copy = task.list("copy");
        if copy.len() != 3 || copy[2] != last_try(task)["at"] {
            return stop(format!("Task {id} is judging, and its work is on {} already. The words stay.", repo.main));
        }
        let (slot, tip) = (copy[0].as_str().unwrap_or(""), copy[1].as_str().unwrap_or(""));
        let path = repo.slot(slot);
        // A copy that another task has now, or had since, says nothing about this one.
        if !book.list("tasks").iter().any(|each| each.text("slot") == slot) && path.join(".git").exists() {
            let head = git(caller, &["rev-parse", "HEAD"], &path)?;
            if git(caller, &["merge-base", tip, "HEAD"], &path)? == tip && (head != tip || !dirty(caller, &path, &[])?.is_empty()) {
                return stop(format!(
                    "Not taken: your copy {} changed since you handed in, and the judge looks at what you handed in. Take that change out, then say it again.",
                    text(&path)
                ));
            }
        }
        let task = find_mut(book, id)?;
        let mut message = words.to_string();
        if task.is("by_people") {
            message.push_str(&by_people(task));
        }
        task["said"] = words.into();
        task["message"] = message.as_str().into();
        task["finished"] = message.into();
        task["reworded"] = true.into(); // Until a judge reads it.
        page(repo, book)?;
        Ok(id)
    })?;
    caller.say(format!("Task {id}: the judge gets your new words. Go on as you were told when you handed in."));
    Ok(())
}

fn by_people(task: &Value) -> String {
    format!(" ({}: already committed by the user or another task)", task.strs("by_people").join(", "))
}

/// `kept` is set once the words are stored: from then on a refusal need not cost them.
fn take(repo: &Repo, args: &Args, kept: &mut bool) -> Result<()> {
    let caller = repo.caller;
    let checkout = repo.checkout();
    let (mut said, mut files, mut others) = (args.text().to_string(), args.files.clone(), args.others);
    let task = repo.read()?;
    let task = find(&task, &args.id)?;
    // What a refused `done` of this very try said.
    let draft = said.is_empty() && task.is("draft") && task["draft"]["at"] == last_try(task)["at"];
    if draft {
        said = task["draft"].text("words");
    }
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
    let news = super::judge::news(&message);
    let silent: Vec<String> = super::judge::came_back(task)
        .into_iter()
        .filter(|number| !news.iter().any(|line| line.split_once(':').is_some_and(|(head, what)| head.trim_start_matches(|c: char| !c.is_ascii_digit()).trim() == number.to_string() && what.split_whitespace().count() >= 3)))
        .map(|number| format!("\"New {number}: what is different now\""))
        .collect();
    if !resumed && !silent.is_empty() {
        return stop(format!(
            "Named twice in a row, so say in `done` for each, on a line of its own: {}. Only other settings of the same way? Take a wholly different one, or `stuck` \"TOOL MISSING: ...\".",
            silent.join(", ")
        ));
    }
    let group_left = crate::group::hand_in::left(task, &args.group_left, draft || resumed)?;
    if task.str("state") == "judging" && !args.text().is_empty() {
        short_first(repo, task, &message)?;
        return reword(repo, args, &message);
    }
    let mut task = repo.change(|book| {
        let mut task = mine(repo, book, &args.id)?;
        if !resumed {
            // Else they are kept already.
            task["draft"] = json!({"at": last_try(&task)["at"], "words": message});
            if task.is("group") {
                task["group_left"] = group_left.clone();
                crate::group::mark_look(book, &mut task)?;
            }
            keep(book, &task)?;
        }
        Ok(task)
    })?;
    *kept = !resumed;
    let new = heard(repo, &task)?;
    if !new.is_empty() {
        return stop(new);
    }
    // It takes out of the copy what was changed while it ran, and only what it said tells that.
    if outlive::pending(repo, task.id()) {
        return stop(format!("Your proof still runs, or you have not read what it said. This waits for it and shows it: agent task proof {}   Then `done` again.", args.id));
    }
    if let Some(wanted) = crate::parts::lacking(&task, &message) {
        return stop(wanted);
    }
    if !resumed {
        short_first(repo, &task, &message)?;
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
        // Cut up by the parts one knows, what happens before them is nobody's.
        let own = book.list("tasks").iter().filter(|each| each.get("planned_by").and_then(Value::as_i64) == Some(key) && each.str("state") != "dropped");
        if let Some(gap) = own.map(kind).find_map(|kind| untraced(&message, &kind, &|name| name.contains(['/', '.']) && path.join(name).exists())) {
            return stop(format!("Your words lack the whole way that this work takes, so what happens before the parts you know is nobody's. Look, add what is missing, then `done` again, with a line that begins\n  {gap}"));
        }
    }
    crate::refactor::done(repo, &mut task, &path)?;
    if !resumed {
        if let Some(told) = crate::people::noticed(repo, &task, &path)? {
            return stop(told);
        }
        crate::doubles::refuse(repo, &mut task, &path, !args.text().is_empty()).inspect_err(|_| *kept = false)?;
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
    let good_commands = |task: &Value| crate::workflows::good_now(task).any(|(_, line)| crate::faults::command(line).is_some());
    // A failed proof would stop the build or the Good checks.
    if (!task.is("group") && queue && !look_first(&task) || staged && look_first(&task) || !task.is("passed") && good_commands(&task)) && task.is("proof") && !task.is("proven") {
        // Run here, so that the worker need not. What it says is printed, and only a success goes on.
        let for_the_end = |on: bool| {
            repo.change(|book| {
                set_last_try(find_mut(book, key)?, "handing_in", on.into());
                Ok(())
            })
        };
        for_the_end(true)?;
        let ran = super::proof::proof(repo, &Args { id: args.id.clone(), ..Args::default() });
        for_the_end(false)?;
        ran?;
        task = find(&repo.read()?, &args.id)?.clone();
        if !task.is("proven") {
            return stop(format!("The proof has not succeeded in your copy, as it says above. Repair it, then `done` again. Run it alone: agent task proof {}", args.id));
        }
    }
    if !resumed {
        crate::layout::refuse(repo, &mut task).inspect_err(|_| *kept = false)?;
    }
    let shown = if task.is("shown") { task["shown"].clone() } else { json!({"pictures": [], "at": 0}) };
    let reference: Vec<String> = last(&task.strs("reference"), 6).iter().map(|each| each.to_string()).collect();
    let ours: Vec<String> = shown.strs("pictures").iter().map(|each| each.to_string()).collect();
    let mut unseen = unopened(caller, &reference, 0.0).unwrap_or_default();
    unseen.extend(unopened(caller, &ours, shown.num("at")).unwrap_or_default());
    if !unseen.is_empty() {
        return stop(format!(
            "You did not look at these. {EACH}. Then hold yours against the picture and the user's words. Not right yet? Go on with it. Right? Run the same `done` again:\n  {}",
            unseen.join("\n  ")
        ));
    }
    let _done = repo.lock(&format!("done-{name}"), &in_use(key), None)?;
    let _finish = repo.lock(&format!("finish-{name}"), "", None)?;
    let latest = repo.read()?;
    let latest = find(&latest, key)?;
    if (task.is("numbered_good") || latest.is("numbered_good")) && task.str("brief") != latest.str("brief") {
        return stop("The brief changed during hand-in. Read the updated brief, then hand in again.");
    }
    tidy(caller, &path)?;
    lost_stashes(repo, &task)?;
    whose(repo, &task, &path)?;
    if !resumed {
        files.extend(super::own::given(repo, &task, &files)?);
    }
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
    // An earlier try was asked about the others.
    let edits = if task.is("waved") && !left.is_empty() { live_edits(repo)? } else { Map::new() };
    let asked = |name: &String| task["waved"].get(name).is_some() && edits.get(name) == task["live_now"].get(name);
    let fresh: Vec<&String> = left.iter().filter(|name| !asked(name)).collect();
    if !fresh.is_empty() && !others {
        let listed: Vec<String> = fresh.iter().take(40).map(|name| quote(name)).collect();
        return stop(format!(
            "These live files changed since you began, and you did not name them:\n  {}\nYours? Name them behind the message. All of them someone else's? Add --others.",
            listed.join("\n  ")
        ));
    }
    let kept = match &checkout {
        Some(folder) if !live.is_empty() => blobs(caller, folder, &live)?,
        _ => Map::new(),
    };
    // The scratch folder goes with the copy, and with it what the report names there.
    let report = if resumed { None } else { Some(report_pictures(repo, &task, &path, &message)?) };
    // In case it has to wait.
    repo.change(|book| {
        let own = find_mut(book, key)?;
        own["said"] = message.as_str().into();
        if let Some(report) = report {
            own["report"] = report.into();
        }
        own["files"] = live.clone().into();
        own["blobs"] = kept.into();
        own["waved"] = left.iter().map(|name| (name.clone(), task["live"].get(name).cloned().unwrap_or(Value::Null))).collect::<Map<_, _>>().into();
        own["waited"] = now().into();
        event(book, "handed", json!({"task": key}));
        Ok(())
    })?;
    if task.is("by_people") {
        message.push_str(&by_people(&task));
    }
    own_branch(repo, &task, &path, true)?;
    not_ignored(repo, &task, &path)?;
    // Live files get a commit of their own later, which no fault could claim.
    if live.is_empty() {
        crate::faults::handed(repo, &mut task, &path)?;
    }
    commit_copy(repo, &mut task, &path, &message)?;
    talked(repo, &task);
    let start = git(caller, &["merge-base", &repo.main, "HEAD"], &path)?;
    let own = names(caller, &["diff", "--name-only", &start, "HEAD"], &path)?;
    // Without a proof `land` refuses it anyway.
    if own.is_empty() && live.is_empty() && !left.is_empty() && !resumed && task.is("proof") && !task.is("by_people") && !task.is("unchanged") && flow(&task).result != "words" && crate::people::once(repo, &format!("nothing {key} {}", last_try(&task)["at"]))? {
        let listed: Vec<String> = left.iter().take(40).map(|name| quote(name)).collect();
        return stop(format!(
            "You hand in NOTHING: no file of your copy changed, and you named none. In your time these live files changed:\n  {}\nYours? Name them, or they do not land. Really nothing? Run the same `done` again.",
            listed.join("\n  ")
        ));
    }
    crate::group::hand_in::verify(repo, &task, &path, &own, &live)?;
    let (wrong, fixed) = quick(repo, &task, &own, &path)?;
    if !fixed.is_empty() {
        let mut commit = vec!["commit", "-q", "--only", "--no-verify", "-m", "Apply quick fixes", "--"];
        commit.extend(fixed.iter().map(String::as_str));
        git(caller, &commit, &path)?;
        caller.say(format!("`quick` fixed {}", short(&fixed.join(", "), 300)));
    }
    let changed: Vec<String> = names(caller, &["diff", "--name-only", &format!("{}...HEAD", repo.main)], &path)?.into_iter().filter(|name| repo.people_see(name)).collect();
    let seen = blobs(caller, &path, &changed)?;
    // Changed after the judges said yes.
    let proof_changed = !fixed.is_empty() && task.is("proof");
    let judge_again = task.is("passed") && (proof_changed || task.get("saw").map_or_else(
        || fixed.iter().any(|name| repo.people_see(name)),
        |saw| saw.as_object() != Some(&seen),
    ));
    if proof_changed || judge_again {
        repo.change(|book| {
            let own = find_mut(book, key)?;
            if proof_changed {
                own["proven"] = false.into();
            }
            if judge_again {
                own["passed"] = false.into();
            }
            Ok(())
        })?;
    }
    if proof_changed {
        task["proven"] = false.into();
    }
    if judge_again {
        task["passed"] = false.into();
    }
    if !wrong.is_empty() {
        let shown: Vec<String> = wrong.iter().take(10).map(|line| format!("  {}", short(line, 200))).collect();
        return stop(format!("`quick` fails:\n{}\nFix it, then run the same `done` again.", shown.join("\n")));
    }
    if !task.is("passed") && good_commands(&task) {
        let base = git(caller, &["rev-parse", &repo.main], &path)?;
        bring_in_main(repo, &mut task, &path, &base)?;
        with_live_files(repo, &path, &live, || check_good(repo, &task, &path))?;
    }
    // No kind is a way around the judge for what people see.
    // A refactor task that changed nothing leaves a judge nothing to read.
    let look = !task.is("unchanged") && (look_first(&task) || !task.is("passed") && (!seen.is_empty() || live.iter().any(|name| repo.people_see(name))));
    let look = look && !(task.is("group") && crate::unjudged::off(&repo.read()?));
    if !task.is("unchanged") && !task.is("passed") {
        super::proof::true_before(repo, &mut task, &start)?;
    }
    if crate::wrap::away::here(&repo.read()?).is_some() {
        return away_done(repo, &mut task, &path, &message, &left, &live, look);
    }
    if look && hand_in(repo, &mut task, &path, &message, &left, &live, true)? {
        wait_for_judge(repo, key, true)?;
        return Ok(());
    }
    if queue && !task.is("unchanged") && hand_in(repo, &mut task, &path, &message, &left, &live, false)? {
        let files: Vec<String> = own.into_iter().chain(live).collect();
        if !task.is("passed") && (flow(&task).look != "none" || !checking_files(repo, &files)?.is_empty()) && wait_for_judge(repo, key, false)? {
            return Ok(());
        }
        let together = if task.is("group") { "the group" } else { "it together with other work" };
        caller.say(format!(
            "Task {key} is handed in. A builder checks {together} and puts it on {}. Stop, and do not wait for it.",
            repo.main
        ));
        return Ok(());
    }
    let result = land(repo, &mut task, &path, &message, &live)?;
    finish(repo, &task, &path, &message, &result, Some(&left), "")?;
    if find(&repo.read()?, key)?.str("state") != "judging" || !wait_for_judge(repo, key, false)? {
        caller.say("Stop.");
    }
    Ok(())
}

fn wait_for_judge(repo: &Repo, key: i64, judge_first: bool) -> Result<bool> {
    let book = repo.read()?;
    let task = find(&book, key)?;
    let waits = crate::outline::waiting(&book, task);
    if waits.is_empty() && crate::unjudged::off(&book) {
        if !judge_first {
            return Ok(false);
        }
        super::builder::start_builder(repo)?;
        repo.caller.say(format!("Task {key} is handed in, and no judge looks: the user wants it so. Stop."));
    } else if !waits.is_empty() {
        let waits: Vec<String> = waits.iter().map(i64::to_string).collect();
        repo.caller.say(format!("Task {key} is handed in and saved. It waits for the outline of task {} to be approved, and then goes on by itself. Stop.", waits.join(", ")));
    } else if task.is("measure_due") {
        repo.caller.say(format!("Task {key} is handed in. The program measures it now, then the judge looks. Stop: do not wait and do not measure yourself. What fails comes back as a task to start."));
    } else if let Some(manager) = wakes(repo.caller, &book) {
        repo.caller.say(format!(
            "Task {key} is handed in. Do not end your turn. Send with t3_thread_send (thread ID {manager}, mode auto): \"Task {key} is handed in: agent task\"\nThen run this and do what it says (allow 10 minutes): agent task wait {key}"
        ));
    } else if judge_first {
        repo.caller.say(format!("Task {key} is handed in, and the judge looks at it next. Stop, but stay available: you may get the next stage, as you know the work."));
    } else {
        return Ok(false);
    }
    Ok(true)
}

/// [the name in the report, where it is kept] of each picture there that lies in the task's scratch folder.
fn report_pictures(repo: &Repo, task: &Value, path: &Path, message: &str) -> Result<Vec<Value>> {
    let scratch = repo.scratch(task.text("slot"));
    let (Ok(scratch), Ok(picture)) = (scratch.canonicalize(), Regex::new(IMAGE)) else { return Ok(Vec::new()) };
    let mut kept: Vec<Value> = Vec::new();
    for name in picture.find_iter(message).map(|found| found.as_str()) {
        let there = path.join(name.strip_prefix("file://").unwrap_or(name)).canonicalize();
        if kept.len() < 6 && kept.iter().all(|each| each[0] != name) && there.is_ok_and(|there| there.starts_with(&scratch)) {
            let label = format!("{}-report{}", task.id(), kept.len() + 1);
            kept.extend(keep_pictures(repo, name, path, &label, &|_| true)?.into_iter().map(|copy| json!([name, copy])));
        }
    }
    Ok(kept)
}

/// Python's `Path.suffix`.
fn suffix(path: &Path) -> Option<&OsStr> {
    path.extension().filter(|end| !end.is_empty())
}

/// Whether a file of this sort is the folder itself or under it, among the first 2000 found there.
pub(crate) fn holds(folder: &Path, sorts: &HashSet<OsString>) -> bool {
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

/// What changed while a proof ran and is still as it was then: asked about once, so that neither the worker's edits are
/// lost nor what the proof wrote lands unseen.
fn whose(repo: &Repo, task: &Value, path: &Path) -> Result<()> {
    let Some(noted) = task.get("beside").and_then(Value::as_object).filter(|noted| !noted.is_empty()) else { return Ok(()) };
    let names: Vec<String> = noted.keys().cloned().collect();
    let here = blobs(repo.caller, path, &names)?;
    let same: Vec<String> = names.into_iter().filter(|name| here.get(name) == noted.get(name)).collect();
    repo.change(|book| {
        find_mut(book, task.id())?["beside"] = json!({});
        Ok(())
    })?;
    match same.is_empty() {
        true => Ok(()),
        false => stop(format!("{}\nThen, or if all are yours, run the same `done` again.", super::checks::beside(path, &same))),
    }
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
