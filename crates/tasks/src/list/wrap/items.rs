//! What is here and what of it origin has now. `save`, `clean` and `proof` see the project through `inventory`: each
//! takes it afresh. What is here is read before origin is asked.

use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::files::{blobs, secret_name, Index};
use super::{base, refuse, sha, size, talk, tree, BIG, LIST, MANY};
use crate::repo::{decode, git, git_fine, git_with, os, text, Fields, Repo};
use crate::{stop, Result};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// The user's own checkout: saved, never removed.
    Main,
    Tree,
    Branch,
    Stash,
    Ref,
    /// Very many refs of one namespace, as one.
    Refs,
}

pub struct Item {
    pub kind: Kind,
    /// As the lists say it, and as the user names it.
    pub name: String,
    /// Made by the harness, so it goes by itself once origin has it.
    pub ours: bool,
    pub dir: Option<PathBuf>,
    /// The branch or other ref, in full.
    pub full: String,
    /// Nothing in a folder without a first commit.
    pub head: String,
    pub task: Option<i64>,
    /// An earlier try, or the branch of a task that is over: not saved.
    pub old: bool,
    /// The commit that holds all it holds now, unsaved files too. Nothing where there is nothing.
    pub held: String,
    /// The tree of what is staged, where that is neither what the commit holds nor what the files hold.
    pub staged: Option<String>,
}

/// What is not on origin and will not get there.
pub struct Unsaved {
    pub name: String,
    pub why: String,
    pub bytes: u64,
}

impl Unsaved {
    pub fn line(&self) -> String {
        format!("{}: {} ({})", self.name, self.why, size(self.bytes))
    }
}

pub struct Inventory {
    pub items: Vec<Item>,
    /// What cannot be saved safely. While one stands, nothing else is looked at.
    pub refused: Vec<String>,
    pub remote: Remote,
}

pub fn inventory(repo: &Repo, book: &Value, url: &str) -> Result<Inventory> {
    let mut items = items(repo, book)?;
    let refused = refuse::all(repo, book, &items, url)?;
    if !refused.is_empty() {
        return Ok(Inventory { items: Vec::new(), refused, remote: Remote::default() });
    }
    for item in items.iter_mut().filter(|item| item.kind != Kind::Refs) {
        item.held = state(repo, item)?;
        item.staged = staged(repo, item)?;
    }
    Ok(Inventory { items, refused, remote: remote(repo)? })
}

fn task_of<'a>(book: &'a Value, branch: &str) -> (Option<&'a Value>, bool) {
    let Some(rest) = branch.strip_prefix("refs/heads/agent-work/") else { return (None, false) };
    let id = rest.split('-').next().and_then(|id| id.parse::<i64>().ok());
    let task = id.and_then(|id| book.list("tasks").iter().find(|task| task.id() == id));
    let old = task.is_some_and(|task| rest != task.id().to_string() || matches!(task.str("state"), "accepted" | "dropped"));
    (task, old)
}

fn items(repo: &Repo, book: &Value) -> Result<Vec<Item>> {
    let caller = repo.caller;
    let cwd = base(repo);
    let item = |kind, name: String, ours, dir, full: &str, head: &str| {
        let (task, old) = task_of(book, full);
        let head = if head.bytes().all(|c| c == b'0') { String::new() } else { head.to_string() };
        Item { kind, name, ours, dir, full: full.to_string(), head, task: task.map(|task| task.id()), old, held: String::new(), staged: None }
    };
    let mut found = Vec::new();
    let listed = git(caller, &["worktree", "list", "--porcelain", "-z"], &cwd)?;
    for (at, entry) in listed.split("\0\0").filter(|entry| !entry.is_empty()).enumerate() {
        let field = |name: &str| entry.split('\0').find_map(|line| line.strip_prefix(name)).unwrap_or("");
        let (dir, head, branch) = (PathBuf::from(os(field("worktree "))), field("HEAD "), field("branch "));
        if !dir.is_dir() || head.is_empty() {
            continue;
        }
        let kind = if at == 0 { Kind::Main } else { Kind::Tree };
        let ours = dir.parent() == Some(&repo.slots);
        let name = if at == 0 { "the main checkout".into() } else { text(&dir) };
        found.push(item(kind, name, ours, Some(dir), branch, head));
    }
    let main = format!("refs/heads/{}", repo.main);
    let refs = git(caller, &["for-each-ref", "--format=%(refname)%00%(objectname)"], &cwd)?;
    // Refs of git itself, and copies of what a server has.
    let skip = ["refs/remotes/", "refs/replace/", "refs/prefetch/", "refs/bisect/"];
    let space = |full: &str| full.splitn(3, '/').take(2).collect::<Vec<_>>().join("/");
    let other = |full: &str| !full.starts_with("refs/heads/") && !full.starts_with("refs/tags/");
    let wanted: Vec<(&str, &str)> = refs.lines().filter_map(|line| line.split_once('\0')).filter(|(full, _)| *full != main && *full != "refs/stash" && !skip.iter().any(|start| full.starts_with(start))).collect();
    let mut spaces: BTreeMap<String, usize> = BTreeMap::new();
    for (full, _) in wanted.iter().filter(|(full, _)| other(full)) {
        *spaces.entry(space(full)).or_default() += 1;
    }
    let asked = book["wrapup"].strs("refs");
    for (full, head) in wanted {
        if other(full) && spaces[&space(full)] > MANY && !asked.contains(&full) {
            continue;
        }
        let (kind, name) = match full.strip_prefix("refs/heads/") {
            Some(name) => (Kind::Branch, name.to_string()),
            None => (Kind::Ref, full.to_string()),
        };
        found.push(item(kind, name, full.starts_with("refs/heads/agent-work/"), None, full, head));
    }
    for (space, count) in spaces.into_iter().filter(|(_, count)| *count > MANY) {
        found.push(item(Kind::Refs, format!("{space} ({count} refs)"), false, None, "", ""));
    }
    let stashes = git(caller, &["stash", "list", "--format=%H"], &cwd).unwrap_or_default();
    for (number, head) in stashes.lines().enumerate() {
        found.push(item(Kind::Stash, format!("stash@{{{number}}}"), false, None, "", head));
    }
    Ok(found)
}

pub fn commit(repo: &Repo, tree: &str, parents: &[&str], message: &str) -> Result<String> {
    let mut args = vec!["commit-tree", tree, "-m", message];
    for parent in parents {
        args.extend(["-p", parent]);
    }
    git(repo.caller, &args, &base(repo))
}

fn empty_tree(repo: &Repo) -> Result<String> {
    git(repo.caller, &["hash-object", "-t", "tree", "/dev/null"], &base(repo))
}

/// A copy of the index of a folder, to work in.
fn copied(repo: &Repo, dir: &Path) -> Result<Index> {
    let index = Index::new(repo);
    let own = crate::repo::git_file(repo.caller, dir, "index")?;
    if own.is_file() {
        fs::copy(own, &index.0)?;
    }
    Ok(index)
}

/// The commit that holds all an item holds now: its head, with the unsaved files of its folder.
pub fn state(repo: &Repo, item: &Item) -> Result<String> {
    if item.kind == Kind::Stash {
        return stashed(repo, &item.head);
    }
    let Some(dir) = &item.dir else {
        // A tag or a tree behind a ref has no commit, and stays as it is.
        return Ok(sha(repo, &item.head)?.unwrap_or_else(|| item.head.clone()));
    };
    if git(repo.caller, &["status", "--porcelain", "-z", "-uall"], dir)?.is_empty() {
        return Ok(item.head.clone());
    }
    let index = copied(repo, dir)?;
    index.git(repo, &["add", "-A", "--sparse"], dir, None)?;
    let tree = index.git(repo, &["write-tree"], dir, None)?;
    if item.head.is_empty() {
        return if tree == empty_tree(repo)? { Ok(String::new()) } else { commit(repo, &tree, &[], "unsaved work") };
    }
    commit(repo, &tree, &[&item.head], "unsaved work")
}

/// What is staged may be in neither the commit nor the files: then it is lost when only those are saved.
pub fn staged(repo: &Repo, item: &Item) -> Result<Option<String>> {
    let cwd = base(repo);
    let (before, index) = match (item.kind, &item.dir) {
        (Kind::Stash, _) => (tree(repo, &format!("{}^1", item.head))?, tree(repo, &format!("{}^2", item.head))?),
        (_, Some(dir)) => {
            let before = if item.head.is_empty() { empty_tree(repo)? } else { tree(repo, &item.head)? };
            // With conflicts there is no such tree, and that is refused.
            let Ok(index) = copied(repo, dir)?.git(repo, &["write-tree"], dir, None) else { return Ok(None) };
            (before, index)
        }
        _ => return Ok(None),
    };
    let held = if item.held.is_empty() { empty_tree(repo)? } else { tree(repo, &item.held)? };
    if index == before || index == held {
        return Ok(None);
    }
    let changed = |from: &str, to: &str| git(repo.caller, &["diff-tree", "-r", "-z", "--name-only", "--no-renames", from, to], &cwd);
    let staged = changed(&before, &index)?;
    let later = changed(&index, &held)?;
    let later: Vec<&str> = later.split('\0').collect();
    Ok(staged.split('\0').any(|name| !name.is_empty() && later.contains(&name)).then_some(index))
}

/// A stash keeps new files apart, in a third parent.
fn stashed(repo: &Repo, stash: &str) -> Result<String> {
    let cwd = base(repo);
    let Some(new) = sha(repo, &format!("{stash}^3"))? else { return Ok(stash.to_string()) };
    let index = Index::new(repo);
    index.git(repo, &["read-tree", &format!("{stash}^{{tree}}")], &cwd, None)?;
    let files = git(repo.caller, &["ls-tree", "-r", "-z", "--full-tree", &new], &cwd)?;
    index.git(repo, &["update-index", "-z", "--index-info"], &cwd, Some(os(&files).as_encoded_bytes()))?;
    let tree = index.git(repo, &["write-tree"], &cwd, None)?;
    commit(repo, &tree, &[&format!("{stash}^1")], "stash")
}

/// The tree of `commit`, without what may not go up, told in `left`. `since`: what origin has already.
pub fn clean_tree(repo: &Repo, since: Option<&str>, commit: &str, name: &str, left: &mut Vec<Unsaved>) -> Result<String> {
    let cwd = base(repo);
    let before = match since {
        Some(since) => since.to_string(),
        None => empty_tree(repo)?,
    };
    let diff = git(repo.caller, &["diff-tree", "-r", "-z", "--no-renames", "--ignore-submodules=none", &before, commit], &cwd)?;
    // Each change: ":OLD NEW OLDSHA NEWSHA X", then the path.
    let changes: Vec<(Vec<&str>, &str)> = diff
        .split('\0')
        .collect::<Vec<_>>()
        .chunks(2)
        .filter_map(|pair| Some((pair.first()?.strip_prefix(':')?.split(' ').collect(), *pair.get(1)?)))
        .collect();
    let new: Vec<&str> = changes.iter().filter(|(was, _)| was[1] != "000000" && was[1] != "160000").map(|(was, _)| was[3]).collect();
    let found = blobs(repo, &new)?;
    let mut drop = Vec::new();
    for (was, path) in &changes {
        let Some(blob) = found.get(was[3]) else { continue };
        let why = if blob.bytes > BIG {
            "over 100 MB, which the hosts refuse"
        } else if blob.secret || secret_name(path) {
            "looks like a secret, which is never pushed"
        } else {
            continue;
        };
        left.push(Unsaved { name: format!("{name}: {path}"), why: why.into(), bytes: blob.bytes });
        drop.push((was.clone(), *path));
    }
    if drop.is_empty() {
        return tree(repo, commit);
    }
    let index = Index::new(repo);
    index.git(repo, &["read-tree", commit], &cwd, None)?;
    let back: String = drop
        .iter()
        .map(|(was, path)| match was[0] {
            ":000000" | "000000" => format!("0 {}\t{path}\0", "0".repeat(40)),
            mode => format!("{} {}\t{path}\0", mode.trim_start_matches(':'), was[2]),
        })
        .collect();
    index.git(repo, &["update-index", "-z", "--index-info"], &cwd, Some(os(&back).as_encoded_bytes()))?;
    index.git(repo, &["write-tree"], &cwd, None)
}

/// What origin has, asked now: not what was meant to be pushed.
#[derive(Default)]
pub struct Remote {
    pub main: Option<String>,
    /// Name without `refs/heads/`, and commit.
    pub saved: BTreeMap<String, String>,
    /// Branches that others pushed there: what they hold is on origin too.
    pub others: Vec<String>,
    /// Their history is there as well.
    pub tags: Vec<String>,
    /// The files of the saved list: name, mode and content.
    pub list: BTreeMap<String, (String, String)>,
}

impl Remote {
    /// Every commit that a branch of origin has.
    pub fn heads(&self) -> Vec<&str> {
        let saved = self.saved.iter().filter(|(name, _)| *name != LIST).map(|(_, commit)| commit);
        self.main.iter().chain(&self.others).chain(saved).map(String::as_str).collect()
    }
}

/// Takes nothing away here, whatever the user's settings say: no tag, and no copy of a branch that origin has no more.
pub fn remote(repo: &Repo) -> Result<Remote> {
    let only = ["fetch", "-q", "--no-tags", "--no-prune", "--no-prune-tags", "--no-recurse-submodules", "--refmap=", "origin", "+refs/heads/*:refs/remotes/origin/*"];
    let fetched = talk(repo, &only)?;
    let asked = talk(repo, &["ls-remote", "--heads", "--tags", "origin"])?;
    if !fetched.status.success() || !asked.status.success() {
        let why = if fetched.status.success() { asked.stderr } else { fetched.stderr };
        return stop(format!("Not done: origin cannot be reached: {}", decode(&why).trim()));
    }
    let mut found = Remote::default();
    for (commit, full) in decode(&asked.stdout).lines().filter_map(|line| line.split_once('\t')) {
        if full.starts_with("refs/tags/") {
            found.tags.push(commit.to_string());
            continue;
        }
        let name = full.trim_start_matches("refs/heads/");
        if name == repo.main {
            found.main = Some(commit.to_string());
        } else if name.starts_with("unfinished/") {
            found.saved.insert(name.to_string(), commit.to_string());
        } else {
            found.others.push(commit.to_string());
        }
    }
    if let Some(list) = found.saved.get(LIST) {
        let listed = git(repo.caller, &["ls-tree", "-r", "-z", "--full-tree", list], &base(repo))?;
        for (about, name) in listed.split('\0').filter_map(|line| line.split_once('\t')) {
            let mut words = about.split(' ');
            let (mode, sum) = (words.next().unwrap_or_default(), words.nth(1).unwrap_or_default());
            found.list.insert(name.to_string(), (mode.to_string(), sum.to_string()));
        }
    }
    Ok(found)
}

/// Whether all that this commit brings is in one of those. One git merges them all: one each is too slow where there are many.
pub fn within_any(repo: &Repo, commit: &str, others: &[&str]) -> Result<bool> {
    if others.is_empty() {
        return Ok(false);
    }
    let cwd = base(repo);
    // Nothing of its own: it is in one's history.
    if git(repo.caller, &[&["rev-list", "--max-count=1", commit, "--not"][..], others].concat(), &cwd)?.is_empty() {
        return Ok(true);
    }
    let found = git(repo.caller, &[&["log", "--no-walk=unsorted", "--format=%H %T", "--ignore-missing"][..], others].concat(), &cwd)?;
    let each: Vec<(&str, &str)> = found.lines().filter_map(|line| line.split_once(' ')).collect();
    let own = tree(repo, commit)?;
    if each.iter().any(|(_, tree)| *tree == own) {
        return Ok(true);
    }
    let pairs: String = each.iter().map(|(other, _)| format!("{other} {commit}\n")).collect();
    let merged = git_with(repo.caller, &["merge-tree", "--write-tree", "--stdin", "-Xno-renames", "--allow-unrelated-histories", "--no-messages", "--name-only"], &cwd, &[], Some(pairs.as_bytes()))?;
    // Each answer: whether it merged, the tree, the files in conflict, an empty part. No rename search: it is slow
    // where trees differ much, and what is there is there under the same name.
    let said = decode(&merged.stdout);
    let mut parts = said.split('\0');
    for (_, tree) in &each {
        if (parts.next(), parts.next()) == (Some("1"), Some(*tree)) {
            return Ok(true);
        }
        parts.by_ref().find(|part| part.is_empty());
    }
    Ok(false)
}

/// Proven: main on origin or one of the saved branches there has all of it.
pub fn on_origin(repo: &Repo, commit: &str, remote: &Remote) -> Result<bool> {
    if sha(repo, commit)?.is_none() {
        return Ok(false);
    }
    within_any(repo, commit, &remote.heads())
}

/// Whether a commit in the history of these has exactly this tree.
pub fn holds_tree(repo: &Repo, tips: &[&str], tree: &str) -> Result<bool> {
    let found = git(repo.caller, &[&["log", "--ignore-missing", "--format=%T"][..], tips].concat(), &base(repo))?;
    Ok(found.lines().any(|line| line == tree))
}

/// Whether origin has all of an item: what it holds, and what is staged. The main checkout stays, so what can never go
/// up is not looked for there.
pub fn proven(repo: &Repo, item: &Item, remote: &Remote) -> Result<bool> {
    let (mut held, mut staged) = (item.held.clone(), item.staged.clone());
    if held.is_empty() {
        return Ok(true);
    }
    if item.kind == Kind::Main {
        let since = remote.main.as_deref().filter(|main| sha(repo, main).is_ok_and(|found| found.is_some()));
        let wanted = clean_tree(repo, since, &held, &item.name, &mut Vec::new())?;
        if wanted != tree(repo, &held)? {
            held = commit(repo, &wanted, sha(repo, &item.head)?.as_deref().as_slice(), "what may go up")?;
        }
        if let Some(index) = &item.staged {
            let index = commit(repo, index, &[], "staged")?;
            staged = Some(clean_tree(repo, since, &index, &item.name, &mut Vec::new())?);
        }
    }
    Ok(on_origin(repo, &held, remote)? && match &staged {
        // As a tree of its own: a merge would take it for the file.
        Some(staged) => holds_tree(repo, &remote.heads(), staged)?,
        None => true,
    })
}

/// How many commits of this one origin has in no branch or tag.
pub fn history(repo: &Repo, head: &str, remote: &Remote) -> Result<u64> {
    if sha(repo, head)?.is_none() {
        return Ok(0);
    }
    let count = git(repo.caller, &[&["rev-list", "--count", "--ignore-missing", head, "--not"][..], &everything(remote)].concat(), &base(repo))?;
    Ok(count.parse().unwrap_or(0))
}

/// Every commit that origin names.
pub fn everything(remote: &Remote) -> Vec<&str> {
    remote.main.iter().chain(&remote.others).chain(&remote.tags).chain(remote.saved.values()).map(String::as_str).collect()
}

/// Commits that no ref, stash or folder holds any more, only git's log of what was where: their number, the newest, and
/// what some say. Those in `known` were answered for.
pub fn reflog_only(repo: &Repo, remote: &Remote, known: &[&str]) -> Result<Option<(usize, String, Vec<String>)>> {
    let cwd = base(repo);
    let stashes = git(repo.caller, &["stash", "list", "--format=%H"], &cwd).unwrap_or_default();
    let mut args = vec!["log", "--ignore-missing", "--format=%H %h %s", "--reflog", "--not", "--all"];
    args.extend(stashes.lines().chain(everything(remote)).chain(known.iter().copied()));
    // In a repository without a commit, or without a log, there is nothing.
    let found = git_fine(repo.caller, &args, &cwd)?;
    let said = decode(&found.stdout);
    let all: Vec<(&str, &str)> = said.lines().filter_map(|line| line.split_once(' ')).collect();
    let some = all.iter().take(3).map(|(_, said)| said.to_string()).collect();
    Ok(all.first().map(|(newest, _)| (all.len(), newest.to_string(), some)))
}

/// The bytes of a file or folder.
pub fn weight(path: &Path) -> u64 {
    let Ok(found) = fs::symlink_metadata(path) else { return 0 };
    if !found.is_dir() {
        return found.len();
    }
    fs::read_dir(path).into_iter().flatten().flatten().map(|entry| weight(&entry.path())).sum()
}

/// A folder that a build tool makes and can make again: the same ones that `done` knows, without what only looks alike.
pub fn made_by_builds(dir: &Path, name: &str) -> bool {
    let folder = dir.join(os(name));
    name.ends_with('/') && (folder.file_name().is_some_and(|last| last == "__pycache__" || last == "node_modules") || folder.join("CACHEDIR.TAG").is_file())
}

/// What git ignores in a folder, whole folders as one, with their sizes.
pub fn ignored(repo: &Repo, dir: &Path) -> Result<Vec<(String, u64)>> {
    let found = git(repo.caller, &["ls-files", "-z", "--others", "--ignored", "--exclude-standard", "--directory"], dir)?;
    Ok(found.split('\0').filter(|name| !name.is_empty()).map(|name| (name.to_string(), weight(&dir.join(os(name))))).collect())
}
