//! A fresh clone in an empty folder has the list and passes the check, or the project is not ready.

use serde_json::{json, Value};
use std::fs;
use std::path::Path;

use super::items::{self, Remote};
use super::save::{listed, settings_saved};
use super::{base, clean, folder, ours, path_text, take, LIST};
use crate::repo::{decode, git, now, os, quote, short, Fields, Repo};
use crate::workflows::kind;
use crate::{stop, Result};

/// What a clone must show the same: the open tasks, the standing wishes and the goal.
fn same_as(book: &Value) -> Value {
    let open: Vec<Value> = book
        .list("tasks")
        .iter()
        .filter(|task| !matches!(task.str("state"), "accepted" | "dropped"))
        .map(|task| json!([task.id(), task.strs("words"), task.str("brief")]))
        .collect();
    json!([open, book["always"], book["goal"]])
}

/// The check over every file, as a fresh machine would run it.
fn check(repo: &Repo, clone: &Repo) -> Result<Option<String>> {
    let config = clone.config().check.clone();
    if config.is_empty() {
        return Ok(Some("the project has no check, so nothing shows that a clone builds".into()));
    }
    let root = clone.here.clone();
    let files = git(repo.caller, &["ls-files", "-z"], &root)?;
    let quoted: Vec<String> = files.split('\0').filter(|name| !name.is_empty()).map(quote).collect();
    let script = config.replace("{files}", &quoted.join(" "));
    let seconds = (clone.config().timeout_minutes.max(1) * 60).to_string();
    // From a file: one word of a command cannot hold the names of a large project.
    let file = clone.home.join("wrap-check.sh");
    fs::write(&file, os(&script).as_encoded_bytes())?;
    let mut run = repo.caller.command("timeout");
    let run = run.args(["-k", "10", &seconds, "sh"]).arg(&file).current_dir(&root).output()?;
    fs::remove_file(&file)?;
    let said = format!("{}{}", decode(&run.stdout), decode(&run.stderr));
    Ok((!run.status.success()).then(|| format!("`{}` fails: {}", short(&config, 60), short(&crate::copies::tail(&said, 6), 600))))
}

/// Clones, takes over and builds. What is wrong, and what was tried of the unfinished work.
fn clone_of(repo: &Repo, book: &Value, remote: &Remote, url: &str, at: &Path) -> Result<(Vec<String>, String)> {
    let mut wrong = Vec::new();
    let from = folder(repo, url).map_or_else(|| url.to_string(), |path| path_text(&path));
    git(repo.caller, &["clone", "-q", &from, &path_text(at)], &base(repo))?;
    let caller = repo.caller.in_folder(at)?;
    let clone = Repo::open(&caller)?;
    fs::create_dir_all(&clone.home)?;
    if !take::take_over(&clone, false)? {
        return Ok((vec!["a clone finds no saved list on origin".into()], String::new()));
    }
    let taken = clone.read()?;
    if same_as(&taken) != same_as(book) {
        wrong.push("the clone's list, wishes or goal differ from those here: agent task wrap-up save again".into());
    }
    // Every picture and other file that the list names must be there, and the same.
    let mut here = std::collections::BTreeSet::new();
    super::save::named_in(repo, &listed(book), &mut here);
    for file in here {
        let Ok(name) = file.strip_prefix(&repo.home) else { continue };
        let kept = book["wrapup"].strs("unsaved").iter().any(|line| line.starts_with(&path_text(&file)));
        if !kept && fs::read(clone.home.join(name)).ok() != fs::read(&file).ok() {
            wrong.push(format!("the clone lacks {} or has another one", name.display()));
        }
    }
    let clone = Repo::open(&caller)?; // Its settings are there now.
    wrong.extend(check(repo, &clone)?.map(|why| format!("in a fresh clone {why}")));
    let mut picked = String::new();
    if let Some(name) = remote.saved.keys().find(|name| *name != LIST) {
        git(repo.caller, &["checkout", "-q", "-B", "picked-up", &format!("origin/{name}")], at)?;
        picked = match check(repo, &clone)? {
            None => format!("{name} is picked up and passes the check."),
            Some(why) => format!("{name} is picked up; it is unfinished and {why}"),
        };
    }
    let _ = fs::remove_dir_all(&clone.slots);
    Ok((wrong, picked))
}

pub fn proof(repo: &Repo) -> Result<()> {
    let book = super::asked(repo)?;
    let found = ours(repo)?;
    if !book["wrapup"].is("saved") {
        return stop("Not yet: first agent task wrap-up save, then clean.");
    }
    let remote = items::remote(repo)?;
    let at = std::env::temp_dir().join(format!("agent-wrap-proof-{}-{}", std::process::id(), now() as u64));
    let tried = clone_of(repo, &book, &remote, &found.url, &at);
    // The folder made just above, by its full name.
    let _ = fs::remove_dir_all(&at);
    let (mut wrong, picked) = tried?;
    let open: Vec<&Value> = book.list("tasks").iter().filter(|task| !matches!(task.str("state"), "accepted" | "dropped")).collect();
    let faults: Vec<String> = open.iter().filter(|task| task.is("fault") || kind(task) == "fix").map(|task| task.id().to_string()).collect();
    if !faults.is_empty() {
        wrong.push(format!("known faults are not fixed: tasks {}", faults.join(", ")));
    }
    if !settings_saved(repo)? {
        wrong.push(format!("{} is not committed, so a clone has no settings", crate::repo::CONFIG));
    }
    let survey = clean::survey(repo, &book, &remote)?;
    if !survey.sure.is_empty() {
        wrong.push("agent task wrap-up clean has not removed all yet".into());
    }
    let waiting: Vec<&str> = survey.ask.iter().filter(|entry| !clean::answered(&book, entry)).map(|entry| entry.name.as_str()).collect();
    if !waiting.is_empty() {
        wrong.push(format!("{} wait for the user's answer (agent task wrap-up clean): {}", waiting.len(), short(&waiting.join(", "), 400)));
    }
    let since = book["wrapup"].num("at");
    let fixed: Vec<String> = book.list("tasks").iter().filter(|task| task.str("state") == "accepted" && kind(task) == "fix" && task.list("tries").iter().any(|one| one.num("at") >= since)).map(|task| format!("{} {}", task.id(), short(task.strs("words").first().copied().unwrap_or(""), 60))).collect();
    let unfinished: Vec<String> = book["saved"].as_object().into_iter().flatten().map(|(name, _)| name.clone()).collect();
    let lost: Vec<&str> = survey.ask.iter().filter(|entry| clean::answered(&book, entry)).map(|entry| entry.name.as_str()).collect();
    let mut said = vec![if wrong.is_empty() { "READY.".to_string() } else { format!("NOT ready:\n  {}", wrong.join("\n  ")) }];
    for (title, some) in [("Fixed", fixed), ("Unfinished, on origin", unfinished), ("Removed here", book["wrapup"].strs("removed").iter().map(|each| each.to_string()).collect())] {
        if !some.is_empty() {
            said.push(format!("{title}:\n  {}", some.join("\n  ")));
        }
    }
    if !lost.is_empty() {
        said.push(format!("Not saved, as the user agreed:\n  {}", lost.join("\n  ")));
    }
    said.extend((!picked.is_empty()).then_some(picked));
    if wrong.is_empty() {
        let root = repo.checkout().unwrap_or_else(|| repo.here.clone());
        said.push(format!("A clone of {} has it all, so the user can delete {}. Never delete it yourself. Report this.", found.url, root.display()));
        repo.change(|book| {
            if let Some(book) = book.as_object_mut() {
                book.shift_remove("wrapup");
            }
            Ok(())
        })?;
    } else {
        said.push("Do not tell the user that the folder can be deleted.".into());
    }
    repo.caller.say(said.join("\n"));
    Ok(())
}
