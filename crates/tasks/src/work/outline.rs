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
    KNOWN.with(|known| {
        if let Some(sum) = known.borrow().get(file) {
            return sum.clone();
        }
        let sum = fs::read(file).ok().map(|bytes| sha1(&bytes));
        known.borrow_mut().insert(file.to_string(), sum.clone());
        sum
    })
}

/// The lengths that a picture has which can be the same as one this task has or names. None: any length can. Only such
/// files are read for one task: reading every picture of a long list took longer than the rest of the command.
fn alike(task: &Value) -> Option<HashSet<u64>> {
    let files: Vec<&str> = matched(task).into_iter().chain(task.strs("sent_pictures")).collect();
    let own: HashSet<String> = files.iter().copied().filter_map(sum).collect();
    let length = |file: &str| fs::metadata(file).ok().map(|found| found.len());
    task.strs("shows").into_iter().all(|each| own.contains(each)).then(|| files.into_iter().filter_map(length).collect())
}

/// What is in the pictures that a task has to match, of those that have one of these lengths.
fn sums(task: &Value, alike: &Option<HashSet<u64>>) -> Vec<String> {
    let fits = |file: &&str| alike.as_ref().is_none_or(|alike| fs::metadata(file).is_ok_and(|found| alike.contains(&found.len())));
    matched(task).into_iter().filter(fits).filter_map(sum).collect()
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
    let mine = had(task);
    if mine.is_empty() {
        return mine;
    }
    let alike = alike(task);
    let others = book.list("tasks").iter().filter(|each| each.str("state") != "dropped");
    among(mine, task, &others.flat_map(|each| sums(each, &alike)).collect())
}

/// The pictures that it has or names, of any sort.
fn had(task: &Value) -> HashSet<String> {
    let files = matched(task).into_iter().chain(task.strs("sent_pictures")).filter_map(sum);
    files.chain(task.strs("shows").into_iter().map(String::from)).collect()
}

/// Of these, the ones to be matched: by another task, or by itself.
fn among(mut mine: HashSet<String>, task: &Value, theirs: &HashSet<String>) -> HashSet<String> {
    let own: Vec<String> = matched(task).into_iter().filter_map(sum).collect();
    mine.retain(|each| theirs.contains(each) || own.contains(each));
    mine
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

/// Whether a yes took it past its outline, or a judge accepted it: all that is known of a task from before anything
/// was kept. Where the manager only put a task with `--from`, nobody said yes.
fn passed_once(task: &Value) -> bool {
    if task.str("state") == "dropped" || task.is("apart") {
        return false;
    }
    let Some(outline) = at(task) else { return false };
    task.str("state") == "accepted" && task.is("checked") || tried_past(task)
}

/// Whether one of its tries says that it got past its outline.
fn tried_past(task: &Value) -> bool {
    let Some(outline) = at(task) else { return false };
    let after = flow(task).stages.get(outline + 1).map(|(name, _)| format!("All before {name} "));
    after.is_some_and(|after| task.list("tries").iter().any(|each| each.str("ended").starts_with(&after)))
}

/// Whether anything kept says that a judge said yes to an outline of this picture.
fn said_yes(book: &Value, picture: &str) -> bool {
    let kept = &book["outlines"][picture];
    match kept.as_array() {
        Some(old) => old.get(1).and_then(Value::as_bool) == Some(true),
        None => kept.as_object().is_some_and(|each| each.values().any(|said| said.as_bool() == Some(true))),
    }
}

/// Whether the outline that this task made of the picture is approved.
fn approves(book: &Value, task: &Value, picture: &str) -> bool {
    // Nothing is kept of it from before the gate. Its own tries tell, or else that nobody else has a yes to follow.
    let before_the_gate = || unkept(book, task) && passed_once(task) && (tried_past(task) || !said_yes(book, picture));
    task.str("state") != "dropped" && shows_picture(task, picture) && (entry(book, picture, task.id()) == Some(true) || before_the_gate())
}

/// Whether nothing is kept of any picture it has to match.
fn unkept(book: &Value, task: &Value) -> bool {
    matched(task).into_iter().filter_map(sum).all(|each| entry(book, &each, task.id()).is_none())
}

/// What only state and tries tell of an approval is written down, before another's yes or a new view can hide it.
pub fn write_down(book: &mut Value) {
    let mut told = Vec::new();
    for task in book.list("tasks") {
        for picture in matched(task).into_iter().filter_map(sum) {
            if entry(book, &picture, task.id()).is_none() && approves(book, task, &picture) {
                told.push((task.id(), picture));
            }
        }
    }
    for (id, picture) in told {
        record(book, id, &picture, true);
    }
}

/// Whether a view that it was just given has to be outlined first: all before it was approved without that view.
pub fn widened(book: &Value, task: &Value) -> bool {
    if at(task).is_none_or(|outline| apart(task) || task.int("stage") as usize <= outline) {
        return false;
    }
    match unkept(book, task) {
        true => !approved(book, task),
        false => !matched(task).into_iter().filter_map(sum).all(|picture| approves(book, task, &picture)),
    }
}

/// What the manager put a task behind. Its parts, in `needs`, name no outline: they are waited for whole.
fn ordered(task: &Value) -> impl Iterator<Item = i64> + '_ {
    task.list("behind").iter().filter_map(Value::as_i64)
}

/// Where the user's words send a task: to its outline at the most, and one that follows to the stage after it. Who makes
/// the outline and who waits stays as it was.
pub fn sent_back(book: &mut Value, task: &Value) -> usize {
    let stage = task.int("stage") as usize;
    let Some(outline) = at(task) else { return 0 };
    let pictures: Vec<String> = matched(task).into_iter().filter_map(sum).collect();
    if stage <= outline || apart(task) || pictures.is_empty() {
        return stage.min(outline);
    }
    // What only its state and tries tell of an approval changes now, so it is written down first.
    write_down(book);
    let follows = pictures.iter().all(|picture| entry(book, picture, task.id()).is_none());
    outline + usize::from(follows)
}

/// Whether it is open, and at or before its outline stage.
fn before_outline(task: &Value) -> bool {
    unfinished(task) && !apart(task) && at(task).is_some_and(|outline| task.int("stage") as usize <= outline)
}

fn unfinished(task: &Value) -> bool {
    !matches!(task.str("state"), "accepted" | "dropped")
}

/// Whether a task before its outline, with this picture to match, makes an outline of it. Who does is known: the
/// founder, each that a worker has had at it or a judge sent back to it, and each that the manager put there with
/// `--from`. All others wait, and then follow.
fn claims(book: &Value, task: &Value, picture: &str, started: bool, founder: Option<i64>) -> bool {
    match entry(book, picture, task.id()) {
        Some(approved) => !approved,
        // Nothing is kept of a task from before this gate: that a worker had it says so then.
        None => {
            let unknown = || matched(task).into_iter().filter_map(sum).all(|each| entry(book, &each, task.id()).is_none());
            task.is("anew") || founder == Some(task.id()) || started && unknown()
        }
    }
}

/// Who makes and who approved the outline of each picture: worked out once, for as long as the list stays as it is.
/// Asked anew for each task, a long list took seconds.
pub struct Outlines<'a> {
    pub book: &'a Value,
    /// The pictures that a task has to match.
    theirs: HashSet<String>,
    /// Those that a judge said yes to.
    approved: HashSet<String>,
    /// Who makes the outline of a picture that has no yes yet, before anybody is at it: the first such task in the list.
    founders: HashMap<String, i64>,
    /// The open outlines of each picture that have no yes. All of them have to get it.
    makers: HashMap<String, Vec<i64>>,
}

impl<'a> Outlines<'a> {
    pub fn of(book: &'a Value) -> Self {
        Self::read(book, &None)
    }

    /// For what this one task asks: right about its pictures, and no more.
    fn about(book: &'a Value, task: &Value) -> Self {
        Self::read(book, &alike(task))
    }

    fn read(book: &'a Value, alike: &Option<HashSet<u64>>) -> Self {
        let tasks = book.list("tasks").iter().filter(|task| task.str("state") != "dropped");
        let all: Vec<(&Value, Vec<String>)> = tasks.map(|task| (task, sums(task, alike))).collect();
        let theirs = all.iter().flat_map(|(_, pictures)| pictures.clone()).collect();
        let mut approved = HashSet::new();
        let recorded = book["outlines"].as_object().into_iter().flatten().map(|(picture, _)| picture);
        approved.extend(recorded.filter(|picture| said_yes(book, picture)).cloned());
        for (task, pictures) in all.iter().filter(|(task, pictures)| !pictures.is_empty() && passed_once(task)) {
            approved.extend(pictures.iter().filter(|picture| approves(book, task, picture)).cloned());
        }
        let open: Vec<_> = all.iter().filter(|(task, pictures)| !pictures.is_empty() && before_outline(task)).collect();
        let mut founders = HashMap::new();
        for (task, pictures) in &open {
            // One that the order puts behind an outline of the picture follows that one, wherever it stands in the list.
            let follows = |picture: &String| ordered(task).any(|id| open.iter().any(|(other, theirs)| other.id() == id && theirs.contains(picture)));
            for picture in pictures.iter().filter(|picture| !approved.contains(*picture) && !follows(picture)) {
                founders.entry(picture.clone()).or_insert(task.id());
            }
        }
        let mut makers: HashMap<String, Vec<i64>> = HashMap::new();
        for (task, pictures) in &open {
            for picture in pictures {
                if claims(book, task, picture, task.is("tries"), founders.get(picture).copied()) {
                    let known = makers.entry(picture.clone()).or_default();
                    if !known.contains(&task.id()) {
                        known.push(task.id());
                    }
                }
            }
        }
        Outlines { book, theirs, approved, founders, makers }
    }

    /// Whether it makes an outline of any picture it has to match.
    fn shapes(&self, task: &Value, started: bool) -> bool {
        before_outline(task)
            && matched(task).into_iter().filter_map(sum).any(|picture| claims(self.book, task, &picture, started, self.founders.get(&picture).copied()))
    }

    /// Whether this picture's outline is approved, as far as other tasks than this one go.
    fn approved_picture(&self, picture: &str, task: &Value) -> bool {
        self.approved.contains(picture) && self.wanted(picture, task).iter().all(|&each| each == task.id())
    }

    /// The open outlines of a picture that a task waits for: those that the manager's order names, where it names one
    /// that makes or made an outline of it, as details of a head need not wait for the body. Else all of them.
    fn wanted(&self, picture: &str, task: &Value) -> Vec<i64> {
        let mut makers = self.makers.get(picture).cloned().unwrap_or_default();
        let named: Vec<i64> = ordered(task)
            .filter(|id| makers.contains(id) || find(self.book, &Value::from(*id)).is_ok_and(|other| approves(self.book, other, picture)))
            .collect();
        if !named.is_empty() {
            makers.retain(|each| named.contains(each));
        }
        makers
    }

    /// Whether the order puts `other` before this task for its outline alone, as its words say, and that is approved:
    /// then nothing more of it is waited for.
    pub fn released(&self, task: &Value, other: &Value) -> bool {
        if apart(task) || at(task).is_none() || !task.str("uses").to_lowercase().contains("outline") {
            return false;
        }
        let shared: Vec<String> = matched(task).into_iter().filter_map(sum).filter(|picture| shows_picture(other, picture)).collect();
        // Every view that the other has to match now needs its yes, also one that this task does not have.
        !shared.is_empty() && matched(other).into_iter().filter_map(sum).all(|picture| approves(self.book, other, &picture))
    }

    /// Whose outlines it waits for: every open one of a picture it names. Who makes an outline waits for no other: two
    /// may make body and head of one figure side by side.
    pub fn waiting(&self, task: &Value) -> Vec<i64> {
        let mut waits = Vec::new();
        if apart(task) {
            return waits;
        }
        let mine = had(task);
        if mine.is_empty() || self.shapes(task, task.is("tries")) {
            return waits;
        }
        for picture in among(mine, task, &self.theirs) {
            for id in self.wanted(&picture, task) {
                if id != task.id() && !waits.contains(&id) && !leads_to(self.book, &Value::from(id), task.id()) {
                    waits.push(id);
                }
            }
        }
        waits.sort_unstable();
        waits
    }

    /// Whether what it handed in waits, unjudged and unbuilt, for an outline. No failure of the task.
    pub fn held(&self, task: &Value) -> bool {
        !self.waiting(task).is_empty()
    }
}

/// A worker starts. A task that makes no outline, on pictures whose outlines are all approved, begins after that
/// stage, so that the parts of one thing are made side by side. Else it shapes what is not approved.
pub fn begun(book: &mut Value, task: &mut Value) {
    let Some(outline) = at(task).filter(|_| !apart(task)) else { return };
    if task.int("stage") as usize > outline {
        return;
    }
    let started = task.list("tries").len() > 1;
    let known = Outlines::about(book, task);
    let shaper = known.shapes(task, started);
    let own: Vec<String> = matched(task).into_iter().filter_map(sum).collect();
    let mut pictures = named(book, task);
    pictures.retain(|picture| {
        let makes = unfinished(task) && own.contains(picture) && claims(book, task, picture, started, known.founders.get(picture).copied());
        makes || !known.approved_picture(picture, task)
    });
    // One with an outline of its own on record was put back to it by the user's words: it stays there.
    let kept = own.iter().any(|picture| entry(book, picture, task.id()).is_some());
    if !shaper && !kept && pictures.is_empty() && !own.is_empty() {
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
    let known = Outlines::of(book);
    if !pictures.iter().any(|picture| known.approved.contains(picture)) {
        return None;
    }
    for picture in pictures {
        record(book, task.id(), &picture, false);
    }
    let known = Outlines::of(book);
    let others = known.book.list("tasks").iter().filter(|other| unfinished(other));
    Some(others.filter(|other| known.waiting(other).contains(&task.id())).map(Fields::id).collect())
}

/// A judge has answered about a task that was at stage `before`.
pub fn judged(book: &mut Value, task: &Value, before: usize) {
    let Some(outline) = at(task).filter(|_| !apart(task)) else { return };
    let passed = task.int("stage") as usize > outline || task.str("state") == "accepted";
    // Said of the outline: passed or refused at that stage, or sent back to it from a later one.
    if !(passed && before <= outline || !passed && before >= outline) {
        return;
    }
    if passed {
        write_down(book);
    }
    for picture in named(book, task) {
        record(book, task.id(), &picture, passed);
    }
}

/// Of one task. For several, ask `Outlines` once.
pub fn waiting(book: &Value, task: &Value) -> Vec<i64> {
    Outlines::about(book, task).waiting(task)
}

/// Whether every picture it has to match has its approval.
pub fn approved(book: &Value, task: &Value) -> bool {
    let known = Outlines::about(book, task);
    named(book, task).iter().all(|picture| known.approved_picture(picture, task))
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
