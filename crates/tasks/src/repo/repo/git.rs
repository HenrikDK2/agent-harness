//! Running git.

use std::fs::{self};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::Duration;
use crate::{stop, stopped, Caller, Result};
use super::*;

/// Personal settings that would stop or change what happens here.
pub const PLAIN: [&str; 4] = ["-c", "merge.ff=true", "-c", "commit.gpgsign=false"];

/// What the user alone can decide. All else is for the manager.
pub const ONLY: [(&str, &str); 6] = [
    ("login", "a login or key that only they have"),
    ("money", "it costs money"),
    ("publish", "something leaves this computer"),
    ("delete", "something of theirs is lost for good"),
    ("files", "their own open or unsaved files"),
    ("wish", "nothing they ever wrote or showed tells what they want"),
];

/// What git printed, whatever its exit code. `given` is its input.
pub fn git_with(caller: &Caller, args: &[&str], cwd: &Path, env: &[(&str, &str)], given: Option<&[u8]>) -> Result<Output> {
    // The project's hooks are for people. They run when main moves, not for the bookkeeping in the copies.
    // `push --verify`: the one push that asks for them.
    let asked = args.first() == Some(&"rev-parse") || args.contains(&"--ff-only") || args.first() == Some(&"push") && args.contains(&"--verify");
    let hooks: &[&str] = if asked { &[] } else { &["-c", "core.hooksPath=/dev/null"] };
    for attempt in 1.. {
        let mut command = caller.command("git");
        command.args(PLAIN).args(hooks).args(args.iter().map(|arg| os(arg))).current_dir(cwd);
        command.env("AGENT_TASK", "1").env("GIT_LITERAL_PATHSPECS", "1").env("GIT_OPTIONAL_LOCKS", "0");
        command.envs(env.iter().map(|(name, value)| (*name, os(value))));
        command.stdin(if given.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn()?;
        let pipe = child.stdin.take();
        // Written beside, or a long input and a long answer wait for each other.
        let run = std::thread::scope(|scope| {
            if let (Some(mut pipe), Some(given)) = (pipe, given) {
                scope.spawn(move || pipe.write_all(given));
            }
            child.wait_with_output()
        })?;
        stopped()?;
        // Another program that has the lock usually needs only a moment.
        if run.status.success() || attempt == 20 || !run.stderr.windows(10).any(|part| part == b"index.lock") {
            return Ok(run);
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    unreachable!()
}

/// What git printed, without the last line end. Python's `git(..., cwd=cwd)`.
pub fn git(caller: &Caller, args: &[&str], cwd: &Path) -> Result<String> {
    let run = git_fine(caller, args, cwd)?;
    if !run.status.success() {
        let said = if run.stderr.is_empty() { &run.stdout } else { &run.stderr };
        return stop(format!("git {} failed: {}", args.first().copied().unwrap_or_default(), decode(said).trim()));
    }
    Ok(decode(&run.stdout).trim_end_matches('\n').to_string())
}

/// Python's `git(..., fine=True)`.
pub fn git_fine(caller: &Caller, args: &[&str], cwd: &Path) -> Result<Output> {
    git_with(caller, args, cwd, &[], None)
}

/// File names from a git command, whatever characters they hold. A rename counts as both names.
pub fn names(caller: &Caller, args: &[&str], cwd: &Path) -> Result<Vec<String>> {
    let Some((&command, rest)) = args.split_first() else { return Ok(Vec::new()) };
    let renames: &[&str] = if matches!(command, "diff" | "show") { &["--no-renames"] } else { &[] };
    let all = [&[command, "-z"], renames, rest].concat();
    Ok(git(caller, &all, cwd)?.split('\0').filter(|name| !name.trim_matches('\n').is_empty()).map(String::from).collect())
}

/// Files with unsaved changes, new ones included. `only`: the paths to look at.
pub fn dirty(caller: &Caller, path: &Path, only: &[&str]) -> Result<Vec<String>> {
    let args = [&["status", "--porcelain", "-z", "-uall", "--no-renames", "--"], only].concat();
    Ok(git(caller, &args, path)?.split('\0').filter(|entry| !entry.is_empty()).map(|entry| entry.get(3..).unwrap_or_default().to_string()).collect())
}

/// Where git keeps a file of this one folder.
pub fn git_file(caller: &Caller, path: &Path, name: &str) -> Result<PathBuf> {
    let link = path.join(".git");
    let shared = name.starts_with("hooks/"); // The settings may move those.
    if !shared && link.is_dir() {
        return Ok(link.join(name));
    }
    if !shared && link.is_file() {
        if let Some(to) = decode(&fs::read(&link)?).trim().strip_prefix("gitdir: ") {
            return Ok(path.join(self::path(to)).join(name));
        }
    }
    Ok(self::path(&git(caller, &["rev-parse", "--path-format=absolute", "--git-path", name], path)?))
}

/// How a printed git command begins.
pub fn git_in(path: &Path) -> String {
    format!("git -C {}", quote(&text(path)))
}

/// `shlex.quote`.
pub fn quote(word: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || "@%_-+=:,./".contains(c);
    if !word.is_empty() && word.chars().all(safe) {
        word.into()
    } else {
        format!("'{}'", word.replace('\'', "'\"'\"'"))
    }
}
