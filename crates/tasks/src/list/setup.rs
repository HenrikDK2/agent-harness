//! Setting up a repository: its settings, and the hook that keeps agents from changing main directly.

use agent_base::provider::ALL;
use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::copies::unfinished;
use super::repo::{git, git_file, git_fine, Config, Fields, Repo, CONFIG};
use super::{stop, Args, Error, Result};

const CHECKS: [(&str, &str); 9] = [
    ("Cargo.toml", "cargo test --quiet --no-fail-fast"),
    ("go.mod", "go test ./..."),
    ("pyproject.toml", "python3 -m pytest -q"),
    ("pom.xml", "mvn -q -fae test"),
    ("mix.exs", "mix test"),
    ("build.gradle", "./gradlew test --continue"),
    ("build.gradle.kts", "./gradlew test --continue"),
    ("spec/spec_helper.rb", "bundle exec rspec"),
    ("test/test_helper.rb", "bundle exec rake test"),
];
/// A new copy has no packages yet. Later ones get them again only when the list has changed.
const PACKAGES: [(&str, &str); 3] = [
    ("package-lock.json", "{ [ node_modules/.package-lock.json -nt package-lock.json ] || npm ci; } && npm test"),
    ("pnpm-lock.yaml", "pnpm install --frozen-lockfile && pnpm test"),
    ("yarn.lock", "yarn install --frozen-lockfile && yarn test"),
];
/// The hook for this branch. It stops an agent of any provider.
fn hook_for(main: &str) -> String {
    let agents = ALL.map(|app| format!("${{{}:-}}", app.agent_var())).concat();
    HOOK.replace("AGENTS", &agents).replace("MAIN", main)
}
const HOOK: &str = r#"#!/bin/sh
# agent task: agents change MAIN only through `agent task done`. People are never stopped.
[ "$1" = prepared ] && [ -z "${AGENT_TASK:-}" ] && [ -n "${T3CODE_THREAD_ID:-}AGENTS" ] || exit 0
while read -r old new ref; do
    [ "$ref" = "refs/heads/MAIN" ] || continue
    case $new in *[!0]*) ;; *) continue ;; esac
    was=$(git rev-parse -q --verify "$ref")
    [ "$new" = "$was" ] && continue
    # Work that a server already has may be pulled. Going back to it would drop what is only here.
    git merge-base --is-ancestor "${was:-$new}" "$new" && [ -n "$(git branch -r --contains "$new" 2>/dev/null)" ] && continue
    echo 'Not allowed: agents change MAIN with `agent task done`. Run `agent task` to see how.' >&2
    echo 'Leave all files as they are, also if this changed some, and report it. They may hold work of the user.' >&2
    exit 1
done
"#;

fn guess_check(root: &Path) -> String {
    let package = root.join("package.json");
    if package.is_file() {
        let found: Option<Value> = fs::read_to_string(&package).ok().and_then(|text| serde_json::from_str(&text).ok());
        let test = found.as_ref().and_then(Value::as_object).and_then(|found| match found.get("scripts") {
            None => Some(""),
            Some(scripts) => scripts.as_object().map(|scripts| scripts.get("test").and_then(Value::as_str).unwrap_or("")),
        });
        if test.is_some_and(|test| !test.is_empty() && !test.contains("no test specified")) {
            return PACKAGES.iter().find(|(name, _)| root.join(name).is_file()).map_or("npm test", |(_, command)| command).into();
        }
    }
    if let Some((_, command)) = CHECKS.iter().find(|(name, _)| root.join(name).is_file()) {
        return (*command).into();
    }
    let file = root.join("Makefile");
    let text = if file.is_file() { String::from_utf8_lossy(&fs::read(file).unwrap_or_default()).into_owned() } else { String::new() };
    ["check", "test"]
        .iter()
        .find(|name| text.split('\n').any(|line| line.strip_prefix(**name).is_some_and(|rest| rest.starts_with(':'))))
        .map_or(String::new(), |name| format!("make {name}"))
}

/// `agent task init`.
pub fn init(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    if args.shared {
        repo.change(|book| {
            book["shared"] = true.into();
            Ok(())
        })?;
        caller.say("Noted: all agents here have the same ID. Never let a worker judge its own work. Now run: agent task");
        return Ok(());
    }
    let branch = args.main.as_deref().filter(|branch| !branch.is_empty());
    let fresh;
    let mut repo = repo;
    if let Some(branch) = branch {
        let has = |name: String| Ok::<_, crate::Error>(git_fine(caller, &["rev-parse", "-q", "--verify", &name], &caller.folder)?.status.success());
        if !has(format!("refs/heads/{branch}"))? {
            // Only origin has it, as in a fresh clone.
            if !has(format!("refs/remotes/origin/{branch}"))? {
                return stop(format!("There is no branch {branch}."));
            }
            git(caller, &["branch", "-q", branch, &format!("refs/remotes/origin/{branch}")], &caller.folder)?;
        }
        let begun = repo.change(|book| {
            Ok(book
                .list("tasks")
                .iter()
                .filter(|task| task.is("tries") && (task.is("see") || !matches!(task.str("state"), "judging" | "accepted" | "dropped")))
                .map(|task| task.text("id"))
                .collect::<Vec<_>>())
        })?;
        if !begun.is_empty() && branch != repo.main {
            return stop(format!("Work on {} began on {}, and would take all of {} along to {branch}. Finish or drop that first.", begun.join(", "), repo.main, repo.main));
        }
        fs::write(repo.home.join("main"), branch)?;
        fresh = Repo::open(caller)?;
        repo = &fresh;
        if repo.main != branch {
            return stop(format!("{CONFIG} says main = \"{}\", and that counts. Change it there.", repo.main));
        }
        repo.change(|book| {
            if book.str("paused").contains("init --main") {
                book["paused"] = "".into();
            }
            Ok(())
        })?;
        caller.say(format!("Finished work now goes to {branch}."));
    }
    let root = repo.checkout().unwrap_or_else(|| repo.here.clone());
    let file = root.join(CONFIG);
    fs::create_dir_all(&repo.home)?;
    fs::write(repo.home.join("main"), &repo.main)?;
    let main = &repo.main;
    if !repo.known.get() {
        let guess = guess_check(&root);
        let defaults = Config::default();
        // Writing to a link would write wherever it points.
        if file.is_symlink() {
            return super::stop(format!("{CONFIG} is a link to a file that is not there. Remove it, or make that file, then run `agent task init` again."));
        }
        fs::write(
            &file,
            format!(
                r#"# How agents work here. They start with: agent task
# Must pass before work reaches {main}. Any command. {{files}} becomes the changed files, deleted ones too.
check = {check}
# quick = "COMMAND {{files}}": optional, under 60 s at `done`. Keeps fixes to changed files and reports new faults there.
# again = "COMMAND {{problems}}": optional. Checks only these lines, one argument each.
# For each line print it again if it still fails, or print "ok: LINE" if it passes.
# Matching problem lines are style faults: `quick` sends new ones back at `done`, but they do not stop a landing. Set this only when your check goes on after style faults and still runs the tests.
# style = "REGEX"
# A larger check of everything. It runs once a day in the background, without an agent. What it finds becomes a task.
daily = ""
# Workers at the same time.
workers = {workers}
# A check or proof that takes longer is stopped.
timeout_minutes = {timeout}
# Folders edited straight in the main checkout, for content you watch live.
direct = []
# Folders and files that people see, such as models, pictures and styles. A change there needs pictures and the yes of two judges before it lands, whatever kind of task it is.
seen = []
# true: `done` only hands work in, and one builder in the background checks all that waits together. For checks that take minutes.
queue = false
# The most that the harness keeps on this computer, of all projects together, in GB: copies of the code with their builds,
# scratch folders and temporary files. Without it: a tenth of the disk, at most 100, and less while the disk is nearly full.
# Where projects say different numbers, the largest counts.
# cache_gb = 100
"#,
                check = serde_json::to_string(&guess)?,
                workers = defaults.workers,
                timeout = defaults.timeout_minutes,
            ),
        )?;
        fs::write(repo.home.join("settings.toml"), fs::read(&file)?)?;
        let has = if guess.is_empty() { "It has no check yet. A worker gets the task to find one, or in a new project the first code brings it.".into() } else { format!("Its check is `{guess}`.") };
        caller.say(format!("Wrote {}. {has}", file.display()));
        let open = git(caller, &["branch", "--show-current"], &repo.here)?;
        if open.is_empty() || &open == main {
            save(repo, &root)?;
        } else {
            // The answer saves them.
            let paused = format!(
                "Finished work would go to {main}, but {open} is open. Ask the user which one it should be, then run agent task init --main {open}   or   agent task init --main {main}"
            );
            repo.change(|book| {
                book["paused"] = paused.as_str().into();
                Ok(())
            })?;
            caller.say(format!("Paused: {paused}"));
        }
    } else if branch.is_some() && file.is_file() && !git_fine(caller, &["cat-file", "-e", &format!("{main}:{CONFIG}")], &caller.folder)?.status.success() {
        save(repo, &root)?;
    }
    install_hook(repo, &root)?;
    caller.say("Does the check build something? Then it uses the quick build, and the optimized one is for a release only.");
    caller.say("Ready. Now run: agent task");
    Ok(())
}

/// Commit the new settings. Nothing else is touched.
fn save(repo: &Repo, root: &Path) -> Result<()> {
    let caller = repo.caller;
    let commit = || -> Result<bool> {
        if repo.checkout().is_none() || !unfinished(caller, root)?.is_empty() {
            return Ok(false);
        }
        git(caller, &["add", "--", CONFIG], root)?;
        git(caller, &["commit", "-q", "--no-verify", "-m", "Settings for agent task", "--only", "--", CONFIG], root)?;
        Ok(true)
    };
    match commit() {
        Ok(true) => return Ok(()),
        Ok(false) => {}
        Err(Error::Stop(why)) => caller.say(why),
        Err(why) => return Err(why),
    }
    caller.say(format!("Ask the user to commit {CONFIG} on {}. It already counts here.", repo.main));
    Ok(())
}

fn hook_file(repo: &Repo) -> PathBuf {
    repo.home.parent().unwrap_or(&repo.home).join("hooks").join("reference-transaction")
}

/// `Path.resolve`: as far as it exists, and the rest as written.
fn resolve(path: &Path) -> PathBuf {
    if let Ok(real) = path.canonicalize() {
        return real;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => resolve(parent).join(name),
        _ => path.into(),
    }
}

/// Whether git takes its hooks from where ours goes.
fn git_looks_there(repo: &Repo, root: &Path, hook: &Path) -> Result<bool> {
    Ok(resolve(&git_file(repo.caller, root, "hooks/reference-transaction")?) == resolve(hook))
}

fn ours(hook: &Path) -> Result<bool> {
    Ok(String::from_utf8_lossy(&fs::read(hook)?).contains("agent task"))
}

/// Put the hook on first use, and replace an older one.
pub fn protect(repo: &Repo) -> Result<()> {
    let (root, hook) = (repo.checkout().unwrap_or_else(|| repo.here.clone()), hook_file(repo));
    if !repo.known.get() || hook.exists() && String::from_utf8_lossy(&fs::read(&hook)?) == hook_for(&repo.main) {
        return Ok(());
    }
    if (!hook.exists() || ours(&hook)?) && git_looks_there(repo, &root, &hook)? {
        install_hook(repo, &root)?;
    }
    Ok(())
}

fn install_hook(repo: &Repo, root: &Path) -> Result<()> {
    let (hook, main) = (hook_file(repo), &repo.main);
    if !git_looks_there(repo, root, &hook)? {
        repo.caller.say(format!("Git's hooks are set to another folder (core.hooksPath), so nothing stops agents from changing {main} directly."));
    } else if hook.exists() && !ours(&hook)? {
        repo.caller.say(format!("{} already exists, so nothing stops agents from changing {main} directly.", hook.display()));
    } else {
        fs::create_dir_all(hook.parent().unwrap_or(&repo.home))?;
        fs::write(&hook, hook_for(main))?;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755))?;
        repo.caller.say(format!("Agents in T3 Code and Claude Code can now change {main} only with `agent task done`. Others are only told so."));
    }
    Ok(())
}
