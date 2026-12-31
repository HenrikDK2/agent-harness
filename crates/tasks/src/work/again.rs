//! What an agent is told after its app shortened the conversation: who it is here, under 1,500 characters.

use std::path::Path;

use super::claim::last_try;
use super::judge::{came_back, to_fix};
use super::repo::{failures, me, quote, short, text, Fields, Repo};
use super::workflows::{flow, of_stage};
use super::Caller;

const MOST: usize = 1490;
const SHORTENED: &str = "The conversation was shortened.";

pub fn again(folder: &Path) -> Option<String> {
    let caller = Caller::own().ok()?.in_folder(folder).ok()?;
    let repo = Repo::look(&caller).ok()?;
    let book = repo.read().ok()?;
    let who = me(&caller, &book);
    let here = repo.worker_slot();
    let running = |each: &&serde_json::Value| each.str("state") == "running";
    let own = book.list("tasks").iter().filter(running).find(|task| !who.is_empty() && last_try(task).str("who") == who || here.is_some() && task["slot"].as_i64() == here);
    let Some(task) = own else {
        let open = book.list("tasks").iter().any(|each| !matches!(each.str("state"), "accepted" | "dropped"));
        return (here.is_none() && open && book.str("manager") == who).then(|| format!("{SHORTENED} You lead this project's tasks: `agent task` shows their state."));
    };
    let id = task.id();
    let tries = task.list("tries").len();
    let key = if tries > 1 { format!("{id}.{tries}") } else { id.to_string() };
    let copy = quote(&text(&repo.slot(task.text("slot"))));
    let head = format!("{SHORTENED} You are the worker of task {id}. Your copy, the only place you work in: cd {copy}");
    let mut middle = vec!["The user said:".to_string()];
    middle.extend(task.strs("words").iter().map(|words| format!("  {}", short(words, 500))));
    if task.is("brief") {
        middle.push(format!("The manager found out: {}", short(&of_stage(task), 400)));
    }
    let how = flow(task);
    let stage = how.stages.get(task.int("stage") as usize).map(|(name, _)| format!("Stage now: {name}. Leave later stages alone."));
    let mut wrong: Vec<String> = to_fix(task).iter().take(3).enumerate().map(|(at, issue)| format!("  {}. {}", at + 1, short(issue, 140))).collect();
    if wrong.is_empty() {
        wrong.extend(failures(task).last().map(|why| format!("  {}", short(why, 250))));
    }
    if task.is("sent_back") {
        wrong.push(format!("  It could not land: {}", short(task.str("sent_back"), 200)));
    }
    let mut tail = Vec::new();
    tail.extend(stage);
    if !wrong.is_empty() {
        tail.push("Still wrong, the worst first:".into());
        tail.extend(wrong);
    }
    let back = came_back(task);
    if !back.is_empty() {
        let new: Vec<String> = back.iter().map(|number| format!("\"New {number}: ...\"")).collect();
        tail.push(format!("Came twice: a wholly different method, or `stuck`. `done` wants {}.", new.join(", ")));
    }
    let at = tail.len();
    tail.push(if task.is("proof") {
        format!("Proof: agent task proof {key}   ({})", short(task.str("proof"), 150))
    } else {
        format!("Proof: agent task proof {key} \"COMMAND\"")
    });
    tail.push(format!("Hand in: agent task done {key} \"WHAT CHANGED\". The whole brief again: `agent task` in your copy."));
    // The newest of what was tried, as far as there is room: how to hand in is never cut off.
    let mut tried: Vec<String> = task.list("tries").iter().map(|each| each.str("way")).filter(|way| !way.is_empty()).map(|way| format!("  {way}")).collect();
    tried.drain(..tried.len().saturating_sub(3));
    let long = |lines: &[String]| lines.iter().map(|line| line.chars().count() + 1).sum::<usize>();
    while !tried.is_empty() && head.chars().count() + long(&tail) + long(&tried) + 30 > MOST - 60 {
        tried.remove(0);
    }
    if !tried.is_empty() {
        tried.insert(0, "Tried, and not enough:".into());
        tail.splice(at..at, tried);
    }
    let tail = tail.join("\n");
    let middle = middle.join("\n");
    // What the user said gives way, never how to prove it and hand it in.
    let room = MOST.saturating_sub(head.chars().count() + tail.chars().count() + 2);
    let middle: String = if middle.chars().count() > room { middle.chars().take(room.saturating_sub(3)).chain("...".chars()).collect() } else { middle };
    Some(format!("{head}\n{middle}\n{tail}").chars().take(MOST).collect())
}
