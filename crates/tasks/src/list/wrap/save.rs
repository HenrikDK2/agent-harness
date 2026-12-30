//! Main goes up, then what each place holds beyond it, one branch each, then what a clone would lack. Nothing is
//! ever forced: a branch that is there gets a commit on top.

use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::items::{self, clean_tree, commit, items, state, Item, Kind, Remote, Unsaved};
use super::{ancestor, base, origin, ours, path_text, sha, talk, tree, Origin, LIST};
use crate::repo::{decode, failures, git, git_with, os, short, text, Fields, Repo, CONFIG};
use crate::{stop, Args, Result};

fn slug(words: &str) -> String {
    let plain: String = words.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let parts: Vec<&str> = plain.split('-').filter(|part| !part.is_empty()).collect();
    parts.join("-").chars().take(30).collect::<String>().trim_end_matches('-').to_string()
}

/// The branch that an item's work goes to.
fn branch_of(book: &Value, item: &Item) -> String {
    match item.task.filter(|_| !item.old).and_then(|id| book.list("tasks").iter().find(|task| task.id() == id)) {
        Some(task) => format!("unfinished/{}-{}", task.id(), slug(task.strs("words").first().copied().unwrap_or(""))),
        None if item.kind == Kind::Main => "unfinished/x-main-checkout".into(),
        None if item.kind == Kind::Stash => format!("unfinished/x-stash-{}", &item.head[..10]),
        None => {
            let name = item.dir.as_ref().and_then(|dir| dir.file_name()).map_or_else(|| item.name.clone(), |name| text(Path::new(name)));
            let name = if item.full.is_empty() { name } else { item.full.trim_start_matches("refs/").trim_start_matches("heads/").to_string() };
            format!("unfinished/x-{}", slug(&name))
        }
    }
}

/// What the next one needs to know of a task. Others may see it: then the user's words stay out of it.
fn message(book: &Value, item: &Item, name: &str, seen: bool) -> String {
    if seen {
        return item.task.map_or_else(|| "Unfinished work".into(), |id| format!("Unfinished task {id}"));
    }
    let Some(task) = item.task.and_then(|id| book.list("tasks").iter().find(|task| task.id() == id)) else {
        return format!("Unfinished work: {name}");
    };
    let mut said = format!("Unfinished task {}: {}", task.id(), short(&task.strs("words").join(" / "), 500));
    if task.is("brief") {
        said.push_str(&format!("\n\nWhat is missing and how to go on:\n{}", task.str("brief")));
    }
    if let Some(why) = failures(task).last() {
        said.push_str(&format!("\n\nThe last try: {}", short(why, 1000)));
    }
    said
}

fn push(repo: &Repo, what: &str, to: &str, failed: &mut Vec<String>) -> Result<bool> {
    let refspec = format!("{what}:refs/heads/{to}");
    let mut args = vec!["push", "-q", "origin", refspec.as_str()];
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

/// Main goes up as it is, when origin has nothing that it lacks.
fn push_main(repo: &Repo, remote: &Remote, failed: &mut Vec<String>) -> Result<()> {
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
    // All that goes up with it, also what a later commit removed.
    let range = if since.is_empty() { here.clone() } else { format!("{since}..{here}") };
    let listed = git(repo.caller, &["rev-list", "--objects", &range], &base(repo))?;
    let named: Vec<(&str, &str)> = listed.lines().filter_map(|line| line.split_once(' ')).filter(|(_, path)| !path.is_empty()).collect();
    let mut bad = Vec::new();
    for (name, path, bytes, secret) in items::objects(repo, &named)? {
        if bytes > super::BIG || secret || items::secret_name(path) {
            bad.push(Unsaved { name: path.to_string(), why: format!("in a commit of {} that origin lacks: {}", repo.main, if bytes > super::BIG { "over 100 MB" } else { "looks like a secret" }), bytes });
        }
    }
    if !bad.is_empty() {
        let lines: Vec<String> = bad.iter().map(Unsaved::line).collect();
        return stop(format!("Not done, {} cannot be pushed:\n  {}\nTell the user. The commits that hold these must not go up; only they can decide what happens to them.", repo.main, lines.join("\n  ")));
    }
    push(repo, &here, &repo.main, failed)?;
    Ok(())
}

/// One branch: a commit with this tree on top of what is there, or on main where nothing is.
fn put(repo: &Repo, name: &str, wanted: &str, since: Option<&str>, message: &str, remote: &Remote, failed: &mut Vec<String>) -> Result<Option<String>> {
    let new = match remote.saved.get(name) {
        Some(there) if sha(repo, there)?.is_some() => {
            if tree(repo, there)? == wanted {
                return Ok(Some(there.clone())); // Nothing changed: nothing to push.
            }
            let mut parents = vec![there.as_str()];
            if let Some(since) = since {
                if !ancestor(repo, since, there)? {
                    parents.push(since);
                }
            }
            commit(repo, wanted, &parents, message)?
        }
        _ => commit(repo, wanted, since.as_slice(), message)?,
    };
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

fn files_of(path: &Path, found: &mut Vec<PathBuf>) {
    match fs::symlink_metadata(path) {
        Ok(it) if it.is_dir() => fs::read_dir(path).into_iter().flatten().flatten().for_each(|entry| files_of(&entry.path(), found)),
        Ok(it) if it.is_file() => found.push(path.to_path_buf()),
        _ => {}
    }
}

/// The names that a user's checkout would give what is under `.git/agent`, under the root or outside.
fn in_list(repo: &Repo, file: &Path) -> String {
    let root = repo.checkout().unwrap_or_else(|| repo.here.clone());
    match (file.strip_prefix(&repo.home), file.strip_prefix(&root)) {
        (Ok(rest), _) => format!("home/{}", text(rest)),
        (_, Ok(rest)) => format!("files/{}", text(rest)),
        _ => format!("outside/{}", text(file).trim_start_matches('/')),
    }
}

/// The list as a clone gets it: what is of this computer only stays here.
pub fn listed(book: &Value) -> Value {
    let mut book = book.clone();
    if let Some(book) = book.as_object_mut() {
        for key in ["wrapup", "manager", "sessions", "events", "paused", "stopped"] {
            book.shift_remove(key);
        }
    }
    book
}

/// The branch without history: the list, what it names, the given files, and where the rest comes from. None: it
/// waits for the user's yes, as others can see origin and it holds their words.
fn list_tree(repo: &Repo, book: &Value, found: &Origin, left: &mut Vec<Unsaved>) -> Result<Option<String>> {
    let mut kept = BTreeSet::new();
    named_in(repo, &listed(book), &mut kept);
    for name in ["main-problems", "settings.toml"] {
        if repo.home.join(name).is_file() {
            kept.insert(repo.home.join(name));
        }
    }
    for extra in book["wrapup"].strs("extra") {
        let mut all = Vec::new();
        files_of(Path::new(&os(extra)), &mut all);
        kept.extend(all);
    }
    let mut files = Vec::new();
    for file in kept {
        let bytes = fs::metadata(&file)?.len();
        let data = if bytes <= 2_000_000 { fs::read(&file)? } else { Vec::new() };
        let name = in_list(repo, &file);
        let why = if bytes > super::BIG {
            "over 100 MB, which the hosts refuse"
        } else if items::secret_name(&name) || items::secret_text(&data) {
            "looks like a secret, which is never pushed"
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
    let mut all = listed(book);
    all["home"] = path_text(&repo.home).into();
    let tags = git(repo.caller, &["for-each-ref", "--format=%(refname:short) %(objectname)", "refs/tags"], &base(repo))?;
    all["tags"] = tags.lines().collect::<Vec<_>>().into();
    let mut readme = String::from("What a clone lacks: the list of `agent task` (tasks.json), what it names (home/, under .git/agent), files of the project that git does not hold (files/) and from outside it (outside/).\n`agent task` in a clone takes this over by itself. Unfinished work is on the branches `unfinished/ID-name`.\n");
    for from in book["wrapup"].strs("from") {
        readme.push_str(&format!("\nWhere the rest is fetched from: {from}"));
    }
    let made = repo.home.join(format!("wrap-list-{}", std::process::id()));
    fs::create_dir_all(&made)?;
    fs::write(made.join("tasks.json"), serde_json::to_vec_pretty(&all)?)?;
    fs::write(made.join("README.md"), readme)?;
    files.extend(["tasks.json", "README.md"].map(|name| (name.to_string(), made.join(name))));
    let built = items::tree_of(repo, &files);
    let _ = fs::remove_dir_all(&made);
    built.map(Some)
}

/// Paths given to `save`, kept for every later one.
fn note_given(repo: &Repo, args: &Args, paths: &[String]) -> Result<()> {
    let (refs, paths): (Vec<&String>, Vec<&String>) = paths.iter().partition(|path| path.starts_with("refs/"));
    for name in &refs {
        if sha(repo, name)?.is_none() {
            return stop(format!("There is no {name}."));
        }
    }
    let refs: Vec<String> = refs.into_iter().cloned().collect();
    let given: Vec<String> = paths.iter().map(|path| repo.caller.path(path)).map(|path| path.canonicalize().map(|path| path_text(&path)).or_else(|_| stop(format!("There is no {}.", path.display())))).collect::<Result<_>>()?;
    repo.change(|book| {
        for (key, new) in [("extra", given), ("refs", refs), ("from", args.begin.iter().cloned().collect())] {
            for each in new {
                if !book["wrapup"].strs(key).contains(&each.as_str()) {
                    if !book["wrapup"].is(key) {
                        book["wrapup"][key] = json!([]);
                    }
                    book["wrapup"].list_mut(key).push(each.into());
                }
            }
        }
        Ok(())
    })
}

pub fn save(repo: &Repo, args: &Args, paths: &[String]) -> Result<()> {
    super::asked(repo)?;
    super::still(repo, &repo.read()?)?;
    ours(repo)?;
    let found = origin(repo)?;
    note_given(repo, args, paths)?;
    let mut remote = items::remote(repo)?;
    let mut failed = Vec::new();
    push_main(repo, &remote, &mut failed)?;
    remote = items::remote(repo)?;
    let book = repo.read()?;
    let (mut left, mut old) = (Vec::new(), Vec::new());
    let mut pushed: BTreeMap<String, String> = BTreeMap::new();
    let mut branches: BTreeMap<String, Option<i64>> = BTreeMap::new();
    let mut all = items(repo, &book)?;
    // A task's copy holds more than its branch: it goes first, so the branch is found inside it.
    all.sort_by_key(|item| (item.task.is_none(), item.kind == Kind::Branch));
    for item in all.iter().filter(|item| item.kind != Kind::Refs) {
        let held = state(repo, item)?;
        if sha(repo, &held)?.is_none() {
            continue;
        }
        // On main, or on a branch that someone else pushed.
        if items::on_origin(repo, &held, &Remote { main: remote.main.clone(), saved: BTreeMap::new(), others: remote.others.clone() })? {
            continue;
        }
        if item.old {
            old.push(item.name.clone());
            continue;
        }
        if items::within_any(repo, &held, &pushed.values().map(String::as_str).collect::<Vec<_>>())? {
            continue;
        }
        let since = match &remote.main {
            Some(main) => {
                let found = git_with(repo.caller, &["merge-base", main, &held], &base(repo), &[], None)?;
                found.status.success().then(|| decode(&found.stdout).trim().to_string())
            }
            None => None,
        };
        let mut name = branch_of(&book, item);
        if pushed.contains_key(&name) {
            name = format!("{name}-{}", &held[..8]);
        }
        let wanted = clean_tree(repo, since.as_deref(), &held, item.dir.as_deref(), &item.name, &mut left)?;
        if since.as_deref().is_some_and(|since| tree(repo, since).is_ok_and(|tree| tree == wanted)) {
            continue; // Nothing of it may go up.
        }
        if let Some(done) = put(repo, &name, &wanted, since.as_deref(), &message(&book, item, &item.name, !found.private && !book["wrapup"].is("shown")), &remote, &mut failed)? {
            pushed.insert(name.clone(), done);
            branches.insert(name, item.task);
        }
    }
    let saved: Map<String, Value> = branches.iter().map(|(name, task)| (name.clone(), json!(task))).collect();
    repo.change(|book| {
        // What an earlier save put there stays listed.
        for (name, task) in &saved {
            if !book["saved"].is_object() {
                book["saved"] = json!({});
            }
            book["saved"][name.as_str()] = task.clone();
        }
        Ok(())
    })?;
    let book = repo.read()?;
    let list = list_tree(repo, &book, &found, &mut left)?;
    if let Some(list) = list {
        if let Some(done) = put(repo, LIST, &list, None, "The list of agent task", &remote, &mut failed)? {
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

/// Whether the settings are in git, so a clone has them.
pub fn settings_saved(repo: &Repo) -> Result<bool> {
    Ok(git_with(repo.caller, &["cat-file", "-e", &format!("{}:{CONFIG}", repo.main)], &base(repo), &[], None)?.status.success())
}
