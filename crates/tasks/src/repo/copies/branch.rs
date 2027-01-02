//! Git in a copy: what is unfinished there, and how it is kept.

use std::path::Path;

use crate::repo::{decode, dirty, git, git_file, git_fine, git_with, names, text};
use crate::{stop, Caller, Result};

/// The last lines, indented. 12 where Python says nothing.
pub fn tail(text: &str, lines: usize) -> String {
    let kept: Vec<String> = text.split(['\n', '\r']).filter(|line| !line.trim().is_empty()).map(|line| line.chars().take(220).collect()).collect();
    let from = kept.len().saturating_sub(lines);
    kept[from..].iter().map(|line| format!("  {line}")).collect::<Vec<_>>().join("\n")
}

/// Git with more in its environment or on its input, and a refusal when it fails.
pub(crate) fn git_given(caller: &Caller, args: &[&str], cwd: &Path, env: &[(&str, &str)], given: Option<&[u8]>) -> Result<String> {
    let run = git_with(caller, args, cwd, env, given)?;
    if !run.status.success() {
        let said = if run.stderr.is_empty() { &run.stdout } else { &run.stderr };
        return stop(format!("git {} failed: {}", args[0], decode(said).trim()));
    }
    Ok(decode(&run.stdout).trim_end_matches('\n').to_string())
}

/// Whether git ends with 0.
pub(crate) fn git_ok(caller: &Caller, args: &[&str], cwd: &Path) -> Result<bool> {
    Ok(git_fine(caller, args, cwd)?.status.success())
}

/// What git printed, also when it failed, without the blanks around it.
pub(crate) fn git_said(caller: &Caller, args: &[&str], cwd: &Path) -> Result<String> {
    Ok(decode(&git_fine(caller, args, cwd)?.stdout).trim().to_string())
}

/// The name itself, or with the first free number behind it.
pub fn unused(caller: &Caller, name: &str, cwd: &Path) -> Result<String> {
    let (mut number, mut free) = (1, name.to_string());
    while git_ok(caller, &["rev-parse", "-q", "--verify", &format!("refs/heads/{free}")], cwd)? {
        number += 1;
        free = format!("{name}-{number}");
    }
    Ok(free)
}

pub fn conflicts(caller: &Caller, path: &Path) -> Result<Vec<String>> {
    names(caller, &["diff", "--name-only", "--diff-filter=U"], path)
}

/// The git operation that is half done in a folder, if any.
pub fn unfinished(caller: &Caller, path: &Path) -> Result<String> {
    let steps = [("MERGE_HEAD", "merge"), ("rebase-merge", "rebase"), ("rebase-apply", "rebase"), ("CHERRY_PICK_HEAD", "cherry-pick"), ("REVERT_HEAD", "revert"), ("BISECT_START", "bisect")];
    for (file, name) in steps {
        if git_file(caller, path, file)?.exists() {
            return Ok(name.into());
        }
    }
    Ok(String::new())
}

/// Keep a half-made merge on a branch of its own. The work itself goes back to before it.
fn undo_half(caller: &Caller, path: &Path, name: &str, branch: &str) -> Result<()> {
    let operation = unfinished(caller, path)?;
    if operation.is_empty() {
        return Ok(());
    }
    let file = git_file(caller, path, "agent-index")?;
    let file = text(&file);
    let index = [("GIT_INDEX_FILE", file.as_str())];
    git_given(caller, &["read-tree", "HEAD"], path, &index, None)?;
    git_given(caller, &["add", "-A"], path, &index, None)?;
    let written = git_given(caller, &["write-tree"], path, &index, None)?;
    let commit = git(caller, &["commit-tree", &written, "-p", "HEAD", "-m", &format!("Half a {operation}: {name}")], path)?;
    let free = unused(caller, &format!("{branch}-half-merged"), path)?;
    git(caller, &["branch", &free, &commit], path)?;
    git(caller, &[&operation, if operation == "bisect" { "reset" } else { "--abort" }], path)?;
    Ok(())
}

/// Commit whatever is unfinished in a copy, so nothing is ever lost.
pub(crate) fn save_leftovers(caller: &Caller, path: &Path, name: &str, branch: &str) -> Result<()> {
    undo_half(caller, path, name, branch)?;
    if !dirty(caller, path, &[])?.is_empty() {
        git(caller, &["add", "-A", "--sparse"], path)?;
        let left = names(caller, &["diff", "--name-only", "--ignore-submodules=none"], path)?;
        if !left.is_empty() {
            return stop(format!("Unsaved work inside {}, which is a repository of its own", left.join(", ")));
        }
        git(caller, &["commit", "-q", "--no-verify", "--allow-empty", "-m", &format!("Unfinished: {name}")], path)?;
        if git(caller, &["branch", "--show-current"], path)?.is_empty() {
            let free = unused(caller, branch, path)?;
            git(caller, &["branch", &free], path)?;
        }
    }
    if git_file(caller, path, "sequencer")?.exists() {
        // Else the next task here cannot pick commits.
        git_fine(caller, &["cherry-pick", "--quit"], path)?;
    }
    Ok(())
}
