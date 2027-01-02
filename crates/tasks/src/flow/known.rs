//! What main fails with, remembered for each of its commits: a fault that is there already is nobody's, and is never looked
//! for twice. It goes by the files of a commit, as a bundle that lands makes a new commit of files that were checked before.

use serde_json::{json, Value};
use std::path::Path;

use crate::checks::{firsts, same};
use crate::copies::{git_ok, git_said};
use crate::repo::{now, Fields, Repo};
use crate::Result;

const FILE: &str = "main-fails.json";
/// So many commits are remembered.
const KEPT: usize = 60;

/// A line of a check without the folder that it ran in.
pub(super) fn plain(line: &str, folder: &Path) -> String {
    line.replace(&*folder.to_string_lossy(), "").trim().to_string()
}

/// Whether two lines say the same, whenever they were printed.
pub(super) fn alike(one: &str, other: &str) -> bool {
    same(one) == same(other)
}

/// Several looks as one: each was at other files.
pub(super) fn both(all: &[Value]) -> Value {
    let code = all.iter().map(|one| one.int("code")).find(|code| *code != 0).unwrap_or(0);
    let problems: serde_json::Map<String, Value> = all.iter().filter_map(|one| one["problems"].as_object()).flatten().map(|(kind, found)| (kind.clone(), found.clone())).collect();
    let ending: Vec<&Value> = all.iter().flat_map(|one| one.list("ending")).collect();
    json!({"code": code, "problems": problems, "ending": ending})
}

/// One commit, and what is known of it and of those before it.
pub(super) struct Main {
    commit: String,
    tree: String,
    all: Value,
}

fn load(repo: &Repo) -> Value {
    std::fs::read(repo.home.join(FILE)).ok().and_then(|said| serde_json::from_slice(&said).ok()).unwrap_or_else(|| json!([]))
}

impl Main {
    pub fn read(repo: &Repo, commit: &str) -> Result<Main> {
        let tree = git_said(repo.caller, &["rev-parse", &format!("{commit}^{{tree}}")], &repo.home)?;
        Ok(Main { commit: commit.into(), tree, all: load(repo) })
    }

    fn entry(&self) -> Option<&Value> {
        self.all.as_array()?.iter().find(|one| one.str("tree") == self.tree)
    }

    /// Whether it fails with this. None: nobody looked yet.
    pub fn fails(&self, line: &str) -> Option<bool> {
        self.entry()?["lines"][same(line)][0].as_bool()
    }

    /// Whether the mains before it failed with it, as the last one says of which that is known. For what the project cannot be
    /// asked about one by one.
    pub fn before(&self, repo: &Repo, line: &str) -> Result<Option<bool>> {
        let key = same(line);
        for one in self.all.as_array().into_iter().flatten().rev() {
            let Some(said) = one["lines"][&key][0].as_bool() else { continue };
            if self.after(repo, one)? {
                return Ok(Some(said));
            }
        }
        Ok(None)
    }

    /// Whether that commit, or the files it was made of, came to main before this one.
    fn after(&self, repo: &Repo, one: &Value) -> Result<bool> {
        if git_ok(repo.caller, &["merge-base", "--is-ancestor", one.str("commit"), &self.commit], &repo.home)? {
            return Ok(true);
        }
        // What a bundle lands is one new commit, with the files of the one that was checked.
        let trees = git_said(repo.caller, &["log", "--first-parent", "-n", "300", "--format=%T", &self.commit], &repo.home)?;
        Ok(trees.lines().any(|tree| tree == one.str("tree")))
    }

    /// All that it is known to fail with.
    pub fn faults(&self) -> Vec<String> {
        self.lines(|_| true, true)
    }

    /// Those of its faults that a check of these files would have met again.
    pub fn seen(&self, files: &[String], targeted: bool) -> Vec<String> {
        self.lines(|whole| !targeted || { let had = whole.strs("files"); !had.is_empty() && had.iter().all(|file| files.iter().any(|one| one == file)) }, !targeted)
    }

    fn lines(&self, of: impl Fn(&Value) -> bool, single: bool) -> Vec<String> {
        let Some(one) = self.entry() else { return Vec::new() };
        let mut all: Vec<String> = Vec::new();
        if single {
            all.extend(one["lines"].as_object().into_iter().flatten().filter(|(_, said)| said[0] == true).filter_map(|(_, said)| said[1].as_str()).map(String::from));
        }
        for line in one.list("wholes").iter().filter(|whole| of(whole)).flat_map(|whole| firsts(&whole["problems"])) {
            // One by one it was asked later, and more closely.
            if one["lines"][same(line)][0] != false && !all.iter().any(|known| alike(known, line)) {
                all.push(line.trim().into());
            }
        }
        all
    }

    /// What whole checks of it said that looked at these files, and the files that none of them looked at. Those of an earlier
    /// main count where only bundles landed since, which were all checked.
    pub fn whole(&self, repo: &Repo, check: &str, files: &[String]) -> Result<(Vec<Value>, Vec<String>)> {
        let book = repo.read()?;
        let (mut found, mut left) = (Vec::new(), files.to_vec());
        for one in self.all.as_array().into_iter().flatten().rev() {
            let own = one.str("tree") == self.tree;
            let useful: Vec<&Value> = one.list("wholes").iter().filter(|seen| seen.str("check") == check && seen.get("until").is_none_or(|until| own && until.as_f64() > Some(now()))).collect();
            if useful.is_empty() || !own && !self.only_landed(repo, &book, one.str("commit"))? {
                continue;
            }
            for seen in useful {
                let had = seen.strs("files");
                let much = left.len();
                left.retain(|file| !had.contains(&file.as_str()));
                if files.is_empty() && had.is_empty() || left.len() < much {
                    found.push(seen.clone());
                }
            }
            if !found.is_empty() && left.is_empty() {
                break;
            }
        }
        Ok((found, left))
    }

    fn only_landed(&self, repo: &Repo, book: &Value, from: &str) -> Result<bool> {
        if !git_ok(repo.caller, &["merge-base", "--is-ancestor", from, &self.commit], &repo.home)? {
            return Ok(false);
        }
        let since = git_said(repo.caller, &["rev-list", "--first-parent", &format!("{from}..{}", self.commit)], &repo.home)?;
        Ok(since.lines().all(|commit| book.list("events").iter().any(|event| event.str("kind") == "landed" && event.str("commit") == commit)))
    }

    /// Remembers this of it, for this and for all later commands.
    pub fn note(&mut self, repo: &Repo, lines: &[(String, bool)], whole: Option<Value>) -> Result<()> {
        if lines.is_empty() && whole.is_none() {
            return Ok(());
        }
        let _one = repo.lock("main-fails", "", None)?;
        let mut all = load(repo);
        let Some(list) = all.as_array_mut() else { return Ok(()) };
        let mut one = match list.iter().position(|one| one.str("tree") == self.tree) {
            Some(at) => list.remove(at),
            None => json!({"tree": self.tree, "commit": self.commit, "lines": {}}),
        };
        for (line, fails) in lines {
            one["lines"][same(line)] = json!([fails, line]);
        }
        if let Some(whole) = whole {
            let all = one.list_mut("wholes");
            all.retain(|old| old.get("until").is_none());
            all.push(whole);
        }
        list.push(one);
        let old = list.len().saturating_sub(KEPT);
        list.drain(..old);
        let beside = repo.home.join(format!("{FILE}.new"));
        std::fs::write(&beside, all.to_string())?;
        std::fs::rename(beside, repo.home.join(FILE))?;
        self.all = all;
        Ok(())
    }
}
