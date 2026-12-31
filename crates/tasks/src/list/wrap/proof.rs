//! A fresh clone in an empty folder has the list and passes the check, or the project is not ready.

use serde_json::{json, Value};
use std::fs;
use std::path::Path;

use super::files::{source, unlisted};
use super::items::{self, inventory, Remote};
use super::save::{named_files, settings_saved, still_has};
use super::{ancestor, base, clean, folder, ours, path_text, sha, take, LIST};
use crate::checks::{self, TIMED_OUT};
use crate::repo::{git, git_fine, os, quote, short, Fields, Repo, CONFIG};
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

/// The check over every file, as a fresh machine would run it: in the room and under the limits of any check.
fn check(repo: &Repo, clone: &Repo) -> Result<Option<String>> {
    let config = clone.config().check.clone();
    if config.is_empty() {
        return Ok(Some("the project has no check, so nothing shows that a clone builds".into()));
    }
    let root = clone.here.clone();
    let files = git(repo.caller, &["ls-files", "-z"], &root)?;
    let quoted: Vec<String> = files.split('\0').filter(|name| !name.is_empty()).map(quote).collect();
    let script = config.replace("{files}", &quoted.join(" "));
    // From a file: one word of a command cannot hold the names of a large project.
    let file = clone.home.join("wrap-check.sh");
    fs::write(&file, os(&script).as_encoded_bytes())?;
    let log = repo.home.join("logs").join("wrap-proof.log");
    let minutes = clone.config().timeout_minutes.max(1) as f64;
    let (code, said, _) = checks::run(repo.caller, &format!("sh {}", quote(&path_text(&file))), &root, minutes, &log, "wrap-proof", None)?;
    fs::remove_file(&file)?;
    let how = if code == TIMED_OUT { "does not end in time" } else { "fails" };
    Ok((code != 0).then(|| format!("`{}` {how}: {}", short(&config, 60), short(&crate::copies::tail(&said, 6), 600))))
}

/// What origin has no longer as it was saved, or never got.
fn gone(repo: &Repo, book: &Value, remote: &Remote) -> Result<Vec<String>> {
    let mut wrong = Vec::new();
    for (name, saved) in book["tips"].as_object().into_iter().flatten() {
        let saved = saved.as_str().unwrap_or_default();
        if !still_has(repo, remote, name, saved)? {
            wrong.push(format!("origin no longer has {name} as it was saved ({}). Look who changed it, or save again", saved.get(..10).unwrap_or(saved)));
        }
    }
    if let Some(here) = sha(repo, &format!("refs/heads/{}", repo.main))? {
        let has = match remote.main.as_deref().filter(|main| sha(repo, main).is_ok_and(|found| found.is_some())) {
            Some(main) => ancestor(repo, &here, main)?,
            None => false,
        };
        if !has {
            wrong.push(format!("origin's {} lacks commits of the one here: agent task wrap-up save", repo.main));
        }
    }
    // What `save` said it cannot take is not waited for: the user is asked about it.
    let told = |file: &Path| book["wrapup"].strs("unsaved").iter().any(|line| line.starts_with(&format!("{}: ", path_text(file))));
    for name in book.strs("given") {
        let here = source(repo, name);
        if here.symlink_metadata().is_ok() && unlisted(repo, book, &here, &remote.list)?.1.iter().any(|file| !told(file)) {
            wrong.push(format!("origin's list lacks what {} holds now: agent task wrap-up save", here.display()));
        }
    }
    Ok(wrong)
}

/// Clones, takes over and builds. What is wrong, and what was tried of the unfinished work.
fn clone_of(repo: &Repo, book: &Value, remote: &Remote, url: &str, at: &Path) -> Result<(Vec<String>, String)> {
    let mut wrong = Vec::new();
    let from = folder(repo, url).map_or_else(|| url.to_string(), |path| path_text(&path));
    git(repo.caller, &["clone", "-q", &from, &path_text(at)], &base(repo))?;
    if !git_fine(repo.caller, &["rev-parse", "-q", "--verify", "HEAD"], at)?.status.success() {
        let main = &repo.main;
        return Ok((vec![format!("origin's default branch is not {main}, so a plain clone checks nothing out. Set it there (on the host, or in a folder: git symbolic-ref HEAD refs/heads/{main}), then prove again")], String::new()));
    }
    let caller = repo.caller.in_folder(at)?;
    let clone = Repo::open(&caller)?;
    let _ = fs::remove_dir_all(&clone.slots); // Of a proof that was killed.
    fs::create_dir_all(&clone.home)?;
    if !take::take_over(&clone, false)? {
        return Ok((vec!["a clone finds no saved list on origin".into()], String::new()));
    }
    let tags = |folder: &Path| git(repo.caller, &["for-each-ref", "--format=%(refname:lstrip=2) %(objectname)", "refs/tags"], folder);
    let there = tags(at)?;
    let missing: Vec<String> = tags(&base(repo))?.lines().filter(|line| !there.lines().any(|other| other == *line)).filter_map(|line| line.split(' ').next()).map(str::to_string).collect();
    if !missing.is_empty() {
        wrong.push(format!("the clone lacks these tags or has others: {}", short(&missing.join(", "), 300)));
    }
    let taken = clone.read()?;
    if same_as(&taken) != same_as(book) {
        wrong.push("the clone's list, wishes or goal differ from those here: agent task wrap-up save again".into());
    }
    // Every picture and other file that goes with the list must be there, and the same.
    for file in named_files(repo, book).0 {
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
    // A build like any other: one at a time.
    let one = repo.lock("builder", "The builder is at work. Wait for it, then run the proof again.", None)?;
    // On disk beside the project's caches, and always the same name, so what a killed proof left goes with the next.
    let at = repo.slots.join("wrap-proof");
    if at.exists() {
        fs::remove_dir_all(&at)?;
    }
    fs::create_dir_all(&repo.slots)?;
    let tried = clone_of(repo, &book, &remote, &found.url, &at);
    let _ = fs::remove_dir_all(&at);
    drop(one);
    let (mut wrong, picked) = tried?;
    let open: Vec<&Value> = book.list("tasks").iter().filter(|task| !matches!(task.str("state"), "accepted" | "dropped")).collect();
    let faults: Vec<String> = open.iter().filter(|task| task.is("fault") || kind(task) == "fix").map(|task| task.id().to_string()).collect();
    if !faults.is_empty() {
        wrong.push(format!("known faults are not fixed: tasks {}", faults.join(", ")));
    }
    // Looked at afresh, after the build: minutes have passed, here and on origin.
    let inv = inventory(repo, &book, &found.url)?;
    if inv.refused.is_empty() {
        wrong.extend(gone(repo, &book, &inv.remote)?);
        let holds_settings = inv.remote.list.contains_key(&format!("files/{CONFIG}"));
        let survey = clean::survey(repo, &book, inv)?;
        wrong.extend(survey.unproven.clone());
        if !settings_saved(repo)? && !holds_settings {
            wrong.push(format!("{CONFIG} is not committed and not in origin's list, so a clone has no settings"));
        }
        if !book["wrapup"].strs("waiting").is_empty() {
            wrong.push("what waits for the user's yes is not on origin yet: agent task wrap-up save".into());
        }
        if !survey.sure.is_empty() {
            wrong.push("agent task wrap-up clean has not removed all yet".into());
        }
        let waiting: Vec<&str> = survey.ask.iter().filter(|entry| !clean::answered(&book, entry)).map(|entry| entry.name.as_str()).collect();
        if !waiting.is_empty() {
            wrong.push(format!("{} wait for the user's answer (agent task wrap-up clean): {}", waiting.len(), short(&waiting.join(", "), 400)));
        }
    } else {
        wrong.extend(inv.refused);
    }
    let since = book["wrapup"].num("at");
    let fixed: Vec<String> = book.list("tasks").iter().filter(|task| task.str("state") == "accepted" && kind(task) == "fix" && task.list("tries").iter().any(|one| one.num("at") >= since)).map(|task| format!("{} {}", task.id(), short(task.strs("words").first().copied().unwrap_or(""), 60))).collect();
    let unfinished: Vec<String> = book["saved"].as_object().into_iter().flatten().map(|(name, _)| name.clone()).collect();
    // What the user let go, also what went with a folder that is not here any more. An upload is no loss.
    let lost: Vec<&str> = book["wrapup"]["answered"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, _)| key.split_once(' '))
        .filter(|(group, _)| !matches!(*group, "users" | "upload"))
        .map(|(_, name)| name)
        .collect();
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
