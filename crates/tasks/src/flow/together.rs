//! One check for all the work that waits for one: it is merged in a copy that stays warm, and checked once. What fails there
//! is asked of each part alone, by the project's own `again`, so that only the one that broke it gets it back.

use serde_json::{json, Value};
use std::path::Path;

use super::check::{again_on, whole};
use crate::checks::{findings, firsts, CANNOT_RUN, TIMED_OUT};
use crate::copies::{git_ok, git_said, prepare};
use crate::repo::{git, git_fine, git_file, names, Config, Fields, Lock, Repo};
use crate::Result;

const FILE: &str = "together.json";
/// So many others are checked with one. With more, one of them would mostly fail.
const MOST: usize = 5;
/// So many of the last verdicts are kept.
const KEPT: usize = 40;

fn read(repo: &Repo) -> Value {
    let said = std::fs::read(repo.home.join(FILE)).ok().and_then(|said| serde_json::from_slice(&said).ok());
    said.unwrap_or_else(|| json!({"passed": [], "alone": []}))
}

/// Only with the lock `check`.
fn keep(repo: &Repo, kind: &str, more: Vec<Value>) -> Result<()> {
    let mut all = read(repo);
    let list = all.list_mut(kind);
    list.extend(more);
    let old = list.len().saturating_sub(KEPT);
    list.drain(..old);
    let beside = repo.home.join(format!("{FILE}.new"));
    std::fs::write(&beside, all.to_string())?;
    Ok(std::fs::rename(beside, repo.home.join(FILE))?)
}

/// Tells who checks now that this work waits for the same.
pub(super) fn wait(repo: &Repo, id: i64, head: &str, base: &str) -> Result<Lock> {
    let held = repo.lock(&format!("waiting-{id}"), "", None)?;
    std::fs::write(repo.home.join(format!("waiting-{id}.json")), json!({"id": id, "head": head, "base": base}).to_string())?;
    Ok(held)
}

/// Whether this work passed with others.
pub(super) fn known(repo: &Repo, id: i64, head: &str) -> bool {
    read(repo).list("passed").iter().any(|one| one.list("parts").contains(&json!([id, head])))
}

/// Checks this work with all that waits. False: there is nothing else, or this one has to be looked at alone.
pub(super) fn check(repo: &Repo, config: &Config, task: &Value, head: &str, base: &str) -> Result<bool> {
    let caller = repo.caller;
    let before = read(repo);
    let alone = |part: &Value| before.list("alone").contains(part);
    let mine = json!([task.id(), head]);
    if alone(&mine) {
        return Ok(false);
    }
    let mut others = Vec::new();
    for entry in std::fs::read_dir(&repo.home)?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(id) = name.strip_prefix("waiting-").and_then(|rest| rest.strip_suffix(".json")?.parse::<i64>().ok()) else { continue };
        if id == task.id() || repo.is_free(&format!("waiting-{id}")) {
            continue;
        }
        let Some(one) = std::fs::read(entry.path()).ok().and_then(|said| serde_json::from_slice::<Value>(&said).ok()) else { continue };
        let part = json!([id, one.str("head")]);
        if !alone(&part) && !known(repo, id, one.str("head")) && git_ok(caller, &["merge-base", "--is-ancestor", one.str("base"), base], &repo.home)? {
            others.push(part);
        }
    }
    others.sort_by_key(|part| part[0].as_i64());
    // What passed and waits for its review comes along, as both will be on main: then neither is checked again to land.
    for one in repo.read()?.list("tasks").iter().filter(|one| one.str("state") == "review" && one.id() != task.id()) {
        let (Some(head), Some(from)) = (one["checked"][0].as_str(), one["checked"][1].as_str()) else { continue };
        if git_ok(caller, &["merge-base", "--is-ancestor", from, base], &repo.home)? {
            others.push(json!([one.id(), head]));
        }
    }
    if others.is_empty() {
        return Ok(false);
    }
    let copy = repo.slot("together");
    prepare(repo, &copy, head, false)?;
    let mut parts = vec![mine.clone()];
    for part in others.into_iter().take(MOST) {
        if git_ok(caller, &["merge", "-q", "--no-edit", "--no-verify", part[1].as_str().unwrap_or_default()], &copy)? {
            parts.push(part);
        } else if git_file(caller, &copy, "MERGE_HEAD")?.exists() {
            git(caller, &["merge", "--abort"], &copy)?; // It meets that one when it lands.
        }
    }
    if parts.len() == 1 {
        return Ok(false);
    }
    let all = git(caller, &["rev-parse", "HEAD"], &copy)?;
    prepare(repo, &copy, &all, false)?; // With the submodules as all together want them.
    let files = names(caller, &["diff", "--name-only", base, "HEAD"], &copy)?;
    let (code, text) = whole(repo, task, config, &files, &copy, "check-together")?;
    let broken = if code == 0 { Some(Vec::new()) } else { breakers(repo, config, task, &parts, base, code, &text, &copy)? };
    let Some(broken) = broken else {
        keep(repo, "alone", parts)?;
        return Ok(false);
    };
    let good: Vec<Value> = parts.into_iter().filter(|part| !broken.contains(part)).collect();
    let passed = good.contains(&mine);
    keep(repo, "alone", broken)?;
    keep(repo, "passed", vec![json!({"base": base, "parts": good})])?;
    Ok(passed)
}

/// The parts that fail with one of these faults also by themselves. None: that is not clear.
#[expect(clippy::too_many_arguments)]
fn breakers(repo: &Repo, config: &Config, task: &Value, parts: &[Value], base: &str, code: i32, text: &str, copy: &Path) -> Result<Option<Vec<Value>>> {
    let found = findings(text, copy, config.style.as_ref());
    let here = copy.to_string_lossy();
    let mut open: Vec<String> = firsts(&found.problems).map(|line| line.replace(&*here, "").trim().to_string()).collect();
    if code == TIMED_OUT || CANNOT_RUN.contains(&code) {
        return Ok(None);
    }
    if open.is_empty() {
        return Ok((!found.style.is_empty()).then(Vec::new));
    }
    prepare(repo, copy, base, false)?;
    let Some(old) = again_on(repo, task, config, &open, copy)? else { return Ok(None) };
    open.retain(|line| !old.contains(line));
    let (mut broken, mut seen) = (Vec::new(), Vec::new());
    for part in parts.iter().filter(|_| !open.is_empty()) {
        prepare(repo, copy, part[1].as_str().unwrap_or_default(), false)?;
        let Some(fails) = again_on(repo, task, config, &open, copy)? else { return Ok(None) };
        if !fails.is_empty() {
            broken.push(part.clone());
            seen.extend(fails);
        }
    }
    // What none of them does alone, they do together.
    Ok(open.iter().all(|line| seen.contains(line)).then_some(broken))
}

/// The commit that was checked, where the copy still holds just that and what git itself merged in from main.
pub(super) fn as_checked(repo: &Repo, task: &Value, path: &Path) -> Result<Option<String>> {
    let Some(head) = task["checked"][0].as_str() else { return Ok(None) };
    let merged = git_fine(repo.caller, &["merge-tree", "--write-tree", head, &repo.main], path)?;
    let tree = String::from_utf8_lossy(&merged.stdout).lines().next().unwrap_or_default().to_string();
    Ok((merged.status.success() && tree == git_said(repo.caller, &["rev-parse", "HEAD^{tree}"], path)?).then(|| head.to_string()))
}

/// Whether this work was checked with all that came to main since: then it needs no second check to land.
pub(super) fn stands(repo: &Repo, task: &Value, path: &Path, base: &str) -> Result<bool> {
    let Some(head) = as_checked(repo, task, path)? else { return Ok(false) };
    let part = json!([task.id(), head]);
    let book = repo.read()?;
    for one in read(repo).list("passed").iter().filter(|one| one.list("parts").contains(&part)) {
        let since = git_said(repo.caller, &["rev-list", "--first-parent", &format!("{}..{base}", one.str("base"))], path)?;
        let ours = |commit: &str| {
            let landed = book.list("events").iter().find(|event| event.str("kind") == "landed" && event.str("commit") == commit);
            landed.is_some_and(|event| one.list("parts").contains(&json!([event.int("task"), event.str("head")])))
        };
        if git_ok(repo.caller, &["merge-base", "--is-ancestor", one.str("base"), base], path)? && since.lines().all(ours) {
            return Ok(true);
        }
    }
    Ok(false)
}
