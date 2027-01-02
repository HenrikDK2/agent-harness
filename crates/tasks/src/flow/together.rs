//! One check for all the work that waits for one: it is merged in a copy that stays warm, and checked once. What fails there
//! is asked of each part alone, by the project's own `again`, so that only the one that broke it gets it back.

use serde_json::{json, Value};
use std::path::Path;

use super::check::{again_on, compared, mended, said, whole, New, Ran};
use super::known::alike;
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
    said.unwrap_or_else(|| json!({"passed": [], "alone": [], "broken": []}))
}

fn keep(repo: &Repo, kind: &str, more: Vec<Value>) -> Result<()> {
    let _one = repo.lock("together-list", "", None)?;
    let all = read(repo);
    let mut list = all.list(kind).to_vec();
    list.extend(more);
    let old = list.len().saturating_sub(KEPT);
    list.drain(..old);
    write(repo, all, kind, list)
}

fn write(repo: &Repo, mut all: Value, kind: &str, list: Vec<Value>) -> Result<()> {
    all[kind] = list.into();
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

/// Whether this work passed, alone or with others. Its commit holds the main that it was made on.
pub(super) fn known(repo: &Repo, id: i64, head: &str) -> bool {
    read(repo).list("passed").iter().any(|one| one.list("parts").contains(&json!([id, head])))
}

pub(super) fn passed(repo: &Repo, base: &str, parts: Vec<Value>) -> Result<()> {
    keep(repo, "passed", vec![json!({"base": base, "parts": parts})])
}

/// What a check found broken is kept until the worker has it.
pub(super) fn broke(repo: &Repo, parts: Vec<(Value, String)>) -> Result<()> {
    keep(repo, "broken", parts.into_iter().map(|(part, why)| json!({"part": part, "why": why})).collect())
}

/// The bundle's worker has its answer. The same work asked about again is looked at again.
pub(super) fn heard(repo: &Repo, bundle: i64) -> Result<()> {
    let _one = repo.lock("together-list", "", None)?;
    let all = read(repo);
    let (own, left): (Vec<Value>, Vec<Value>) = all.list("broken").iter().cloned().partition(|one| one["part"][0] == bundle);
    if own.is_empty() { Ok(()) } else { write(repo, all, "broken", left) }
}

pub(super) enum Verdict {
    Passed,
    Broken(String),
    /// There is nothing else, or this one has to be looked at alone.
    Alone,
}

/// Checks this work with all that waits. Who broke something has the answer for it too, and is not checked again.
pub(super) fn check(repo: &Repo, config: &Config, task: &Value, head: &str, base: &str, copy: &Path) -> Result<Verdict> {
    let caller = repo.caller;
    let before = read(repo);
    let alone = |part: &Value| before.list("alone").contains(part);
    let mine = json!([task.id(), head]);
    // Another one may have checked this meanwhile.
    if known(repo, task.id(), head) {
        return Ok(Verdict::Passed);
    }
    if let Some(one) = before.list("broken").iter().find(|one| one["part"] == mine) {
        return Ok(Verdict::Broken(one.text("why")));
    }
    if !config.queue || alone(&mine) {
        return Ok(Verdict::Alone);
    }
    // What the user holds back lands who knows when.
    let held: Vec<i64> = repo.read()?.list("tasks").iter().filter(|one| one.is("held")).map(|one| one.id()).collect();
    let mut others = Vec::new();
    for entry in std::fs::read_dir(&repo.home)?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(id) = name.strip_prefix("waiting-").and_then(|rest| rest.strip_suffix(".json")?.parse::<i64>().ok()) else { continue };
        if id == task.id() || held.contains(&id) || repo.is_free(&format!("waiting-{id}")) {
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
    // Not what has to be looked at alone.
    for one in repo.read()?.list("tasks").iter().filter(|one| one.str("state") == "review" && !one.is("held") && one.id() != task.id()) {
        let (Some(head), Some(from)) = (one["checked"][0].as_str(), one["checked"][1].as_str()) else { continue };
        let part = json!([one.id(), head]);
        if !alone(&part) && git_ok(caller, &["merge-base", "--is-ancestor", from, base], &repo.home)? {
            others.push(part);
        }
    }
    if others.is_empty() {
        return Ok(Verdict::Alone);
    }
    prepare(repo, copy, head, false)?;
    let mut parts = vec![mine.clone()];
    for part in others.into_iter().take(MOST) {
        if git_ok(caller, &["merge", "-q", "--no-edit", "--no-verify", part[1].as_str().unwrap_or_default()], copy)? {
            parts.push(part);
        } else if git_file(caller, copy, "MERGE_HEAD")?.exists() {
            git(caller, &["merge", "--abort"], copy)?; // It meets that one when it lands.
        }
    }
    if parts.len() == 1 {
        return Ok(Verdict::Alone);
    }
    let all = git(caller, &["rev-parse", "HEAD"], copy)?;
    prepare(repo, copy, &all, false)?; // With the submodules as all together want them.
    let files = names(caller, &["diff", "--name-only", base, "HEAD"], copy)?;
    let (code, text) = whole(repo, task, config, &files, copy, "check-together")?;
    let ran = Ran { code, text: &text, at: copy, head: &all, base, files: &files };
    let broken = if code == 0 { Some(Vec::new()) } else { breakers(repo, config, task, &parts, &ran)? };
    let Some(broken) = broken else {
        keep(repo, "alone", parts)?;
        return Ok(Verdict::Alone);
    };
    let why = broken.iter().find(|(part, _)| *part == mine).map(|(_, why)| why.clone());
    let good: Vec<Value> = parts.into_iter().filter(|part| !broken.iter().any(|(bad, _)| bad == part)).collect();
    if broken.is_empty() {
        mended(repo, config, &text, copy, &all, base, &files)?;
    }
    broke(repo, broken)?;
    if !good.is_empty() {
        passed(repo, base, good)?;
    }
    Ok(why.map_or(Verdict::Passed, Verdict::Broken))
}

/// The parts that fail with one of these faults also by themselves, each with its own. None: that is not clear.
fn breakers(repo: &Repo, config: &Config, task: &Value, parts: &[Value], ran: &Ran) -> Result<Option<Vec<(Value, String)>>> {
    if ran.code == TIMED_OUT || CANNOT_RUN.contains(&ran.code) {
        return Ok(None);
    }
    let found = findings(ran.text, ran.at, config.style.as_ref());
    if firsts(&found.problems).next().is_none() {
        return Ok((!found.style.is_empty()).then(Vec::new));
    }
    let new = match compared(repo, task, config, ran, &found)? {
        New::Nothing => return Ok(Some(Vec::new())),
        New::Unnamed(_) => return Ok(None),
        New::Lines(new) => new,
    };
    let (mut broken, mut seen) = (Vec::new(), Vec::new());
    for part in parts {
        prepare(repo, ran.at, part[1].as_str().unwrap_or_default(), false)?;
        let fails = again_on(repo, task, config, &new, ran.at)?;
        if !fails.open.is_empty() {
            return Ok(None);
        }
        let own: Vec<String> = new.iter().filter(|line| fails.failed.iter().any(|failed| alike(failed, line))).cloned().collect();
        if let Some(why) = said(&own, &found, ran.text, ran.at) {
            broken.push((part.clone(), why.replace(&*ran.at.to_string_lossy(), &repo.slot(slot_of(repo, part)?).to_string_lossy())));
            seen.extend(own);
        }
    }
    // What none of them does alone, they do together.
    Ok(new.iter().all(|line| seen.contains(line)).then_some(broken))
}

/// The copy of the bundle that this part is.
fn slot_of(repo: &Repo, part: &Value) -> Result<String> {
    let book = repo.read()?;
    Ok(book.list("tasks").iter().find(|task| Some(task.id()) == part[0].as_i64()).map(|task| task.text("slot")).unwrap_or_default())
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
