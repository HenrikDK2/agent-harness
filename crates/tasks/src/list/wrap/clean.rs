//! What origin has all of, and the harness made, goes by itself. Everything else that a wrap-up would remove or
//! lose stands in one list, which the user answers once.

use serde_json::{json, Value};
use std::fs;
use std::path::Path;

use super::items::{self, ignored, items, on_origin, state, Item, Kind, Remote};
use super::{base, ours, path_text, sha, size};
use crate::repo::{git, git_with, os, Fields, Repo};
use crate::{stop, Args, Result};

/// The groups of the question, in its order, and what each says.
const GROUPS: [(&str, &str); 7] = [
    ("users", "Not made by the harness. What they hold is on origin, their own history may not be: remove here?"),
    ("old-tries", "Old tries and branches of finished tasks, NOT saved: remove, and their content is gone?"),
    ("lost", "NOT on origin and cannot be saved: remove, and it is gone for good?"),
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

pub struct Survey {
    pub items: Vec<Item>,
    /// Goes by itself.
    pub sure: Vec<usize>,
    pub ask: Vec<Entry>,
    /// Stays whatever anybody says.
    pub stays: Vec<String>,
}

/// Whether the user said yes to exactly this.
pub fn answered(book: &Value, entry: &Entry) -> bool {
    book["wrapup"]["answered"][format!("{} {}", entry.group, entry.name).as_str()].as_str() == Some(&entry.held)
}

pub fn survey(repo: &Repo, book: &Value, remote: &Remote) -> Result<Survey> {
    let cwd = base(repo);
    let mut found = Survey { items: items(repo, book)?, sure: Vec::new(), ask: Vec::new(), stays: Vec::new() };
    let extra: Vec<String> = book["wrapup"].strs("extra").iter().map(|each| each.to_string()).collect();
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
        // A tag on what main has costs nothing to lose and nothing to keep: the list holds its name.
        if item.full.starts_with("refs/tags/") && remote.main.as_deref().is_some_and(|main| sha(repo, &item.head).ok().flatten().is_some_and(|tag| super::ancestor(repo, &tag, main).unwrap_or(false))) {
            continue;
        }
        let held = state(repo, item)?;
        let proven = on_origin(repo, &held, remote)?;
        let unseen = match &item.dir {
            Some(dir) if item.kind == Kind::Main || !item.ours => {
                let mut all = ignored(repo, dir)?;
                all.retain(|(name, _)| !extra.iter().any(|kept| dir.join(os(name)).starts_with(os(kept))));
                all
            }
            _ => Vec::new(),
        };
        if item.kind == Kind::Main {
            for (name, bytes) in unseen {
                found.ask.push(Entry { group: "ignored", name, held: bytes.to_string(), bytes, note: String::new(), item: None });
            }
            continue;
        }
        if here || open.contains(&item.full) && item.kind == Kind::Branch {
            continue;
        }
        if item.ours && proven {
            found.sure.push(at);
            continue;
        }
        let group = match (proven, item.old) {
            (true, _) => "users",
            (false, true) => "old-tries",
            (false, false) => "lost",
        };
        let mut notes = Vec::new();
        if !proven && sha(repo, &held)?.is_some() {
            let against = remote.main.as_deref().filter(|main| sha(repo, main).is_ok_and(|found| found.is_some()));
            if let Some(main) = against {
                let files = git(repo.caller, &["diff", "--name-only", &format!("{main}...{held}")], &cwd).unwrap_or_default();
                notes.push(format!("{} files", files.lines().count()));
            }
        }
        if !unseen.is_empty() {
            let bytes: u64 = unseen.iter().map(|(_, bytes)| bytes).sum();
            notes.push(format!("ignored files in it, not saved: {} ({})", unseen.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(" "), size(bytes)));
        }
        let name = if item.kind == Kind::Stash { format!("stash {}", &item.head[..10]) } else { item.name.clone() };
        found.ask.push(Entry { group, name, held: git(repo.caller, &["rev-parse", &format!("{held}^{{tree}}")], &cwd).unwrap_or(held), bytes: 0, note: notes.join("; "), item: Some(at) });
    }
    for line in book["wrapup"].strs("unsaved") {
        let group = if line.contains(UPLOAD) { "upload" } else { "unsaved" };
        found.ask.push(Entry { group, name: line.to_string(), held: line.to_string(), bytes: 0, note: String::new(), item: None });
    }
    Ok(found)
}

/// Removes one by its name. What git refuses stays, and is said.
fn remove(repo: &Repo, item: &Item) -> Result<Option<String>> {
    let cwd = base(repo);
    let stash;
    let args: Vec<&str> = match item.kind {
        Kind::Main | Kind::Refs => return Ok(None),
        Kind::Tree => vec!["worktree", "remove", "--force", &item.name],
        Kind::Branch => vec!["branch", "-q", "-D", &item.name],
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
    if used || !repo.slots.is_dir() || repo.here.starts_with(&repo.slots) {
        return Ok(None);
    }
    let bytes = items::weight(&repo.slots);
    fs::remove_dir_all(&repo.slots)?;
    Ok(Some(format!("{} ({})", path_text(&repo.slots), size(bytes))))
}

pub fn clean(repo: &Repo, args: &Args, names: &[String]) -> Result<()> {
    let book = super::asked(repo)?;
    ours(repo)?;
    if !book["wrapup"].is("saved") {
        return stop("Not yet: first all of it goes to origin: agent task wrap-up save");
    }
    // A copy of a task that runs looks done with until its worker writes.
    super::still(repo, &book)?;
    let remote = items::remote(repo)?;
    let found = survey(repo, &book, &remote)?;
    let listed = &book["wrapup"]["asked"];
    let key = |entry: &Entry| format!("{} {}", entry.group, entry.name);
    // A yes is only for what the list named, as it was then.
    let mut yes = Vec::new();
    if args.yes.is_some() {
        let unknown: Vec<&String> = names.iter().filter(|name| !found.ask.iter().any(|entry| entry.group == **name || entry.name == **name)).collect();
        if !unknown.is_empty() {
            return stop(format!("Not in the list: {}. Nothing was removed.", unknown.iter().map(|name| name.as_str()).collect::<Vec<_>>().join(", ")));
        }
        yes = found.ask.iter().enumerate().filter(|(_, entry)| (names.is_empty() || names.iter().any(|name| entry.group == name || entry.name == *name)) && listed[key(entry).as_str()].as_str() == Some(&entry.held)).map(|(at, _)| at).collect();
    }
    let mut going: Vec<usize> = found.sure.clone();
    going.extend(yes.iter().filter_map(|&at| found.ask[at].item));
    // Folders first: a branch that one has open cannot go before it.
    going.sort_by_key(|&at| match found.items[at].kind {
        Kind::Tree => 0,
        Kind::Branch => 1,
        _ => 2,
    });
    let (mut removed, mut refused) = (Vec::new(), found.stays.clone());
    for at in going {
        let item = &found.items[at];
        match remove(repo, item)? {
            Some(why) => refused.push(why),
            None => removed.push(if item.kind == Kind::Stash { format!("stash {}", &item.head[..10]) } else { item.name.clone() }),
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
                if entry.bytes > 0 {
                    note = size(entry.bytes);
                }
                said.push(if note.is_empty() { format!("  {}", entry.name) } else { format!("  {}: {note}", entry.name) });
            }
        }
        said.push("Then: agent task wrap-up clean --yes \"THEIR WORDS\" [GROUP or NAME...]   without any: all that is listed".into());
    } else if upload {
        said.push("Now: agent task wrap-up save".into());
    } else {
        said.push("Next: agent task wrap-up proof".into());
    }
    repo.caller.say(said.join("\n"));
    Ok(())
}
