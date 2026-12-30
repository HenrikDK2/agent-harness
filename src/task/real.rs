//! What a picture may be used for. Agents match whatever picture they find, also one that the user wanted only for
//! its mood, and what has to look real becomes a copy of a drawing.

use regex::Regex;
use serde_json::{json, Map, Value};
use std::fs;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};

use super::checks::{keep_pictures, IMAGE};
use super::repo::{find, sha1, Fields, Repo};
use super::workflows::flow;
use super::{stop, Args, Caller, Error, Result};

pub const WANT_PHOTO: &str = "This has to look real, so it needs a real PHOTO of such a thing, not a drawing, a render or our own picture. Search the web for one, close, in daylight, \
of ONE thing, open it, and give its address: --photo URL. A picture that the user sent for it: --like PATH. Flat by nature, as an icon or a map: --flat --like PATH";

pub fn wants_real(book: &Value) -> bool {
    let Ok(real) = Regex::new(r"(?i)photo-?\s?real|like (?:a |real )?photo") else { return false };
    book.strs("always").iter().any(|each| real.is_match(each))
}

fn content(file: &Path) -> Result<String> {
    Ok(sha1(&fs::read(file)?))
}

/// `Path(name).expanduser().resolve()`: links followed as far as the path exists.
fn resolve(caller: &Caller, name: &str) -> PathBuf {
    let path = match name.strip_prefix('~') {
        Some("") => caller.home(),
        Some(rest) if rest.starts_with('/') => caller.home().join(&rest[1..]),
        _ => caller.path(name),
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
    let mut named = Map::new();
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
            named.insert(each.file_name().unwrap_or_default().to_string_lossy().into_owned(), content(each)?.into());
        }
        if path.is_dir() {
            let parts: Vec<_> = path.components().map(|part| part.as_os_str().to_string_lossy()).collect();
            named.insert(parts[parts.len().saturating_sub(2)..].join("/"), "".into());
        }
    }
    let (again, wishes) = repo.change(|book| {
        if !book["feel"].is_object() {
            book["feel"] = json!({});
        }
        if let Some(feel) = book["feel"].as_object_mut() {
            feel.extend(named.clone());
        }
        let felt = book.clone();
        let mut again = Vec::new();
        for task in book["tasks"].as_array_mut().into_iter().flatten() {
            if ["accepted", "dropped"].contains(&task.str("state")) {
                continue;
            }
            let mut kept = Vec::new();
            for each in task.list("reference") {
                if matchable(&felt, &repo.caller.path(each.as_str().unwrap_or("")))? {
                    kept.push(each.clone());
                }
            }
            task["reference"] = kept.into();
            if !used(&felt, task.str("brief")).is_empty() && task.str("state") != "running" {
                task["brief"] = "".into(); // It does not start before somebody wrote it anew.
            }
            if !used(&felt, &format!("{} {}", task.str("brief"), task.str("proof"))).is_empty() {
                again.push(task.id().to_string());
            }
        }
        let wishes: Vec<String> = felt.strs("always").iter().enumerate().filter(|(_, each)| !used(&felt, each).is_empty()).map(|(at, _)| (at + 1).to_string()).collect();
        Ok((again, wishes))
    })?;
    let names: Vec<&str> = named.keys().map(String::as_str).collect();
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
    let real = flow(task).needs == "picture" && wants_real(book) && !args.flat;
    let sent = |file: &Path| file.components().any(|part| part.as_os_str() == "attachments");
    if real && args.like.iter().any(|name| !sent(&resolve(caller, name))) {
        return stop(format!("Nothing saved. {WANT_PHOTO}"));
    }
    let text = std::iter::once(words).chain(args.like.iter().map(String::as_str)).collect::<Vec<_>>().join(" ");
    let before = task.list("reference").len();
    let label = format!("{}-reference{}", task.id(), if before == 0 { String::new() } else { before.to_string() });
    let fresh = |file: &Path| matchable(book, file).unwrap_or(false) && (!real || sent(&file.canonicalize().unwrap_or_else(|_| file.to_path_buf())));
    let mut kept = keep_pictures(repo, &text, &caller.folder, &label, &fresh)?;
    for url in &args.photo {
        let file = fetch(repo, url, &format!("{}-photo-{}", task.id(), task.list("photos").len() + 1))?;
        let file = file.to_string_lossy().into_owned();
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

/// `%20` and the like.
fn decoded(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let (mut found, mut at) = (Vec::new(), 0);
    while at < bytes.len() {
        let code = (bytes[at] == b'%').then(|| text.get(at + 1..at + 3)).flatten().and_then(|hex| u8::from_str_radix(hex, 16).ok());
        found.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    found
}

/// Wait for it, or for the signal to stop.
fn finished(child: &mut Child) -> Result<()> {
    let found = unsafe { libc::syscall(libc::SYS_pidfd_open, child.id() as libc::pid_t, 0) };
    if found < 0 {
        return Err(io::Error::last_os_error().into());
    }
    let ended = unsafe { OwnedFd::from_raw_fd(found as i32) };
    let mut waited = [ended.as_raw_fd(), super::signal_fd()].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
    loop {
        if let Err(why) = super::stopped() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(why);
        }
        if unsafe { libc::poll(waited.as_mut_ptr(), 2, -1) } > 0 && waited[0].revents != 0 {
            return Ok(());
        }
    }
}

/// The picture at that address, kept with the project. The web is asked with `curl`, as this program speaks no TLS.
fn fetch(repo: &Repo, url: &str, name: &str) -> Result<PathBuf> {
    let folder = repo.home.join("pictures");
    let file_of = |kind: &str| -> Result<PathBuf> {
        let Some(end) = kind.strip_prefix("image/") else {
            return stop(format!("Nothing saved. That address gives {kind}, not a picture. Give the address of the picture itself."));
        };
        let end = end.replace("jpeg", "jpg");
        Ok(folder.join(format!("{name}.{}", end.split('+').next().unwrap_or(""))))
    };
    if let Some(local) = url.strip_prefix("file://") {
        let local = local.strip_prefix("localhost").unwrap_or(local);
        let source = PathBuf::from(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(decoded(local)));
        let data = match fs::read(&source) {
            Ok(data) => data,
            Err(why) => return unfetched(why),
        };
        let file = file_of(kind_of(&source))?;
        fs::create_dir_all(&folder)?;
        fs::write(&file, data)?;
        return Ok(file);
    }
    if !url.contains("://") {
        return unfetched(format!("unknown url type: {url:?}"));
    }
    fs::create_dir_all(&folder)?;
    let part = folder.join(format!("{name}.part"));
    let mut curl = repo.caller.command("curl");
    curl.args(["-sSfL", "--proto", "=http,https,ftp", "--connect-timeout", "30", "--speed-time", "30", "--speed-limit", "1", "--max-filesize", "30000000"])
        .args(["-A", "Mozilla/5.0 (compatible; agent-task)", "-w", "%{content_type}", "-o"])
        .arg(&part)
        .args(["--", url])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match curl.spawn() {
        Ok(child) => child,
        Err(why) => return unfetched(format!("curl: {why}")),
    };
    let done = finished(&mut child).and_then(|()| Ok(child.wait_with_output()?));
    let fetched = done.and_then(|done| {
        if !done.status.success() {
            return unfetched(String::from_utf8_lossy(&done.stderr).trim());
        }
        let kind = String::from_utf8_lossy(&done.stdout).split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        let file = file_of(&kind)?;
        fs::rename(&part, &file)?;
        Ok(file)
    });
    if fetched.is_err() {
        let _ = fs::remove_file(&part);
    }
    fetched
}

/// Nobody makes a coast who cannot make a stone. Until one thing was accepted as real, only the first task that draws
/// may go on, and all others that draw wait for it.
pub fn proves(book: &Value, task: &Value) -> Result<Vec<i64>> {
    let closed = |each: &Value| ["accepted", "dropped"].contains(&each.str("state"));
    let draws = |each: &Value| flow(each).needs == "picture" && !closed(each) && each.str("state") != "asking";
    if !draws(task) || book.is("standard") || !wants_real(book) {
        return Ok(Vec::new());
    }
    let waits = |each: &Value| -> Result<bool> {
        for key in each.list("needs").iter().chain(each.list("behind")) {
            if !closed(find(book, key)?) {
                return Ok(true);
            }
        }
        Ok(false)
    };
    let mut line: Vec<&Value> = book.list("tasks").iter().collect();
    line.sort_by_key(|each| each.str("state") == "open");
    let mut first = task;
    for each in line {
        if draws(each) && !waits(each)? {
            first = each;
            break;
        }
    }
    Ok(if first.id() == task.id() || task.str("state") != "open" { Vec::new() } else { vec![first.id()] })
}

/// What a worker or a judge has to know about the pictures it gets.
pub fn shown(task: &Value) -> Vec<String> {
    let mut lines = Vec::new();
    if task.is("photos") {
        let photos: Vec<String> = task.list("photos").iter().map(|photo| format!("{} (from {})", photo[0].as_str().unwrap_or(""), photo[1].as_str().unwrap_or(""))).collect();
        lines.push(format!("Real photos: {}. They say how REAL it has to look, in material, light, edges, wear and shadow. Its shape need not be the same.", photos.join(", ")));
    }
    if task.is("sent_pictures") {
        lines.push(format!("The user sent these with their words. Read there whether one shows what is WRONG or what they want: {}", task.strs("sent_pictures").join(" ")));
    }
    lines
}
