//! With a picture to be matched, the outline comes first: nothing goes round it, and each view is proven at every
//! hand-in from then on. Told only in words, details were painted on a shape that the judge was still refusing.

use regex::Regex;
use serde_json::{json, Value};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::checks::IMAGE;
use super::real::matched;
use super::repo::{find, orders, sha1, text, Fields, Repo};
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

/// The pictures that a task has to match, by content. One that cannot be read goes by its name, so no yes covers it.
fn pictures(task: &Value) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for each in matched(task).into_iter().map(|file| sum(file).unwrap_or_else(|| file.to_string())) {
        if !found.contains(&each) {
            found.push(each);
        }
    }
    found
}

fn length(file: &str) -> Option<u64> {
    fs::metadata(file).ok().map(|found| found.len())
}

/// The lengths that a picture has which can be the same as one this task has or names. None: any length can. Only such
/// files are read for one task: reading every picture of a long list took longer than the rest of the command.
fn alike(task: &Value) -> Option<HashSet<Option<u64>>> {
    let files: Vec<&str> = matched(task).into_iter().chain(task.strs("sent_pictures")).collect();
    let own: HashSet<String> = files.iter().copied().filter_map(sum).collect();
    task.strs("shows").into_iter().all(|each| own.contains(each)).then(|| files.into_iter().map(length).collect())
}

/// The same pictures, or none where no file of the task has one of these lengths.
fn fitting(task: &Value, alike: &Option<HashSet<Option<u64>>>) -> Vec<String> {
    let fits = alike.as_ref().is_none_or(|alike| matched(task).into_iter().any(|file| alike.contains(&length(file))));
    if fits { pictures(task) } else { Vec::new() }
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

/// The pictures that it has or names, of any sort.
fn had(task: &Value) -> HashSet<String> {
    let named = task.strs("sent_pictures").into_iter().filter_map(sum).chain(task.strs("shows").into_iter().map(String::from));
    pictures(task).into_iter().chain(named).collect()
}

/// Whether it neither shapes nor waits: a repair, a tool, a result in words, or what the manager set apart.
fn apart(task: &Value) -> bool {
    let how = flow(task);
    task.is("fault") || task.is("apart") || task.get("asked_by").is_some() || how.name.is_empty() || how.outline == "apart" || how.result == "words"
}

/// Why it cannot be worked on: this kind would change what is seen of a matched picture with no outline stage, or a
/// picture to be matched is gone.
pub fn refused(book: &Value, task: &Value) -> Option<String> {
    let id = task.id();
    if apart(task) {
        return None;
    }
    if at(task).is_some() {
        let gone = matched(task).into_iter().find(|file| sum(file).is_none())?;
        return Some(format!("Task {id} has to match {gone}, and that cannot be read. Put it back, or add the task anew with its pictures"));
    }
    if flow(task).outline == "waits" || had(task).is_empty() || Outlines::about(book, task).names(task).is_empty() {
        return None;
    }
    let kind = kind(task);
    Some(format!(
        "Task {id} names a picture to be matched, and `{kind}` has no outline stage: agent task as art {id}\n\
         (A screen: `screen`. Only a tool, motion or another thing, so this one stays as it looks? agent task as {kind} {id} --apart)"
    ))
}

// Who makes an outline, and who approved it, is only what `outlines` says: {picture: {task: approved}}. A task that is
// in it for a picture makes that outline, all others follow. `false` holds them, until a judge says yes to that task.

fn entry(record: &Value, picture: &str, id: i64) -> Option<bool> {
    record[picture][id.to_string()].as_bool()
}

fn record(book: &mut Value, id: i64, picture: &str, approved: bool) {
    book["outlines"][picture][id.to_string()] = approved.into();
}

fn said_yes(record: &Value, picture: &str) -> bool {
    record[picture].as_object().is_some_and(|each| each.values().any(|said| said.as_bool() == Some(true)))
}

/// A list from before all of this was kept is written down when it is first changed. From then on nothing is guessed.
pub fn settle(book: &mut Value) {
    if !book.is("outlined") {
        book["outlines"] = guessed(book);
        book["outlined"] = true.into();
    }
}

/// What the state and tries of an older list tell, beside what it kept.
fn guessed(book: &Value) -> Value {
    let mut kept = json!({});
    for (picture, said) in book["outlines"].as_object().into_iter().flatten() {
        // The first release kept one task for each picture.
        kept[picture] = said.as_array().map_or_else(|| said.clone(), |old| json!({old[0].to_string(): old[1]}));
    }
    let mut told = Vec::new();
    for task in book.list("tasks").iter().filter(|task| task.str("state") != "dropped" && !apart(task)) {
        let Some(outline) = at(task) else { continue };
        let after = flow(task).stages.get(outline + 1).map(|(name, _)| format!("All before {name} "));
        let passed = after.is_some_and(|after| task.list("tries").iter().any(|each| each.str("ended").starts_with(&after)));
        let makes = before_outline(task) && (task.is("anew") || task.is("tries"));
        if !makes && !passed && !(task.str("state") == "accepted" && task.is("checked")) {
            continue;
        }
        let own: Vec<String> = matched(task).into_iter().filter_map(sum).collect();
        let said: Vec<Option<bool>> = own.iter().map(|picture| entry(&kept, picture, task.id())).collect();
        for (picture, _) in own.into_iter().zip(&said).filter(|(_, said)| said.is_none()) {
            // An accepted one whose tries tell nothing of an outline followed, where anything is kept of anybody's.
            if makes && (task.is("anew") || said.iter().all(Option::is_none)) {
                told.push((picture, task.id(), false));
            } else if !makes && !said.contains(&Some(false)) && (passed || !kept.is(&picture)) {
                told.push((picture, task.id(), true));
            }
        }
    }
    for (picture, id, approved) in told {
        kept[picture][id.to_string()] = approved.into();
    }
    kept
}

/// What the manager put a task behind. Its parts, in `needs`, name no outline: they are waited for whole.
fn ordered(task: &Value) -> impl Iterator<Item = i64> + '_ {
    task.list("behind").iter().filter_map(Value::as_i64)
}

/// Where the user's words send a task: to its outline at the most, and one that follows to the stage after it. Who makes
/// the outline and who waits stays as it was.
pub fn sent_back(book: &Value, task: &Value) -> usize {
    let (stage, own) = (task.int("stage") as usize, pictures(task));
    let Some(outline) = at(task) else { return 0 };
    if stage <= outline || apart(task) || own.is_empty() {
        return stage.min(outline);
    }
    outline + usize::from(own.iter().all(|picture| entry(&book["outlines"], picture, task.id()).is_none()))
}

/// Whether it is open, and at or before its outline stage.
fn before_outline(task: &Value) -> bool {
    unfinished(task) && !apart(task) && at(task).is_some_and(|outline| task.int("stage") as usize <= outline)
}

fn unfinished(task: &Value) -> bool {
    !matches!(task.str("state"), "accepted" | "dropped")
}

/// Who makes and who approved the outline of each picture: worked out once, for as long as the list stays as it is.
/// Asked anew for each task, a long list took seconds.
pub struct Outlines<'a> {
    pub book: &'a Value,
    record: Cow<'a, Value>,
    /// The pictures that a task has to match.
    theirs: HashSet<String>,
    /// The open outlines of each picture that have no yes: all of them have to get it. Where there is neither a yes nor
    /// anybody at it, the first such task in the list makes it.
    makers: HashMap<String, Vec<i64>>,
    /// Whose outlines each task waits for.
    waits: HashMap<i64, Vec<i64>>,
}

impl<'a> Outlines<'a> {
    pub fn of(book: &'a Value) -> Self {
        let mut all = Self::read(book, &None);
        all.waits = all.without_circles();
        all
    }

    /// For what this one task asks: right about its pictures, and no more.
    fn about(book: &'a Value, task: &Value) -> Self {
        Self::read(book, &alike(task))
    }

    fn read(book: &'a Value, alike: &Option<HashSet<Option<u64>>>) -> Self {
        let record = if book.is("outlined") { Cow::Borrowed(&book["outlines"]) } else { Cow::Owned(guessed(book)) };
        let tasks = book.list("tasks").iter().filter(|task| task.str("state") != "dropped");
        let all: Vec<(&Value, Vec<String>)> = tasks.map(|task| (task, fitting(task, alike))).filter(|(_, own)| !own.is_empty()).collect();
        let open: Vec<(i64, &String)> = all.iter().filter(|(task, _)| before_outline(task)).flat_map(|(task, own)| own.iter().map(|each| (task.id(), each))).collect();
        let mut makers: HashMap<String, Vec<i64>> = HashMap::new();
        for (id, picture) in &open {
            if entry(&record, picture, *id) == Some(false) {
                makers.entry(picture.to_string()).or_default().push(*id);
            }
        }
        for (id, picture) in &open {
            if !said_yes(&record, picture) {
                makers.entry(picture.to_string()).or_insert_with(|| vec![*id]);
            }
        }
        let theirs = all.into_iter().flat_map(|(_, own)| own).collect();
        Outlines { book, record, theirs, makers, waits: HashMap::new() }
    }

    /// The pictures to be matched, of any task, that this one has or names.
    fn names(&self, task: &Value) -> HashSet<String> {
        let own = pictures(task);
        had(task).into_iter().filter(|each| self.theirs.contains(each) || own.contains(each)).collect()
    }

    /// Whether it makes an outline of any picture it has to match.
    fn shapes(&self, task: &Value) -> bool {
        let makes = |picture: &String| entry(&self.record, picture, task.id()).is_some() || self.makers.get(picture).is_some_and(|ids| ids.contains(&task.id()));
        before_outline(task) && pictures(task).iter().any(makes)
    }

    /// The pictures it may not go past the outline with: its own has no yes, or it makes none and others have none.
    fn lacks(&self, task: &Value) -> Vec<String> {
        let open = |picture: &String| match entry(&self.record, picture, task.id()) {
            Some(approved) => !approved,
            None => !said_yes(&self.record, picture) || self.wanted(picture, task).iter().any(|&id| id != task.id()),
        };
        pictures(task).into_iter().filter(open).collect()
    }

    /// The open outlines of a picture that a task waits for: those that the manager's order names, where it names one
    /// that makes or made an outline of it, as details of a head need not wait for the body. Else all of them.
    fn wanted(&self, picture: &str, task: &Value) -> Vec<i64> {
        let mut makers = self.makers.get(picture).cloned().unwrap_or_default();
        let made = |id: &i64| entry(&self.record, picture, *id) == Some(true) && find(self.book, id).is_ok_and(|other| other.str("state") != "dropped");
        let named: Vec<i64> = ordered(task).filter(|id| makers.contains(id) || made(id)).collect();
        if !named.is_empty() {
            makers.retain(|each| named.contains(each));
        }
        makers
    }

    /// Whether the order puts `other` before this task for its outline alone, as its words say, and that is approved in
    /// every view that the other has to match, also in one that this task does not have: then no more is waited for.
    pub fn released(&self, task: &Value, other: &Value) -> bool {
        if apart(task) || at(task).is_none() || !task.str("uses").to_lowercase().contains("outline") {
            return false;
        }
        let (own, theirs) = (pictures(task), pictures(other));
        theirs.iter().any(|picture| own.contains(picture)) && theirs.iter().all(|picture| entry(&self.record, picture, other.id()) == Some(true))
    }

    /// Every open outline of a picture it names. Who makes an outline waits for no other: two may make body and head of
    /// one figure side by side.
    fn wants(&self, task: &Value) -> Vec<i64> {
        if !unfinished(task) || apart(task) || had(task).is_empty() || self.shapes(task) {
            return Vec::new();
        }
        let mut wants: Vec<i64> = self.names(task).iter().flat_map(|picture| self.wanted(picture, task)).filter(|&id| id != task.id()).collect();
        wants.sort_unstable();
        wants.dedup();
        wants
    }

    /// The same for each task, but nobody waits for one that waits for it, by order or over other outlines: one opened
    /// again closes such a circle at any time, and nothing in it would ever start. Of those in it, one that is not past
    /// its outline is let go first, as it then makes that outline too: see `begun`.
    fn without_circles(&self) -> HashMap<i64, Vec<i64>> {
        let mut tasks: Vec<&Value> = self.book.list("tasks").iter().collect();
        tasks.sort_by_key(|task| before_outline(task));
        let (mut waits, mut before) = (HashMap::<i64, Vec<i64>>::new(), HashMap::new());
        for task in tasks {
            for id in self.wants(task) {
                if !self.leads_to(id, task.id(), &waits, &mut before) {
                    waits.entry(task.id()).or_default().push(id);
                }
            }
        }
        waits
    }

    fn leads_to(&self, from: i64, to: i64, waits: &HashMap<i64, Vec<i64>>, before: &mut HashMap<i64, Vec<i64>>) -> bool {
        // What is at work already waits for nothing that it was put behind.
        let open = |task: &&Value| matches!(task.str("state"), "open" | "asking" | "held");
        let (mut left, mut seen) = (vec![from], HashSet::new());
        while let Some(id) = left.pop() {
            if id == to {
                return true;
            }
            if seen.insert(id) {
                let ordered = before.entry(id).or_insert_with(|| find(self.book, id).ok().filter(open).and_then(|task| orders(self, task, true).ok()).unwrap_or_default());
                left.extend(ordered.iter().chain(waits.get(&id).into_iter().flatten()));
            }
        }
        false
    }

    pub fn waiting(&self, task: &Value) -> Vec<i64> {
        self.waits.get(&task.id()).cloned().unwrap_or_default()
    }

    /// Whether what it handed in waits, unjudged and unbuilt, for an outline. No failure of the task.
    pub fn held(&self, task: &Value) -> bool {
        self.waits.contains_key(&task.id())
    }
}

/// A worker starts. A task that makes no outline, on pictures whose outlines are all approved, begins after that
/// stage, so that the parts of one thing are made side by side. Else it shapes what is not approved.
pub fn begun(book: &mut Value, task: &mut Value) {
    let Some(outline) = at(task).filter(|_| !apart(task)) else { return };
    let stage = task.int("stage") as usize;
    if stage > outline && task.is("finished") {
        return; // It only has to land.
    }
    let known = Outlines::about(book, task);
    let (lacks, shapes, own) = (known.lacks(task), known.shapes(task), !pictures(task).is_empty());
    if !lacks.is_empty() {
        task["stage"] = stage.min(outline).into();
    } else if own && !shapes {
        task["stage"] = stage.max(outline + 1).into();
    }
    for picture in lacks {
        record(book, task.id(), &picture, false);
    }
}

/// The manager chose how `task`, which was `had`, goes on. Put at or before the outline on purpose, it makes one. Given
/// one more view, who makes an outline has to make it anew with that, and any other has to outline that view if nobody
/// did. Whether an approved outline is open again by this. None: it cannot be, as it was put past one that nobody approved.
pub fn chosen(book: &mut Value, had: &Value, task: &mut Value, put: bool) -> Option<bool> {
    let Some(outline) = at(task).filter(|_| !apart(task)) else { return Some(false) };
    if put {
        task["anew"] = (task.int("stage") as usize <= outline).into();
    }
    let (own, before, early) = (pictures(task), pictures(had), task.int("stage") as usize <= outline);
    let known = Outlines::about(book, task);
    let makes = task.is("anew") || own.iter().any(|picture| entry(&known.record, picture, task.id()).is_some());
    let mut opened = own.clone();
    if !(put && early || makes && own.iter().any(|picture| !before.contains(picture))) {
        opened.retain(|picture| !early && !before.contains(picture) && !said_yes(&known.record, picture) && !known.makers.contains_key(picture));
    }
    let again = !opened.is_empty() && own.iter().any(|picture| said_yes(&known.record, picture));
    if put && !early && (!opened.is_empty() || !known.lacks(task).is_empty()) {
        return None;
    }
    if !opened.is_empty() && !early {
        task["stage"] = outline.into();
    }
    for picture in opened {
        record(book, task.id(), &picture, false);
    }
    Some(again)
}

/// A judge has answered about a task that was at stage `before`.
pub fn judged(book: &mut Value, task: &Value, before: usize) {
    let Some(outline) = at(task).filter(|_| !apart(task)) else { return };
    let passed = task.int("stage") as usize > outline || task.str("state") == "accepted";
    // Said of the outline: passed or refused at that stage, or sent back to it from a later one.
    if passed && before <= outline || !passed && before >= outline {
        for picture in matched(task).into_iter().filter_map(sum) {
            record(book, task.id(), &picture, passed); // Of one that cannot be read, nobody saw anything.
        }
    }
}

/// Of one task. For several, ask `Outlines` once.
pub fn waiting(book: &Value, task: &Value) -> Vec<i64> {
    // Most wait for nothing, and that is known without the rest of the list.
    if Outlines::about(book, task).wants(task).is_empty() { Vec::new() } else { Outlines::of(book).waiting(task) }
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
