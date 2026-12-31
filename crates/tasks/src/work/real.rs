//! What a picture may be used for. Agents match whatever picture they find, also one that the user wanted only for
//! its mood, and what has to look real becomes a copy of a drawing.

use crate::outline::Outlines;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use super::checks::{keep_pictures, IMAGE};
use super::repo::{find, path as named, sha1, text, Fields, Repo, unjudged_plan};
use super::web;
use super::wishes::for_task;
use super::workflows::flow;
use super::{stop, Args, Caller, Error, Result};

pub const WANT_PHOTO: &str = "This has to look real, so it needs a real PHOTO of such a thing, not a drawing, a render or our own picture. Search the web for one, close, in daylight, \
of ONE thing, open it, and give its address: --photo URL. A picture that the user sent and wants matched: --like PATH. Flat by nature, as an icon or a map: --flat --like PATH";

/// Only a wish that this task's worker gets can ask it of the task.
pub fn wants_real(book: &Value, task: &Value) -> bool {
    let Ok(real) = Regex::new(r"(?i)photo-?\s?real|like (?:a |real )?photo") else { return false };
    for_task(book, task).iter().any(|each| real.is_match(each))
}

fn content(file: &Path) -> Result<String> {
    Ok(sha1(&fs::read(file)?))
}

/// `Path(name).expanduser().resolve()`: links followed as far as the path exists.
fn resolve(caller: &Caller, name: &str) -> PathBuf {
    let path = match name.strip_prefix('~') {
        Some("") => caller.home(),
        Some(rest) if rest.starts_with('/') => caller.home().join(&rest[1..]),
        _ => caller.path(named(name)),
    };
    let mut there = path.as_path();
    let mut rest = Vec::new();
    loop {
        if let Ok(found) = there.canonicalize() {
            return rest.iter().rev().fold(found, |found, part| found.join(part));
        }
        let (Some(parent), Some(last)) = (there.parent(), there.file_name()) else { return path.clone() };
        rest.push(last);
        there = parent;
    }
}

/// All files below that are named as pictures. Links to folders are not entered.
fn pictures(folder: &Path, image: &Regex, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            pictures(&path, image, found);
        } else if path.is_file() && image.is_match(&entry.file_name().to_string_lossy().replace(' ', "_")) {
            found.push(path);
        }
    }
}

/// `agent task feel`. The user wants the mood of these pictures and nothing in them copied. So no agent gets them as
/// something to match, whatever it is told.
pub fn feel(repo: &Repo, args: &Args) -> Result<()> {
    if repo.worker_slot().is_some_and(|slot| slot != 0) {
        return stop("Only the manager writes down what the user wants.");
    }
    let image = Regex::new(&format!("^(?:{IMAGE})$")).map_err(|why| Error::Fault(why.to_string()))?;
    let mut felt = Map::new();
    for name in &args.pictures {
        let path = resolve(repo.caller, name);
        let mut found = Vec::new();
        if path.is_dir() {
            pictures(&path, &image, &mut found);
        } else if path.is_file() {
            found.push(path.clone());
        }
        if found.is_empty() {
            return stop(format!("There is no picture at {name}."));
        }
        for each in &found {
            felt.insert(text(Path::new(each.file_name().unwrap_or_default())), content(each)?.into());
        }
        if path.is_dir() {
            let parts: Vec<_> = path.components().map(|part| text(Path::new(part.as_os_str()))).collect();
            felt.insert(parts[parts.len().saturating_sub(2)..].join("/"), "".into());
        }
    }
    let (again, wishes) = repo.change(|book| {
        if !book["feel"].is_object() {
            book["feel"] = json!({});
        }
        if let Some(feel) = book["feel"].as_object_mut() {
            feel.extend(felt.clone());
        }
        let seen = book.clone();
        let mut again = Vec::new();
        for task in book["tasks"].as_array_mut().into_iter().flatten() {
            if ["accepted", "dropped"].contains(&task.str("state")) {
                continue;
            }
            let mut kept = Vec::new();
            for each in task.list("reference") {
                if matchable(&seen, &repo.caller.path(named(each.as_str().unwrap_or(""))))? {
                    kept.push(each.clone());
                }
            }
            task["reference"] = kept.into();
            if !used(&seen, task.str("brief")).is_empty() && task.str("state") != "running" {
                task["brief"] = "".into(); // It does not start before somebody wrote it anew.
            }
            if !used(&seen, &format!("{} {}", task.str("brief"), task.str("proof"))).is_empty() {
                again.push(task.id().to_string());
            }
        }
        let wishes: Vec<String> = seen.strs("always").iter().enumerate().filter(|(_, each)| !used(&seen, each).is_empty()).map(|(at, _)| (at + 1).to_string()).collect();
        Ok((again, wishes))
    })?;
    let names: Vec<&str> = felt.keys().map(String::as_str).collect();
    repo.caller.say(format!("Only for the feel from now on: {}. Say in words what that feel is: agent task always \"...\"", names.join(", ")));
    if !again.is_empty() {
        repo.caller.say(format!("Task {} still matches one of them. Tell the worker, and give it a new brief or proof.", again.join(", ")));
    }
    if !wishes.is_empty() {
        repo.caller.say(format!("These standing wishes still name one: {}. Write each anew, then: agent task always --drop N", wishes.join(", ")));
    }
    Ok(())
}

fn used(book: &Value, text: &str) -> Vec<String> {
    book.get("feel").and_then(Value::as_object).into_iter().flatten().map(|(name, _)| name).filter(|name| text.contains(name.as_str())).cloned().collect()
}

pub fn not_to_match(book: &Value, text: &str) -> Result<()> {
    let names = used(book, text);
    if names.is_empty() {
        return Ok(());
    }
    stop(format!("Nothing saved. The user wants only the feel of {}: nobody matches, compares with or copies it. Say in words what you need from it, without its name.", names.join(", ")))
}

fn matchable(book: &Value, file: &Path) -> Result<bool> {
    if !file.is_file() {
        return Ok(true);
    }
    let own = content(file)?;
    Ok(!book.get("feel").and_then(Value::as_object).into_iter().flatten().any(|(_, sum)| sum.as_str() == Some(&own)))
}

/// The pictures that this task has to look like. What has to look real is held against photos, and against what the
/// user sent for it. Adds `photos` to the task.
pub fn given(repo: &Repo, book: &Value, task: &mut Value, args: &Args, words: &str) -> Result<Vec<String>> {
    let caller = repo.caller;
    not_to_match(book, &args.like.join(" "))?;
    let real = flow(task).needs == "picture" && wants_real(book, task) && !args.flat;
    // The harness's own copy of what a task has to match is that picture still. A photo's copy is not.
    let theirs: Vec<PathBuf> = book.list("tasks").iter().flat_map(matched).filter_map(|each| Path::new(each).canonicalize().ok()).collect();
    let sent = |file: &Path| file.components().any(|part| part.as_os_str() == "attachments") || theirs.iter().any(|each| each == file);
    if real && args.like.iter().any(|name| !sent(&resolve(caller, name))) {
        return stop(format!("Nothing saved. {WANT_PHOTO}"));
    }
    let liked: Vec<PathBuf> = args.like.iter().map(|name| resolve(caller, name)).collect();
    let before = task.list("reference").len();
    let label = format!("{}-reference{}", task.id(), if before == 0 { String::new() } else { before.to_string() });
    let fresh = |file: &Path| matchable(book, file).unwrap_or(false) && (!real || sent(&file.canonicalize().unwrap_or_else(|_| file.to_path_buf())));
    let mut kept = keep_pictures(repo, &args.like.join(" "), &caller.folder, &label, &fresh)?;
    // A picture that the words only name: nobody said that it is to be matched.
    let named = |file: &Path| fresh(file) && !liked.iter().any(|like| like.canonicalize().ok() == file.canonicalize().ok());
    let named = keep_pictures(repo, words, &caller.folder, &format!("{}-sent1", task.id()), &named)?;
    if !named.is_empty() {
        task.list_mut("sent_pictures").extend(named.into_iter().map(Value::from));
    }
    for url in &args.photo {
        let file = fetch(repo, url, &format!("{}-photo-{}", task.id(), task.list("photos").len() + 1))?;
        let file = text(&file);
        task.list_mut("photos").push(json!([file, url]));
        kept.push(file);
    }
    Ok(kept)
}

fn unfetched<T>(why: impl std::fmt::Display) -> Result<T> {
    stop(format!("Nothing saved. That photo cannot be fetched: {why}. Take another one."))
}

/// The kind of a picture on this computer, by its name.
fn kind_of(path: &Path) -> &'static str {
    match path.extension().and_then(|end| end.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("bmp") => "image/bmp",
        Some("tif" | "tiff") => "image/tiff",
        Some("avif") => "image/avif",
        _ => "text/plain",
    }
}

/// The picture at that address, kept with the project.
fn fetch(repo: &Repo, url: &str, name: &str) -> Result<PathBuf> {
    let (kind, data) = if let Some(local) = url.strip_prefix("file://") {
        let local = local.strip_prefix("localhost").unwrap_or(local);
        let source = PathBuf::from(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(web::decoded(local)));
        let mut data = Vec::new();
        if let Err(why) = fs::File::open(&source).and_then(|file| file.take(web::LIMIT + 1).read_to_end(&mut data)) {
            return unfetched(why);
        }
        (kind_of(&source).to_string(), data)
    } else {
        match web::get(repo.caller, url) {
            Ok(found) => found,
            Err(Error::Fault(why)) => return unfetched(why),
            Err(other) => return Err(other),
        }
    };
    if data.len() as u64 > web::LIMIT {
        return stop("Nothing saved. That picture is over 30 MB. Take a smaller one.");
    }
    let Some(end) = kind.strip_prefix("image/") else {
        return stop(format!("Nothing saved. That address gives {kind}, not a picture. Give the address of the picture itself."));
    };
    let folder = repo.home.join("pictures");
    let end = end.replace("jpeg", "jpg");
    let file = folder.join(format!("{name}.{}", end.split('+').next().unwrap_or("")));
    fs::create_dir_all(&folder)?;
    fs::write(&file, data)?;
    Ok(file)
}

/// Nobody makes a coast who cannot make a stone. Until one thing was accepted as real, only the first task that draws
/// may go on, and all others that draw wait for it, unless the manager set their order with `after`.
pub fn proves(outlines: &Outlines, task: &Value) -> Result<Vec<i64>> {
    let book = outlines.book;
    let closed = |each: &Value| ["accepted", "dropped"].contains(&each.str("state"));
    let draws = |each: &Value| flow(each).needs == "picture" && !closed(each) && each.str("state") != "asking";
    if !draws(task) || task.is("ordered") || book.is("standard") || !wants_real(book, task) {
        return Ok(Vec::new());
    }
    let waits = |each: &Value| -> Result<bool> {
        if unjudged_plan(book, each)?.is_some() {
            return Ok(true);
        }
        if outlines.held(each) {
            return Ok(true);
        }
        for key in each.list("needs").iter().chain(each.list("behind")) {
            if !closed(find(book, key)?) {
                return Ok(true);
            }
        }
        Ok(false)
    };
    let mut line: Vec<&Value> = book.list("tasks").iter().collect();
    // What is at work first. Then as they stand, those that the manager put after unfinished ones last.
    let after = |each: &Value| each.list("order").iter().any(|key| find(book, key).is_ok_and(|other| !closed(other)));
    line.sort_by_key(|each| (each.str("state") == "open", after(each)));
    let mut first = task;
    for each in line {
        if draws(each) && !waits(each)? {
            first = each;
            break;
        }
    }
    Ok(if first.id() == task.id() || task.str("state") != "open" { Vec::new() } else { vec![first.id()] })
}

/// Where one of these waits is `proves`' own: what it is for, and how the manager lifts it.
pub fn lift(book: &Value, task: &Value, waits: &[i64]) -> Result<Option<String>> {
    let proving = proves(&Outlines::of(book), task)?.iter().any(|id| waits.contains(id));
    Ok(proving.then(|| format!("one picture is proven real first; side by side: agent task after {}", task.id())))
}

/// The pictures to match: all but the photos, which say only how real it has to look.
pub fn matched(task: &Value) -> Vec<&str> {
    let photos = task.list("photos");
    task.strs("reference").into_iter().filter(|each| photos.iter().all(|photo| photo[0].as_str() != Some(each))).collect()
}

/// What a worker or a judge has to know about the pictures it gets.
pub fn shown(task: &Value) -> Vec<String> {
    let mut lines = Vec::new();
    if task.is("photos") {
        let photos: Vec<String> = task.list("photos").iter().map(|photo| format!("{} (from {})", photo[0].as_str().unwrap_or(""), photo[1].as_str().unwrap_or(""))).collect();
        lines.push(format!("Real photos: {}. They say only how REAL it has to look, in material, light, edges, wear and shadow: nothing in them has to match.", photos.join(", ")));
    }
    if task.is("sent_pictures") {
        lines.push(format!("The user sent these with their words: they show what is WRONG, or the feel. They are not to be matched: {}", task.strs("sent_pictures").join(" ")));
    }
    lines
}
