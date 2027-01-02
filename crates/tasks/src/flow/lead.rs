//! What the lead does: adds the user's wishes, sees what comes next, and passes on what the user says.

use serde_json::{json, Value};

use super::book::{self, called, find, find_mut, handing_in, held_by, item_mut, items, left, name_of, places};
use super::bundle;
use super::{ladder, rooms, worker, Words};
use crate::checks::stop_running;
use crate::copies::disk;
use crate::repo::{ago, event, me, now, quote, short, text, unlimited, Fields, Repo};
use crate::{stop, Result};

const HOW: &str = "You lead. Web search, research, more than 5 files to read: send scouts, one for each separate topic, at most 4, all at once. You compare, judge and write.\n\
Scripts and small edits you do yourself: agent task quick \"WHAT\" gives you a copy to edit, and no review.\n\
Bigger work a worker does: agent task add \"SIZE ABOUT: THE USER'S WORDS\"..., as in \"small doors: The handles are too dark\". SIZE: small (minutes), medium (up to an hour), large (more). ABOUT: one or two words, the same ones for the same thing. The program bundles by that, so be right about the size. Each wish is ONE change that can be seen working by itself: is it several systems, write each as a wish. Rests it on another bundle? --after ID. Look nothing up for a worker, it reads for itself.\n\
The user wants to see something on their screen: agent task open \"THEIR WORDS\" -- COMMAND";

/// A helper's call goes back to its own bundle.
fn only_lead(repo: &Repo, what: &str) -> Result<()> {
    if repo.worker_slot().is_some() {
        return stop(format!("Only the lead {what}. Is more wanted than your bundle holds? Say so in your report."));
    }
    Ok(())
}

pub(super) fn wishes(task: &Value) -> String {
    task.list("items").iter().filter(|item| matches!(item.str("state"), "open" | "done")).map(|item| format!("\n     {}. {}{}", item.int("n"), short(item.str("words"), 90), if item.str("state") == "done" { " (done)" } else { "" })).collect()
}

fn go(repo: &Repo, what: &str, id: i64) -> String {
    let folder = repo.checkout().unwrap_or_else(|| repo.here.clone());
    format!("cd {} && agent task {what} {id}", quote(&text(&folder)))
}

/// What is open: at work, waiting, and to be done by the lead now.
struct Open {
    at_work: Vec<String>,
    waits: Vec<String>,
    /// Paused, while others go on.
    held: Vec<String>,
    later: Vec<String>,
    todo: Vec<String>,
}

impl Open {
    fn todo(&self, caller: &crate::Caller) -> String {
        let lines: Vec<String> = self.todo.iter().enumerate().map(|(at, line)| format!("  {}. {line}", at + 1)).collect();
        let ready = if crate::slim::in_t3(caller) && lines.iter().any(|line| line.contains("delegate_task on")) { ". The calls are complete: send each as it is, and look up no models or settings for them" } else { "" };
        format!("DO NOW, all at once{ready}\n{}", lines.join("\n"))
    }
}

/// For a new conversation in a project where work waits and nobody is at it: what `agent task` would say, so that it
/// need not go looking for it. Changes nothing.
pub(super) fn begin(repo: &Repo, book: &Value) -> Option<String> {
    let caller = repo.caller;
    if book.is("paused") || !ladder::knows(caller) {
        return None;
    }
    let open = open(repo, book);
    (open.at_work.is_empty() && !open.todo.is_empty()).then(|| {
        format!("Work is open in this project. Only if the user wants the tasks worked on, now or later: this is what `agent task` says, so begin with it. No help, settings or rule files have to be read for it: each worker is given its own.\n{}\n\n{HOW}", open.todo(caller))
    })
}

/// What the lead has to do about each bundle, and then how all goes on.
pub(super) fn screen(repo: &Repo) -> Result<()> {
    let caller = repo.caller;
    if let Some(slot) = repo.worker_slot() {
        let book = repo.read()?;
        let Some(task) = book.list("tasks").iter().find(|task| task.str("state") == "running" && task.int("slot") == slot) else {
            return stop("This copy has no bundle now: it was handed in, dropped or given back. Report and stop.");
        };
        return worker::tell_work(repo, task);
    }
    crate::slim::add(caller);
    let (book, told) = repo.change(|book| {
        book::lead(repo, book);
        let told = book.str("told").to_string();
        book["told"] = "".into();
        Ok((book.clone(), told))
    })?;
    if !told.is_empty() {
        caller.say(told);
    }
    // Inside a room they are there, and no second one can be tried.
    if caller.var_os("AGENT_ROOM").is_none() && agent_walls::room::walls_missed() {
        caller.say(format!("Tell the user once: {}", agent_walls::room::UNWALLED));
    }
    if let Some(said) = disk::said(repo) {
        caller.say(said);
    }
    if book.is("paused") {
        caller.say(format!("PAUSED: \"{}\". Start nothing. On the user's word: agent task resume", book.str("paused")));
    }
    crate::usage::refresh(caller);
    let open = open(repo, &book);
    if !open.at_work.is_empty() {
        caller.say(format!("AT WORK (ended without a word? agent task gone ID)\n{}", open.at_work.join("\n")));
    }
    if !open.waits.is_empty() {
        caller.say(format!("WAITS for a free place: {}", open.waits.join(", ")));
    }
    if !open.held.is_empty() {
        caller.say(format!("PAUSED by the user, start none of them: {}\n  Together with more: agent task resume --only ID...   All, on the user's word: agent task resume", open.held.join(", ")));
    }
    if !open.later.is_empty() {
        caller.say(format!("LATER, by itself: {}", open.later.join(", ")));
    }
    if open.todo.is_empty() {
        caller.say(if open.at_work.is_empty() { "Nothing is open." } else { "Nothing to do until one of them ends. End your turn." });
    } else {
        caller.say(open.todo(caller));
    }
    let areas = bundle::areas(&book);
    caller.say(format!("\n{HOW}{}", if areas.is_empty() { String::new() } else { format!("\nOpen wishes are about: {}", areas.join(", ")) }));
    Ok(())
}

fn open(repo: &Repo, book: &Value) -> Open {
    let caller = repo.caller;
    let (mut at_work, mut todo, mut later) = (Vec::new(), Vec::new(), Vec::new());
    let mut free = if book.is("paused") { 0 } else { places(repo, book) };
    let (mut waits, mut held) = (Vec::new(), Vec::new());
    let all_stand = repo.slots.join("paused").exists(); // Not with `--finish`: then reviews go on too.
    for task in book.list("tasks") {
        let (id, name) = (task.id(), called(task));
        match task.str("state") {
            "running" => {
                let last = task.list("tries").last().cloned().unwrap_or_default();
                let of = if task.is("quick") { String::new() } else { format!(", {} of {} items done", items(task, "done").len(), left(task)) };
                let on = [last.str("model"), last.str("effort")].iter().filter(|word| !word.is_empty()).copied().collect::<Vec<_>>().join(" ");
                let now = if handing_in(repo, id) { ", handing in" } else { "" };
                at_work.push(format!("  {name}: {}since {}{of}{now}", if on.is_empty() { on } else { format!("{on}, ") }, ago(last.num("at"))));
            }
            "waiting" | "review" | "ready" if task.is("held") => held.push(name),
            "waiting" if held_by(book, task).is_some() => later.push(format!("{name} after {}", held_by(book, task).map_or(0, Fields::id))),
            "waiting" if free == 0 => waits.push(name),
            "review" | "ready" if all_stand => waits.push(name),
            "waiting" => {
                free -= 1;
                let why = match task.int("fails") {
                    0 => String::new(),
                    fails => format!(", try {} of 3, a NEW worker", fails + 1),
                };
                todo.push(format!("Start a worker for {name}{why}: {}", ladder::worker(caller, task).start(caller, task, "implementation", &go(repo, "start", id))));
            }
            "review" => todo.push(match ladder::reviewer(caller, task) {
                Some(pick) => format!("Start a NEW reviewer for {name}: {}", pick.start(caller, task, "review", &go(repo, "review", id))),
                None => format!("No other provider has room to review {name}, so its check counts: agent task land {id}"),
            }),
            "ready" => todo.push(format!("{name} is finished, but not on {}: {} Tell the user. Then: agent task land {id}", repo.main, task.str("fault"))),
            "asking" => todo.push(format!("Ask the user about {name}: {}\n     Then: agent task tell {id} \"THEIR ANSWER\"   or: agent task drop {id} \"THEIR WORDS\"", task.str("question"))),
            _ => {}
        }
    }
    Open { at_work, waits, held, later, todo }
}

pub(super) fn add(repo: &Repo, words: &Words) -> Result<()> {
    only_lead(repo, "adds wishes")?;
    let caller = repo.caller;
    if words.has("--to") && words.has("--new") {
        return stop("Either --to or --new. Nothing was added.");
    }
    if words.has("--after") && words.has("--to") {
        return stop("--after does not go with --to. Nothing was added.");
    }
    let number = |id: &str| id.trim_start_matches('#').parse::<i64>().or_else(|_| stop(format!("'{id}' is no number of a bundle.")));
    let to = words.option("--to").map(number).transpose()?;
    let after = words.all("--after").iter().flat_map(|ids| ids.split([',', ' '])).filter(|id| !id.is_empty()).map(number).collect::<Result<Vec<i64>>>()?;
    let (said, joined) = repo.change(|book| {
        book::lead(repo, book);
        let wishes = bundle::read(book, &words.given)?;
        for before in &after {
            find(book, *before)?;
        }
        let (went, mut said) = if let Some(id) = to {
            let said = bundle::into(repo, book, id, &wishes)?;
            (vec![id; wishes.len()], said)
        } else {
            bundle::place(repo, book, &wishes, words.option("--new"), &after)?
        };
        let mut joined = true;
        for (wish, id) in wishes.iter().zip(went) {
            let task = find(book, id)?;
            let running = task.str("state") == "running";
            joined &= running;
            said.push(format!("  {} -> bundle {}{}", short(wish.words(), 60), called(task), if running { ", at work: its worker is told when it finishes its next item" } else { "" }));
        }
        Ok((said, joined))
    })?;
    caller.say(format!("Added:\n{}", said.join("\n")));
    if joined {
        caller.say("There is nothing to start.");
        return Ok(());
    }
    screen(repo)
}

pub(super) fn quick(repo: &Repo, words: &Words) -> Result<()> {
    only_lead(repo, "starts something new")?;
    let id = repo.change(|book| {
        book::lead(repo, book);
        Ok(book::new_bundle(book, &name_of(words.at(0)), &words.given, true))
    })?;
    worker::take(repo, id)
}

pub(super) fn tell(repo: &Repo, words: &Words) -> Result<()> {
    only_lead(repo, "passes on the user's words")?;
    let id = words.id()?;
    let state = repo.change(|book| {
        let task = find_mut(book, id)?;
        let state = task.str("state").to_string();
        if matches!(&*state, "accepted" | "dropped") {
            return stop(format!("Bundle {id} is {state}. Add what is wanted now: agent task add \"SIZE ABOUT: WORDS\""));
        }
        task.list_mut("notes").push(json!({"text": words.at(1), "at": now(), "told": false}));
        task["passed"] = false.into();
        if state == "asking" {
            // After an answer there is one more try, and not the three from the start.
            task["fails"] = task.int("fails").min(2).into();
            task["question"] = "".into();
            task["state"] = "waiting".into();
        } else if state != "running" {
            task["state"] = "waiting".into();
            task["fault"] = "The user said something after it was handed in: see below.".into();
        }
        Ok(state)
    })?;
    if state == "running" {
        repo.caller.say("Noted. Its worker sees it at its next command.");
        return Ok(());
    }
    screen(repo)
}

pub(super) fn drop(repo: &Repo, words: &Words) -> Result<()> {
    only_lead(repo, "drops something")?;
    let id = words.id()?;
    if words.given.len() == 3 {
        let number: i64 = words.at(1).parse().or_else(|_| stop(format!("'{}' is no number of an item.", words.at(1))))?;
        repo.change(|book| {
            let task = find_mut(book, id)?;
            if left(task) == 1 {
                return stop(format!("That is its last item. All of it: agent task drop {id} \"THE USER'S WORDS\""));
            }
            let item = item_mut(task, number)?;
            if item.str("state") != "open" {
                return stop(format!("Item {number} is {} already. Is it to be undone? agent task tell {id} \"Undo item {number}\"", item.str("state")));
            }
            item["state"] = "dropped".into();
            task.list_mut("notes").push(json!({"text": format!("Item {number} is no longer wanted: {}", words.at(2)), "at": now(), "told": false}));
            Ok(())
        })?;
        repo.caller.say(format!("Dropped item {number} of bundle {id}."));
        return Ok(());
    }
    stop_running(repo, id);
    // What is on its way to main right now is there in a moment, and then it is too late to drop it.
    let _one = repo.lock("land", "", Some(&json!({"id": id})))?;
    repo.change(|book| {
        event(book, "dropped", json!({"task": id, "why": words.at(1)}));
        let task = find_mut(book, id)?;
        if matches!(task.str("state"), "accepted" | "dropped") {
            return stop(format!("Bundle {id} is {} already.", task.str("state")));
        }
        task["state"] = "dropped".into();
        worker::release(repo, task)?;
        disk::task_ended(repo, task);
        task["dropped"] = words.at(1).into();
        Ok(())
    })?;
    repo.caller.say(format!("Dropped bundle {id}. Has it a worker? Stop that one. What was done stays on the branch {}.", book::branch(id)));
    Ok(())
}

pub(super) fn pause(repo: &Repo, words: &Words) -> Result<()> {
    only_lead(repo, "pauses the work")?;
    let finish = words.has("--finish");
    let (running, spare) = repo.change(|book| {
        book::lead(repo, book);
        book["paused"] = words.at(0).into();
        event(book, "paused", json!({"why": words.at(0)}));
        if finish {
            return Ok((Vec::new(), Vec::new()));
        }
        let at_work: Vec<(i64, String)> = book.list("tasks").iter().filter(|task| task.str("state") == "running").map(|task| (task.id(), book::who(task).to_string())).collect();
        book["stopped"] = at_work.iter().map(|(_, who)| who.as_str()).filter(|who| !who.is_empty() && *who != book.str("manager")).collect::<Vec<_>>().into();
        Ok((at_work, vec![book.text("manager"), me(repo.caller, book)]))
    })?;
    if finish {
        repo.caller.say("Nothing new starts. What is at work goes on to its end. Again all, on the user's word: agent task resume");
        return Ok(());
    }
    std::fs::create_dir_all(&repo.slots)?;
    // The hooks and the rooms look for this before they look at anything else.
    std::fs::File::options().create(true).append(true).open(repo.slots.join("paused"))?;
    rooms::stop(repo, &spare)?;
    for (id, _) in &running {
        stop_running(repo, *id);
    }
    super::builder::halt(repo);
    repo.change(|book| {
        for (id, _) in &running {
            let task = find_mut(book, *id)?;
            if task.str("state") == "running" {
                worker::release(repo, task)?;
                task["state"] = "waiting".into();
            }
        }
        Ok(())
    })?;
    repo.caller.say("Paused: all workers are stopped, and their work is kept. Again, on the user's word: agent task resume");
    Ok(())
}

/// All goes on, or only these bundles and what is wished from now on.
pub(super) fn resume(repo: &Repo, words: &Words) -> Result<()> {
    only_lead(repo, "resumes the work")?;
    let only = words.all("--only").iter().map(|id| id.parse().or_else(|_| stop(format!("'{id}' is no number of a bundle.")))).collect::<Result<Vec<i64>>>()?;
    repo.change(|book| {
        for id in &only {
            find(book, *id)?;
        }
        for task in book.list_mut("tasks") {
            let held = !only.is_empty() && !only.contains(&task.id()) && !task.is("quick") && !matches!(task.str("state"), "accepted" | "dropped");
            if held || task.is("held") {
                task["held"] = held.into();
            }
        }
        book["paused"] = "".into();
        book["stopped"] = json!([]);
        Ok(())
    })?;
    let _ = std::fs::remove_file(repo.slots.join("paused"));
    super::builder::wake(repo)?;
    screen(repo)
}

pub(super) fn show(repo: &Repo, words: &Words) -> Result<()> {
    let book = repo.read()?;
    let caller = repo.caller;
    if words.given.is_empty() {
        let (over, open): (Vec<&Value>, Vec<&Value>) = book.list("tasks").iter().partition(|task| matches!(task.str("state"), "accepted" | "dropped"));
        for task in over.iter().skip(over.len().saturating_sub(15)).chain(&open) {
            caller.say(format!("{} {}: {}{}", task.id(), task.str("state"), task.str("name"), if matches!(task.str("state"), "accepted" | "dropped") { String::new() } else { wishes(task) }));
        }
        let limit = if unlimited(caller) { "no limit".into() } else { repo.config().workers.to_string() };
        caller.say(format!("{} open, {} finished or dropped. Workers at once: {limit}.", open.len(), over.len()));
        return Ok(());
    }
    let task = find(&book, words.id()?)?;
    caller.say(format!("Bundle {}: {}", called(task), task.str("state")));
    for item in task.list("items") {
        caller.say(format!("  {}. {}: {}", item.int("n"), item.str("state"), item.str("words")));
        for (word, said) in [("done", item.str("said")), ("on main as", item.str("landed"))] {
            if !said.is_empty() {
                caller.say(format!("     {word}: {said}"));
            }
        }
        for why in item.strs("why") {
            caller.say(format!("     failed: {why}"));
        }
    }
    for (at, one) in task.list("tries").iter().enumerate() {
        caller.say(format!("  Try {}: {} {}, {} ago{}", at + 1, one.str("model"), one.str("effort"), ago(one.num("at")), if one.is("failed") { format!(", failed: {}", one.str("failed")) } else { String::new() }));
    }
    for note in task.list("notes") {
        caller.say(format!("  The user: {}", note.str("text")));
    }
    for key in ["fault", "question", "dropped"] {
        if task.is(key) {
            caller.say(format!("  {key}: {}", task.str(key)));
        }
    }
    Ok(())
}

pub(super) fn init(repo: &Repo, words: &Words) -> Result<()> {
    crate::setup::init(repo, words.has("--shared"), words.option("--main"))?;
    book::begin(repo)
}
