//! What origin has all of, and the harness made, goes by itself. Everything else that a wrap-up would remove or
//! lose stands in one list, which the user answers once.

use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::files::{source, unlisted};
use super::items::{self, ignored, inventory, proven, reflog_only, state, Inventory, Item, Kind};
use super::{base, ours, path_text, sha, size};
use crate::repo::{decode, git, git_fine, git_with, os, short, text, Fields, Repo};
use crate::{stop, Args, Result};

/// The groups of the question, in its order, and what each says.
const GROUPS: [(&str, &str); 8] = [
    ("users", "Not made by the harness. All they hold is on origin: remove here?"),
    ("history", "NOT on origin: what only git's reflog holds. Lost with the folder. Not needed? Else: wrap-up save COMMIT"),
    ("old-tries", "Old tries and branches of finished tasks, NOT saved: remove, and their content is gone?"),
    ("lost", "NOT on origin and not saved: remove, and it is gone for good?"),
    ("refs", "Snapshots that apps keep in refs, very many, NOT saved, lost with the folder. Not needed? Else: wrap-up save REF"),
    ("ignored", "Files that git ignores, NOT saved, lost with the folder. Can all be made again? Else: wrap-up save PATH"),
    ("unsaved", "NOT saved, lost with the folder. Not needed?"),
    ("upload", "Others can see origin. Upload these pictures and files?"),
];
const UPLOAD: &str = "goes up only with the user's yes";

pub struct Entry {
    pub group: &'static str,
    pub name: String,
    /// What it held when it was listed: a yes is for that only.
    pub held: String,
    pub bytes: u64,
    pub note: String,
    pub item: Option<usize>,
}

/// What an item held when it was proven or listed: it goes only while that is still so.
pub struct Seen {
    held: String,
    ignored: Option<Vec<(String, u64)>>,
}

pub struct Survey {
    pub items: Vec<Item>,
    /// Goes by itself.
    pub sure: Vec<usize>,
    /// Would too, once the user has said what becomes of its ignored files.
    pub waits: Vec<usize>,
    pub ask: Vec<Entry>,
    /// Stays whatever anybody says.
    pub stays: Vec<String>,
    /// The main checkout stays, and origin lacks something that it holds.
    pub unproven: Option<String>,
    seen: BTreeMap<usize, Seen>,
    /// The files of origin's list, as they were for this look.
    list: BTreeMap<String, (String, String)>,
    /// The entries about an item's ignored files.
    needs: BTreeMap<usize, Vec<usize>>,
}

/// Whether the user said yes to exactly this.
pub fn answered(book: &Value, entry: &Entry) -> bool {
    book["wrapup"]["answered"][format!("{} {}", entry.group, entry.name).as_str()].as_str() == Some(&entry.held)
}

/// The ignored files that would be lost with a folder. In the harness's own copies, what builds make again is not named.
/// What the user gave counts as saved file by file: as far as origin's list holds that file as it is now.
fn unseen(repo: &Repo, book: &Value, item: &Item, dir: &Path, list: &BTreeMap<String, (String, String)>) -> Result<Vec<(String, u64)>> {
    let given: Vec<PathBuf> = book.strs("given").iter().map(|name| source(repo, name)).collect();
    let mut found = Vec::new();
    for (name, bytes) in ignored(repo, dir, item.ours)? {
        let path = dir.join(os(&name)).components().collect::<PathBuf>();
        if !given.iter().any(|kept| path.starts_with(kept) || kept.starts_with(&path)) {
            found.push((name, bytes));
            continue;
        }
        let (all, missing) = unlisted(repo, book, &path, list)?;
        if missing.is_empty() {
            continue;
        }
        let bytes = missing.iter().map(|file| items::weight(file)).sum();
        let name = if missing.len() < all { format!("{name} ({} files not saved)", missing.len()) } else { name };
        found.push((name, bytes));
    }
    Ok(found)
}

/// Whether a copy of the harness may hold what an unfinished task made. A finished task's does not, and the builder's
/// only while a task is in it.
fn unfinished_copy(book: &Value, item: &Item, dir: &Path) -> bool {
    let name = dir.file_name().map_or_else(String::new, |name| text(Path::new(name)));
    let over = |task: &Value| matches!(task.str("state"), "accepted" | "dropped");
    let held = book.list("tasks").iter().any(|task| !over(task) && task.text("slot") == name);
    let done = item.task.and_then(|id| book.list("tasks").iter().find(|task| task.id() == id)).is_some_and(over);
    held || !done && name.bytes().all(|c| c.is_ascii_digit())
}

/// `hidden`: others can read origin and the user has not said yes, so what `save` would push waits, unasked.
pub fn survey(repo: &Repo, book: &Value, inv: Inventory, hidden: bool) -> Result<Survey> {
    let cwd = base(repo);
    let (remote, missing, on_main) = (inv.remote, inv.missing, inv.on_main);
    let mut found = Survey { items: inv.items, sure: Vec::new(), waits: Vec::new(), ask: Vec::new(), stays: Vec::new(), unproven: None, seen: BTreeMap::new(), list: remote.list.clone(), needs: BTreeMap::new() };
    // The ignored files of unfinished tasks' copies, by name: ten copies with one such folder are one line.
    let mut copies: BTreeMap<String, Vec<(usize, PathBuf, u64)>> = BTreeMap::new();
    // Branches that a folder which stays has open.
    let mut open = Vec::new();
    for (at, item) in found.items.iter().enumerate() {
        let here = item.dir.as_ref().is_some_and(|dir| repo.here.starts_with(dir) && item.kind == Kind::Tree);
        if item.kind == Kind::Main || here {
            open.push(item.full.clone());
            if here {
                found.stays.push(format!("{}: you stand in it", item.name));
            }
        }
        if item.kind == Kind::Refs {
            found.ask.push(Entry { group: "refs", name: item.name.clone(), held: item.name.clone(), bytes: 0, note: String::new(), item: None });
            continue;
        }
        // A commit that the user named: nothing here to remove.
        if item.kind == Kind::Ref && item.full.is_empty() {
            continue;
        }
        let proven = proven(repo, item, &missing, &on_main)?;
        if item.kind == Kind::Main && !proven {
            found.unproven = Some(format!("{} holds what origin lacks: agent task wrap-up save", item.name));
        }
        // A tag on what origin has costs nothing to lose and nothing to keep: the list holds it.
        if item.full.starts_with("refs/tags/") && proven {
            continue;
        }
        let listed = match &item.dir {
            Some(dir) if item.kind == Kind::Main || !item.ours => Some(unseen(repo, book, item, dir, &remote.list)?),
            Some(dir) if unfinished_copy(book, item, dir) => {
                let all = unseen(repo, book, item, dir, &remote.list)?;
                for (name, bytes) in &all {
                    copies.entry(name.clone()).or_default().push((at, dir.clone(), *bytes));
                }
                Some(all)
            }
            _ => None,
        };
        // Never removed, or not while its folder stays: only what would be lost is said.
        if item.kind == Kind::Main || here || open.contains(&item.full) && item.kind == Kind::Branch {
            if item.kind == Kind::Main {
                for (name, bytes) in listed.into_iter().flatten() {
                    found.ask.push(Entry { group: "ignored", name, held: bytes.to_string(), bytes, note: String::new(), item: None });
                }
            }
            continue;
        }
        if hidden && !proven && !item.old && !item.stray() && missing.contains(&item.held) {
            continue;
        }
        found.seen.insert(at, Seen { held: item.held.clone(), ignored: listed.clone() });
        if item.ours && proven {
            found.sure.push(at);
            continue;
        }
        let group = match (proven, item.old) {
            (true, _) => "users",
            (false, true) => "old-tries",
            (false, false) => "lost",
        };
        let mut notes: Vec<String> = Vec::new();
        let against = remote.main.as_deref().filter(|main| !proven && !item.held.is_empty() && sha(repo, main).is_ok_and(|found| found.is_some()));
        if let Some(main) = against {
            let (mut from, mut first) = (main.to_string(), String::new());
            if item.stray() {
                // What it holds beyond the last of its commits that main has.
                for line in git(repo.caller, &["log", "--first-parent", "--format=%H %s", &format!("{main}..{}", item.held)], &cwd)?.lines() {
                    let (commit, subject) = line.split_once(' ').unwrap_or((line, ""));
                    if on_main.has(repo, commit)? {
                        from = commit.to_string();
                        break;
                    }
                    first = subject.to_string();
                }
            }
            let files = git(repo.caller, &["diff", "--name-only", &format!("{from}...{}", item.held)], &cwd).unwrap_or_default();
            let files = format!("{} files", files.lines().count());
            notes.push(if item.stray() { format!("'{}', {files}, keep it: wrap-up save {}", short(&first, 80), &item.head[..10]) } else { files });
        }
        if !item.ours && matches!(item.kind, Kind::Branch | Kind::Tree) && on_main.has(repo, &item.held)? {
            notes.push("main has all of it".into());
        }
        let unsaved = listed.filter(|all| !item.ours && !all.is_empty());
        if let Some(all) = unsaved {
            let bytes: u64 = all.iter().map(|(_, bytes)| bytes).sum();
            notes.push(format!("ignored files in it, not saved: {} ({})", all.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(" "), size(bytes)));
        }
        let name = if item.kind == Kind::Stash { format!("stash {}", &item.head[..10]) } else { item.name.clone() };
        // A yes is for what is in it and for the commits it has now.
        let left: u64 = item.left.iter().map(|each| each.bytes).sum();
        found.ask.push(Entry { group, name, held: format!("{} {} {left}", item.held, item.head), bytes: 0, note: notes.join("; "), item: Some(at) });
    }
    let known: Vec<&str> = book["wrapup"]["answered"].as_object().into_iter().flatten().filter_map(|(_, held)| held.as_str()).flat_map(str::split_whitespace).chain(book["wrapup"].strs("gone")).filter(|word| word.len() == 40).collect();
    let logged = reflog_only(repo, &remote, &on_main, &known)?;
    if !logged.is_empty() {
        let some: Vec<&str> = logged.iter().take(3).map(|(_, said)| said.as_str()).collect();
        let note = format!("{}, the newest: {}; one is kept by: wrap-up save COMMIT", logged.len(), some.join(", "));
        let commits: BTreeSet<&str> = logged.iter().map(|(commit, _)| commit.as_str()).collect();
        // What takes a part of that log with it goes only once this line is answered.
        let going: Vec<usize> = found.sure.iter().copied().chain(found.ask.iter().filter_map(|entry| entry.item)).collect();
        for at in going {
            let item = &found.items[at];
            let (from, dir) = match &item.dir {
                Some(dir) => ("HEAD", dir.clone()),
                None if !item.full.is_empty() => (item.full.as_str(), cwd.clone()),
                None => continue,
            };
            let was = git_fine(repo.caller, &["log", "-g", "--format=%H", from], &dir)?;
            if decode(&was.stdout).lines().any(|commit| commits.contains(commit)) {
                found.needs.entry(at).or_default().push(found.ask.len());
            }
        }
        // All of them: a yes is for these, and they are not asked about again.
        let held = commits.into_iter().collect::<Vec<_>>().join(" ");
        found.ask.push(Entry { group: "history", name: "commits that only the reflog knows".into(), held, bytes: 0, note, item: None });
    }
    for (name, all) in copies {
        let bytes: u64 = all.iter().map(|(_, _, bytes)| bytes).sum();
        let places = all.iter().map(|(_, dir, _)| path_text(dir.strip_prefix(&repo.slots).unwrap_or(dir))).collect::<Vec<_>>().join(", ");
        for (at, _, _) in &all {
            found.needs.entry(*at).or_default().push(found.ask.len());
        }
        let copies = if all.len() == 1 { "copy" } else { "copies" };
        let note = format!("{} in {} {copies} under {}: {places}", size(bytes), all.len(), path_text(&repo.slots));
        found.ask.push(Entry { group: "ignored", name: format!("{name} in the harness's copies"), held: format!("{bytes} {places}"), bytes, note, item: None });
    }
    for line in book["wrapup"].strs("unsaved") {
        let group = if line.contains(UPLOAD) { "upload" } else { "unsaved" };
        found.ask.push(Entry { group, name: line.to_string(), held: line.to_string(), bytes: 0, note: String::new(), item: None });
    }
    let answered_all = |at: &usize| found.needs.get(at).is_none_or(|all| all.iter().all(|&entry| answered(book, &found.ask[entry])));
    (found.sure, found.waits) = std::mem::take(&mut found.sure).into_iter().partition(answered_all);
    Ok(found)
}

/// Looks at a folder again, directly before it goes: minutes may have passed.
fn changed(repo: &Repo, book: &Value, item: &Item, seen: &Seen, list: &BTreeMap<String, (String, String)>) -> Result<bool> {
    let Some(dir) = &item.dir else { return Ok(false) };
    if !dir.is_dir() {
        return Ok(false);
    }
    let head = git_fine(repo.caller, &["rev-parse", "-q", "--verify", "HEAD"], dir)?;
    if crate::repo::decode(&head.stdout).trim() != item.head {
        return Ok(true);
    }
    if state(repo, item)?.0 != seen.held {
        return Ok(true);
    }
    Ok(match &seen.ignored {
        Some(listed) => unseen(repo, book, item, dir, list)? != *listed,
        None => false,
    })
}

/// Removes one by its name, and a ref only while it is where it was. What stays is said.
fn remove(repo: &Repo, book: &Value, item: &Item, found: &Survey, at: usize) -> Result<Option<String>> {
    let cwd = base(repo);
    let stash;
    let args: Vec<&str> = match item.kind {
        Kind::Main | Kind::Refs => return Ok(None),
        Kind::Tree => {
            if found.seen.get(&at).is_some_and(|seen| changed(repo, book, item, seen, &found.list).unwrap_or(true)) {
                return Ok(Some(format!("{}: something in it changed since the look. Run save and clean again", item.name)));
            }
            vec!["worktree", "remove", "--force", &item.name]
        }
        Kind::Branch => {
            // `update-ref` deletes also what a folder has open.
            let trees = git(repo.caller, &["worktree", "list", "--porcelain"], &cwd)?;
            if trees.lines().any(|line| line.strip_prefix("branch ") == Some(&item.full)) {
                return Ok(Some(format!("{}: a folder that stays has it open", item.name)));
            }
            vec!["update-ref", "-d", &item.full, &item.head]
        }
        Kind::Ref => vec!["update-ref", "-d", &item.full, &item.head],
        Kind::Stash => {
            // Their numbers move as others go.
            let listed = git(repo.caller, &["stash", "list", "--format=%H"], &cwd)?;
            let Some(at) = listed.lines().position(|head| head == item.head) else { return Ok(None) };
            stash = format!("stash@{{{at}}}");
            vec!["stash", "drop", "-q", &stash]
        }
    };
    let run = git_with(repo.caller, &args, &cwd, &[], None)?;
    Ok((!run.status.success()).then(|| format!("{}: {}", item.name, crate::repo::short(&crate::repo::decode(&run.stderr), 200))))
}

/// The copies' folder, once no copy of git's is left in it: builds and what workers tried out.
fn caches(repo: &Repo) -> Result<Option<String>> {
    let trees = git(repo.caller, &["worktree", "list", "--porcelain"], &base(repo))?;
    let used = trees.lines().filter_map(|line| line.strip_prefix("worktree ")).any(|dir| Path::new(&os(dir)).starts_with(&repo.slots));
    // A copy that git could not save was set aside under such a name: those are its only files.
    let broken = fs::read_dir(&repo.slots).into_iter().flatten().flatten().any(|entry| entry.file_name().to_string_lossy().contains("-broken-"));
    if used || broken || !repo.slots.is_dir() || repo.here.starts_with(&repo.slots) {
        return Ok(None);
    }
    let bytes = items::weight(&repo.slots);
    fs::remove_dir_all(&repo.slots)?;
    Ok(Some(format!("{} ({})", path_text(&repo.slots), size(bytes))))
}

/// The entries of the list that the user said yes to: all, whole groups, or names.
fn said_yes(found: &Survey, args: &Args, names: &[String]) -> Result<Vec<usize>> {
    let group = |word: &str| GROUPS.iter().any(|(group, _)| *group == word);
    let named = |entry: &Entry, name: &str| entry.name == name || entry.item.is_some_and(|at| found.items[at].full == name);
    for word in &args.group {
        if !group(word) {
            return stop(format!("There is no group {word}. Nothing was removed."));
        }
    }
    for name in names {
        if group(name) {
            return stop(format!("{name} is a group: --group {name}. A branch of that name: refs/heads/{name}. Nothing was removed."));
        }
        match found.ask.iter().filter(|entry| named(entry, name)).count() {
            0 => return stop(format!("Not in the list: {name}. Nothing was removed.")),
            1 => {}
            _ => return stop(format!("{name} fits several lines: name it in full. Nothing was removed.")),
        }
    }
    let all = names.is_empty() && args.group.is_empty();
    Ok((0..found.ask.len()).filter(|&at| all || args.group.iter().any(|group| found.ask[at].group == group) || names.iter().any(|name| named(&found.ask[at], name))).collect())
}

pub fn clean(repo: &Repo, args: &Args, names: &[String]) -> Result<()> {
    let book = super::asked(repo)?;
    let origin = ours(repo)?;
    if !book["wrapup"].is("saved") {
        return stop("Not yet: first all of it goes to origin: agent task wrap-up save");
    }
    // A copy of a task that runs looks done with until its worker writes.
    super::still(repo, &book)?;
    let inv = inventory(repo, &book, &origin.url)?;
    if !inv.refused.is_empty() {
        return stop(format!("Nothing was removed. First settle:\n  {}", inv.refused.join("\n  ")));
    }
    let found = survey(repo, &book, inv, !origin.private && !book["wrapup"].is("shown"))?;
    let listed = &book["wrapup"]["asked"];
    let key = |entry: &Entry| format!("{} {}", entry.group, entry.name);
    // A yes is only for what the list named, as it was then.
    let mut yes = Vec::new();
    if args.yes.is_some() {
        yes = said_yes(&found, args, names)?;
        yes.retain(|&at| listed[key(&found.ask[at]).as_str()].as_str() == Some(&found.ask[at].held));
    }
    // An item goes when what it has ignored is answered too.
    let agreed = |at: &usize| found.needs.get(at).is_none_or(|all| all.iter().all(|entry| yes.contains(entry) || answered(&book, &found.ask[*entry])));
    let mut going: Vec<usize> = found.sure.clone();
    let asked_for = found.waits.iter().copied().chain(yes.iter().filter_map(|&at| found.ask[at].item));
    let (may, may_not): (Vec<usize>, Vec<usize>) = asked_for.partition(agreed);
    going.extend(may);
    // Folders first: a branch that one has open cannot go before it.
    going.sort_by_key(|&at| match found.items[at].kind {
        Kind::Tree => 0,
        Kind::Branch => 1,
        _ => 2,
    });
    let (mut removed, mut refused, mut gone) = (Vec::new(), found.stays.clone(), Vec::new());
    refused.extend(found.unproven.clone());
    if args.yes.is_some() {
        refused.extend(may_not.iter().map(|&at| format!("{}: what would go with it is not answered", found.items[at].name)));
    }
    // Only in the build for tests: what happens between the look and the removal.
    #[cfg(feature = "for-tests")]
    if !repo.caller.var("AGENT_TEST_BEFORE_REMOVE").is_empty() {
        repo.caller.command("sh").args(["-c", &repo.caller.var("AGENT_TEST_BEFORE_REMOVE")]).status()?;
    }
    for at in going {
        let item = &found.items[at];
        match remove(repo, &book, item, &found, at)? {
            Some(why) => refused.push(why),
            None => {
                removed.push(if item.kind == Kind::Stash { format!("stash {}", &item.head[..10]) } else { item.name.clone() });
                gone.push(item.head.clone());
            }
        }
    }
    removed.extend(caches(repo)?);
    let upload = yes.iter().any(|&at| found.ask[at].group == "upload");
    let rest: Vec<&Entry> = found.ask.iter().enumerate().filter(|(at, entry)| !(yes.contains(at) && entry.item.is_some()) && !(yes.contains(at) || answered(&book, entry))).map(|(_, entry)| entry).collect();
    repo.change(|book| {
        let wrapup = &mut book["wrapup"];
        for key_of in ["removed", "answered", "asked"] {
            if !wrapup[key_of].is_object() && key_of != "removed" {
                wrapup[key_of] = json!({});
            }
        }
        if !wrapup["removed"].is_array() {
            wrapup["removed"] = json!([]);
        }
        wrapup.list_mut("removed").extend(removed.iter().map(|name| Value::from(name.as_str())));
        if !wrapup["gone"].is_array() {
            wrapup["gone"] = json!([]);
        }
        wrapup.list_mut("gone").extend(gone.iter().map(|head| Value::from(head.as_str())));
        for &at in &yes {
            wrapup["answered"][key(&found.ask[at]).as_str()] = found.ask[at].held.clone().into();
        }
        for entry in &rest {
            wrapup["asked"][key(entry).as_str()] = entry.held.clone().into();
        }
        if let Some(words) = &args.yes {
            wrapup["yes"] = words.clone().into();
        }
        if upload {
            wrapup["shown"] = true.into();
        }
        Ok(())
    })?;
    let mut said = Vec::new();
    if !removed.is_empty() {
        said.push(format!("Removed, each proven on origin or named in the user's yes:\n  {}", removed.join("\n  ")));
    }
    if !refused.is_empty() {
        said.push(format!("Stays:\n  {}", refused.join("\n  ")));
    }
    if !rest.is_empty() {
        said.push("\nAsk the user this, once, as it stands:".into());
        for (group, question) in GROUPS {
            let some: Vec<&&Entry> = rest.iter().filter(|entry| entry.group == group).collect();
            if some.is_empty() {
                continue;
            }
            let bytes: u64 = some.iter().map(|entry| entry.bytes).sum();
            let total = if bytes > 0 { format!(", {}", size(bytes)) } else { String::new() };
            said.push(format!("[{group}] {question} ({}{total})", some.len()));
            for entry in some {
                let mut note = entry.note.clone();
                if entry.bytes > 0 && note.is_empty() {
                    note = size(entry.bytes);
                }
                said.push(if note.is_empty() { format!("  {}", entry.name) } else { format!("  {}: {note}", entry.name) });
            }
        }
        said.push("Then: agent task wrap-up clean --yes \"THEIR WORDS\" [NAME...] [--group GROUP]   without any: all that is listed".into());
    } else if upload {
        said.push("Now: agent task wrap-up save".into());
    } else {
        said.push("Next: agent task wrap-up proof".into());
    }
    repo.caller.say(said.join("\n"));
    Ok(())
}
