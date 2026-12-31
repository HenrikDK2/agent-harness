//! With a picture to be matched, the outline comes first: nothing goes round it, and each view is proven at every
//! hand-in from then on. Told only in words, details were painted on a shape that the judge was still refusing.

use regex::Regex;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::checks::IMAGE;
use super::real::matched;
use super::repo::{find, sha1, text, Fields, Repo};
use super::workflows::{flow, kind};
use super::Result;

/// The place of the stage that is the outline, in kinds that have one.
pub fn at(task: &Value) -> Option<usize> {
    let how = flow(task);
    how.stages.iter().position(|(name, _)| *name == how.outline)
}

/// Whether this hand-in has to prove each view.
pub fn gated(task: &Value) -> bool {
    at(task).is_some_and(|outline| task.int("stage") as usize >= outline) && !matched(task).is_empty()
}

/// What is in a file. Kept: the same pictures are asked about for every task in the list.
fn sum(file: &str) -> Option<String> {
    thread_local!(static KNOWN: RefCell<HashMap<String, Option<String>>> = RefCell::default());
    KNOWN.with(|known| known.borrow_mut().entry(file.to_string()).or_insert_with(|| fs::read(file).ok().map(|bytes| sha1(&bytes))).clone())
}

/// The pictures named in the task's words and brief, by content, for `shows`.
pub fn shows(repo: &Repo, words: &[&str]) -> Vec<Value> {
    let Ok(image) = Regex::new(IMAGE) else { return Vec::new() };
    let mut found: Vec<Value> = Vec::new();
    for name in words.iter().flat_map(|words| image.find_iter(words)) {
        let there = [repo.caller.path(Path::new(name.as_str())), repo.home.join(name.as_str())];
        if let Some(sum) = there.iter().find_map(|file| sum(&file.to_string_lossy())) {
            found.push(sum.into());
        }
    }
    found
}

/// The pictures to be matched, of any task, that this one has or names.
fn named(book: &Value, task: &Value) -> HashSet<String> {
    let theirs: HashSet<String> = book.list("tasks").iter().filter(|each| each.str("state") != "dropped").chain([task]).flat_map(matched).filter_map(sum).collect();
    let mine = matched(task).into_iter().chain(task.strs("sent_pictures")).filter_map(sum);
    mine.chain(task.strs("shows").into_iter().map(String::from)).filter(|each| theirs.contains(each)).collect()
}

/// Whether it neither shapes nor waits: a repair, a tool, a result in words, or what the manager set apart.
fn apart(task: &Value) -> bool {
    let how = flow(task);
    task.is("fault") || task.is("apart") || task.get("asked_by").is_some() || how.name.is_empty() || how.outline == "apart" || how.result == "words"
}

/// Why this kind cannot be: it would change what is seen of a matched picture with no outline stage.
pub fn refused(book: &Value, task: &Value) -> Option<String> {
    if apart(task) || at(task).is_some() || flow(task).outline == "waits" || named(book, task).is_empty() {
        return None;
    }
    let (id, kind) = (task.id(), kind(task));
    Some(format!(
        "Task {id} names a picture to be matched, and `{kind}` has no outline stage: agent task as art {id}\n\
         (A screen: `screen`. Only a tool, motion or another thing, so this one stays as it looks? agent task as {kind} {id} --apart)"
    ))
}

/// Whether `from` waits for `to`, directly or over others, by the manager's own order.
fn leads_to(book: &Value, from: &Value, to: i64) -> bool {
    let from = if from.is_object() { Some(from) } else { find(book, from).ok() };
    let mut left: Vec<&Value> = from.into_iter().collect();
    let mut seen = HashSet::new();
    while let Some(task) = left.pop() {
        for each in task.list("needs").iter().chain(task.list("behind")).filter_map(Value::as_i64) {
            if each == to {
                return true;
            }
            if seen.insert(each) {
                left.extend(find(book, &Value::from(each)).ok());
            }
        }
    }
    false
}

/// What was last said of a picture's outline: passed by judges, or open again with this task, as one of them sent it
/// back or a task began it anew. An approval counts for what was approved, and no longer.
fn last(book: &Value, picture: &str) -> Option<(i64, bool)> {
    let (by, approved) = (book["outlines"][picture][0].as_i64()?, book["outlines"][picture][1].as_bool()?);
    // Nothing is left to approve where that task is gone.
    let there = |task: &Value| task.str("state") != "dropped" && !task.is("apart") && at(task).is_some();
    (approved || find(book, &Value::from(by)).is_ok_and(there)).then_some((by, approved))
}

fn record(book: &mut Value, id: i64, pictures: HashSet<String>, approved: bool) {
    for picture in pictures {
        book["outlines"][picture] = json!([id, approved]);
    }
}

/// A worker starts. On pictures whose outline is approved, a task that no judge saw yet begins after that stage, so
/// that the parts of one thing are made side by side. What is not approved is open with it.
pub fn begun(book: &mut Value, task: &mut Value) {
    let Some(outline) = at(task).filter(|_| !apart(task)) else { return };
    if task.int("stage") as usize > outline || task.is("anew") {
        return;
    }
    let mut open = named(book, task);
    open.retain(|picture| !passed(book, task, picture));
    let judged = |each: &Value| each.str("failed").starts_with("the judge said") || each.str("ended").starts_with("All before ");
    if open.is_empty() && !matched(task).is_empty() && !task.list("tries").iter().any(judged) {
        task["stage"] = (outline + 1).into();
    } else {
        record(book, task.id(), open, false);
    }
}

/// The manager has a task begin at or before the outline on purpose: where that was approved, it is open again. Who it
/// holds up, or nothing where no approval was.
pub fn reopen(book: &mut Value, task: &Value) -> Option<Vec<i64>> {
    at(task).filter(|&outline| !apart(task) && task.int("stage") as usize <= outline)?;
    let mut approved = named(book, task);
    approved.retain(|picture| passed(book, task, picture));
    if approved.is_empty() {
        return None;
    }
    record(book, task.id(), approved, false);
    let others = book.list("tasks").iter().filter(|other| !matches!(other.str("state"), "accepted" | "dropped"));
    Some(others.filter(|other| waiting(book, other).contains(&task.id())).map(Fields::id).collect())
}

/// A judge has answered about a task that was at stage `before`.
pub fn judged(book: &mut Value, task: &Value, before: usize) {
    let Some(outline) = at(task).filter(|_| !apart(task)) else { return };
    let passed = task.int("stage") as usize > outline || task.str("state") == "accepted";
    // Said of the outline: passed or refused at that stage, or sent back to it from a later one.
    if passed && before <= outline || !passed && before >= outline {
        let mut pictures = named(book, task);
        if !passed && before == outline {
            // A picture that other work had approved is not opened by the no to this one.
            pictures.retain(|picture| !self::passed(book, task, picture));
        }
        record(book, task.id(), pictures, passed);
    }
}

/// Whether what it handed in waits, unjudged and unbuilt, for an outline. No failure of the task.
pub fn held(book: &Value, task: &Value) -> bool {
    !waiting(book, task).is_empty()
}

/// Whose outline it waits for: the one that a picture of it is open with. Where nothing was said yet, of the tasks that
/// shape the picture, the first in the list.
pub fn waiting(book: &Value, task: &Value) -> Vec<i64> {
    let mut waits = Vec::new();
    if apart(task) {
        return waits;
    }
    let mut mine = named(book, task);
    mine.retain(|picture| match last(book, picture) {
        Some((by, approved)) => {
            if !approved && by != task.id() && !leads_to(book, &Value::from(by), task.id()) && !waits.contains(&by) {
                waits.push(by);
            }
            false
        }
        None => !passed(book, task, picture),
    });
    if mine.is_empty() || at(task).is_some_and(|outline| task.int("stage") as usize > outline) {
        return waits;
    }
    for other in book.list("tasks") {
        if other.id() == task.id() {
            if at(task).is_some() {
                break;
            }
            continue;
        }
        let open = !matches!(other.str("state"), "accepted" | "dropped") && !other.is("apart");
        let unapproved = at(other).is_some_and(|outline| other.int("stage") as usize <= outline);
        let theirs = named(book, other);
        if open && unapproved && !theirs.is_disjoint(&mine) && !leads_to(book, other, task.id()) {
            waits.push(other.id());
            mine.retain(|each| !theirs.contains(each));
        }
    }
    waits
}

/// Whether judges passed the outline of this picture, for any task.
fn passed(book: &Value, task: &Value, picture: &str) -> bool {
    if let Some((_, approved)) = last(book, picture) {
        return approved;
    }
    book.list("tasks").iter().chain([task]).any(|other| {
        at(other).is_some_and(|outline| other.str("state") == "accepted" || other.str("state") != "dropped" && other.int("stage") as usize > outline)
            && named(book, other).contains(picture)
    })
}

/// Whether judges passed the outline of every picture it has to match.
pub fn approved(book: &Value, task: &Value) -> bool {
    named(book, task).iter().all(|picture| passed(book, task, picture))
}

/// Whether it is a whole picture by its first and last bytes. No library here decodes one.
fn opens(bytes: &[u8]) -> bool {
    let tail = |end: &[u8]| bytes.ends_with(end);
    bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.get(12..16) == Some(b"IHDR") && bytes.windows(4).rev().take(64).any(|some| some == b"IEND")
        || bytes.starts_with(b"\xff\xd8\xff") && tail(b"\xff\xd9")
        || (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) && tail(b";")
        || bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") && bytes.len() > 20
        || String::from_utf8_lossy(bytes).contains("<svg") && String::from_utf8_lossy(bytes).trim_end().ends_with('>')
}

/// The form of the line that the proof prints for each matched picture.
pub const LINE: &str = "compare: PICTURE | BESIDE | OVERLAY";

/// The comparisons this run printed, kept: (the files, what is wrong with them or nothing).
pub fn compared(repo: &Repo, task: &Value, cwd: &Path, output: &str, began: f64, label: &str) -> Result<(Vec<String>, String)> {
    let line = Regex::new(r"(?m)^\s*compare:\s*([^|\n]+?)\s*\|\s*([^|\n]+?)\s*\|\s*([^|\n]+?)\s*$").expect("a fixed pattern");
    let lines: Vec<[&str; 3]> = line.captures_iter(output).map(|found| [1, 2, 3].map(|part| found.get(part).map_or("", |part| part.as_str()))).collect();
    let folder = repo.home.join("pictures");
    let (mut kept, mut wrong, mut used) = (Vec::new(), Vec::new(), HashSet::new());
    for (number, picture) in matched(task).into_iter().enumerate() {
        let number = number + 1;
        let theirs = sum(picture);
        used.extend(theirs.clone());
        let Some(found) = lines.iter().find(|found| cwd.join(found[0]) == Path::new(picture) || theirs.is_some() && sum(&text(&cwd.join(found[0]))) == theirs) else {
            wrong.push(format!("View {number} is missing: no line for {picture}"));
            continue;
        };
        for (name, what) in [(found[1], "beside"), (found[2], "overlay")] {
            let file: PathBuf = cwd.join(name);
            let written = file.metadata().and_then(|found| found.modified()).ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok());
            let bytes = fs::read(&file).unwrap_or_default();
            let why = if written.is_none() {
                "is not there"
            } else if written.is_some_and(|at| at.as_secs_f64() < began - 0.05) {
                "was not made by this run"
            } else if !opens(&bytes) {
                "cannot be opened as a picture"
            } else if !used.insert(sha1(&bytes)) {
                "is the same file as another one"
            } else {
                fs::create_dir_all(&folder)?;
                let end = file.extension().map_or(String::new(), |end| format!(".{}", end.to_string_lossy().to_lowercase()));
                let target = folder.join(format!("{label}-view{number}-{what}{end}"));
                fs::write(&target, &bytes)?;
                kept.push(text(&target));
                continue;
            };
            wrong.push(format!("View {number}, {what}: {name} {why}"));
        }
    }
    Ok((kept, wrong.join("\n")))
}
