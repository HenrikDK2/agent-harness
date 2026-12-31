//! Main goes up, then what each place holds beyond it, one branch each, then what a clone would lack. Nothing is
//! ever forced: a branch that is there gets a commit on top.

use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::files::{self, blobs, in_list, secret_name, secret_text, source, under};
use super::items::{self, everything, inventory, landed, main_here, token, Item, Kind, Remote, Unsaved};
use super::{ancestor, base, folder, origin, ours, path_text, sha, talk, tree, Origin, BIG, LIST};
use crate::repo::{decode, git, git_with, os, short, text, Fields, Repo, CONFIG};
use crate::{stop, Args, Result};

fn slug(words: &str, long: usize) -> String {
    let plain: String = words.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let parts: Vec<&str> = plain.split('-').filter(|part| !part.is_empty()).collect();
    parts.join("-").chars().take(long).collect::<String>().trim_end_matches('-').to_string()
}

/// A name of eight letters for what others may not read.
fn coded(repo: &Repo, words: &str) -> Result<String> {
    let run = git_with(repo.caller, &["hash-object", "--stdin"], &base(repo), &[], Some(words.as_bytes()))?;
    Ok(decode(&run.stdout).chars().take(8).collect())
}

/// The unfinished task whose work an item holds.
fn open_task<'a>(book: &'a Value, item: &Item) -> Option<&'a Value> {
    let id = item.task.filter(|_| !item.old)?;
    book.list("tasks").iter().find(|task| task.id() == id && !matches!(task.str("state"), "accepted" | "dropped"))
}

/// The branch that an item's work goes to. Unless origin is private, no words of the user are in it.
fn branch_of(repo: &Repo, book: &Value, item: &Item, private: bool) -> Result<String> {
    Ok(match open_task(book, item) {
        Some(task) if private => format!("unfinished/{}-{}", task.id(), slug(task.strs("words").first().copied().unwrap_or(""), 30)),
        Some(task) => format!("unfinished/{}", task.id()),
        None if item.kind == Kind::Main => "unfinished/x-main-checkout".into(),
        None if item.kind == Kind::Stash => format!("unfinished/x-stash-{}", &item.head[..10]),
        None => {
            let name = item.dir.as_ref().and_then(|dir| dir.file_name()).map_or_else(|| item.name.clone(), |name| text(Path::new(name)));
            let name = if item.full.is_empty() { name } else { item.full.trim_start_matches("refs/").trim_start_matches("heads/").to_string() };
            format!("unfinished/x-{}", if private { slug(&name, 30) } else { coded(repo, &name)? })
        }
    })
}

/// No setting of the user adds anything to a push: what goes up is what is named.
pub const PUSH: [&str; 9] = ["-c", "push.followTags=false", "-c", "remote.origin.mirror=false", "push", "-q", "--no-follow-tags", "--no-recurse-submodules", "origin"];

fn push(repo: &Repo, what: &str, to: &str, failed: &mut Vec<String>) -> Result<bool> {
    let refspec = format!("{what}:refs/heads/{to}");
    let mut args = [&PUSH[..], &[refspec.as_str()]].concat();
    // Hooks are off for the program's git. Git LFS uploads from this one: without it origin gets names and no content.
    let hook = base(repo).join(git(repo.caller, &["rev-parse", "--git-path", "hooks/pre-push"], &base(repo))?);
    if std::fs::read_to_string(hook).is_ok_and(|hook| hook.contains("git lfs") || hook.contains("git-lfs")) {
        args.push("--verify"); // Git's word for running it, which `git_with` leaves alone.
    }
    let run = talk(repo, &args)?;
    if !run.status.success() {
        failed.push(format!("{to}: {}", short(&decode(&run.stderr), 300)));
    }
    Ok(run.status.success())
}

/// What a push would take up that may not: every name in every commit that is new there, also what a later one
/// removed, and what their messages say. `range`: revisions, `^` for what origin has.
pub(super) fn unpushable(repo: &Repo, range: &[String], of: &str, why: &str, url: &str) -> Result<Vec<Unsaved>> {
    let cwd = base(repo);
    let given: String = range.iter().map(|each| format!("{each}\n")).collect();
    let log = |how: &[&str]| -> Result<String> {
        let args = [&["log", "--ignore-missing", "-z"][..], how, &["--stdin"]].concat();
        let found = git_with(repo.caller, &args, &cwd, &[], Some(given.as_bytes()))?;
        if !found.status.success() {
            return stop(format!("git log failed: {}", decode(&found.stderr).trim()));
        }
        Ok(decode(&found.stdout))
    };
    let listed = log(&["--raw", "--no-abbrev", "--no-renames", "--root", "--diff-merges=separate", "--format=%x01%H"])?;
    let mut parts = listed.split('\0');
    let (mut named, mut commit) = (BTreeMap::new(), "");
    // Each: ":OLD NEW OLDSHA NEWSHA X", then the path; before those of a commit, its name.
    while let Some(mut part) = parts.next() {
        if let Some((_, rest)) = part.split_once('\u{1}') {
            (commit, part) = rest.split_at(rest.len().min(8));
            part = part.trim_start_matches(|c: char| c != ':');
        }
        let Some(change) = part.trim_start().strip_prefix(':') else { continue };
        let words: Vec<&str> = change.split(' ').collect();
        if let (Some(path), [_, mode, _, sum, ..]) = (parts.next(), &words[..]) {
            if *mode != "000000" && *mode != "160000" {
                named.insert((path, *sum), commit);
            }
        }
    }
    // What origin has already is out, and stops nothing.
    let lacked = git_with(repo.caller, &["rev-list", "--objects", "--no-object-names", "--ignore-missing", "--stdin"], &cwd, &[], Some(given.as_bytes()))?;
    let lacked = decode(&lacked.stdout);
    let lacked: BTreeSet<&str> = lacked.lines().collect();
    named.retain(|(_, sum), _| lacked.contains(sum));
    let found = blobs(repo, &named.keys().map(|(_, sum)| *sum).collect::<Vec<_>>())?;
    let origin = folder(repo, url);
    let mut bad = Vec::new();
    for ((path, sum), commit) in named {
        let Some(blob) = found.get(sum) else { continue };
        let what = if blob.bytes > BIG {
            "over 100 MB"
        } else if blob.secret || secret_name(path) {
            "looks like a secret"
        } else if blob.large.as_ref().is_some_and(|large| !files::holds_large(origin.as_deref(), large)) {
            "a file of git LFS whose content origin does not show"
        } else {
            continue;
        };
        bad.push(Unsaved::new(format!("{of}{path}"), format!("{why} {commit}: {what}"), blob.bytes));
    }
    for said in log(&["--format=%h%n%B"])?.split('\0').filter(|said| secret_text(said.as_bytes())) {
        let commit = said.lines().next().unwrap_or_default();
        bad.push(Unsaved::new(format!("{of}a commit message"), format!("{why} {commit}: looks like a secret"), 0));
    }
    Ok(bad)
}

/// Main goes up as it is, when origin has nothing that it lacks.
fn push_main(repo: &Repo, remote: &Remote, url: &str, failed: &mut Vec<String>) -> Result<()> {
    let Some(here) = sha(repo, &format!("refs/heads/{}", repo.main))? else { return Ok(()) };
    let since = match &remote.main {
        Some(there) if *there == here || sha(repo, there)?.is_some() && ancestor(repo, &here, there)? => return Ok(()),
        Some(there) if sha(repo, there)?.is_some() && ancestor(repo, there, &here)? => there.clone(),
        Some(_) => {
            return stop(format!(
                "Not done: origin's {0} has moved on, and nothing is ever forced. Bring it in first, as a task: agent task add \"Bring origin/{0} into {0}\". Then save again.",
                repo.main
            ))
        }
        None => String::new(),
    };
    let mut range = vec![here.clone()];
    range.extend((!since.is_empty()).then(|| format!("^{since}")));
    let bad = unpushable(repo, &range, "", &format!("in a commit of {} that origin lacks,", repo.main), url)?;
    if !bad.is_empty() {
        let lines: Vec<String> = bad.iter().map(Unsaved::line).collect();
        return stop(format!("Not done, {} cannot be pushed:\n  {}\nTell the user. The commits that hold these must not go up; only they can decide what happens to them.", repo.main, lines.join("\n  ")));
    }
    push(repo, &here, &repo.main, failed)?;
    Ok(())
}

/// `new` goes to the branch `name`. Where it does not go on from what is there, it goes under a commit on top of that.
fn send(repo: &Repo, name: &str, new: &str, remote: &Remote, failed: &mut Vec<String>) -> Result<Option<String>> {
    let there = remote.saved.get(name).filter(|there| sha(repo, there).is_ok_and(|found| found.is_some()));
    let new = match there {
        Some(there) if !ancestor(repo, there, new)? => commit(repo, &tree(repo, new)?, &[there, new], "On top of what was here")?,
        _ => new.to_string(),
    };
    Ok(push(repo, &new, name, failed)?.then_some(new))
}

pub(super) fn commit(repo: &Repo, tree: &str, parents: &[&str], message: &str) -> Result<String> {
    let mut args = vec!["commit-tree", tree, "-m", message];
    for parent in parents {
        args.extend(["-p", parent]);
    }
    git(repo.caller, &args, &base(repo))
}

/// Every file under `.git/agent` that the list names, and what it needs to be read.
pub fn named_in(repo: &Repo, value: &Value, found: &mut BTreeSet<PathBuf>) {
    let home = format!("{}/", path_text(&repo.home));
    match value {
        Value::String(said) => {
            for (at, _) in said.match_indices(&home) {
                let rest = &said[at..];
                // A path alone, or one among words.
                let whole = [rest, rest.split_whitespace().next().unwrap_or(""), rest.split([' ', '\n', '"', '\'', ':', ',', ')']).next().unwrap_or("")];
                found.extend(whole.iter().map(|name| PathBuf::from(os(name))).find(|path| path.is_file()));
            }
        }
        Value::Array(all) => all.iter().for_each(|each| named_in(repo, each, found)),
        Value::Object(all) => all.values().for_each(|each| named_in(repo, each, found)),
        _ => {}
    }
}

/// The list as a clone gets it: what is of this computer only stays here.
pub fn listed(book: &Value) -> Value {
    let mut book = book.clone();
    if let Some(book) = book.as_object_mut() {
        for key in ["wrapup", "manager", "sessions", "events", "paused", "stopped", "finish", "keeps_list", "list_made", "away_from"] {
            book.shift_remove(key);
        }
    }
    // What is away holds the key to what lies on origin.
    for task in book.get_mut("tasks").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
        task.shift_remove("away");
    }
    // The list cannot name its own commit, and one that did would differ each time.
    if let Some(tips) = book["tips"].as_object_mut() {
        tips.shift_remove(LIST);
    }
    book
}

/// A file that a new try makes again, by its name: a picture, a log, the page of results.
fn made_again(file: &Path) -> bool {
    let end = file.extension().map_or_else(String::new, |end| end.to_string_lossy().to_ascii_lowercase());
    let picture = ["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "tif", "tiff", "avif", "mp4", "webm", "mov"];
    picture.contains(&end.as_str()) || end == "log" || file.file_name().is_some_and(|name| name == "results.html")
}

/// Of the files that the list names, those that go up: what the user gave, how it was before an open task, what waits
/// for a judge, and what else is named that no new try makes. Second, all the others.
pub fn named_files(repo: &Repo, book: &Value) -> (BTreeSet<PathBuf>, BTreeSet<PathBuf>) {
    let book = listed(book);
    let named = |value: &Value| {
        let mut found = BTreeSet::new();
        named_in(repo, value, &mut found);
        found
    };
    let mut wanted = BTreeSet::new();
    for (key, value) in book.as_object().into_iter().flatten() {
        match key.as_str() {
            "tasks" => {}
            "goal" | "always" | "feel" => wanted.extend(named(value)),
            _ => wanted.extend(named(value).into_iter().filter(|file| !made_again(file))),
        }
    }
    for task in book.list("tasks") {
        for key in ["reference", "photos", "sent_pictures", "words"] {
            wanted.extend(named(&task[key]));
        }
        if !matches!(task.str("state"), "accepted" | "dropped") {
            wanted.extend(named(&task["before"]));
            if task.str("state") == "judging" {
                wanted.extend(named(&task["after"]));
            }
            wanted.extend(named(task).into_iter().filter(|file| !made_again(file)));
        }
    }
    let rest = named(&book).into_iter().filter(|file| !wanted.contains(file)).collect();
    (wanted, rest)
}

/// Each word that stands anywhere in this.
fn words_of(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::String(said) => found.push(token(said)),
        Value::Array(all) => all.iter().for_each(|each| words_of(each, found)),
        Value::Object(all) => all.values().for_each(|each| words_of(each, found)),
        _ => {}
    }
}

/// The branch without history: the list, what it names, the given files, the annotated tags, and where the rest comes
/// from. Second, one word for each thing in it that others could read: what the user's yes must cover.
fn list_tree(repo: &Repo, book: &Value, found: &Origin, remote: &Remote, left: &mut Vec<Unsaved>) -> Result<(String, Vec<String>, Vec<String>)> {
    let (mut named, rest) = named_files(repo, book);
    for name in ["main-problems", "settings.toml"] {
        if repo.home.join(name).is_file() {
            named.insert(repo.home.join(name));
        }
    }
    let rest: Vec<&PathBuf> = rest.difference(&named).collect();
    if !rest.is_empty() {
        let name = format!("{} other pictures and files that the task list names", rest.len());
        left.push(Unsaved::new(name, "a new try makes them again, or their task is over; `wrap-up save PATH` adds one", rest.iter().map(|file| items::weigh(file).0).sum()));
    }
    // The given files as they are now. What is gone here stays as the list had it.
    let mut given: Vec<(String, PathBuf)> = named.into_iter().map(|file| (in_list(repo, &file), file)).collect();
    let (mut earlier, mut empty, mut repos) = (Vec::new(), Vec::new(), Vec::new());
    for name in book.strs("given") {
        let here = source(repo, name);
        if here.symlink_metadata().is_ok() {
            under(name, &here, &mut given, &mut empty, &mut repos);
            continue;
        }
        let within = |other: &str| other == name || other.strip_prefix(name).is_some_and(|rest| rest.starts_with('/'));
        earlier.extend(remote.list.iter().filter(|(other, _)| within(other)).map(|(other, held)| (other.clone(), held.clone())));
        empty.extend(book.strs("empty").into_iter().filter(|other| within(other)).map(str::to_string));
    }
    for dir in repos {
        left.push(Unsaved::new(path_text(&dir), "a repository of its own inside a given folder, not saved", items::weigh(&dir).0));
    }
    given.sort();
    given.dedup();
    let mut files = Vec::new();
    for (name, file) in given {
        let link = fs::symlink_metadata(&file)?.is_symlink();
        let bytes = if link { 0 } else { fs::metadata(&file)?.len() };
        let data = if link || bytes > BIG { Vec::new() } else { fs::read(&file)? };
        let why = if bytes > BIG {
            "over 100 MB, which the hosts refuse"
        } else if secret_name(&name) || secret_text(&data) {
            "looks like a secret, which is never pushed"
        } else if files::large_file(&data).is_some_and(|large| !files::holds_large(folder(repo, &found.url).as_deref(), &large)) {
            "a file of git LFS whose content origin does not show"
        } else {
            files.push((name, file));
            continue;
        };
        left.push(Unsaved::new(path_text(&file), why, bytes));
    }
    let names: Vec<String> = files.iter().map(|(name, _)| name.clone()).collect();
    repo.change(|book| {
        book["empty"] = json!(empty);
        Ok(())
    })?;
    let mut all = listed(book);
    all["empty"] = json!(empty);
    all["home"] = path_text(&repo.home).into();
    let made = repo.home.join(format!("wrap-list-{}", std::process::id()));
    fs::create_dir_all(&made)?;
    let tags = git(repo.caller, &["for-each-ref", "--format=%(refname:lstrip=2) %(objectname) %(objecttype)", "refs/tags"], &base(repo))?;
    let mut lines = Vec::new();
    for tag in tags.lines() {
        let Some((line, kind)) = tag.rsplit_once(' ') else { continue };
        lines.push(line);
        // An annotated tag is an object of its own, with words and a date.
        if let Some((_, at)) = line.split_once(' ').filter(|_| kind == "tag") {
            for (at, raw) in files::tag_objects(repo, at)? {
                fs::write(made.join(&at), raw)?;
                files.push((format!("tags/{at}"), made.join(&at)));
            }
        }
    }
    all["tags"] = lines.into();
    let mut readme = String::from("What a clone lacks: the list of `agent task` (tasks.json), what it names (home/, under .git/agent), files of the project that git does not hold (files/) and from outside it (outside/), and annotated tags (tags/).\n`agent task` in a clone takes this over by itself. Unfinished work is on the branches `unfinished/ID-name` (of a task) and `unfinished/x-name`: each with its own history, what was not committed as a commit on top. A stash is one too: `git stash apply origin/unfinished/x-stash-...`.\n");
    for from in book["wrapup"].strs("from") {
        readme.push_str(&format!("\nWhere the rest is fetched from: {from}"));
    }
    let mut said = Vec::new();
    let mut words = all.clone();
    if let Some(words) = words.as_object_mut() {
        // Written by this program itself as it saves.
        for key in ["tips", "had", "saved", "tidied"] {
            words.shift_remove(key);
        }
    }
    words_of(&words, &mut said);
    words_of(&book["wrapup"]["from"], &mut said);
    fs::write(made.join("tasks.json"), serde_json::to_vec_pretty(&all)?)?;
    fs::write(made.join("README.md"), readme)?;
    files.extend(["tasks.json", "README.md"].map(|name| (name.to_string(), made.join(name))));
    let built = files::tree_of(repo, &files, &earlier);
    let _ = fs::remove_dir_all(&made);
    let built = built?;
    let held = git(repo.caller, &["ls-tree", "-r", "--full-tree", &built], &base(repo))?;
    said.extend(held.lines().filter(|line| !line.ends_with("\ttasks.json") && !line.ends_with("\tREADME.md")).map(|line| token(&line)));
    Ok((built, said, names))
}

/// What `save` was given, kept for every later one: paths, and branches, tags or commits to save with their history.
fn note_given(repo: &Repo, args: &Args, words: &[String]) -> Result<()> {
    let (mut refs, mut given) = (Vec::new(), Vec::new());
    for word in words {
        let full = if word.starts_with("refs/") {
            sha(repo, word)?.map(|_| word.clone())
        } else {
            let mut found = None;
            for space in ["refs/heads/", "refs/tags/"] {
                let full = format!("{space}{word}");
                if found.is_none() && sha(repo, &full)?.is_some() {
                    found = Some(full);
                }
            }
            match found {
                // A commit by its name.
                None if word.len() >= 7 && word.bytes().all(|c| c.is_ascii_hexdigit()) => sha(repo, word)?,
                found => found,
            }
        };
        // A name that is a file as well is both.
        // A link given by its name is the link: only the folders that lead to it are resolved.
        let path = repo.caller.path(word);
        let resolved = match (path.symlink_metadata(), path.parent(), path.file_name()) {
            (Ok(it), Some(folder), Some(name)) if it.is_symlink() => folder.canonicalize().map(|folder| folder.join(name)),
            _ => path.canonicalize(),
        };
        match resolved {
            Ok(path) if !word.starts_with("refs/") => given.push(in_list(repo, &path)),
            _ if full.is_none() => return stop(format!("There is no {word}.")),
            _ => {}
        }
        refs.extend(full);
    }
    let from: Vec<String> = args.begin.iter().cloned().collect();
    repo.change(|book| {
        let add = |all: &mut Value, new: &[String]| {
            let mut held: Vec<Value> = all.as_array().cloned().unwrap_or_default();
            held.extend(new.iter().map(|each| Value::from(each.as_str())).filter(|each| !held.contains(each)).collect::<Vec<_>>());
            if !held.is_empty() {
                *all = held.into();
            }
        };
        add(&mut book["given"], &given);
        add(&mut book["wrapup"]["refs"], &refs);
        add(&mut book["wrapup"]["from"], &from);
        Ok(())
    })
}

pub fn save(repo: &Repo, args: &Args, words: &[String]) -> Result<()> {
    super::asked(repo)?;
    // What an earlier save proved says nothing about now.
    repo.change(|book| {
        book["wrapup"]["saved"] = false.into();
        Ok(())
    })?;
    super::still(repo, &repo.read()?)?;
    ours(repo)?;
    let found = origin(repo)?;
    note_given(repo, args, words)?;
    if !settings_saved(repo)? && repo.checkout().is_some_and(|root| root.join(CONFIG).is_file()) {
        repo.change(|book| {
            let name = Value::from(format!("files/{CONFIG}"));
            if !book["given"].is_array() {
                book["given"] = json!([]);
            }
            if !book.strs("given").contains(&name.as_str().unwrap_or_default()) {
                book.list_mut("given").push(name);
            }
            Ok(())
        })?;
    }
    let book = repo.read()?;
    let mut inv = inventory(repo, &book, &found.url)?;
    if !inv.refused.is_empty() {
        return stop(format!("Not done, nothing was pushed. First settle:\n  {}", inv.refused.join("\n  ")));
    }
    // A list that another clone put there holds what this one has not: it is never written over.
    let known = [book["tips"][LIST].as_str(), book["list_made"].as_str()];
    if inv.remote.saved.get(LIST).is_some_and(|there| !known.contains(&Some(there.as_str()))) {
        return stop("Not done, nothing was pushed: origin's saved list is from another clone, or changed since this one took it over, and it is never overwritten. Go on in that clone. To go on here instead: ask the user, move .git/agent/tasks.json away, run agent task (it takes origin's list over), then add what the moved list had.");
    }
    let mut failed = Vec::new();
    push_main(repo, &inv.remote, &found.url, &mut failed)?;
    let remote = items::remote(repo)?;
    let (mut left, mut old) = (Vec::new(), Vec::new());
    let mut pushed: BTreeMap<String, String> = BTreeMap::new();
    let mut branches: BTreeMap<String, Option<i64>> = BTreeMap::new();
    let mut all = std::mem::take(&mut inv.items);
    let held_back: Vec<Unsaved> = all.iter().flat_map(|item| item.left.clone()).collect();
    // First what a task needs under its own name, its copy before its branch; then each folder before the branch it has
    // open, so what is not committed lies on top of that; the main checkout last.
    all.sort_by_key(|item| match item.kind {
        _ if item.task.is_some() && !item.old => (0, item.kind != Kind::Tree),
        Kind::Tree => (1, false),
        Kind::Main => (3, false),
        _ => (2, false),
    });
    let has = everything(&remote);
    let missing = items::missing(repo, &all.iter().map(|item| item.held.as_str()).collect::<Vec<_>>(), &has)?;
    let main = main_here(repo, &remote)?;
    // Where others can read, only main and what the user said yes to go up.
    let shown: BTreeSet<&str> = book["wrapup"].strs("shown").into_iter().collect();
    let mut waiting: BTreeMap<String, String> = BTreeMap::new();
    let mut others: BTreeSet<String> = BTreeSet::new();
    for item in all {
        let held = &item.held;
        if !missing.contains(held) || item.ours && landed(repo, &main, held)? || item.stray() {
            // A save that was killed after its push: a branch that nothing is noted for, at exactly what is held here.
            for (name, there) in remote.saved.iter().filter(|(name, there)| *name != LIST && *there == held && book["tips"][name.as_str()].is_null()) {
                pushed.entry(name.clone()).or_insert_with(|| there.clone());
                branches.entry(name.clone()).or_insert_with(|| open_task(&book, &item).map(Fields::id));
            }
            continue;
        }
        if item.old {
            old.push(item.name.clone());
            continue;
        }
        let has: Vec<&str> = has.iter().copied().chain(pushed.values().chain(waiting.values()).map(String::as_str)).collect();
        if items::missing(repo, &[held], &has)?.is_empty() {
            continue; // It went up with another.
        }
        let mut name = branch_of(repo, &book, &item, found.private)?;
        if pushed.contains_key(&name) || waiting.contains_key(&name) {
            name = format!("{name}-{}", &held[..8]);
        }
        let range: Vec<String> = has.iter().map(|commit| format!("^{commit}")).chain([held.clone()]).collect();
        let bad = unpushable(repo, &range, &format!("{}: ", item.name), "in commit", &found.url)?;
        if !bad.is_empty() {
            left.extend(bad);
        } else if !found.private && !shown.contains(held.as_str()) {
            waiting.insert(name, held.clone());
        } else if let Some(done) = send(repo, &name, held, &remote, &mut failed)? {
            // It went on top of what others put there: this work does not have that, so no tidy may take it away.
            if let Some(there) = remote.saved.get(&name) {
                let had = book["had"][name.as_str()].as_str();
                if !ancestor(repo, there, held)? && !had.map_or(Ok(false), |had| ancestor(repo, there, had))? {
                    others.insert(name.clone());
                }
            }
            pushed.insert(name.clone(), done);
            branches.insert(name, open_task(&book, &item).map(Fields::id));
        }
    }
    let saved: Map<String, Value> = branches.iter().map(|(name, task)| (name.clone(), json!(task))).collect();
    repo.change(|book| {
        for key in ["saved", "tips", "had"] {
            if !book[key].is_object() {
                book[key] = json!({});
            }
        }
        // What an earlier save put there stays listed.
        for (name, task) in &saved {
            book["saved"][name.as_str()] = task.clone();
        }
        // The exact commit of each, which must stay on origin. `had`: of those, the ones whose all is this work's, and so
        // all that may be deleted there later.
        for (name, done) in &pushed {
            book["tips"][name.as_str()] = done.as_str().into();
            if !others.contains(name) {
                book["had"][name.as_str()] = done.as_str().into();
            }
        }
        Ok(())
    })?;
    let book = repo.read()?;
    let (list, words, names) = list_tree(repo, &book, &found, &remote, &mut left)?;
    let new: Vec<&String> = words.iter().chain(waiting.values()).filter(|word| !found.private && !shown.contains(word.as_str())).collect();
    repo.change(|book| {
        book["wrapup"]["waiting"] = json!(new);
        Ok(())
    })?;
    if !new.is_empty() {
        let range: Vec<String> = waiting.values().cloned().chain(has.iter().map(|commit| format!("^{commit}"))).collect();
        let run = git_with(repo.caller, &["rev-list", "--objects", "--disk-usage", "--ignore-missing", "--stdin"], &base(repo), &[], Some(range.join("\n").as_bytes()))?;
        let bytes = decode(&run.stdout).trim().parse().unwrap_or(0) * u64::from(!waiting.is_empty()) + names.iter().map(|name| items::weigh(&source(repo, name)).0).sum::<u64>() + fs::metadata(&repo.file).map_or(0, |it| it.len());
        let all = if waiting.is_empty() { String::new() } else { format!("{} branches, tags and stashes with their history and messages, and ", waiting.len()) };
        let what = format!("{all}the task list with the user's words{}{}", if names.is_empty() { "" } else { " and " }, names.join(" "));
        left.push(Unsaved::new(what, "others can see this origin, so it goes up only with the user's yes", bytes));
    } else {
        let there = remote.saved.get(LIST).filter(|there| sha(repo, there).is_ok_and(|found| found.is_some()));
        let done = match there {
            Some(there) if tree(repo, there)? == list => Some(there.clone()),
            _ => {
                let new = commit(repo, &list, there.map(String::as_str).as_slice(), "The list of agent task")?;
                // Noted first: a save that is killed now still knows its own list.
                repo.change(|book| {
                    book["list_made"] = new.as_str().into();
                    Ok(())
                })?;
                push(repo, &new, LIST, &mut failed)?.then_some(new)
            }
        };
        if let Some(done) = done {
            repo.change(|book| {
                book["tips"][LIST] = done.as_str().into();
                Ok(())
            })?;
            pushed.insert(LIST.into(), done);
        }
    }
    // Proven by what origin says it has now.
    let remote = items::remote(repo)?;
    for (name, done) in &pushed {
        if remote.saved.get(name) != Some(done) {
            failed.push(format!("{name}: pushed, but origin does not show it"));
        }
    }
    forget(repo, &pushed, &remote, &mut left)?;
    let lines: Vec<String> = left.iter().map(Unsaved::line).collect();
    // What the folders hold back is not noted: `clean` and `proof` look for themselves.
    let held_back: Vec<String> = held_back.iter().map(Unsaved::line).collect();
    repo.change(|book| {
        book["wrapup"]["unsaved"] = json!(lines);
        book["wrapup"]["saved"] = failed.is_empty().into();
        Ok(())
    })?;
    let mut said = vec![format!("On origin, as a fresh fetch shows: {}{}", repo.main, pushed.keys().map(|name| format!(", {name}")).collect::<String>())];
    let unsaved: Vec<String> = held_back.into_iter().chain(lines).collect();
    for (title, some) in [("Not saved", &unsaved), ("Old tries, not saved (in the list of `wrap-up clean`)", &old), ("FAILED, run save again", &failed)] {
        if !some.is_empty() {
            said.push(format!("{title}:\n  {}", some.join("\n  ")));
        }
    }
    if failed.is_empty() {
        said.push("Next: agent task wrap-up clean".into());
    }
    repo.caller.say(said.join("\n"));
    if !failed.is_empty() {
        return Err(crate::Error::Exit(1));
    }
    Ok(())
}

/// A branch that was saved, that origin does not have so any more and that nothing here holds: the user hears of it once,
/// in the list, and it is not waited for again.
fn forget(repo: &Repo, pushed: &BTreeMap<String, String>, remote: &Remote, left: &mut Vec<Unsaved>) -> Result<()> {
    let book = repo.read()?;
    let mut lost = Vec::new();
    for (name, saved) in book["tips"].as_object().into_iter().flatten().filter(|(name, _)| !pushed.contains_key(*name) && *name != LIST) {
        if still_has(repo, remote, name, saved.as_str().unwrap_or_default())? {
            continue;
        }
        let done = book.list("tasks").iter().any(|task| Some(task.id()) == book["saved"][name.as_str()].as_i64() && matches!(task.str("state"), "accepted" | "dropped"));
        if !done {
            let sum = saved.as_str().unwrap_or_default().chars().take(12).collect::<String>();
            left.push(Unsaved::new(name.clone(), format!("origin no longer has it as it was saved, and nothing here is on it. Its commit, if still here, goes up again with: wrap-up save {sum}"), 0));
        }
        lost.push(name.clone());
    }
    repo.change(|book| {
        for name in &lost {
            for key in ["saved", "tips", "had"] {
                if let Some(all) = book[key].as_object_mut() {
                    all.shift_remove(name);
                }
            }
        }
        Ok(())
    })
}

/// Whether origin's branch of this name still has that commit.
pub fn still_has(repo: &Repo, remote: &Remote, name: &str, saved: &str) -> Result<bool> {
    let there = remote.saved.get(name).filter(|there| sha(repo, there).is_ok_and(|found| found.is_some()));
    Ok(match there {
        Some(there) => sha(repo, saved)?.is_some() && ancestor(repo, saved, there)?,
        None => false,
    })
}

/// Whether the settings are in git, so a clone has them.
pub fn settings_saved(repo: &Repo) -> Result<bool> {
    Ok(git_with(repo.caller, &["cat-file", "-e", &format!("{}:{CONFIG}", repo.main)], &base(repo), &[], None)?.status.success())
}
