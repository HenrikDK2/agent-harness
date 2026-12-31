//! What a task keeps outside git, in `agent-harness/<Project>/ID` and in `left-out/ID`. When the task is closed or
//! dropped, its folders go by themselves if every file in them is also in the project or in main's history. What is
//! nowhere else stays, and the user is asked about it once. What someone made there by hand is only listed.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, Metadata};
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::read::tasks;
use super::repo::{git, text, Fields, Repo};
use super::{Args, Result};
use agent_walls::guard::{kept_folder, KEPT_MARK};

/// More files than this in one folder are not looked through, and it is kept.
const MOST: usize = 50_000;

/// The project's folder for what its tasks keep.
pub fn folder(repo: &Repo) -> PathBuf {
    let caller = repo.caller;
    let common = repo.home.parent().unwrap_or(&repo.home);
    let common = fs::canonicalize(common).unwrap_or_else(|_| common.to_path_buf());
    kept_folder(caller.var_os("XDG_DATA_HOME").map(Into::into), &caller.home(), &common)
}

/// The folder of one task, to name it to a worker. The project's own is made and marked, so that another project of
/// the same name takes another.
pub fn hand_out(repo: &Repo, id: i64) -> PathBuf {
    let folder = folder(repo);
    let common = repo.home.parent().unwrap_or(&repo.home);
    let mark = folder.join(KEPT_MARK);
    if !mark.exists() && fs::create_dir_all(&folder).is_ok() {
        let _ = fs::write(mark, text(&fs::canonicalize(common).unwrap_or_else(|_| common.to_path_buf())));
    }
    folder.join(id.to_string())
}

fn closed(task: &Value) -> bool {
    matches!(task.str("state"), "accepted" | "dropped")
}

/// Changes when the task was worked on again.
fn stamp(task: &Value) -> String {
    format!("{} {} {}", task.num("closed"), task.list("words").len(), task.list("tries").len())
}

struct Due {
    path: PathBuf,
    /// None: made by hand.
    id: Option<i64>,
    stamp: String,
}

/// The folders to look at. Only what is there is gone through, not all tasks for each.
fn due(repo: &Repo, book: &Value) -> Vec<Due> {
    let all: HashMap<i64, &Value> = tasks(book).iter().map(|task| (task.id(), task)).collect();
    let mut found = Vec::new();
    for (folder, shared) in [(folder(repo), true), (repo.home.join("left-out"), false)] {
        let Ok(entries) = fs::read_dir(folder) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name == KEPT_MARK {
                continue;
            }
            let id = name.to_str().and_then(|name| name.parse::<i64>().ok());
            let (id, stamp) = match id.and_then(|id| all.get(&id).map(|task| (id, task))) {
                Some((id, task)) if closed(task) => (Some(id), stamp(task)),
                Some(_) => continue,
                None if shared => (None, "hand".to_string()),
                None => continue,
            };
            let path = entry.path();
            if book.get("keeping").and_then(|keeping| keeping.get(text(&path))).is_none_or(|known| known.str("stamp") != stamp) {
                found.push(Due { path, id, stamp });
            }
        }
    }
    found
}

/// From the manager's screen: what there is to look at is looked at apart, as it may be large.
pub fn later(repo: &Repo, book: &Value) -> Result<()> {
    if due(repo, book).is_empty() {
        return Ok(());
    }
    let log = repo.home.join("logs");
    fs::create_dir_all(&log)?;
    crate::builder::apart(repo, false, None, &["sweep".into()], &repo.checkout().unwrap_or_else(|| repo.here.clone()), File::create(log.join("sweep.log"))?)?;
    Ok(())
}

/// Whether a task that is not closed still speaks of this folder.
fn named(book: &Value, project: &Path, path: &Path, id: i64) -> bool {
    let name = project.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let last = path.parent().and_then(Path::file_name).map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    // Also as `~/...` or `$XDG_DATA_HOME/...`.
    let ways = [text(path), format!("{name}/{id}"), format!("{last}/{id}")];
    tasks(book).iter().filter(|task| !closed(task)).any(|task| {
        let said = task.to_string();
        ways.iter().any(|way| said.match_indices(way.as_str()).any(|(at, _)| !said[at + way.len()..].starts_with(|c: char| c.is_ascii_digit())))
    })
}

#[derive(Default)]
struct Held {
    files: Vec<(PathBuf, Metadata)>,
    links: Vec<PathBuf>,
    /// The folder itself first.
    folders: Vec<PathBuf>,
    /// Too many, unreadable, or a thing that is no file: it cannot be said that all of it is elsewhere.
    unsure: bool,
}

/// All that is in a folder, but for what `skip` says. No link is followed.
fn walk(path: &Path, skip: impl Fn(&Path) -> bool, most: usize) -> Held {
    let mut held = Held::default();
    let mut next = vec![path.to_path_buf()];
    while let Some(path) = next.pop() {
        if held.files.len() + held.links.len() + held.folders.len() > most {
            held.unsure = true;
            break;
        }
        let Ok(about) = fs::symlink_metadata(&path) else {
            held.unsure = true;
            continue;
        };
        if about.is_symlink() {
            held.links.push(path);
        } else if about.is_file() {
            held.files.push((path, about));
        } else if about.is_dir() {
            match fs::read_dir(&path) {
                Ok(entries) => next.extend(entries.flatten().map(|entry| entry.path()).filter(|path| !skip(path))),
                Err(_) => held.unsure = true,
            }
            held.folders.push(path);
        } else {
            held.unsure = true;
        }
    }
    held
}

fn same_content(one: &Path, other: &Path) -> std::io::Result<bool> {
    let (mut one, mut other) = (File::open(one)?, File::open(other)?);
    let (mut a, mut b) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let read = one.read(&mut a)?;
        if read == 0 {
            return Ok(other.read(&mut b)? == 0);
        }
        if other.read_exact(&mut b[..read]).is_err() || a[..read] != b[..read] {
            return Ok(false);
        }
    }
}

fn head(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut start = Vec::new();
    File::open(path)?.take(4096).read_to_end(&mut start)?;
    Ok(start)
}

/// Of these files those whose content is neither in a file of the project nor anywhere in main's history.
fn only_here(repo: &Repo, files: &[(PathBuf, u64)]) -> Result<HashSet<PathBuf>> {
    // A folder that an open task still names is met on every look, and the project is not walked through for it.
    if files.is_empty() {
        return Ok(HashSet::new());
    }
    let mut left: Vec<&(PathBuf, u64)> = files.iter().collect();
    if let Some(checkout) = repo.checkout() {
        let sizes: HashSet<u64> = left.iter().map(|file| file.1).collect();
        // By how they begin too: many files can be of one size, and each compared with each takes minutes.
        let mut alike: HashMap<(u64, Vec<u8>), Vec<PathBuf>> = HashMap::new();
        let data = folder(repo);
        // Git's own files are not the project's: what is only there is not safe.
        let skip = |path: &Path| path == data || path.file_name().is_some_and(|name| name == ".git");
        for (path, about) in walk(&checkout, skip, 10 * MOST).files {
            if sizes.contains(&about.len()) {
                if let Ok(start) = head(&path) {
                    alike.entry((about.len(), start)).or_default().push(path);
                }
            }
        }
        left.retain(|file| {
            let others = head(&file.0).ok().and_then(|start| alike.get(&(file.1, start)));
            !others.is_some_and(|others| others.iter().any(|other| same_content(&file.0, other).unwrap_or(false)))
        });
    }
    let mut only: HashSet<PathBuf> = HashSet::new();
    let mut hashed: Vec<(String, &Path)> = Vec::new();
    let caller = repo.caller;
    for some in left.chunks(100) {
        let paths: Vec<&str> = some.iter().filter_map(|file| file.0.to_str()).collect();
        only.extend(some.iter().filter(|file| file.0.to_str().is_none()).map(|file| file.0.clone()));
        if paths.is_empty() {
            continue;
        }
        let said = git(caller, &[&["hash-object", "--no-filters", "--"], paths.as_slice()].concat(), &repo.home)?;
        hashed.extend(said.lines().map(str::to_string).zip(paths.iter().map(|path| Path::new(*path))));
    }
    if !hashed.is_empty() {
        let history = git(caller, &["rev-list", "--objects", &repo.main], &repo.home)?;
        let mut wanted: HashSet<&str> = hashed.iter().map(|each| each.0.as_str()).collect();
        for line in history.lines() {
            wanted.remove(line.split(' ').next().unwrap_or_default());
        }
        only.extend(hashed.iter().filter(|each| wanted.contains(each.0.as_str())).map(|each| each.1.to_path_buf()));
    }
    Ok(only)
}

/// Exactly what was looked at, one by one: what came since stays, and so does the folder it is in.
fn remove(held: &Held) {
    let unchanged = |path: &Path, about: &Metadata| fs::symlink_metadata(path).is_ok_and(|now| now.is_file() && now.len() == about.len() && now.modified().ok() == about.modified().ok());
    if !held.files.iter().all(|(path, about)| unchanged(path, about)) {
        return;
    }
    for path in held.files.iter().map(|file| &file.0).chain(&held.links) {
        let _ = fs::remove_file(path);
    }
    // The deepest first.
    for folder in held.folders.iter().rev() {
        let _ = fs::remove_dir(folder);
    }
}

/// `agent task sweep`, which only the harness starts.
pub fn sweep(repo: &Repo, _args: &Args) -> Result<()> {
    let _held = repo.lock("kept", "Another one looks there now.", None)?;
    let book = repo.read()?;
    let project = folder(repo);
    let (mut records, mut looked) = (Vec::new(), Vec::new());
    for each in due(repo, &book) {
        match each.id {
            None => {
                let held = walk(&each.path, |_| false, MOST);
                let bytes: u64 = held.files.iter().map(|file| file.1.len()).sum();
                records.push((text(&each.path), json!({"stamp": each.stamp, "hand": true, "files": held.files.len(), "bytes": bytes, "more": held.unsure})));
            }
            Some(id) if !named(&book, &project, &each.path, id) => {
                // A link in its place is not the harness's folder.
                if fs::symlink_metadata(&each.path).is_ok_and(|about| about.is_dir()) {
                    looked.push((id, walk(&each.path, |_| false, MOST), each));
                }
            }
            Some(_) => {}
        }
    }
    let files: Vec<(PathBuf, u64)> = looked.iter().filter(|each| !each.1.unsure).flat_map(|each| each.1.files.iter().map(|file| (file.0.clone(), file.1.len()))).collect();
    let only = only_here(repo, &files)?;
    repo.change(|book| {
        for (id, held, each) in &looked {
            // It may have been taken up again meanwhile.
            if tasks(book).iter().find(|task| task.id() == *id).is_none_or(|task| !closed(task) || stamp(task) != each.stamp) || named(book, &project, &each.path, *id) {
                continue;
            }
            let kept: Vec<&(PathBuf, Metadata)> = held.files.iter().filter(|file| held.unsure || only.contains(&file.0)).collect();
            if kept.is_empty() && !held.unsure {
                remove(held);
                continue;
            }
            let bytes: u64 = kept.iter().map(|file| file.1.len()).sum();
            let names: Vec<String> = kept.iter().take(3).map(|file| text(file.0.strip_prefix(&each.path).unwrap_or(&file.0))).collect();
            records.push((text(&each.path), json!({"stamp": each.stamp, "task": id, "files": kept.len(), "bytes": bytes, "names": names, "more": held.unsure})));
        }
        let mut keeping = book.get("keeping").and_then(Value::as_object).cloned().unwrap_or_default();
        keeping.retain(|path, _| Path::new(path).exists());
        keeping.extend(records);
        book["keeping"] = keeping.into();
        Ok(())
    })
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{} KB", bytes / 1_000),
        1_000_000..1_000_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

/// The step that asks the user, all together and only once.
pub fn step(book: &mut Value) -> Option<String> {
    let keeping = book.get_mut("keeping")?.as_object_mut()?;
    let mut lines = Vec::new();
    let mut tasks_too = false;
    for (path, about) in keeping.iter_mut() {
        if about.is("asked") {
            continue;
        }
        about["asked"] = true.into();
        let (files, more) = (about.int("files"), if about.is("more") { "or more, " } else { "" });
        let whose = if about.is("hand") {
            "made by hand, only listed".to_string()
        } else {
            tasks_too = true;
            format!("task {}", about.int("task"))
        };
        let names = about.strs("names").join(", ");
        let names = if names.is_empty() { names } else { format!(": {names}") };
        lines.push(format!("     {whose}: {path} ({files} files, {more}{}{names})", size(about.num("bytes") as u64)));
    }
    if lines.is_empty() {
        return None;
    }
    if lines.len() > 20 {
        let over = lines.len() - 20;
        lines.truncate(20);
        lines.push(format!("     and {over} more"));
    }
    let delete = if tasks_too { "\n   Only if they say to delete what a task left: agent task drop ID \"THEIR WORDS\" --kept" } else { "" };
    Some(format!("Ask the user, this once: these files may be nowhere else, so they stay until the user decides.\n{}{delete}", lines.join("\n")))
}

/// `agent task drop ID "WORDS" --kept`: the user said that what this closed task left may go.
pub fn delete(repo: &Repo, key: &str) -> Result<()> {
    let project = folder(repo);
    let said = repo.change(|book| {
        let task = super::repo::find(book, key)?;
        let id = task.id();
        if !closed(task) {
            return super::stop(format!("Task {id} is not closed. Its files stay."));
        }
        let mut gone = Vec::new();
        for path in [project.join(id.to_string()), repo.home.join("left-out").join(id.to_string())] {
            if !fs::symlink_metadata(&path).is_ok_and(|about| about.is_dir()) {
                continue;
            }
            if named(book, &project, &path, id) {
                return super::stop(format!("An open task still names {}. It stays.", path.display()));
            }
            // Removes links, and follows none.
            fs::remove_dir_all(&path)?;
            if let Some(keeping) = book.get_mut("keeping").and_then(Value::as_object_mut) {
                keeping.remove(&text(&path));
            }
            gone.push(text(&path));
        }
        Ok(if gone.is_empty() { format!("Nothing is kept for task {id}.") } else { format!("Deleted {}", gone.join(" and ")) })
    })?;
    repo.caller.say(said);
    Ok(())
}
