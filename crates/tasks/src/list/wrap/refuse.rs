//! What the program cannot save safely: one line each, what, where and what to do. Nothing is pushed or removed while
//! one stands.

use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::files::{holds_large, secret_text, tag_objects, under};
use super::items::{Item, Kind};
use super::{base, folder, save, talk_in};
use crate::repo::{decode, git, git_fine, git_with, os, text, Repo};
use crate::Result;

pub fn all(repo: &Repo, book: &Value, items: &[Item], url: &str) -> Result<Vec<String>> {
    let mut found = Vec::new();
    let cwd = base(repo);
    let folders: Vec<&Item> = items.iter().filter(|item| matches!(item.kind, Kind::Main | Kind::Tree)).collect();

    // Where it goes is what was looked at, and is not lost with the folder.
    let urls = |push: &[&str]| git(repo.caller, &[&["remote", "get-url", "--all"][..], push, &["origin"]].concat(), &cwd);
    let (from, to) = (urls(&[])?, urls(&["--push"])?);
    // git's own rewriting (pushInsteadOf) names the same place another way; an address set for pushing may not.
    let set = |key: &str| -> Result<String> { Ok(decode(&git_fine(repo.caller, &["config", "--get-all", key], &cwd)?.stdout).trim().to_string()) };
    let other = set("remote.origin.pushurl")?;
    if to.lines().count() != 1 || from.lines().count() != 1 || !other.is_empty() && other != set("remote.origin.url")? {
        found.push(format!("origin: its push address is another than the one looked at, or there are several ({}). Keep one: git config --unset-all remote.origin.pushurl", to.replace('\n', ", ")));
    }
    if let Some(path) = folder(repo, url).and_then(|path| path.canonicalize().ok()) {
        let here = folders.iter().filter_map(|item| item.dir.clone()).chain([repo.home.parent().unwrap_or(&repo.home).to_path_buf(), repo.slots.clone()]);
        if here.filter_map(|dir| dir.canonicalize().ok()).any(|dir| path.starts_with(dir)) {
            found.push(format!("origin {}: it lies inside the project and would go with it. Move it elsewhere, then: git remote set-url origin ADDRESS", path.display()));
        }
    }

    let trees: BTreeSet<PathBuf> = folders.iter().filter_map(|item| item.dir.as_ref()?.canonicalize().ok()).collect();
    for item in &folders {
        let Some(dir) = &item.dir else { continue };
        let own = PathBuf::from(os(&git(repo.caller, &["rev-parse", "--absolute-git-dir"], dir)?));
        let signs = [("rebase-merge", "rebase"), ("rebase-apply", "rebase"), ("MERGE_HEAD", "merge"), ("CHERRY_PICK_HEAD", "cherry-pick"), ("REVERT_HEAD", "revert"), ("BISECT_LOG", "bisect")];
        let begun = signs.iter().find(|(file, _)| own.join(file).exists()).map(|(_, what)| *what);
        let begun = match begun {
            None if !git(repo.caller, &["ls-files", "-u"], dir)?.is_empty() => Some("conflict"),
            _ => begun,
        };
        if let Some(what) = begun {
            found.push(format!("{}: an unfinished {what}. Finish it or give it up, then save again", item.name));
        }
        let mut modules = Vec::new();
        hidden(repo, dir, &item.name, &mut modules, &mut found)?;
        // A repository of its own that git does not hold as a submodule.
        let status = git(repo.caller, &["status", "--porcelain", "-z", "-uall"], dir)?;
        modules.extend(status.split('\0').filter_map(|line| line.strip_prefix("?? ")).filter(|path| path.ends_with('/')).map(str::to_string));
        for path in modules {
            let inside = dir.join(os(&path));
            if inside.canonicalize().is_ok_and(|inside| trees.contains(&inside)) {
                continue; // A folder of this project's own.
            }
            if let Some(why) = module(repo, &inside)? {
                found.push(format!("{}: {path}: a repository of its own with {why}. Commit and push it there, then save again", item.name));
            }
        }
    }
    // Submodules that are not checked out here still have their commits in git's folder.
    let mut kept = vec![repo.home.parent().unwrap_or(&repo.home).join("modules")];
    while let Some(dir) = kept.pop() {
        if dir.join("HEAD").is_file() {
            // As a folder of its own: the one it was checked out in may be gone.
            let at = format!("--git-dir={}", text(&dir));
            if let Some(why) = lacks(repo, &[&at, "--work-tree=."], &dir)? {
                found.push(format!("{}: a submodule's repository with {why}. Push it from there", dir.display()));
            }
            kept.push(dir.join("modules"));
        } else {
            kept.extend(fs::read_dir(&dir).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.is_dir()));
        }
    }

    // A tag that restores to nothing.
    // All in one call: there may be thousands.
    let tags = git(repo.caller, &["for-each-ref", "--format=%(refname)%00%(objecttype)%00%(*objecttype)%00%(type)%00%(object)%00%(contents)%01", "refs/tags"], &cwd)?;
    for tag in tags.split('\u{1}') {
        let [name, kind, under, tags, object, message] = tag.trim_start_matches('\n').splitn(6, '\0').collect::<Vec<_>>()[..] else { continue };
        if kind != "commit" && under != "commit" {
            found.push(format!("{name}: a tag of a tree or a file, which cannot be saved. Delete it: git update-ref -d {name}"));
        } else if kind == "tag" {
            // Each tag object that goes up: also those that this one tags.
            let inner = if tags == "tag" { tag_objects(repo, object)? } else { Vec::new() };
            if secret_text(message.as_bytes()) || inner.iter().any(|(_, raw)| secret_text(raw)) {
                found.push(format!("{name}: its message looks like a secret. Make the tag again without it"));
            }
        }
    }
    large(repo, url, &mut found)?;
    let list = format!("{} {}", save::listed(book), book["wrapup"]["from"]);
    if secret_text(list.as_bytes()) {
        found.push("the task list: it holds what looks like a secret, and the list goes to origin. Take it out of .git/agent/tasks.json".into());
    }
    Ok(found)
}

/// Files that git was told not to look at, and that are not what it has. Also collects the submodules.
fn hidden(repo: &Repo, dir: &Path, name: &str, modules: &mut Vec<String>, found: &mut Vec<String>) -> Result<()> {
    let listed = git(repo.caller, &["ls-files", "-z", "-v", "-s"], dir)?;
    let sparse = git_fine(repo.caller, &["config", "--bool", "core.sparseCheckout"], dir)?.stdout.starts_with(b"true");
    for (about, path) in listed.split('\0').filter_map(|line| line.split_once('\t')) {
        let words: Vec<&str> = about.split(' ').collect();
        let [flag, mode, sum, ..] = words[..] else { continue };
        if mode == "160000" {
            modules.push(path.to_string());
        }
        let skipped = flag.eq_ignore_ascii_case("s");
        if mode == "160000" || !(skipped || flag.chars().all(|c| c.is_ascii_lowercase())) {
            continue;
        }
        let file = dir.join(os(path));
        let now = match fs::symlink_metadata(&file) {
            Err(_) if flag == "S" && sparse => continue,
            Err(_) => String::new(),
            Ok(it) if it.is_symlink() => {
                let was = git(repo.caller, &["cat-file", "blob", sum], dir)?;
                if fs::read_link(&file).is_ok_and(|link| link == Path::new(&os(&was))) { sum.to_string() } else { String::new() }
            }
            Ok(_) => git(repo.caller, &["hash-object", &format!("--path={path}"), &text(&file)], dir)?,
        };
        if now != sum {
            found.push(format!("{name}: {path}: changed, but git was told not to look. git update-index --no-assume-unchanged --no-skip-worktree -- {path}, then save again"));
        }
    }
    Ok(())
}

/// What a repository has, checked out or not, that its own origin lacks. `at`: tells git which one.
fn lacks(repo: &Repo, at: &[&str], dir: &Path) -> Result<Option<&'static str>> {
    let run = |args: &[&str]| git(repo.caller, &[at, args].concat(), dir);
    if git_fine(repo.caller, &[at, &["rev-parse", "-q", "--verify", "refs/stash"]].concat(), dir)?.status.success() {
        return Ok(Some("a stash"));
    }
    let fetched = talk_in(repo, &[at, &["fetch", "-q", "--no-tags", "--no-prune", "origin"]].concat(), dir)?;
    let asked = talk_in(repo, &[at, &["ls-remote", "--heads", "--tags", "origin"]].concat(), dir)?;
    if !fetched.status.success() || !asked.status.success() {
        return Ok(Some("no origin that can be asked"));
    }
    let said = decode(&asked.stdout);
    // On its input: there may be more of them than a command can hold.
    let had: String = said.lines().filter_map(|line| line.split_once('\t')).map(|(commit, _)| format!("^{commit}\n")).collect();
    let only = git_with(repo.caller, &[at, &["rev-list", "--max-count=1", "--ignore-missing", "--stdin", "HEAD", "--branches", "--tags"]].concat(), dir, &[], Some(had.as_bytes()))?;
    if !only.status.success() || !only.stdout.is_empty() {
        return Ok(Some("commits that its origin lacks"));
    }
    let there: BTreeSet<&str> = said.lines().collect();
    let tags = run(&["for-each-ref", "--format=%(objectname)%09%(refname)", "refs/tags"])?;
    Ok(tags.lines().any(|tag| !there.contains(tag)).then_some("a tag that its origin lacks"))
}

/// What a repository inside has that is not on its own origin.
fn module(repo: &Repo, dir: &Path) -> Result<Option<&'static str>> {
    if !dir.join(".git").exists() {
        return Ok(None);
    }
    if !git(repo.caller, &["status", "--porcelain"], dir)?.is_empty() {
        return Ok(Some("changes that are not committed"));
    }
    if let Some(why) = lacks(repo, &[], dir)? {
        return Ok(Some(why));
    }
    let listed = git(repo.caller, &["ls-files", "-s", "-z"], dir)?;
    for (_, path) in listed.split('\0').filter_map(|line| line.split_once('\t')).filter(|(about, _)| about.starts_with("160000")) {
        if let Some(why) = module(repo, &dir.join(os(path)))? {
            return Ok(Some(why));
        }
    }
    Ok(None)
}

/// Content of git LFS that is here, and that origin does not show: whatever names it, a branch or a rule of this clone.
fn large(repo: &Repo, url: &str, found: &mut Vec<String>) -> Result<()> {
    let set = git_fine(repo.caller, &["config", "--get", "lfs.storage"], &base(repo))?;
    let set = decode(&set.stdout);
    let store = repo.home.parent().unwrap_or(&repo.home).join(os(if set.trim().is_empty() { "lfs" } else { set.trim() })).join("objects");
    let origin = folder(repo, url);
    let (mut files, mut empty, mut repos) = (Vec::new(), Vec::new(), Vec::new());
    under("objects", &store, &mut files, &mut empty, &mut repos);
    let lost: Vec<&str> = files.iter().filter_map(|(name, _)| name.rsplit('/').next()).filter(|sum| sum.len() == 64 && !holds_large(origin.as_deref(), sum)).collect();
    if let Some(first) = lost.first() {
        let how = if origin.is_some() { "git lfs push origin --all" } else { "wrap-up cannot look into a hosted origin: upload them (git lfs push origin --all), check there that they are, then delete the folder yourself; wrap-up will not call it ready" };
        found.push(format!("{} files of git LFS ({first}): origin does not show their content. {how}", lost.len()));
    }
    Ok(())
}
