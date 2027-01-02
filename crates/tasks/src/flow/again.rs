//! What an agent is told at the start of a conversation, and after its app shortened it: who it is here, and what is to do.

use std::path::Path;

use super::book::{called, who};
use crate::repo::{me, quote, short, text, Fields, Repo};
use crate::Caller;

const SHORTENED: &str = "The conversation was shortened.";

/// For a new conversation of the user's in the main checkout: the open work, where nobody is at it.
pub fn begin(folder: &Path) -> Option<String> {
    let caller = Caller::own().ok()?.in_folder(folder).ok()?;
    // What the builder had begun before the computer was off goes on with the first session, whoever it is.
    if let Some(repo) = Repo::look(&caller).ok().filter(|repo| repo.home.join("builds").is_dir()) {
        let _ = super::builder::wake(&repo);
    }
    if caller.var("T3CODE_THREAD_ID").starts_with(agent_base::DELEGATED) || !caller.var("AGENT_ID").is_empty() || caller.var_os("AGENT_ROOM").is_some() {
        return None;
    }
    let repo = Repo::look(&caller).ok()?;
    if repo.worker_slot().is_some() {
        return None;
    }
    super::lead::begin(&repo, &repo.read().ok()?)
}

pub fn again(folder: &Path) -> Option<String> {
    let caller = Caller::own().ok()?.in_folder(folder).ok()?;
    let repo = Repo::look(&caller).ok()?;
    let book = repo.read().ok()?;
    let (me, here) = (me(&caller, &book), repo.worker_slot());
    let open: Vec<_> = book.list("tasks").iter().filter(|task| !matches!(task.str("state"), "accepted" | "dropped")).collect();
    if let Some(task) = open.iter().find(|task| task.str("state") == "running" && (!me.is_empty() && who(task) == me || here.is_some_and(|slot| task.int("slot") == slot))) {
        let copy = quote(&text(&repo.slot(task.text("slot"))));
        if !task.is("quick") || here.is_some() {
            return Some(format!("{SHORTENED} You are the worker of bundle {}. Your copy, the only place you work in: cd {copy}. What is asked, what is done and how to hand in: `agent task` in your copy. Run it now.", short(&called(task), 200)));
        }
        return Some(format!("{SHORTENED} You were making a small change: \"{}\", in your copy: {copy}. Then: agent task done {} \"WHAT CHANGED\". All else: agent task", short(task.str("name"), 200), task.id()));
    }
    if let Some(task) = open.iter().find(|task| !me.is_empty() && task.str("reviewer") == me) {
        return Some(format!("{SHORTENED} You are the reviewer of bundle {}: agent task review {} shows all of it again.", short(&called(task), 200), task.id()));
    }
    (here.is_none() && !open.is_empty() && book.str("manager") == me).then(|| format!("{SHORTENED} You lead this project's tasks: `agent task` shows their state and how you work."))
}
