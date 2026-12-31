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

/// What judges, or a task that began it anew, last said of this picture's outline for this task: passed or open. Kept
/// per picture and task, as two tasks may each make an outline of one picture.
fn entry(book: &Value, picture: &str, id: i64) -> Option<bool> {
    let kept = &book["outlines"][picture];
    match kept.as_array() {
        // As the first release kept it: one task for each picture.
        Some(old) => (old.first()?.as_i64()? == id).then(|| old.get(1)?.as_bool()).flatten(),
        None => kept[id.to_string()].as_bool(),
    }
}

fn record(book: &mut Value, id: i64, picture: &str, approved: bool) {
    if let Some(old) = book["outlines"][picture].as_array().cloned() {
        book["outlines"][picture] = json!({});
        if let Some(by) = old.first().and_then(Value::as_i64) {
            book["outlines"][picture][by.to_string()] = old.get(1).cloned().unwrap_or_default();
        }
    }
    book["outlines"][picture][id.to_string()] = approved.into();
}

fn shows_picture(task: &Value, picture: &str) -> bool {
    matched(task).into_iter().any(|each| sum(each).as_deref() == Some(picture))
}

/// Whether a judge said yes to an outline of this picture. Of a task from before anything was kept: a yes that took it
/// past that stage, or one that a judge accepted. Where the manager only put a task with `--from`, nobody said yes.
fn yes(book: &Value, picture: &str) -> bool {
    let kept = &book["outlines"][picture];
    let recorded = match kept.as_array() {
        Some(old) => old.get(1).and_then(Value::as_bool) == Some(true),
        None => kept.as_object().is_some_and(|each| each.values().any(|said| said.as_bool() == Some(true))),
    };
    recorded
        || book.list("tasks").iter().any(|task| {
            let Some(outline) = at(task).filter(|_| task.str("state") != "dropped" && !task.is("apart")) else { return false };
            let after = flow(task).stages.get(outline + 1).map(|(name, _)| format!("All before {name} "));
            let judged = task.str("state") == "accepted" && task.is("checked")
                || after.is_some_and(|after| task.list("tries").iter().any(|each| each.str("ended").starts_with(&after)));
            judged && entry(book, picture, task.id()).is_none() && shows_picture(task, picture)
        })
}

fn unfinished(task: &Value) -> bool {
    !matches!(task.str("state"), "accepted" | "dropped")
}

/// Whether it is open, at or before its outline stage, and has this picture to match.
fn before_outline(task: &Value, picture: &str) -> bool {
    unfinished(task) && !apart(task) && at(task).is_some_and(|outline| task.int("stage") as usize <= outline) && shows_picture(task, picture)
}

/// Who makes the outline of a picture that has no yes yet, before anybody is at it: the first such task in the list.
fn founder(book: &Value, picture: &str) -> Option<i64> {
    let first = || book.list("tasks").iter().find(|task| before_outline(task, picture)).map(Fields::id);
    (!yes(book, picture)).then(first).flatten()
}

/// Whether it makes an outline of this picture. Who does is known: the founder, each that a worker has had at it or a
/// judge sent back to it, and each that the manager put there with `--from`. All others wait, and then follow.
fn makes(book: &Value, task: &Value, picture: &str, started: bool, founder: Option<i64>) -> bool {
    if !before_outline(task, picture) {
        return false;
    }
    match entry(book, picture, task.id()) {
        Some(approved) => !approved,
        // Nothing is kept of a task from before this gate: that a worker had it says so then.
        None => {
            let unknown = || matched(task).into_iter().filter_map(sum).all(|each| entry(book, &each, task.id()).is_none());
            task.is("anew") || founder == Some(task.id()) || started && unknown()
        }
    }
}

/// Whether it makes an outline of any picture it has to match.
fn shapes(book: &Value, task: &Value, started: bool) -> bool {
    matched(task).into_iter().filter_map(sum).any(|picture| makes(book, task, &picture, started, founder(book, &picture)))
}

/// The open outlines of this picture that have no yes. All of them have to get it.
fn open(book: &Value, picture: &str) -> Vec<i64> {
    let founder = founder(book, picture);
    let makers = book.list("tasks").iter().filter(|task| makes(book, task, picture, task.is("tries"), founder));
    makers.map(Fields::id).collect()
}

/// Whether this picture's outline is approved, as far as other tasks than this one go.
fn approved_picture(book: &Value, picture: &str, id: i64) -> bool {
    yes(book, picture) && open(book, picture).iter().all(|&each| each == id)
}

/// A worker starts. A task that makes no outline, on pictures whose outlines are all approved, begins after that
/// stage, so that the parts of one thing are made side by side. Else it shapes what is not approved.
pub fn begun(book: &mut Value, task: &mut Value) {
    let Some(outline) = at(task).filter(|_| !apart(task)) else { return };
    if task.int("stage") as usize > outline {
        return;
    }
    let started = task.list("tries").len() > 1;
    let shaper = shapes(book, task, started);
    let mut pictures = named(book, task);
    pictures.retain(|picture| {
        makes(book, task, picture, started, founder(book, picture)) || !approved_picture(book, picture, task.id())
    });
    if !shaper && pictures.is_empty() && !matched(task).is_empty() {
        task["stage"] = (outline + 1).into();
    }
    for picture in pictures {
        record(book, task.id(), &picture, false);
    }
}

/// The manager has a task begin at or before the outline on purpose: where that was approved, it is open again. Who it
/// holds up, or nothing where no approval was.
pub fn reopen(book: &mut Value, task: &Value) -> Option<Vec<i64>> {
    at(task).filter(|&outline| !apart(task) && task.int("stage") as usize <= outline)?;
    let pictures = named(book, task);
    if !pictures.iter().any(|picture| yes(book, picture)) {
        return None;
    }
    for picture in pictures {
        record(book, task.id(), &picture, false);
    }
    let others = book.list("tasks").iter().filter(|other| unfinished(other));
    Some(others.filter(|other| waiting(book, other).contains(&task.id())).map(Fields::id).collect())
}

/// A judge has answered about a task that was at stage `before`.
pub fn judged(book: &mut Value, task: &Value, before: usize) {
    let Some(outline) = at(task).filter(|_| !apart(task)) else { return };
    let passed = task.int("stage") as usize > outline || task.str("state") == "accepted";
    // Said of the outline: passed or refused at that stage, or sent back to it from a later one.
    if !(passed && before <= outline || !passed && before >= outline) {
        return;
    }
    for picture in named(book, task) {
        record(book, task.id(), &picture, passed);
    }
}

/// Whether what it handed in waits, unjudged and unbuilt, for an outline. No failure of the task.
pub fn held(book: &Value, task: &Value) -> bool {
    !waiting(book, task).is_empty()
}

/// Whose outlines it waits for: every open one of a picture it names. Who makes an outline waits for no other: two
/// may make body and head of one figure side by side.
pub fn waiting(book: &Value, task: &Value) -> Vec<i64> {
    let mut waits = Vec::new();
    if apart(task) || shapes(book, task, task.is("tries")) {
        return waits;
    }
    for picture in named(book, task) {
        for id in open(book, &picture) {
            if id != task.id() && !waits.contains(&id) && !leads_to(book, &Value::from(id), task.id()) {
                waits.push(id);
            }
        }
    }
    waits.sort_unstable();
    waits
}

/// Whether every picture it has to match has its approval.
pub fn approved(book: &Value, task: &Value) -> bool {
    named(book, task).iter().all(|picture| approved_picture(book, picture, task.id()))
}

/// Two tasks that make an outline of the same picture: for the manager to see, as they may make one thing twice.
pub fn twice(book: &Value) -> Option<(i64, i64)> {
    let mut seen: HashMap<String, i64> = HashMap::new();
    let open = book.list("tasks").iter().filter(|task| unfinished(task));
    for task in open.filter(|task| shapes(book, task, task.is("tries"))) {
        for picture in matched(task).into_iter().filter_map(sum) {
            if let Some(&first) = seen.get(&picture) {
                return Some((first, task.id()));
            }
            seen.insert(picture, task.id());
        }
    }
    None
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
