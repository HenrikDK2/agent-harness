//! What is here and what of it origin has now. `save`, `clean` and `proof` see the project through `inventory`: each
//! takes it afresh. What is here is read before origin is asked.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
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
    /// The commit that origin must have: its head, or with what is not committed on top. Empty: nothing to save.
    pub held: String,
    /// What of it that commit cannot hold.
    pub left: Vec<Unsaved>,
    /// A copy of the harness on no branch that holds no task.
    pub free: bool,
}

impl Item {
    /// What only such a copy holds is nobody's work to save: where origin lacks it, the user is asked.
    pub fn stray(&self) -> bool {
        self.free && self.held == self.head
    }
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
    /// Of what the items hold, the commits that origin lacks.
    pub missing: BTreeSet<String>,
    pub on_main: OnMain,
}

pub fn inventory(repo: &Repo, book: &Value, url: &str) -> Result<Inventory> {
    let mut items = items(repo, book)?;
    let refused = refuse::all(repo, book, &items, url)?;
    if !refused.is_empty() {
        return Ok(Inventory { items: Vec::new(), refused, remote: Remote::default(), missing: BTreeSet::new(), on_main: OnMain::default() });
    }
    for item in items.iter_mut().filter(|item| item.dir.is_some()) {
        (item.held, item.left) = state(repo, item)?;
    }
    let remote = remote(repo)?;
    let missing = missing(repo, &items.iter().map(|item| item.held.as_str()).collect::<Vec<_>>(), &everything(&remote))?;
    let on_main = OnMain::read(repo, remote.main.as_deref())?;
    Ok(Inventory { items, refused, remote, missing, on_main })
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
        Item { kind, name, ours, dir, full: full.to_string(), held: head.clone(), head, task: task.map(|task| task.id()), old, left: Vec::new(), free: false }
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
        let slot = dir.file_name().map_or_else(String::new, |name| text(Path::new(name)));
        let used = book.list("tasks").iter().any(|task| !matches!(task.str("state"), "accepted" | "dropped") && task.text("slot") == slot);
        let mut one = item(kind, name, ours, Some(dir), branch, head);
        one.free = ours && branch.is_empty() && !used;
        found.push(one);
    }
    let main = format!("refs/heads/{}", repo.main);
    let refs = git(caller, &["for-each-ref", "--format=%(refname)%00%(objectname)%00%(objecttype)%00%(*objectname)%00%(*objecttype)"], &cwd)?;
    // Refs of git itself, and copies of what a server has.
    let skip = ["refs/remotes/", "refs/replace/", "refs/prefetch/", "refs/bisect/"];
    let space = |full: &str| full.splitn(3, '/').take(2).collect::<Vec<_>>().join("/");
    let other = |full: &str| !full.starts_with("refs/heads/") && !full.starts_with("refs/tags/");
    let wanted: Vec<Vec<&str>> = refs.lines().map(|line| line.split('\0').collect::<Vec<_>>()).filter(|of| of.len() == 5 && of[0] != main && of[0] != "refs/stash" && !skip.iter().any(|start| of[0].starts_with(start))).collect();
    let mut spaces: BTreeMap<String, usize> = BTreeMap::new();
    for of in wanted.iter().filter(|of| other(of[0])) {
        *spaces.entry(space(of[0])).or_default() += 1;
    }
    let asked = book["wrapup"].strs("refs");
    for of in wanted {
        let (full, head) = (of[0], of[1]);
        if other(full) && spaces[&space(full)] > MANY && !asked.contains(&full) {
            continue;
        }
        let (kind, name) = match full.strip_prefix("refs/heads/") {
            Some(name) => (Kind::Branch, name.to_string()),
            None => (Kind::Ref, full.to_string()),
        };
        let mut one = item(kind, name, full.starts_with("refs/heads/agent-work/"), None, full, head);
        // A tag stands for its commit.
        one.held = [(of[2], of[1]), (of[4], of[3])].iter().find(|(what, _)| *what == "commit").map_or_else(String::new, |(_, commit)| commit.to_string());
        if one.held.is_empty() {
            one.left.push(Unsaved { name: full.to_string(), why: "holds no commit, so it cannot be pushed".into(), bytes: 0 });
        }
        found.push(one);
    }
    // A commit that the user named.
    for name in asked.iter().filter(|name| !name.starts_with("refs/")) {
        if let Some(commit) = sha(repo, name)? {
            found.push(item(Kind::Ref, commit[..8].to_string(), false, None, "", &commit));
        }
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

/// A commit that is the same whenever it is made of the same: so what a save pushed is found again.
fn dated(repo: &Repo, tree: &str, parent: &str, message: &str, date: &str) -> Result<String> {
    let mut args = vec!["commit-tree", tree, "-m", message];
    if !parent.is_empty() {
        args.extend(["-p", parent]);
    }
    let made = git_with(repo.caller, &args, &base(repo), &[("GIT_AUTHOR_DATE", date), ("GIT_COMMITTER_DATE", date)], None)?;
    if !made.status.success() {
        return stop(format!("git commit-tree failed: {}", decode(&made.stderr).trim()));
    }
    Ok(decode(&made.stdout).trim().to_string())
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

/// What a folder holds: its head, and on top what is not committed, staged first where that is not what the files
/// hold. Second, what of it may not go up.
pub fn state(repo: &Repo, item: &Item) -> Result<(String, Vec<Unsaved>)> {
    let (Some(dir), mut held, mut left) = (&item.dir, item.head.clone(), Vec::new()) else { return Ok((item.held.clone(), Vec::new())) };
    if git(repo.caller, &["status", "--porcelain", "-z", "-uall"], dir)?.is_empty() {
        return Ok((held, left));
    }
    let empty = git(repo.caller, &["hash-object", "-t", "tree", "/dev/null"], &base(repo))?;
    let (before, date) = if held.is_empty() { (empty, "@0 +0000".to_string()) } else { (tree(repo, &held)?, format!("@{} +0000", git(repo.caller, &["log", "-1", "--format=%ct", &held], &base(repo))?)) };
    let index = copied(repo, dir)?;
    // With conflicts there is no such tree, and that is refused.
    let staged = index.git(repo, &["write-tree"], dir, None).ok();
    index.git(repo, &["add", "-A", "--sparse"], dir, None)?;
    let files = index.git(repo, &["write-tree"], dir, None)?;
    let of = item.task.map_or_else(String::new, |id| format!(" of task {id}"));
    let mut top = before.clone();
    for (found, what) in [(staged.filter(|staged| *staged != files), "Staged, and not what the files hold"), (Some(files.clone()), "Unsaved work")] {
        let Some(found) = found else { continue };
        let wanted = clean_tree(repo, &before, &found, &item.name, &mut left)?;
        if wanted != top {
            held = dated(repo, &wanted, &held, &format!("{what}{of}"), &date)?;
            top = wanted;
        }
    }
    left.sort_by(|one: &Unsaved, other| one.name.cmp(&other.name));
    left.dedup_by(|one, other| one.name == other.name);
    Ok((held, left))
}

/// `found` without what may not go up, told in `left`. `before`: what its commit holds.
fn clean_tree(repo: &Repo, before: &str, found: &str, name: &str, left: &mut Vec<Unsaved>) -> Result<String> {
    let cwd = base(repo);
    let diff = git(repo.caller, &["diff-tree", "-r", "-z", "--no-renames", "--ignore-submodules=none", before, found], &cwd)?;
    // Each change: ":OLD NEW OLDSHA NEWSHA X", then the path.
    let changes: Vec<(Vec<&str>, &str)> = diff
        .split('\0')
        .collect::<Vec<_>>()
        .chunks(2)
        .filter_map(|pair| Some((pair.first()?.strip_prefix(':')?.split(' ').collect(), *pair.get(1)?)))
        .collect();
    let new: Vec<&str> = changes.iter().filter(|(was, _)| was[1] != "000000" && was[1] != "160000").map(|(was, _)| was[3]).collect();
    let new = blobs(repo, &new)?;
    let mut back = String::new();
    for (was, path) in &changes {
        let Some(blob) = new.get(was[3]) else { continue };
        let why = if blob.bytes > BIG {
            "over 100 MB, which the hosts refuse"
        } else if blob.secret || secret_name(path) {
            "looks like a secret, which is never pushed"
        } else {
            continue;
        };
        left.push(Unsaved { name: format!("{name}: {path}"), why: why.into(), bytes: blob.bytes });
        back.push_str(&match was[0] {
            "000000" => format!("0 {}\t{path}\0", "0".repeat(40)),
            mode => format!("{mode} {}\t{path}\0", was[2]),
        });
    }
    if back.is_empty() {
        return Ok(found.to_string());
    }
    let index = Index::new(repo);
    index.git(repo, &["read-tree", found], &cwd, None)?;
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

/// Of these commits and their history, what none of `has` holds.
pub fn missing(repo: &Repo, commits: &[&str], has: &[&str]) -> Result<BTreeSet<String>> {
    let given: String = commits.iter().filter(|commit| !commit.is_empty()).map(|commit| format!("{commit}\n")).collect();
    if given.is_empty() {
        return Ok(BTreeSet::new());
    }
    let given: String = has.iter().map(|commit| format!("^{commit}\n")).chain([given]).collect();
    let found = git_with(repo.caller, &["rev-list", "--ignore-missing", "--stdin"], &base(repo), &[], Some(given.as_bytes()))?;
    if !found.status.success() {
        return stop(format!("git rev-list failed: {}", decode(&found.stderr).trim()));
    }
    Ok(decode(&found.stdout).lines().map(str::to_string).collect())
}

/// The one question of a proof: whether origin has all that an item holds; for the harness's own, also when main has it
/// under another commit. The main checkout stays, so what can never go up is not counted there.
pub fn proven(repo: &Repo, item: &Item, missing: &BTreeSet<String>, on_main: &OnMain) -> Result<bool> {
    let whole = item.kind == Kind::Main || item.left.is_empty();
    Ok(whole && (!missing.contains(&item.held) || item.ours && on_main.has(repo, &item.held)?))
}

/// What origin's main holds and held: each state and each change, and how long ago. Newest is 0.
#[derive(Default)]
pub struct OnMain {
    main: String,
    at: BTreeMap<String, usize>,
    states: BTreeMap<String, usize>,
    changes: BTreeMap<String, usize>,
}

impl OnMain {
    pub fn read(repo: &Repo, main: Option<&str>) -> Result<OnMain> {
        let mut found = OnMain::default();
        let Some(main) = main.filter(|main| sha(repo, main).is_ok_and(|found| found.is_some())) else { return Ok(found) };
        found.main = main.to_string();
        let log = git(repo.caller, &["log", "--first-parent", "--diff-merges=first-parent", "--raw", "--no-abbrev", "--no-renames", "--format=%x01%H %T", main], &base(repo))?;
        for (age, one) in log.split('\u{1}').skip(1).enumerate() {
            let (names, changes) = one.split_once('\n').unwrap_or((one, ""));
            let (commit, tree) = names.split_once(' ').unwrap_or_default();
            found.at.insert(commit.to_string(), age);
            found.states.entry(tree.to_string()).or_insert(age);
            found.changes.entry(changes.trim().to_string()).or_insert(age);
        }
        Ok(found)
    }

    /// Whether main has all that this commit brings: it is in main's history, or since they parted main was once in
    /// exactly its state, or one commit there made exactly its change. Anything else is in doubt.
    pub fn has(&self, repo: &Repo, commit: &str) -> Result<bool> {
        if self.main.is_empty() || commit.is_empty() {
            return Ok(false);
        }
        let cwd = base(repo);
        let from = git_fine(repo.caller, &["merge-base", &self.main, commit], &cwd)?;
        let from = decode(&from.stdout).trim().to_string();
        if from == commit {
            return Ok(true);
        }
        let Some(&since) = self.at.get(&from) else { return Ok(false) };
        let own = git(repo.caller, &["diff-tree", "-r", "--no-renames", &from, commit], &cwd)?;
        // Commits that in the end change nothing: whether they are wanted, only the user knows.
        if own.trim().is_empty() {
            return Ok(false);
        }
        let made = [self.states.get(&tree(repo, commit)?), self.changes.get(own.trim())];
        Ok(made.into_iter().flatten().any(|&age| age < since))
    }
}

/// Every commit that origin names.
pub fn everything(remote: &Remote) -> Vec<&str> {
    remote.main.iter().chain(&remote.others).chain(&remote.tags).chain(remote.saved.values()).map(String::as_str).collect()
}

/// Commits that no ref, stash or folder holds any more, only git's log of what was where, each with what it says.
/// Not those that main has under another commit, nor those in `known`, which were answered for.
pub fn reflog_only(repo: &Repo, remote: &Remote, on_main: &OnMain, known: &[&str]) -> Result<Vec<(String, String)>> {
    let cwd = base(repo);
    let stashes = git(repo.caller, &["stash", "list", "--format=%H"], &cwd).unwrap_or_default();
    let mut args = vec!["log", "--ignore-missing", "--format=%H %h %s", "--reflog", "--not", "--all"];
    args.extend(stashes.lines().chain(everything(remote)).chain(known.iter().copied()));
    // In a repository without a commit, or without a log, there is nothing.
    let found = git_fine(repo.caller, &args, &cwd)?;
    let said = decode(&found.stdout);
    let all: Vec<(&str, &str)> = said.lines().filter_map(|line| line.split_once(' ')).collect();
    let mut there = Vec::new();
    for (commit, _) in &all {
        if on_main.has(repo, commit)? {
            there.push(*commit);
        }
    }
    // With what lies under those.
    let rest = missing(repo, &all.iter().map(|(commit, _)| *commit).collect::<Vec<_>>(), &there)?;
    Ok(all.iter().filter(|(commit, _)| rest.contains(*commit)).map(|(commit, said)| (commit.to_string(), said.to_string())).collect())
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
fn made_by_builds(dir: &Path, name: &str) -> bool {
    let folder = dir.join(os(name));
    name.ends_with('/') && (folder.file_name().is_some_and(|last| last == "__pycache__" || last == "node_modules") || folder.join("CACHEDIR.TAG").is_file())
}

/// What git ignores in a folder, whole folders as one, with their sizes. `ours`: a copy of the harness, where what
/// builds make again is not looked at: it is most of what there is.
pub fn ignored(repo: &Repo, dir: &Path, ours: bool) -> Result<Vec<(String, u64)>> {
    let found = git(repo.caller, &["ls-files", "-z", "--others", "--ignored", "--exclude-standard", "--directory"], dir)?;
    Ok(found.split('\0').filter(|name| !name.is_empty() && !(ours && made_by_builds(dir, name))).map(|name| (name.to_string(), weight(&dir.join(os(name))))).collect())
}
