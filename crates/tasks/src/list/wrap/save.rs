//! Main goes up, then what each place holds beyond it, one branch each, then what a clone would lack. Nothing is
//! ever forced: a branch that is there gets a commit on top.

use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::files::{self, blobs, in_list, secret_name, secret_text, source, under};
use super::items::{self, clean_tree, commit, everything, holds_tree, inventory, proven, Item, Kind, Remote, Unsaved};
use super::{ancestor, base, folder, origin, ours, path_text, sha, talk, tree, Origin, BIG, LIST};
use crate::repo::{decode, failures, git, git_with, os, short, text, Fields, Repo, CONFIG};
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

/// The branch that an item's work goes to. Unless origin is private, no words of the user are in it.
fn branch_of(repo: &Repo, book: &Value, item: &Item, private: bool) -> Result<String> {
    Ok(match item.task.filter(|_| !item.old).and_then(|id| book.list("tasks").iter().find(|task| task.id() == id)) {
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

/// What the next one needs to know of a task. Where others may read it, the user's words stay out of it.
fn message(book: &Value, item: &Item, private: bool) -> String {
    let plain = item.task.map_or_else(|| "Unfinished work".into(), |id| format!("Unfinished task {id}"));
    if !private {
        return plain;
    }
    let Some(task) = item.task.and_then(|id| book.list("tasks").iter().find(|task| task.id() == id)) else {
        return format!("Unfinished work: {}", item.name);
    };
    let mut said = format!("Unfinished task {}: {}", task.id(), short(&task.strs("words").join(" / "), 500));
    if task.is("brief") {
        said.push_str(&format!("\n\nWhat is missing and how to go on:\n{}", task.str("brief")));
    }
    if let Some(why) = failures(task).last() {
        said.push_str(&format!("\n\nThe last try: {}", short(why, 1000)));
    }
    if secret_text(said.as_bytes()) {
        return plain;
    }
    said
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

/// What a push of these commits would take up that may not: every name in every one of them, also what a later one
/// removed, and what their messages say.
fn unpushable(repo: &Repo, range: &[&str], of: &str, why: &str, url: &str) -> Result<Vec<Unsaved>> {
    let cwd = base(repo);
    let log = |how: &[&str]| git(repo.caller, &[&["log", "--ignore-missing"][..], how, range].concat(), &cwd);
    let listed = log(&["-z", "--raw", "--no-abbrev", "--no-renames", "--root", "--diff-merges=separate", "--format="])?;
    let mut parts = listed.split('\0');
    let mut named: BTreeSet<(&str, &str)> = BTreeSet::new();
    // Each: ":OLD NEW OLDSHA NEWSHA X", then the path.
    while let Some(part) = parts.next() {
        let Some(change) = part.trim_start().strip_prefix(':') else { continue };
        let words: Vec<&str> = change.split(' ').collect();
        if let (Some(path), [_, mode, _, sum, ..]) = (parts.next(), &words[..]) {
            if *mode != "000000" && *mode != "160000" {
                named.insert((path, sum));
            }
        }
    }
    let found = blobs(repo, &named.iter().map(|(_, sum)| *sum).collect::<Vec<_>>())?;
    let origin = folder(repo, url);
    let mut bad = Vec::new();
    for (path, sum) in named {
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
        bad.push(Unsaved { name: format!("{of}{path}"), why: format!("{why}: {what}"), bytes: blob.bytes });
    }
    if secret_text(log(&["--format=%B"])?.as_bytes()) {
        bad.push(Unsaved { name: format!("{of}a commit message"), why: format!("{why}: looks like a secret"), bytes: 0 });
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
    let range = if since.is_empty() { here.clone() } else { format!("{since}..{here}") };
    let bad = unpushable(repo, &[&range], "", &format!("in a commit of {} that origin lacks", repo.main), url)?;
    if !bad.is_empty() {
        let lines: Vec<String> = bad.iter().map(Unsaved::line).collect();
        return stop(format!("Not done, {} cannot be pushed:\n  {}\nTell the user. The commits that hold these must not go up; only they can decide what happens to them.", repo.main, lines.join("\n  ")));
    }
    push(repo, &here, &repo.main, failed)?;
    Ok(())
}

/// A branch, ref or commit that the user named goes up as it is, with all its history, as `unfinished/kept-NAME`. That
/// branch and what it holds now, or nothing where origin has the history already or it may not go.
fn push_history(repo: &Repo, full: &str, remote: &Remote, to: &Origin, left: &mut Vec<Unsaved>, failed: &mut Vec<String>) -> Result<Option<(String, String)>> {
    let Some(head) = sha(repo, full)? else {
        left.push(Unsaved { name: full.to_string(), why: "holds no commit, so it cannot be pushed".into(), bytes: 0 });
        return Ok(None);
    };
    let short_name = full.trim_start_matches("refs/").trim_start_matches("heads/");
    let name = match () {
        _ if !to.private => coded(repo, full)?,
        _ if full.len() == 40 && !full.contains('/') => full[..8].to_string(),
        _ => slug(short_name, 100),
    };
    let name = format!("unfinished/kept-{name}");
    let there = remote.saved.get(&name).filter(|there| sha(repo, there).is_ok_and(|found| found.is_some()));
    if let Some(there) = there {
        if ancestor(repo, &head, there)? {
            return Ok(Some((name, there.clone())));
        }
    } else if items::history(repo, &head, remote)? == 0 {
        return Ok(None);
    }
    let bad = unpushable(repo, &[&[head.as_str(), "--not"][..], &everything(remote)].concat(), &format!("{full}: "), "in its history", &to.url)?;
    if !bad.is_empty() {
        left.extend(bad);
        return Ok(None);
    }
    let new = match there {
        Some(there) if !ancestor(repo, there, &head)? => {
            let of = if to.private { format!("History of {full}") } else { "History".into() };
            commit(repo, &tree(repo, &head)?, &[there, &head], &of)?
        }
        _ => head,
    };
    Ok(push(repo, &new, &name, failed)?.then_some((name, new)))
}

/// One branch: a commit with this tree on top of what is there, or on main where nothing is. `staged`: a commit with
/// what was staged and is in no file.
fn put(repo: &Repo, name: &str, wanted: &str, since: Option<&str>, staged: Option<&str>, message: &str, remote: &Remote, failed: &mut Vec<String>) -> Result<Option<String>> {
    let there = remote.saved.get(name).filter(|there| sha(repo, there).is_ok_and(|found| found.is_some())).map(String::as_str);
    let mut parents = Vec::new();
    parents.extend(there);
    match (there, since) {
        (Some(there), Some(since)) if ancestor(repo, since, there)? => {}
        _ => parents.extend(since),
    }
    if let Some(there) = there {
        let held = match staged {
            Some(staged) => holds_tree(repo, &[there], &tree(repo, staged)?)?,
            None => true,
        };
        if held && tree(repo, there)? == wanted {
            return Ok(Some(there.to_string())); // Nothing changed: nothing to push.
        }
    }
    parents.extend(staged);
    let new = commit(repo, wanted, &parents, message)?;
    Ok(push(repo, &new, name, failed)?.then_some(new))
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
        for key in ["wrapup", "manager", "sessions", "events", "paused", "stopped", "keeps_list"] {
            book.shift_remove(key);
        }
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

/// The branch without history: the list, what it names, the given files, the annotated tags, and where the rest comes
/// from. None: it waits for the user's yes, as others can see origin and it holds their words.
fn list_tree(repo: &Repo, book: &Value, found: &Origin, remote: &Remote, left: &mut Vec<Unsaved>) -> Result<Option<String>> {
    let (mut named, rest) = named_files(repo, book);
    for name in ["main-problems", "settings.toml"] {
        if repo.home.join(name).is_file() {
            named.insert(repo.home.join(name));
        }
    }
    let rest: Vec<&PathBuf> = rest.difference(&named).collect();
    if !rest.is_empty() {
        let name = format!("{} other pictures and files that the task list names", rest.len());
        left.push(Unsaved { name, why: "a new try makes them again, or their task is over; `wrap-up save PATH` adds one".into(), bytes: rest.iter().map(|file| items::weight(file)).sum() });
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
        left.push(Unsaved { name: path_text(&dir), why: "a repository of its own inside a given folder, not saved".into(), bytes: items::weight(&dir) });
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
        left.push(Unsaved { name: path_text(&file), why: why.into(), bytes });
    }
    if !found.private && !book["wrapup"].is("shown") {
        let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
        let what = format!("the task list with the user's words{}{}", if names.is_empty() { "" } else { " and " }, names.join(" "));
        let bytes = files.iter().map(|(_, file)| items::weight(file)).sum::<u64>() + fs::metadata(&repo.file).map_or(0, |it| it.len());
        left.push(Unsaved { name: what, why: "others can see this origin, so it goes up only with the user's yes".into(), bytes });
        return Ok(None);
    }
    repo.change(|book| {
        book["empty"] = json!(empty);
        Ok(())
    })?;
    let mut all = listed(book);
    all["empty"] = json!(empty);
    all["home"] = path_text(&repo.home).into();
    let made = repo.home.join(format!("wrap-list-{}", std::process::id()));
    fs::create_dir_all(&made)?;
    let tags = git(repo.caller, &["for-each-ref", "--format=%(refname:short) %(objectname) %(objecttype)", "refs/tags"], &base(repo))?;
    let mut lines = Vec::new();
    for tag in tags.lines() {
        let Some((line, kind)) = tag.rsplit_once(' ') else { continue };
        lines.push(line);
        // An annotated tag is an object of its own, with words and a date.
        if let ("tag", Some((_, at))) = (kind, line.split_once(' ')) {
            let raw = git_with(repo.caller, &["cat-file", "tag", at], &base(repo), &[], None)?.stdout;
            fs::write(made.join(at), raw)?;
            files.push((format!("tags/{at}"), made.join(at)));
        }
    }
    all["tags"] = lines.into();
    let mut readme = String::from("What a clone lacks: the list of `agent task` (tasks.json), what it names (home/, under .git/agent), files of the project that git does not hold (files/) and from outside it (outside/), and annotated tags (tags/).\n`agent task` in a clone takes this over by itself. Unfinished work is on the branches `unfinished/ID-name`; a branch saved with its history is `unfinished/kept-name`.\n");
    for from in book["wrapup"].strs("from") {
        readme.push_str(&format!("\nWhere the rest is fetched from: {from}"));
    }
    fs::write(made.join("tasks.json"), serde_json::to_vec_pretty(&all)?)?;
    fs::write(made.join("README.md"), readme)?;
    files.extend(["tasks.json", "README.md"].map(|name| (name.to_string(), made.join(name))));
    let built = files::tree_of(repo, &files, &earlier);
    let _ = fs::remove_dir_all(&made);
    built.map(Some)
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
        match repo.caller.path(word).canonicalize() {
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
    let book = repo.read()?;
    let mut inv = inventory(repo, &book, &found.url)?;
    if !inv.refused.is_empty() {
        return stop(format!("Not done, nothing was pushed. First settle:\n  {}", inv.refused.join("\n  ")));
    }
    let mut failed = Vec::new();
    push_main(repo, &inv.remote, &found.url, &mut failed)?;
    let mut remote = items::remote(repo)?;
    let (mut left, mut old) = (Vec::new(), Vec::new());
    let mut pushed: BTreeMap<String, String> = BTreeMap::new();
    let mut branches: BTreeMap<String, Option<i64>> = BTreeMap::new();
    // What the user named with its history goes first: what an item holds may be found in it. So do the commits under
    // annotated tags: a tag is restored only where its commit is.
    let mut whole: Vec<String> = book["wrapup"].strs("refs").iter().map(|each| each.to_string()).collect();
    let tags = git(repo.caller, &["for-each-ref", "--format=%(refname) %(objecttype)", "refs/tags"], &base(repo))?;
    whole.extend(tags.lines().filter_map(|line| line.strip_suffix(" tag")).map(str::to_string));
    for full in whole {
        if let Some((name, done)) = push_history(repo, &full, &remote, &found, &mut left, &mut failed)? {
            remote.saved.insert(name.clone(), done.clone());
            pushed.insert(name.clone(), done);
            branches.insert(name, None);
        }
    }
    // On main, or on a branch that someone else pushed.
    let theirs = Remote { main: remote.main.clone(), others: remote.others.clone(), ..Remote::default() };
    let mut all = std::mem::take(&mut inv.items);
    // A task's copy holds more than its branch: it goes first, so the branch is found inside it.
    all.sort_by_key(|item| (item.task.is_none(), item.kind == Kind::Branch));
    for item in all.iter().filter(|item| item.kind != Kind::Refs) {
        let held = &item.held;
        if sha(repo, held)?.is_none() || proven(repo, item, &theirs)? {
            continue;
        }
        if item.old {
            old.push(item.name.clone());
            continue;
        }
        if item.staged.is_none() && items::within_any(repo, held, &pushed.values().map(String::as_str).collect::<Vec<_>>())? {
            continue;
        }
        let since = match &remote.main {
            Some(main) => {
                let found = git_with(repo.caller, &["merge-base", main, held], &base(repo), &[], None)?;
                found.status.success().then(|| decode(&found.stdout).trim().to_string())
            }
            None => None,
        };
        let mut name = branch_of(repo, &book, item, found.private)?;
        if pushed.contains_key(&name) {
            name = format!("{name}-{}", &held[..8]);
        }
        let wanted = clean_tree(repo, since.as_deref(), held, &item.name, &mut left)?;
        let staged = match &item.staged {
            Some(index) => {
                let index = commit(repo, index, since.as_deref().as_slice(), "staged")?;
                let index = clean_tree(repo, since.as_deref(), &index, &item.name, &mut left)?;
                Some(commit(repo, &index, since.as_deref().as_slice(), "Staged here, and not what the files hold")?)
            }
            None => None,
        };
        if staged.is_none() && since.as_deref().is_some_and(|since| tree(repo, since).is_ok_and(|tree| tree == wanted)) {
            continue; // Nothing of it may go up.
        }
        if let Some(done) = put(repo, &name, &wanted, since.as_deref(), staged.as_deref(), &message(&book, item, found.private), &remote, &mut failed)? {
            pushed.insert(name.clone(), done);
            branches.insert(name, item.task);
        }
    }
    let saved: Map<String, Value> = branches.iter().map(|(name, task)| (name.clone(), json!(task))).collect();
    repo.change(|book| {
        for key in ["saved", "tips"] {
            if !book[key].is_object() {
                book[key] = json!({});
            }
        }
        // What an earlier save put there stays listed.
        for (name, task) in &saved {
            book["saved"][name.as_str()] = task.clone();
        }
        // The exact commit of each: what must stay on origin, and all that may be deleted there later.
        for (name, done) in &pushed {
            book["tips"][name.as_str()] = done.as_str().into();
        }
        Ok(())
    })?;
    let book = repo.read()?;
    let list = list_tree(repo, &book, &found, &remote, &mut left)?;
    if let Some(list) = list {
        if let Some(done) = put(repo, LIST, &list, None, None, "The list of agent task", &remote, &mut failed)? {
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
    repo.change(|book| {
        book["wrapup"]["unsaved"] = json!(lines);
        book["wrapup"]["saved"] = failed.is_empty().into();
        Ok(())
    })?;
    let mut said = vec![format!("On origin, as a fresh fetch shows: {}{}", repo.main, pushed.keys().map(|name| format!(", {name}")).collect::<String>())];
    for (title, some) in [("Not saved", &lines), ("Old tries, not saved (in the list of `wrap-up clean`)", &old), ("FAILED, run save again", &failed)] {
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
            left.push(Unsaved { name: name.clone(), why: format!("origin no longer has it as it was saved, and nothing here is on it. Its commit, if still here, goes up again with: wrap-up save {sum}"), bytes: 0 });
        }
        lost.push(name.clone());
    }
    repo.change(|book| {
        for name in &lost {
            for key in ["saved", "tips"] {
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
