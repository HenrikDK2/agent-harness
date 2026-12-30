//! Everything here that could hold work, what each holds now, and what of it origin has.

use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use super::{base, sha, size, talk, tree, BIG, MANY};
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
    pub head: String,
    pub task: Option<i64>,
    /// An earlier try, or the branch of a task that is over: not saved.
    pub old: bool,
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

fn task_of<'a>(book: &'a Value, branch: &str) -> (Option<&'a Value>, bool) {
    let Some(rest) = branch.strip_prefix("refs/heads/agent-work/") else { return (None, false) };
    let id = rest.split('-').next().and_then(|id| id.parse::<i64>().ok());
    let task = id.and_then(|id| book.list("tasks").iter().find(|task| task.id() == id));
    let old = task.is_some_and(|task| rest != task.id().to_string() || matches!(task.str("state"), "accepted" | "dropped"));
    (task, old)
}

pub fn items(repo: &Repo, book: &Value) -> Result<Vec<Item>> {
    let caller = repo.caller;
    let cwd = base(repo);
    let item = |kind, name: String, ours, dir, full: &str, head: &str| {
        let (task, old) = task_of(book, full);
        Item { kind, name, ours, dir, full: full.to_string(), head: head.to_string(), task: task.map(|task| task.id()), old }
    };
    let mut found = Vec::new();
    let listed = git(caller, &["worktree", "list", "--porcelain", "-z"], &cwd)?;
    for (at, entry) in listed.split("\0\0").filter(|entry| !entry.is_empty()).enumerate() {
        let field = |name: &str| entry.split('\0').find_map(|line| line.strip_prefix(name)).unwrap_or("");
        let (dir, head, branch) = (PathBuf::from(os(field("worktree "))), field("HEAD "), field("branch "));
        if !dir.is_dir() || head.is_empty() || head.bytes().all(|c| c == b'0') {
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

/// A file of its own to build a tree in, so no index of anybody changes.
struct Index(PathBuf);

impl Index {
    fn new(repo: &Repo) -> Index {
        Index(repo.home.join(format!("wrap-index-{}", std::process::id())))
    }

    fn git(&self, repo: &Repo, args: &[&str], cwd: &Path, given: Option<&[u8]>) -> Result<String> {
        let file = text(&self.0);
        let run = git_with(repo.caller, args, cwd, &[("GIT_INDEX_FILE", &file)], given)?;
        if !run.status.success() {
            return stop(format!("git {} failed: {}", args.first().copied().unwrap_or_default(), decode(&run.stderr).trim()));
        }
        Ok(decode(&run.stdout).trim_end_matches('\n').to_string())
    }
}

impl Drop for Index {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub fn commit(repo: &Repo, tree: &str, parents: &[&str], message: &str) -> Result<String> {
    let mut args = vec!["commit-tree", tree, "-m", message];
    for parent in parents {
        args.extend(["-p", parent]);
    }
    git(repo.caller, &args, &base(repo))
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
    let index = Index::new(repo);
    let own = crate::repo::git_file(repo.caller, dir, "index")?;
    if own.is_file() {
        fs::copy(own, &index.0)?;
    }
    index.git(repo, &["add", "-A", "--sparse"], dir, None)?;
    let tree = index.git(repo, &["write-tree"], dir, None)?;
    commit(repo, &tree, &[&item.head], "unsaved work")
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

static SECRET: LazyLock<regex::bytes::Regex> = LazyLock::new(|| {
    regex::bytes::Regex::new(r"-----BEGIN [A-Z ]*PRIVATE KEY-----|\b(?:AKIA|ASIA)[0-9A-Z]{16}\b|\bgh[pousr]_[A-Za-z0-9]{36}|\bgithub_pat_\w{22,}|\bxox[baprs]-[A-Za-z0-9-]{10,}|\bsk-(?:ant-|proj-)?[A-Za-z0-9_-]{32,}")
        .expect("a fixed pattern")
});

pub fn secret_name(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let example = ["example", "sample", "template"].iter().any(|end| name.ends_with(end));
    matches!(name.as_str(), ".env" | ".netrc" | ".pypirc" | "credentials.json" | "id_rsa" | "id_ed25519" | "id_ecdsa")
        || name.starts_with(".env.") && !example
        || [".pem", ".key", ".p12", ".pfx", ".keystore", ".jks"].iter().any(|end| name.ends_with(end))
}

pub fn secret_text(data: &[u8]) -> bool {
    SECRET.is_match(data)
}

/// Each blob's size, and which of them hold a secret.
fn blobs(repo: &Repo, all: &[String]) -> Result<BTreeMap<String, (u64, bool)>> {
    let cwd = base(repo);
    let ask = |args: &[&str], names: &[&str]| git_with(repo.caller, args, &cwd, &[], Some(format!("{}\n", names.join("\n")).as_bytes()));
    let mut found = BTreeMap::new();
    let names: Vec<&str> = all.iter().map(String::as_str).collect();
    if names.is_empty() {
        return Ok(found);
    }
    let sizes = ask(&["cat-file", "--batch-check=%(objectname) %(objecttype) %(objectsize)"], &names)?;
    for line in decode(&sizes.stdout).lines() {
        if let [name, "blob", bytes] = line.split(' ').collect::<Vec<_>>()[..] {
            found.insert(name.to_string(), (bytes.parse().unwrap_or(0), false));
        }
    }
    let small: Vec<&str> = found.iter().filter(|(_, (bytes, _))| *bytes <= 2_000_000).map(|(name, _)| name.as_str()).collect();
    let mut secret = Vec::new();
    for some in small.chunks(200) {
        let read = ask(&["cat-file", "--batch"], some)?.stdout;
        let mut at = 0;
        while let Some(end) = read[at..].iter().position(|&c| c == b'\n') {
            let head = decode(&read[at..at + end]);
            let mut words = head.split(' ');
            let (name, bytes) = (words.next().unwrap_or(""), words.nth(1).and_then(|bytes| bytes.parse::<usize>().ok()).unwrap_or(0));
            let from = at + end + 1;
            if secret_text(&read[from..(from + bytes).min(read.len())]) {
                secret.push(name.to_string());
            }
            at = (from + bytes + 1).min(read.len());
        }
    }
    for name in secret {
        found.entry(name).and_modify(|found| found.1 = true);
    }
    Ok(found)
}

/// (name, path, bytes, holds a secret) of each of these that is a file.
pub fn objects<'a>(repo: &Repo, named: &[(&str, &'a str)]) -> Result<Vec<(String, &'a str, u64, bool)>> {
    let found = blobs(repo, &named.iter().map(|(name, _)| name.to_string()).collect::<Vec<_>>())?;
    Ok(named.iter().filter_map(|(name, path)| found.get(*name).map(|&(bytes, secret)| (name.to_string(), *path, bytes, secret))).collect())
}

/// A tree of these files of the computer, under these names.
pub fn tree_of(repo: &Repo, files: &[(String, PathBuf)]) -> Result<String> {
    let cwd = base(repo);
    let paths: Vec<String> = files.iter().map(|(_, file)| text(file)).collect();
    let run = git_with(repo.caller, &["hash-object", "-w", "--no-filters", "--stdin-paths"], &cwd, &[], Some(os(&format!("{}\n", paths.join("\n"))).as_encoded_bytes()))?;
    let names = decode(&run.stdout);
    if !run.status.success() || names.lines().count() != files.len() {
        return stop(format!("git hash-object failed: {}", decode(&run.stderr).trim()));
    }
    let lines: String = names.lines().zip(files).map(|(sum, (name, _))| format!("100644 {sum}\t{name}\0")).collect();
    let index = Index::new(repo);
    index.git(repo, &["update-index", "-z", "--index-info"], &cwd, Some(os(&lines).as_encoded_bytes()))?;
    index.git(repo, &["write-tree"], &cwd, None)
}

/// Is this submodule's commit on the submodule's own origin, and nothing unsaved in it?
fn module_saved(repo: &Repo, folder: &Path, commit: &str) -> Result<bool> {
    if !folder.join(".git").exists() {
        return Ok(false);
    }
    let on = git_fine(repo.caller, &["branch", "-r", "--contains", commit], folder)?;
    Ok(on.status.success() && !on.stdout.is_empty() && git(repo.caller, &["status", "--porcelain"], folder)?.is_empty())
}

/// The tree of `commit`, without what may not or cannot go up, told in `left`. `since`: what origin has already.
pub fn clean_tree(repo: &Repo, since: Option<&str>, commit: &str, dir: Option<&Path>, name: &str, left: &mut Vec<Unsaved>) -> Result<String> {
    let cwd = base(repo);
    let before = match since {
        Some(since) => since.to_string(),
        None => git(repo.caller, &["hash-object", "-t", "tree", "/dev/null"], &cwd)?,
    };
    let diff = git(repo.caller, &["diff-tree", "-r", "-z", "--no-renames", "--ignore-submodules=none", &before, commit], &cwd)?;
    // Each change: ":OLD NEW OLDSHA NEWSHA X", then the path.
    let changes: Vec<(Vec<&str>, &str)> = diff
        .split('\0')
        .collect::<Vec<_>>()
        .chunks(2)
        .filter_map(|pair| Some((pair.first()?.strip_prefix(':')?.split(' ').collect(), *pair.get(1)?)))
        .collect();
    let new: Vec<String> = changes.iter().filter(|(was, _)| was[1] != "000000" && was[1] != "160000").map(|(was, _)| was[3].to_string()).collect();
    let found = blobs(repo, &new)?;
    let mut drop = Vec::new();
    for (was, path) in &changes {
        if was[1] == "160000" {
            let folder = dir.map_or_else(|| cwd.clone(), Path::to_path_buf).join(crate::repo::os(path));
            if !module_saved(repo, &folder, was[3])? {
                left.push(Unsaved { name: format!("{name}: {path}"), why: "a repository of its own with work that is not on its origin; push it there first".into(), bytes: 0 });
                drop.push((was.clone(), *path));
            }
            continue;
        }
        let Some(&(bytes, secret)) = found.get(was[3]) else { continue };
        let why = if bytes > BIG {
            "over 100 MB, which the hosts refuse"
        } else if secret || secret_name(path) {
            "looks like a secret, which is never pushed"
        } else {
            continue;
        };
        left.push(Unsaved { name: format!("{name}: {path}"), why: why.into(), bytes });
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
            "000000" => format!("0 {}\t{path}\0", "0".repeat(40)),
            mode => format!("{} {}\t{path}\0", mode.trim_start_matches(':'), was[2]),
        })
        .collect();
    index.git(repo, &["update-index", "-z", "--index-info"], &cwd, Some(os(&back).as_encoded_bytes()))?;
    index.git(repo, &["write-tree"], &cwd, None)
}

/// What origin has, asked now: not what was meant to be pushed.
pub struct Remote {
    pub main: Option<String>,
    /// Name without `refs/heads/`, and commit.
    pub saved: BTreeMap<String, String>,
    /// Branches that others pushed there: what they hold is on origin too.
    pub others: Vec<String>,
}

pub fn remote(repo: &Repo) -> Result<Remote> {
    let fetched = talk(repo, &["fetch", "-q", "--prune", "origin"])?;
    let asked = talk(repo, &["ls-remote", "--heads", "origin"])?;
    if !fetched.status.success() || !asked.status.success() {
        let why = if fetched.status.success() { asked.stderr } else { fetched.stderr };
        return stop(format!("Not done: origin cannot be reached: {}", decode(&why).trim()));
    }
    let mut found = Remote { main: None, saved: BTreeMap::new(), others: Vec::new() };
    for (commit, full) in decode(&asked.stdout).lines().filter_map(|line| line.split_once('\t')) {
        let name = full.trim_start_matches("refs/heads/");
        if name == repo.main {
            found.main = Some(commit.to_string());
        } else if name.starts_with("unfinished/") {
            found.saved.insert(name.to_string(), commit.to_string());
        } else {
            found.others.push(commit.to_string());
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
    let saved = remote.saved.iter().filter(|(name, _)| *name != super::LIST).map(|(_, commit)| commit);
    let heads: Vec<&str> = remote.main.iter().chain(&remote.others).chain(saved).map(String::as_str).collect();
    within_any(repo, commit, &heads)
}

/// The bytes of a file or folder.
pub fn weight(path: &Path) -> u64 {
    let Ok(found) = fs::symlink_metadata(path) else { return 0 };
    if !found.is_dir() {
        return found.len();
    }
    fs::read_dir(path).into_iter().flatten().flatten().map(|entry| weight(&entry.path())).sum()
}

/// What git ignores in a folder, whole folders as one, with their sizes.
pub fn ignored(repo: &Repo, dir: &Path) -> Result<Vec<(String, u64)>> {
    let found = git(repo.caller, &["ls-files", "-z", "--others", "--ignored", "--exclude-standard", "--directory"], dir)?;
    Ok(found.split('\0').filter(|name| !name.is_empty()).map(|name| (name.to_string(), weight(&dir.join(os(name))))).collect())
}
