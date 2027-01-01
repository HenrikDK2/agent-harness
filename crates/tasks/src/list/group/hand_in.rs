//! Bring members' work into the group copy and close the members when that copy lands.

use std::{collections::{BTreeMap, BTreeSet}, path::Path};

use serde_json::{json, Value};

use crate::copies::{conflicts, within};
use crate::repo::{closed, failures, find, find_mut, git, git_fine, names, short, Fields, Repo};
use crate::{stop, Result};

use super::{areas, members};

pub(crate) fn merge(repo: &Repo, task: &Value) -> Result<Value> {
    let path = repo.slot(task.text("slot"));
    let book = repo.read()?;
    let mut report = json!({});
    for id in members(task) {
        let member = find(&book, id)?;
        if member["grouped"].as_i64() != Some(task.id()) {
            continue;
        }
        let branch = format!("refs/heads/agent-work/{id}");
        let tip = git_fine(repo.caller, &["rev-parse", "-q", "--verify", &branch], &path)?;
        let key = id.to_string();
        if !tip.status.success() {
            report[&key] = json!({"status": "no branch"});
            continue;
        }
        let tip = String::from_utf8_lossy(&tip.stdout);
        let tip = tip.trim();
        let range = format!("{}...{tip}", repo.main);
        let changed = names(repo.caller, &["diff", "--name-only", &range], &path)?;
        let merged = git_fine(repo.caller, &["merge", "-q", "--ff", "--no-edit", "--no-autostash", tip], &path)?;
        if merged.status.success() {
            report[&key] = json!({"status": "merged", "tip": tip, "files": changed});
            continue;
        }
        let files = conflicts(repo.caller, &path)?;
        if files.is_empty() {
            return stop(format!("Could not merge task {id} ({tip}): {}", String::from_utf8_lossy(&merged.stderr).trim()));
        }
        git(repo.caller, &["merge", "--abort"], &path)?;
        report[&key] = json!({"status": "conflicts", "tip": tip, "files": files});
    }
    Ok(report)
}

pub(crate) fn brief(book: &Value, task: &Value, review: bool) -> Result<Vec<String>> {
    let ids = if review { super::included(task).collect() } else { members(task) };
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut lines = vec!["Group members (in order). Full details: agent task show ID".into()];
    for id in ids {
        let member = find(book, id)?;
        let status = if review {
            String::new()
        } else {
            let facts = &task["group_merge"][id.to_string()];
            match facts.str("status") {
                "conflicts" => format!(" (conflicts at {} in {})", facts.str("tip"), facts.strs("files").join(", ")),
                "merged" => format!(" (merged {})", facts.str("tip")),
                _ => " (no branch)".into(),
            }
        };
        let words = member.strs("words");
        let name = if member.is("name") { member.str("name") } else { words.first().copied().unwrap_or("") };
        let name = short(name, 70);
        let words = if words.len() > 2 { vec![words[0], words[words.len() - 1]] } else { words };
        lines.push(format!("  {id} {name}{status}\n    User: {}\n    Brief: {}",
            short(&words.join(" / "), 320), short(member.str("brief"), 320)));
        if review {
            let references = member.strs("reference");
            if !references.is_empty() {
                lines.push(format!("    Reference pictures: {}", references[references.len().saturating_sub(6)..].join(" ")));
            }
            continue;
        }
        let refusal = member.str("sent_back");
        let refusal = if refusal.is_empty() { failures(member).last().copied().unwrap_or("") } else { refusal };
        if !refusal.is_empty() {
            lines.push(format!("    Last refusal: {}", short(refusal, 200)));
        }
        lines.extend(crate::brief::wishes(book, member));
    }
    if review {
        lines.push(format!("Judge these members together. For a no, name the affected member in each issue: agent task judge {} no \"MEMBER: broke: WHAT\".", task.id()));
        return Ok(lines);
    }
    lines.push(format!("Hand in once with agent task done {} \"WHAT CHANGED\". For unfinished members add --left ID \"WHY\" for each.", task.id()));
    Ok(lines)
}

pub(crate) fn left(task: &Value, given: &[(String, String)], retry: bool) -> Result<Value> {
    if !task.is("group") && !given.is_empty() {
        return stop("--left names an unfinished member of a group.");
    }
    if given.is_empty() && retry {
        return Ok(task["group_left"].clone());
    }
    let ids = members(task);
    let mut left = BTreeMap::new();
    for (id, why) in given {
        let key = id.parse().ok().filter(|id| ids.contains(id));
        if key.is_none() || why.trim().is_empty() {
            return stop(format!("--left needs a member of this group and a reason: {id}"));
        }
        left.insert(key.unwrap_or_default().to_string(), why);
    }
    Ok(json!(left))
}

pub(crate) fn verify(repo: &Repo, task: &Value, path: &Path, changed: &[String], live: &[String]) -> Result<()> {
    if !task.is("group") {
        return Ok(());
    }
    let book = repo.read()?;
    let changed: BTreeSet<_> = changed.iter().chain(live).map(String::as_str).collect();
    let mut missing = Vec::new();
    for id in members(find(&book, task.id())?) {
        let key = id.to_string();
        if task["group_left"].get(&key).is_some() {
            continue;
        }
        let merge = &task["group_merge"][&key];
        if merge.str("status") == "merged" && merge.is("files")
            && merge.strs("files").iter().any(|name| changed.contains(name))
            && within(repo.caller, merge.str("tip"), "HEAD", path)? {
            continue;
        }
        let member = find(&book, id)?;
        let named = areas::named(path, member);
        if !named.iter().any(|name| changed.contains(name.as_str())) && !task["group_warned"].list("ids").contains(&id.into()) {
            missing.push(id);
        }
    }
    if missing.is_empty() {
        return Ok(());
    }
    repo.change(|book| {
        let own = find_mut(book, task.id())?;
        let mut warned = own["group_warned"].list("ids").to_vec();
        warned.extend(missing.iter().copied().map(Value::from));
        own["group_warned"] = json!({"ids": warned});
        Ok(())
    })?;
    stop(format!("Say what became of {}. Leave unfinished members with --left ID \"WHY\", then hand in again.", crate::read::joined(&missing)))
}

pub(crate) fn landed(book: &mut Value, group: &Value, commits: &[String]) -> Result<()> {
    for id in members(group) {
        if find(book, id)?["grouped"].as_i64() != Some(group.id()) {
            continue;
        }
        let task = find_mut(book, id)?;
        let why = group["group_left"][id.to_string()].as_str().unwrap_or_default();
        task["grouped"] = Value::Null;
        task["finished"] = "".into();
        if why.is_empty() {
            task["state"] = "accepted".into();
            let mut landed = task.list("landed").to_vec();
            for commit in commits {
                let commit = json!(commit);
                if !landed.contains(&commit) {
                    landed.push(commit);
                }
            }
            task["landed"] = landed.into();
            task["message"] = format!("Landed with group {}", group.id()).into();
            task["told"] = true.into();
            closed(task);
        } else {
            task["state"] = "open".into();
            task["group_left_reason"] = why.into();
            task["sent"] = 0.into();
        }
    }
    Ok(())
}

pub(crate) fn proofs(repo: &Repo, task: &Value, path: &Path, before: &BTreeSet<String>) -> Result<Value> {
    if task.is("passed") && task["after"].is("group_proofs") {
        return Ok(task["after"].clone());
    }
    let book = repo.read()?;
    let mut failed = Vec::new();
    let mut pictures = BTreeSet::new();
    let mut reports = Vec::new();
    let included = super::included(task).filter_map(|id| find(&book, id).ok())
        .filter(|member| member["grouped"].as_i64() == Some(task.id()));
    for one in std::iter::once(task).chain(included).filter(|one| one.is("proof")) {
        let shown = crate::checks::take_proof(repo, one, path, "after", true, 0.0)?;
        let wrote = crate::checks::rewritten(repo.caller, path, before)?;
        if !wrote.is_empty() {
            crate::copies::set_apart(repo, task, path, &wrote)?;
        }
        if shown.int("code") != 0 {
            failed.push(format!("  Task {} (exit {}): {}\n{}", one.id(), shown.int("code"), one.str("proof"), shown.str("text")));
        }
        pictures.extend(shown.strs("pictures").into_iter().map(str::to_string));
        if shown.is("text") {
            reports.push(format!("Task {}: {}", one.id(), shown.str("text")));
        }
    }
    if failed.is_empty() {
        Ok(json!({"code": 0, "pictures": pictures, "text": reports.join("\n"), "group_proofs": true}))
    } else {
        stop(format!("Proofs failed:\n{}", failed.join("\n")))
    }
}
