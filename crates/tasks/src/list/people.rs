//! Whatever people look at and operate goes through the layout stage first. The program decides it, by the files that a
//! task adds and by the words of who files it: told to whoever chose the kind, a worker built a white reader for an hour.

use agent_base::ui;
use regex::Regex;
use serde_json::Value;
use std::path::Path;

use super::repo::{find, find_mut, git_fine, names, sha1, Fields, Repo};
use super::workflows::{flow, kind};
use super::{Caller, Result};

/// The kind that such a task gets.
const SCREEN: &str = "screen";

/// What the worker is told, once.
fn told(id: i64) -> String {
    format!(
        "People look at this, so task {id} is `screen` now, at stage layout. Only that: a picture of the main view with real content, in the project's own colours.\n\
         No such screen here yet? First see what people DO in the 2 or 3 best tools of that kind: that fills it.\n\
         Then agent task proof {id} \"COMMAND\" that prints the picture's path, and agent task done {id}. Your work is kept."
    )
}

/// Whether a new screen file turns this task. Only new behaviour brings a new screen: a repair, or a component that is
/// split in two, adds such files too and looks as before.
fn turns(task: &Value) -> bool {
    kind(task) == "feature" && flow(task).stages.is_empty() && !task.is("fault") && !task.is("apart")
}

/// The new screen files of the work in `folder`: not on main when it began, and not one that was only moved.
pub fn added(repo: &Repo, folder: &Path) -> Result<Vec<String>> {
    let Some(base) = crate::doubles::base_of(repo, folder) else { return Ok(Vec::new()) };
    let mut found = names(repo.caller, &["diff", "--name-only", "-M", "--diff-filter=A", &base], folder)?;
    found.extend(names(repo.caller, &["ls-files", "--others", "--exclude-standard"], folder)?);
    found.retain(|file| ui::screen(file));
    if found.is_empty() {
        return Ok(found);
    }
    let gone = names(repo.caller, &["diff", "--name-only", "--no-renames", "--diff-filter=D", &base], folder)?;
    let name = |file: &str| file.rsplit('/').next().unwrap_or("").to_string();
    found.retain(|file| !gone.iter().any(|old| name(old) == name(file)));
    let files: Vec<&str> = found.iter().map(String::as_str).collect();
    let made = crate::refactor::made(repo.caller, folder, &files)?;
    found.retain(|file| !made.contains(file));
    Ok(found)
}

/// The task turns into a screen at its first stage, as `agent task as` would do. What to tell its worker, or nothing.
fn turn(repo: &Repo, id: i64) -> Result<Option<String>> {
    repo.change(|book| {
        let mut task = find(book, &id.to_string())?.clone();
        if !turns(&task) {
            return Ok(None);
        }
        crate::add::rekind(&mut task, SCREEN);
        // What ran before shows no picture of this.
        task["proven"] = false.into();
        task["new_screen"] = true.into();
        crate::outline::begun(book, &mut task);
        *find_mut(book, &id.to_string())? = task;
        Ok(Some(told(id)))
    })
}

/// At `proof` and `done`, which see every new file, however it was written.
pub fn noticed(repo: &Repo, task: &Value, folder: &Path) -> Result<Option<String>> {
    if !turns(task) || added(repo, folder)?.is_empty() {
        return Ok(None);
    }
    turn(repo, task.id())
}

/// The guard saw a worker write a screen file that is not in their copy `slot` yet. Cheap for all else: it gets here
/// only for such a file.
pub fn written(gitdir: &Path, slot: i64, name: &str) -> Option<String> {
    let caller = Caller::own().ok()?.in_folder(gitdir.parent()?).ok()?;
    let writer = |repo: &Repo| {
        let book = repo.read().ok()?;
        book.list("tasks").iter().find(|task| task.str("state") == "running" && task["slot"].as_i64() == Some(slot)).filter(|task| turns(task)).map(Fields::id)
    };
    // Looked up without starting git: most such files are written by a task that is a screen already.
    writer(&Repo::look(&caller).ok()?)?;
    let repo = Repo::open(&caller).ok()?;
    // Removed and written again, it is no new screen.
    if git_fine(&caller, &["cat-file", "-e", &format!("{}:{name}", repo.main)], gitdir.parent()?).ok()?.status.success() {
        return None;
    }
    turn(&repo, writer(&repo)?).ok().flatten()
}

/// Whether these words say plainly that people will see something new. Few words, and only the plain ones: a kind is
/// still the manager's to choose.
pub fn seen_in(words: &str) -> bool {
    let words = words.to_lowercase();
    let Ok(opens) = Regex::new(r"\b(?:opens?|runs?|shown?|usable|viewable|clickable)\s+(?:\w+\s+){0,2}?in\s+(?:the|a|my|your)\s+(?:web\s+)?browser\b") else { return false };
    let Ok(new) = Regex::new(
        r"(?x)\b(?:
            (?:build|make|create|add|design|write|want|need|get|have|give\s+(?:me|us))s?\s+(?:me\s+|us\s+)?(?:an?|some|our\s+own|my\s+own|its\s+own)
            | new | our\s+own | my\s+own )
          ((?:\s+[a-z0-9'-]+){0,3}?)
          \s+(?:web\s*page|web\s*site|webpage|website|web\s+app|page|window|app|application|dashboard|panel|screen|ui|gui|interface|popup|pop-up|dialog|overlay|viewer|editor|front[\s-]?end)s?
          \b([\s-]+[a-z]+)?",
    ) else {
        return false;
    };
    // "a flag for the page" names no new page, "a page size option" is about no page.
    const BETWEEN: [&str; 20] = ["sliding", "context", "time", "to", "for", "of", "in", "on", "from", "with", "when", "that", "which", "so", "and", "or", "the", "into", "per", "if"];
    const PART: [&str; 28] = [
        "size", "number", "count", "cache", "fault", "table", "function", "server", "token", "id", "name", "handle", "manager", "reader", "test", "tests", "object", "api", "event", "option",
        "flag", "state", "store", "key", "log", "limit", "endpoint", "config",
    ];
    opens.is_match(&words)
        || new.captures_iter(&words).any(|found| {
            let between = found.get(1).map_or("", |some| some.as_str());
            let after = found.get(2).map_or("", |some| some.as_str()).trim_matches(|c: char| !c.is_alphabetic());
            !between.split_whitespace().any(|word| BETWEEN.contains(&word)) && !PART.contains(&after)
        })
}

/// What a refusal by words comes to.
#[derive(PartialEq)]
pub enum Words {
    /// They name nothing that people see.
    Silent,
    /// Not the first time: said again on purpose.
    Again,
    /// The first time, with what to say.
    Refused(&'static str),
}

pub const ASK: &str = "People look at it? --as screen. Only the inside of one? The same again.";
pub const ASK_LOOK: &str = "It has to LOOK a certain way? --as art. Not about its look? The same again.";
pub const ASK_SLOW: &str = "Is it too slow or too big? --as speed, which measures it. Is something broken? The same again.";

/// Whether these words ask that something looks real: like life or a photo.
pub fn real_in(words: &str) -> bool {
    Regex::new(
        r"(?ix)\blook(?:s|ing)?\s+(?:(?:as|so|more|very|really|much|close|closer|to|like|a|an|just|exactly)\s+){0,6}(?:real\b|realistic|life-?like|photo)
        |\b(?:close|closer)\s+(?:as\s+possible\s+)?to\s+(?:real\s+life|reality)\b
        |\b(?:photo-?\s?real\w*|life-?like|(?:realistic|real)[- ]looking|more\s+realistic)\b",
    )
    .is_ok_and(|real| real.is_match(words))
}

/// Whether these words ask that something looks a certain way: real, like a picture, beautiful.
pub fn looks_in(words: &str) -> bool {
    real_in(words)
        || Regex::new(
            r"(?ix)\blook(?:s|ing)?\s+(?:(?:as|so|more|very|really|much|just|exactly|like|in|on|the|this|that|my|our|a|an)\s+){0,6}(?:beautiful|gorgeous|stunning|pretty|nicer?|picture|photo|image|reference|screenshot|mock-?up|drawing)\b",
        )
        .is_ok_and(|looks| looks.is_match(words))
}

fn slow_in(words: &str) -> bool {
    // As a complaint: "a slow thing" may be any name.
    Regex::new(r"(?ix)\b(?:(?:is|are|too|so|very|feels?|runs?|loads?|opens?|starts?|got|gets?|become)\s+(?:\w+\s+)?slow(?:ly)?|slower|sluggish|laggy|lags|lagging|stutter(?:s|ing)?
        |takes?\s+(?:too\s+long|forever|ages|\d+(?:\.\d+)?\s*(?:ms|s|sec|seconds|min|minutes))|faster|speed\s+(?:it\s+)?up)\b")
        .is_ok_and(|slow| slow.is_match(words))
}

/// Refused once: that it was said is kept in the list, so the same command a second time passes.
pub fn ask(repo: &Repo, work: &str, texts: &[&str]) -> Result<Words> {
    let how = crate::workflows::kinds().iter().find(|(name, _)| name == work).map(|(_, flow)| flow);
    if !how.is_some_and(|how| how.stages.is_empty() && how.result != "words") || work == "refactor" {
        return Ok(Words::Silent);
    }
    let said = if texts.iter().any(|text| seen_in(text)) {
        ASK
    } else if work != "speed" && texts.iter().any(|text| looks_in(text)) {
        ASK_LOOK
    } else if work == "fix" && texts.iter().any(|text| slow_in(text)) {
        ASK_SLOW
    } else {
        return Ok(Words::Silent);
    };
    Ok(if once(repo, &format!("{work}\n{}", texts.join("\n")))? { Words::Refused(said) } else { Words::Again })
}

/// Whether these words are refused now: the first time only.
pub fn once(repo: &Repo, words: &str) -> Result<bool> {
    let key = sha1(words.as_bytes());
    repo.change(|book| {
        if book.strs("asked_people").contains(&key.as_str()) {
            return Ok(false);
        }
        let asked = book.list_mut("asked_people");
        asked.push(key.as_str().into());
        if asked.len() > 50 {
            asked.remove(0);
        }
        Ok(true)
    })
}
