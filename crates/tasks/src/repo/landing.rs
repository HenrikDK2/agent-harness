//! Bringing finished work to main: merged, checked, proven, and never over someone's unsaved edits.

use regex::{Regex, RegexBuilder};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::process::Output;

use super::checks::{check, checking_files, fingerprint, remark, rewritten, rules_changed, take_proof, tell_made, wait_for_repair};
use super::copies::{
    behind_link, conflicts, fresh_submodules, git_given, git_ok, git_said, ignored, marked, no_link_on_the_way, origin, put_back, release, set_apart, submodules, unfinished, unused,
    with_live_files, within,
};
use super::repo::{
    decode, dirty, event, find, find_mut, git, git_file, git_fine, git_in, git_with, moved_on, names, now, parse_config, path as named, quote, repairing, short, text, Fields, Lock, Repo,
    CONFIG,
};
use super::results::page;
use super::workflows::flow;
use super::{stop, Caller, Error, Result};

fn secret(name: &str) -> bool {
    let starts = [0].into_iter().chain(name.match_indices('/').map(|(at, _)| at + 1));
    let key = [".pem", ".p12", ".key"].iter().any(|end| name.ends_with(end));
    key || starts.map(|at| &name[at..]).any(|rest| {
        let env = rest == ".env" || rest.strip_prefix(".env.").is_some_and(|kind| !kind.starts_with("example") && !kind.starts_with("sample"));
        env || ["credentials.json", "id_rsa", "id_ed25519"].contains(&rest)
    })
}

/// `shlex.join`.
fn quoted(words: &[String]) -> String {
    words.iter().map(|word| quote(word)).collect::<Vec<_>>().join(" ")
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|each| each.to_string()).collect()
}

// ---------------------------------------------------------------- files edited straight in the main checkout

/// {name: [mode, object]} of the files as they are now, stored in git. A deleted file has no object.
pub fn blobs(caller: &Caller, folder: &Path, files: &[String]) -> Result<Map<String, Value>> {
    let mut found = Map::new();
    for name in files {
        let file = folder.join(named(name));
        let entry = if behind_link(folder, name) {
            json!(["", ""])
        } else if file.is_symlink() {
            let to = fs::read_link(&file)?;
            json!(["120000", git_given(caller, &["hash-object", "-w", "--stdin"], folder, &[], Some(to.as_os_str().as_bytes()))?])
        } else if file.is_file() {
            let path = CString::new(file.as_os_str().as_bytes()).map_err(|why| Error::Fault(why.to_string()))?;
            let mode = if unsafe { libc::access(path.as_ptr(), libc::X_OK) } == 0 { "100755" } else { "100644" };
            json!([mode, git(caller, &["hash-object", "-w", "--", name], folder)?])
        } else {
            json!(["", ""])
        };
        found.insert(name.clone(), entry);
    }
    Ok(found)
}

fn direct_dirty(repo: &Repo, checkout: &Path) -> Result<Vec<String>> {
    let direct = repo.config().direct.clone();
    let folders: Vec<&str> = direct.iter().map(String::as_str).collect();
    dirty(repo.caller, checkout, &folders)
}

/// The unsaved edits that exist in the live folders before a task begins, so they are never taken for its work.
pub fn live_edits(repo: &Repo) -> Result<Map<String, Value>> {
    let Some(checkout) = repo.checkout() else { return Ok(Map::new()) };
    if repo.config().direct.is_empty() {
        return Ok(Map::new());
    }
    let mut files = direct_dirty(repo, &checkout)?;
    files.retain(|name| !checkout.join(named(name)).join(".git").exists());
    blobs(repo.caller, &checkout, &files)
}

/// The number this worker was given. After a second start it is 3.2, and then 3 alone is refused.
fn called(task: &Value) -> String {
    if task.is("called") {
        task.text("called")
    } else {
        task.text("id")
    }
}

/// `os.path.abspath`: without `.` and `..`, by the words alone.
fn normal(path: &Path) -> PathBuf {
    let mut found = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                found.pop();
            }
            other => found.push(other),
        }
    }
    found
}

/// `os.path.relpath`.
fn relative(path: &Path, base: &Path) -> String {
    let (path, base) = (normal(path), normal(base));
    let (path, base): (Vec<_>, Vec<_>) = (path.components().collect(), base.components().collect());
    let shared = path.iter().zip(&base).take_while(|(a, b)| a == b).count();
    let found: PathBuf = base[shared..].iter().map(|_| Component::ParentDir).chain(path[shared..].iter().copied()).collect();
    if found.as_os_str().is_empty() {
        ".".into()
    } else {
        text(&found)
    }
}

/// The last time this try began.
fn last_start(task: &Value) -> f64 {
    task.list("tries").last().map_or(0.0, |last| last.num("at"))
}

fn first_start(task: &Value) -> f64 {
    task.list("tries").first().map_or(0.0, |first| first.num("at"))
}

/// The files under the live folders that this task changed, from the names the worker gave, now or before it had to wait.
pub fn live_files(repo: &Repo, task: &mut Value, given: &[String], resumed: bool) -> Result<Vec<String>> {
    let caller = repo.caller;
    let Some(checkout) = repo.checkout() else {
        if given.is_empty() {
            return Ok(Vec::new());
        }
        return stop(format!(
            "{0} is not checked out anywhere now, and this task's live files belong there. The user must open it first: agent task ask {1} \"Please check out {0} again, with your unsaved files.\" --only files",
            repo.main,
            called(task)
        ));
    };
    let mut found: Vec<String> = Vec::new();
    for spoken in given {
        let meant = if repo.here == checkout { caller.path(named(spoken)) } else { checkout.join(named(spoken)) };
        let name = relative(&meant, &checkout);
        let direct = repo.config().direct.clone();
        let inside_direct = direct.iter().any(|folder| {
            let folder = folder.trim_end_matches('/');
            name == folder || name.starts_with(&format!("{folder}/"))
        });
        let slot = repo.slot(task.text("slot"));
        if !inside_direct {
            if !checkout.join(named(&name)).exists() && !slot.join(named(&name)).exists() {
                return stop(format!("There is no file {name}. Is it part of the message? Put all of that in quotes: agent task done {} \"WHAT CHANGED\"", called(task)));
            }
            let folders = if direct.is_empty() { format!("nothing, as {CONFIG} lists no `direct` folders") } else { direct.join(", ") };
            return stop(format!("{name} belongs in your own copy, which `done` takes whole. Name only files under: {folders}"));
        }
        let spelled = named(&name);
        let inside = spelled.ancestors().find(|each| each.file_name().is_some() && checkout.join(each).join(".git").exists());
        if let Some(inside) = inside {
            return stop(format!(
                "{0} is a repository of its own, so `done` takes nothing from there. Undo your own edits there, and make them in your own copy instead, in {1}. Commit and push it there. Then run `done` without that name.",
                text(inside),
                text(&slot.join(inside))
            ));
        }
        let changed = dirty(caller, &checkout, &[&name])?;
        let file = checkout.join(&spelled);
        // Also a folder that is gone.
        if !changed.contains(&name) && (!changed.is_empty() || file.is_dir() && !file.is_symlink()) {
            let there: Vec<String> = changed.iter().take(60).map(|each| quote(each)).collect();
            return stop(format!("{name} is a folder, and others may work in it. Name each file you changed. Changed there now:\n  {}", there.join("\n  ")));
        }
        if changed.is_empty() {
            let literal = [("GIT_LITERAL_PATHSPECS", "0")];
            if file.is_file() && git_with(caller, &["check-ignore", "-q", "--", &name], &checkout, &literal, None)?.status.success() {
                return stop(format!(
                    "Git ignores {name}, so it will not land. Part of the work? {} add -f {}\nThen run the same `done` again. Not part of it? Leave that name out.",
                    git_in(&checkout),
                    quote(&name)
                ));
            }
            if landed_files(repo, &landed(repo, task, Some(last_start(task)))?)?.contains(&name) {
                continue; // An earlier `done` was cut off after landing.
            }
            let since = if task.is("finished") && task.is("waited") { task.num("waited") } else { first_start(task) };
            if !git(caller, &["log", "-1", "--format=%h", &format!("--since=@{}", since as i64), &repo.main, "--", &name], &checkout)?.is_empty() {
                task.list_mut("by_people").push(name.clone().into()); // Committed since the task began, by the user or with another task.
                continue;
            }
            let kept = task.get("blobs").and_then(|blobs| blobs.get(&name)).and_then(|kept| kept[1].as_str());
            let other = kept.map_or(String::new(), |object| format!(" Someone else did? The version of this task: git show {object}\nAsk if it is still wanted: agent task ask {} \"...\"", called(task)));
            return stop(format!("{name} has no changes in {}. Did you undo them yourself? Then leave that name out.{other}", text(&checkout)));
        }
        let one = std::slice::from_ref(&name);
        if resumed {
            if let Some(saved) = task.get("blobs").and_then(|blobs| blobs.get(&name)) {
                if blobs(caller, &checkout, one)?.get(&name) != Some(saved) {
                    return stop(format!(
                        "{name} was changed again while this work waited, maybe by someone who is not done. The version of this task: git show {}\nCompare. Was that you, or may all of it land? agent task done {1} \"WHAT CHANGED\" {2}\nNot sure? agent task ask {1} \"...\"",
                        saved[1].as_str().unwrap_or(""),
                        called(task),
                        quoted(given)
                    ));
                }
            }
        }
        if let Some(before) = task.get("live").and_then(|live| live.get(&name)) {
            if blobs(caller, &checkout, one)?.get(&name) == Some(before) {
                return stop(format!("{name} has not changed since this task began. Those edits are someone else's."));
            }
        }
        found.push(name);
    }
    let secrets: Vec<&str> = found.iter().map(String::as_str).filter(|name| secret(name)).collect();
    if !secrets.is_empty() {
        return stop(format!("These look like secrets: {}. Leave them out.", secrets.join(", ")));
    }
    let mut seen = BTreeSet::new();
    found.retain(|name| seen.insert(name.clone()));
    Ok(found)
}

/// Take what was already unsaved when the task began out of the live files in the copy, so that it stays unsaved.
/// Not where the task changed the same lines. Those files keep both.
fn leave_out_earlier(repo: &Repo, task: &Value, path: &Path, live: &[String]) -> Result<Vec<String>> {
    let caller = repo.caller;
    let (mut mixed, mut own) = (Vec::new(), Map::new());
    for (name, now) in blobs(caller, path, live)? {
        let old = task.get("live").and_then(|live| live.get(&name)).unwrap_or(&now).clone();
        let main = json!(saved(caller, path, &name)?);
        if old == now || old == main {
            continue;
        }
        let (mode, object) = (|at: usize| now[at].as_str().unwrap_or(""), |of: &Value| of[1].as_str().unwrap_or("").to_string());
        let (new, before, there) = (object(&now), object(&old), object(&main));
        let link = [&now, &old, &main].iter().any(|each| each[0] == "120000");
        let merged = if !new.is_empty() && !before.is_empty() && !there.is_empty() && !link {
            Some(git_fine(caller, &["merge-file", "--object-id", &new, &before, &there], path)?)
        } else {
            None
        };
        match merged {
            Some(merged) if merged.status.success() => {
                own.insert(name, json!([mode(0), decode(&merged.stdout).trim()]));
            }
            _ => mixed.push(name),
        }
    }
    if !own.is_empty() {
        tree(caller, path, "HEAD", &own)?;
        let index = git_file(caller, path, "agent-index")?;
        let mut args = vec!["checkout-index", "-f", "--"];
        args.extend(own.keys().map(String::as_str));
        git_given(caller, &args, path, &[("GIT_INDEX_FILE", &text(&index))], None)?;
    }
    Ok(mixed)
}

/// Files in the live folders that changed during this task, but that the worker did not name.
pub fn unnamed(repo: &Repo, task: &Value, live: &[String]) -> Result<Vec<String>> {
    let before = task.get("live");
    let book = repo.read()?;
    let handed: Vec<&Value> = book.list("tasks").iter().filter(|each| each.is("handed") && each.str("state") != "dropped").map(|each| &each["handed"]).collect();
    Ok(live_edits(repo)?
        .into_iter()
        .filter(|(name, blob)| !live.contains(name) && before.and_then(|before| before.get(name)) != Some(blob) && !handed.iter().any(|each| each.get(name) == Some(blob)))
        .map(|(name, _)| name)
        .collect())
}

/// Put the live files in the task's branch too, for the builder. They stay as they are in the main checkout. False if others' unsaved edits are in the same lines.
pub fn take_live(repo: &Repo, task: &Value, path: &Path, message: &str, live: &[String]) -> Result<bool> {
    let caller = repo.caller;
    look_again(repo, task, !live.is_empty())?;
    let taken = with_live_files(repo, path, live, || {
        if !leave_out_earlier(repo, task, path, live)?.is_empty() {
            return Ok(None);
        }
        blobs(caller, path, live).map(Some)
    })?;
    let Some(taken) = taken else { return Ok(false) };
    let written = tree(caller, path, "HEAD", &taken)?;
    let commit = git(caller, &["commit-tree", &written, "-p", "HEAD", "-m", message], path)?;
    git(caller, &["reset", "-q", "--hard", &commit], path)?;
    repo.change(|book| {
        let own = find_mut(book, task.id())?;
        let mut handed = own.get("handed").and_then(Value::as_object).cloned().unwrap_or_default();
        let there = repo.checkout().map_or(Ok(Map::new()), |checkout| blobs(caller, &checkout, live))?;
        handed.extend(there);
        own["handed"] = handed.into();
        Ok(())
    })?;
    Ok(true)
}

// ---------------------------------------------------------------- the worker's copy

/// What the user answered, the last time they were asked about this file.
fn answer(task: &Value, name: &str) -> Result<String> {
    let pattern = format!(r"May I commit {}\?.*?\nThe user answered:\W*([^\n]*)", regex::escape(name));
    let asked = RegexBuilder::new(&pattern).dot_matches_new_line(true).build().map_err(|why| Error::Fault(why.to_string()))?;
    let words = task.strs("words").join("\n");
    Ok(asked.captures_iter(&words).last().map_or(String::new(), |found| found[1].to_string()))
}

fn pattern(text: &str) -> Result<Regex> {
    Regex::new(text).map_err(|why| Error::Fault(why.to_string()))
}

/// A clear yes: it begins with one, and nothing after it takes it back.
fn agreed(answer: &str) -> Result<bool> {
    let yes = pattern(r"(?i)^(?:yes|yeah|yep|ok|okay|sure|fine|go ahead)\b")?;
    let but = pattern(r"(?i)\b(?:no|not|never|but|don.?t|instead|except)\b")?;
    Ok(yes.is_match(answer) && !but.is_match(answer))
}

fn denied(answer: &str) -> Result<bool> {
    Ok(pattern(r"(?i)^(?:no|nope|never|don.?t|do not)\b")?.is_match(answer) && !pattern(r"(?i)^no problem")?.is_match(answer))
}

/// Everything in the copy belongs to the task, except files its proof wrote and conflicts nobody decided.
pub fn commit_copy(repo: &Repo, task: &mut Value, path: &Path, message: &str) -> Result<()> {
    let caller = repo.caller;
    let open = conflicts(caller, path)?;
    let both = marked(path, &open);
    if !both.is_empty() {
        return stop(format!("Still in conflict: {}. Edit both versions into one, then run `done` again.", both.join(", ")));
    }
    // Without marks: one side deleted it, or it is still as git left it, such as a picture. Also from a merge or revert of the worker's own.
    let version = |side: u8, name: &str| git_said(caller, &["rev-parse", "-q", "--verify", &format!(":{side}:{name}")], path);
    let mut undecided = Vec::new();
    for name in &open {
        let (ours, theirs) = (version(2, name)?, version(3, name)?);
        let left = ours.is_empty() || theirs.is_empty() || {
            let now = blobs(caller, path, std::slice::from_ref(name))?;
            let object = now.get(name).and_then(|entry| entry[1].as_str()).unwrap_or("");
            object.is_empty() || object == ours
        };
        if left {
            undecided.push(name.clone());
        }
    }
    if !undecided.is_empty() {
        return stop(format!("{}\nThen run the same `done` again.", pick(path, &undecided)));
    }
    let staged: BTreeSet<String> = names(caller, &["diff", "--cached", "--name-only"], path)?.into_iter().collect();
    git(caller, &["add", "-A", "--sparse"], path)?;
    // Compare with where the task began: an earlier try may have saved such files on the branch.
    let began = origin(caller, task, path, &repo.main)?;
    let new = names(caller, &["diff", "--cached", "--name-only", "--diff-filter=A", &began], path)?;
    let committed = names(caller, &["diff", "--name-only", "--diff-filter=A", &began, "HEAD"], path)?; // By the worker. The tool never saves such files.
    let wanted: BTreeSet<String> = staged.iter().chain(&committed).filter(|name| task.strs("made").contains(&name.as_str())).cloned().collect();
    if !wanted.is_empty() {
        let kept: Vec<Value> = task.list("made").iter().filter(|name| !name.as_str().is_some_and(|name| wanted.contains(name))).cloned().collect();
        repo.change(|book| {
            find_mut(book, task.id())?["made"] = kept.clone().into();
            Ok(())
        })?;
        task["made"] = kept.into();
        caller.say(format!("The check or proof wrote these, but you added them, so they land too: {}", wanted.iter().take(20).cloned().collect::<Vec<_>>().join(", ")));
    }
    let made: Vec<String> = task.strs("made").into_iter().filter(|name| new.iter().any(|each| each == name)).map(String::from).collect();
    if !made.is_empty() {
        let mut args = vec!["rm", "-q", "--cached", "--"];
        args.extend(made.iter().map(String::as_str));
        git(caller, &args, path)?;
        let told = tell_made(repo, task)?;
        if !told.is_empty() {
            return stop(format!("{}\nThen run the same `done` again.", told.trim()));
        }
        let folder = set_apart(repo, task, path, &made)?;
        let shown: Vec<&str> = made.iter().take(20).map(String::as_str).collect();
        caller.say(format!("Left out, because the check or proof wrote them: {}. They are now in {}", shown.join(", "), text(&folder)));
    }
    // A sample key for a test may land once the user has answered about it. The worker and the judge see the answer.
    let mut secrets = Vec::new();
    for name in &new {
        if !made.contains(name) && secret(name) && !agreed(&answer(task, name)?)? {
            secrets.push(name.clone());
        }
    }
    let mut ignored = Vec::new();
    for name in &secrets {
        let literal = [("GIT_LITERAL_PATHSPECS", "0")];
        if git_with(caller, &["check-ignore", "-q", "--no-index", "--", name], path, &literal, None)?.status.success() {
            ignored.push(name.as_str());
        }
    }
    if !ignored.is_empty() {
        let mut args = vec!["rm", "-q", "--cached", "--"];
        args.extend(&ignored);
        git(caller, &args, path)?;
    }
    let secrets: Vec<&String> = secrets.iter().filter(|name| !ignored.contains(&name.as_str())).collect();
    if !secrets.is_empty() {
        let (mut unclear, mut said) = (None, String::new());
        for name in &secrets {
            let answered = answer(task, name)?;
            if unclear.is_none() && !denied(&answered)? {
                unclear = Some(name.as_str());
            }
            if !answered.is_empty() {
                said += &format!("\nAbout {name} the user said: {answered}");
            }
        }
        let needed = unclear.map_or(String::new(), |unclear| {
            format!(
                "\nNeeded? agent task ask {} \"May I commit {unclear}? (exactly yes or no)\" --only publish   and only after a yes: {} add -f {}",
                called(task),
                git_in(path),
                quote(unclear)
            )
        });
        let listed: Vec<&str> = secrets.iter().map(|name| name.as_str()).collect();
        return stop(format!("These look like secrets: {}. Not needed on {}? Delete them, or add them to .gitignore.{said}{needed}", listed.join(", "), repo.main));
    }
    own_repositories(repo, task, path, &began, &staged)?;
    if !names(caller, &["diff", "--cached", "--name-only"], path)?.is_empty() || git_file(caller, path, "MERGE_HEAD")?.exists() {
        git(caller, &["commit", "-q", "--no-verify", "--allow-empty", "-m", message], path)?;
    }
    Ok(())
}

fn pick(path: &Path, files: &[String]) -> String {
    format!(
        "Git cannot join these, so choose. Yours: {0} checkout --ours -- FILE   The other side's: the same with --theirs. Or write a new one. Then: {0} add FILE\nDid one side delete it (`does not have our version`, or `their version`)? To keep it deleted: {0} rm FILE\n  {1}",
        git_in(path),
        files.join("\n  ")
    )
}

/// `re.escape`, for git's own patterns.
fn literal(name: &str) -> String {
    let mut found = String::new();
    for c in name.chars() {
        if "()[]{}?*+-|^$\\.&~# \t\n\r\u{b}\u{c}".contains(c) {
            found.push('\\');
        }
        found.push(c);
    }
    found
}

/// A submodule's work must be saved where others can get it, or main would point to nothing.
fn own_repositories(repo: &Repo, task: &Value, path: &Path, began: &str, staged: &BTreeSet<String>) -> Result<()> {
    let caller = repo.caller;
    let left = names(caller, &["diff", "--name-only", "--ignore-submodules=none"], path)?; // `git add` takes everything else.
    if !left.is_empty() {
        return stop(format!("These are repositories of their own with unsaved work: {}. Commit it inside them first.", left.join(", ")));
    }
    for line in git(caller, &["diff", "--cached", "--raw", "--abbrev=40", "--no-renames", began], path)?.lines() {
        let (about, name) = line.split_once('\t').unwrap_or((line, ""));
        let [_, mode, was, commit, _] = about.split_whitespace().collect::<Vec<_>>()[..] else { continue };
        let gone = |object: &str| object.trim_matches('0').is_empty();
        if mode == "160000" && gone(was) && !git_ok(caller, &["config", "-f", ".gitmodules", "--get-regexp", r"\.path$", &format!("^{}$", literal(name))], path)? {
            git(caller, &["reset", "-q", "--", name], path)?;
            return stop(format!("{name} is another git repository inside your copy. Move it out of the copy. Part of the work? Then add it with `git submodule add`."));
        }
        let folder = path.join(named(name));
        if mode != "160000" || !folder.join(".git").exists() {
            continue;
        }
        let merging = git_said(caller, &["rev-parse", "-q", "--verify", &format!("MERGE_HEAD:{name}")], path)?;
        let (theirs, inside) = (if merging.is_empty() { was } else { &merging }, git_in(&folder));
        let meant = staged.contains(name) || !merging.is_empty() && commit == git_said(caller, &["rev-parse", "-q", "--verify", &format!("HEAD:{name}")], path)?;
        if !gone(theirs) && (theirs != was || !meant) && !git_ok(caller, &["merge-base", "--is-ancestor", theirs, commit], &folder)? {
            git(caller, &["reset", "-q", "--", name], path)?;
            let surely = if merging.is_empty() { format!("Meant? {0} add {name} && {0} reset -q --soft {began}\n", git_in(path)) } else { String::new() };
            return stop(format!(
                "{name} is a repository of its own. This would take it back to an older version, or lose what main has there. First: {inside} fetch\nNot meant? {inside} checkout -q {theirs}\nBoth moved it? {inside} merge {theirs}   and push that.\n{surely}Then run the same `done` again."
            ));
        }
        if git_fine(caller, &["branch", "-r", "--contains", commit], &folder)?.stdout.is_empty() {
            return stop(format!(
                "{name} is a repository of its own, and its new commit exists only in your copy. It must be pushed there first. Not allowed to? agent task ask {} \"May I push {name}?\" --only publish",
                called(task)
            ));
        }
    }
    Ok(())
}

pub fn bring_in_main(repo: &Repo, task: &mut Value, path: &Path, base: &str) -> Result<()> {
    let caller = repo.caller;
    let (mut source, begun) = (base.to_string(), origin(caller, task, path, base)?);
    if !within(caller, &begun, base, path)? {
        // The user removed it from main since, and a plain merge would put it back.
        let tree_of = |commit: &str| git(caller, &["rev-parse", &format!("{commit}^{{tree}}")], path);
        let there = tree_of(base)?;
        source = if tree_of(&begun)? == there {
            begun.clone()
        } else {
            git(caller, &["commit-tree", &there, "-p", &begun, "-m", &format!("{} as it is now", repo.main)], path)?
        };
    }
    let failed = !git_ok(caller, &["merge", "-q", "--no-edit", "--no-autostash", &source], path)?;
    let mut brought = if failed { task.list("brought").to_vec() } else { Vec::new() };
    brought.push(source.into());
    repo.change(|book| {
        find_mut(book, task.id())?["brought"] = brought.clone().into();
        Ok(())
    })?;
    task["brought"] = brought.into();
    fresh_submodules(repo, path, false)?; // Also with a conflict, or the next `git add` takes them back to the old commit.
    if !failed {
        return Ok(());
    }
    let clash = conflicts(caller, path)?;
    if clash.is_empty() {
        return stop(format!("Git could not bring in {0}. See why: {1} merge {0}", repo.main, git_in(path)));
    }
    let both = marked(path, &clash);
    let (joined, choose): (Vec<String>, Vec<String>) = clash.into_iter().partition(|name| both.contains(name));
    repo.change(|book| {
        if !task.is("sent_back") {
            // Else the builder has counted it.
            event(book, "conflict", json!({"task": task.id()}));
        }
        Ok(())
    })?;
    let mut said = format!("{} changed the same lines or files.\n", repo.main);
    if !joined.is_empty() {
        said += &format!(
            "Both versions are now in these files in {}. Edit them into one that keeps both intentions:\n  {}\nIs one side right as a whole? Then also: {} add FILE\n",
            text(&path),
            joined.join("\n  "),
            git_in(path)
        );
    }
    if !choose.is_empty() {
        said += &(pick(path, &choose) + "\n");
    }
    stop(said + "Then run the same `done` again.")
}

// ---------------------------------------------------------------- landing

/// The proof's result (null: none), once the change is on main.
pub fn land(repo: &Repo, task: &mut Value, path: &Path, message: &str, live: &[String]) -> Result<Value> {
    if let Some(shown) = attempt(repo, task, path, message, live, false)? {
        return Ok(shown);
    }
    // Main moved during the check, so check again on top of it. Other tasks wait meanwhile. People do not, so a
    // commit of theirs that touches none of these files does not start the check yet again.
    let _held = in_line(repo, task, path, live)?;
    for _ in 0..5 {
        if let Some(shown) = attempt(repo, task, path, message, live, true)? {
            return Ok(shown);
        }
    }
    stop(format!("{} kept changing. Run the same `done` again.", repo.main))
}

/// Live files and all others land in two lines, so quick work on content never waits for a long check of code.
fn lines<'a>(repo: &Repo, files: impl IntoIterator<Item = &'a String>) -> BTreeSet<&'static str> {
    let direct = repo.config().direct.clone();
    files
        .into_iter()
        .map(|name| {
            let live = direct.iter().any(|folder| format!("{name}/").starts_with(&format!("{}/", folder.trim_end_matches('/'))));
            if live {
                "landing-live"
            } else {
                "landing"
            }
        })
        .collect()
}

fn in_line(repo: &Repo, task: &Value, path: &Path, live: &[String]) -> Result<Vec<Lock>> {
    let began = origin(repo.caller, task, path, &repo.main)?;
    let files = names(repo.caller, &["diff", "--name-only", &began, "HEAD"], path)?;
    lines(repo, files.iter().chain(live)).into_iter().map(|name| repo.lock(name, "", Some(task))).collect()
}

/// Whether what main got since that check cannot matter here: other files, none that decide how work is checked, and either
/// after a check that all others waited for, or only from the other line. The daily check sees those together.
pub fn still_checked(repo: &Repo, path: &Path, checked: &Value, base: &str, files: &[String], now: &Value) -> Result<bool> {
    if checked.is_null() || &checked[3] != now {
        return Ok(false);
    }
    let old = checked[0].as_str().unwrap_or("");
    let since = names(repo.caller, &["diff", "--name-only", old, base], path)?;
    if since.iter().any(|name| files.contains(name)) || rules_changed(repo, old, base, &since)? {
        return Ok(false);
    }
    let others = since.iter().filter(|name| *name != CONFIG);
    Ok(checked[2] == true || lines(repo, others).is_disjoint(&lines(repo, files)))
}

fn look_again(repo: &Repo, task: &Value, live: bool) -> Result<()> {
    let folder = repo.main_folder()?;
    if live && folder != repo.checkout() {
        let checkout = repo.checkout().unwrap_or_default();
        return stop(format!(
            "{0} has another branch open now, but this task's live files are there. The user must go back to {1} first: agent task ask {2} \"Please check out {1} again in {0}.\" --only files",
            text(&checkout),
            repo.main,
            called(task)
        ));
    }
    repo.set_checkout(folder);
    Ok(())
}

pub fn changed_files(repo: &Repo, path: &Path, base: &str) -> Result<Vec<String>> {
    let caller = repo.caller;
    let files = names(caller, &["diff", "--name-only", base, "HEAD"], path)?;
    let mut both = Vec::new();
    for name in marked(path, &files) {
        if !decode(&git_fine(caller, &["show", &format!("{base}:{name}")], path)?.stdout).contains("<<<<<<< ") {
            both.push(name);
        }
    }
    if !both.is_empty() {
        return stop(format!("Still both versions of a conflict in: {}. Edit them into one, then run `done` again.", both.join(", ")));
    }
    let config = path.join(CONFIG);
    if files.iter().any(|name| name == CONFIG) && config.is_file() {
        parse_config(&fs::read_to_string(config)?)?;
    }
    Ok(files)
}

/// The proof's result, or None when main moved meanwhile.
fn attempt(repo: &Repo, task: &mut Value, path: &Path, message: &str, live: &[String], locked: bool) -> Result<Option<Value>> {
    let caller = repo.caller;
    look_again(repo, task, !live.is_empty())?;
    let settings = repo.settings()?; // What landed since may have changed them.
    repo.set_config(settings);
    let base = git(caller, &["rev-parse", &repo.main], path)?;
    let checked = task.get("checked_on").cloned().unwrap_or(Value::Null);
    bring_in_main(repo, task, path, &base)?;
    let files = changed_files(repo, path, &base)?;
    if files.is_empty() && live.is_empty() {
        if !landed(repo, task, Some(last_start(task)))?.is_empty() {
            // An earlier `done` was cut off after landing.
            return Ok(Some(task.get("after").cloned().unwrap_or(Value::Null)));
        }
        if !task.is("proof") && !task.is("by_people") && flow(task).result != "words" {
            return stop(format!(
                "Nothing changed in {}. Did you edit somewhere else? Make the change there, and undo the other one if it was surely yours.\nAlready fine without changes? Show it: agent task proof {} \"COMMAND\", then `done` again.",
                text(&path),
                called(task)
            ));
        }
    }
    no_link_on_the_way(repo, path, live)?;
    wait_for_people(repo, task, message, live, &files, false)?;
    let tried = with_live_files(repo, path, live, || {
        let mixed = leave_out_earlier(repo, task, path, live)?;
        let now = blobs(caller, path, live)?;
        let as_now = Value::Object(now.clone());
        let all: Vec<String> = files.iter().chain(live).cloned().collect();
        let shown = if locked && still_checked(repo, path, &checked, &base, &all, &as_now)? {
            let text = format!("{} got other commits during the check. They touch none of these files, and were not checked together.", repo.main);
            remark(repo, task, &text, true)?;
            checked[1].clone()
        } else {
            let shown = verify(repo, task, path, &all, &base)?;
            task["checked_on"] = json!([base, shown, locked, as_now]);
            shown
        };
        Ok((mixed, now, shown))
    });
    let (mixed, now, shown) = match tried {
        Err(Error::Later(why)) => {
            wait_for_repair(repo, &why.task, &why.fault, &why.text)?;
            return Err(Error::Later(why));
        }
        other => other?,
    };
    let _held = if locked { Vec::new() } else { in_line(repo, task, path, live)? };
    let _main = repo.lock("main", "", Some(task))?;
    Ok(move_main(repo, task, path, message, &base, &files, &now, &mixed)?.then_some(shown))
}

/// What the judge already saw and accepted. It is not run once more for that, as the project's check covers what others changed.
/// Python's `task.get("passed") and task["proof"] and task.get("after")`: the `after`, when all three are there.
pub fn judged(task: &Value) -> Option<&Value> {
    (task.is("passed") && task.is("proof") && task.is("after")).then(|| &task["after"])
}

fn verify(repo: &Repo, task: &Value, path: &Path, files: &[String], base: &str) -> Result<Value> {
    let caller = repo.caller;
    let before: BTreeSet<String> = dirty(caller, path, &[])?.into_iter().collect();
    let broken = match if files.is_empty() { Ok(None) } else { check(repo, task, files, path, base) } {
        Err(Error::Later(why)) => {
            // The next `done` would take what the check rewrote for the worker's.
            set_apart(repo, task, path, &rewritten(caller, path, &before)?)?;
            return Err(Error::Later(why));
        }
        found => found?,
    };
    if let Some(broken) = broken.filter(|broken| !broken.is_empty()) {
        let checking = checking_files(repo, files)?;
        let ours = checking.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
        let hint = if ours.is_empty() {
            String::new()
        } else {
            format!("\nDid your change to {ours} make the check look at more? Only then a problem there can be older than your change. Fix it too. Too many? Let the check skip exactly the older ones, which is no loosening, and add them as a task: agent task add \"Fix ...\"")
        };
        return stop(format!("The change breaks something that works on {}:\n{broken}{hint}\nFix it, then run the same `done` again.", repo.main));
    }
    if !task.is("proof") {
        not_rewritten(repo, task, path, &before)?;
        return Ok(Value::Null);
    }
    let shown = match judged(task) {
        Some(shown) => shown.clone(),
        None => take_proof(repo, task, path, "after", true, 0.0)?,
    };
    let unsaved: Vec<String> = before.iter().cloned().collect();
    let state = fingerprint(caller, path, &unsaved)?;
    let code = shown.int("code");
    repo.change(|book| {
        let own = find_mut(book, task.id())?;
        own["shaky"] = (own.is("shaky") || code == 0 && own.str("proof_failed") == state).into();
        own["proof_failed"] = if code != 0 { state.clone() } else { String::new() }.into();
        Ok(())
    })?;
    if code != 0 {
        let mut moved = String::new();
        let wrote = rewritten(caller, path, &before)?;
        if !wrote.is_empty() {
            let shown: Vec<&str> = wrote.iter().take(20).map(String::as_str).collect();
            moved = format!("\nThese changed meanwhile, and were put back: {}. The new versions are in {}", shown.join(", "), set_apart(repo, task, path, &wrote)?.display());
        }
        return stop(format!(
            "The proof fails (exit {code}): {}\n{}{moved}{}\nKeep working. The user wants something else since that proof was written? agent task proof {3} \"NEW COMMAND\"   Cannot solve it? agent task stuck {3} \"WHY\"",
            task.str("proof"),
            shown.str("text"),
            tell_made(repo, task)?,
            called(task)
        ));
    }
    not_rewritten(repo, task, path, &before)?;
    Ok(shown)
}

/// A check may rewrite files, such as a lock file. The worker decides once whether that belongs to the work.
fn not_rewritten(repo: &Repo, task: &Value, path: &Path, before: &BTreeSet<String>) -> Result<()> {
    let caller = repo.caller;
    let written = rewritten(caller, path, before)?;
    if written.is_empty() {
        return Ok(());
    }
    let (again, new) = repo.change(|book| {
        let current = find_mut(book, task.id())?;
        let mut known: Vec<String> = current.strs("rewrote").into_iter().map(String::from).collect();
        // One that belongs to the work may have to change again. Ask that once, as some differ on every run.
        let began = origin(caller, task, path, &repo.main)?;
        let again: Vec<String> = names(caller, &["diff", "--name-only", &began, "HEAD"], path)?
            .into_iter()
            .filter(|name| written.contains(name) && known.iter().filter(|each| *each == name).count() == 1)
            .collect();
        let new: BTreeSet<String> = written.iter().filter(|name| !known.contains(name)).cloned().collect();
        known.extend(again.iter().cloned());
        known.extend(new.iter().cloned());
        current["rewrote"] = known.into();
        Ok((!again.is_empty(), !new.is_empty()))
    })?;
    let folder = set_apart(repo, task, path, &written)?;
    let modules = submodules(caller, path)?;
    if again || new {
        let patched: String = written
            .iter()
            .filter(|name| modules.contains(name))
            .map(|name| {
                let patch = folder.join(named(&format!("{name}.patch")));
                format!("For the submodule {name}: {} apply {}, then commit and push it there. ", git_in(&path.join(named(name))), quote(&text(&patch)))
            })
            .collect();
        let shown: Vec<&str> = written.iter().take(20).map(String::as_str).collect();
        return stop(format!(
            "These changed while the check ran, by it or by you: {}. The new versions are in {}, and your copy is as before.\nDo they belong to the work (a lock file, for example)? Then move them back to {} and run {} add FILE. {patched}Either way, run the same `done` again.{}",
            shown.join(", "),
            text(&folder),
            text(&path),
            git_in(path),
            tell_made(repo, task)?
        ));
    }
    Ok(())
}

/// What the user said since the worker last looked, once.
pub fn heard(repo: &Repo, task: &Value) -> Result<String> {
    let new = repo.change(|book| {
        let current = find_mut(book, task.id())?;
        let read = current.int("read") as usize;
        let words = current.strs("words");
        let count = words.len();
        let new: Vec<String> = strings(words.get(read..).unwrap_or_default());
        current["read"] = count.into();
        if new.is_empty() {
            current["done_for"] = count.into(); // Whatever comes after these words is still to do.
        }
        Ok(new)
    })?;
    Ok(if new.is_empty() { String::new() } else { format!("The user has said more since you began:\n  {}\nDo that too, or instead, then run `done` again.", new.join("\n  ")) })
}

/// Put one commit on main. False when main moved meanwhile.
#[allow(clippy::too_many_arguments)]
fn move_main(repo: &Repo, task: &Value, path: &Path, message: &str, base: &str, files: &[String], live: &Map<String, Value>, mixed: &[String]) -> Result<bool> {
    let caller = repo.caller;
    let changes = !files.is_empty() || !live.is_empty();
    if changes && git(caller, &["rev-parse", &repo.main], path)? != base {
        return Ok(false);
    }
    repo.change(|book| {
        let current = find(book, task.id())?;
        if !["running", "building"].contains(&current.str("state")) || current.list("tries").len() != task.list("tries").len() {
            return stop(format!("Task {} is {} now, so nothing was put on {}. Report that and stop.", task.id(), current.str("state"), repo.main));
        }
        Ok(())
    })?;
    let new = heard(repo, task)?;
    if !new.is_empty() {
        return stop(new);
    }
    if !changes {
        return Ok(true);
    }
    let live_names: Vec<String> = live.keys().cloned().collect();
    look_again(repo, task, !live.is_empty())?;
    let same = wait_for_people(repo, task, message, &live_names, files, true)?;
    let mut ready = live_names.clone();
    ready.extend(same.into_iter().filter(|name| !live.contains_key(name)));
    let mut before = Map::new();
    for (name, old) in task.get("live").and_then(Value::as_object).into_iter().flatten() {
        if !mixed.contains(name) || old[1].as_str().unwrap_or("").is_empty() {
            continue;
        }
        let since = format!("--since=@{}", first_start(task) as i64 + 1);
        let not: Option<String> = task.list("landed").last().and_then(Value::as_str).map(|commit| format!("^{commit}"));
        let mut log = vec!["log", "-1", "--format=%h", &since, base];
        log.extend(not.as_deref());
        log.extend(["--", name]);
        if git(caller, &log, path)?.is_empty() {
            // Or people saved it since.
            before.insert(name.clone(), old.clone());
        }
    }
    let mut early = Vec::new();
    for (name, entry) in live {
        if *entry == json!(saved(caller, path, name)?) {
            early.push(name.as_str());
        }
    }
    let mut message = message.to_string();
    if !early.is_empty() {
        message += &format!(" ({}: already committed by the user or another task)", early.join(", "));
    }
    let mut parent = base.to_string();
    if !before.is_empty() {
        let written = tree(caller, path, base, &before)?;
        parent = git(caller, &["commit-tree", &written, "-p", base, "-m", &format!("Unsaved edits from before task {}", task.id())], path)?;
    }
    let written = tree(caller, path, "HEAD", live)?;
    let commit = git(caller, &["commit-tree", &written, "-p", &parent, "-m", &format!("{message}\n\nTask: {}", task.id())], path)?;
    let moved = forward(repo, path, &commit, base, &ready)?;
    if !moved.status.success() {
        let checkout = repo.checkout();
        let Some(checkout) = checkout.filter(|_| git(caller, &["rev-parse", &repo.main], path).is_ok_and(|now| now == base)) else {
            return Ok(false);
        };
        let why: String = decode(&moved.stderr).trim().chars().take(500).collect();
        repo.change(|book| {
            let said = find(book, task.id())?.str("said").to_string();
            let question = format!("The work is finished, but git refuses to put it on {} in {}: {why} Can you clear that up?", repo.main, text(&checkout));
            put_back(repo, book, task, "asking", None, json!({"only": "files", "put": 0, "finished": said, "question": question}))
        })?;
        return stop(format!("Git refuses to update {}. The user is asked. Your work is kept. Report and stop.", repo.main));
    }
    if let Some(checkout) = repo.checkout() {
        // Else the user's next commit takes a submodule back.
        for name in files {
            if checkout.join(named(name)).join(".git").exists() && !git_ok(caller, &["submodule", "update", "-q", "--recursive", "--", name], &checkout)? {
                caller.say(format!("The submodule {name} in {} is still the old one. Tell the user to run: git submodule update", text(&checkout)));
            }
        }
    }
    Ok(true)
}

/// Move main to this commit. `ready` are the files that already are in the main checkout as this makes them.
pub fn forward(repo: &Repo, path: &Path, commit: &str, base: &str, ready: &[String]) -> Result<Output> {
    let caller = repo.caller;
    let reference = format!("refs/heads/{}", repo.main);
    let update = |folder: &Path| git_fine(caller, &["update-ref", &reference, commit, base], folder);
    let Some(checkout) = repo.checkout() else { return update(&repo.home) };
    let mut changes = Map::new();
    for name in ready {
        let line = git(caller, &["ls-tree", commit, "--", name], path)?;
        let mut words = line.split_whitespace();
        let entry = match (words.next(), words.nth(1)) {
            // A folder where a file was: the file is gone.
            (Some(mode), Some(object)) if mode != "040000" => json!([mode, object]),
            _ => json!(["", ""]),
        };
        changes.insert(name.clone(), entry);
    }
    stage(caller, &checkout, &changes, &[])?; // Git then sees that the live files already are what main becomes.
    let written = git_said(caller, &["write-tree"], &checkout)?;
    if written == git(caller, &["rev-parse", &format!("{commit}^{{tree}}")], path)? {
        // No file is left to change.
        let moved = update(&checkout)?;
        if moved.status.success() {
            return Ok(moved);
        }
    }
    let moved = git_fine(caller, &["merge", "-q", "--ff-only", "--no-autostash", "--no-overwrite-ignore", commit], &checkout)?;
    if !moved.status.success() && !ready.is_empty() {
        let mut args = vec!["reset", "-q", "--"];
        args.extend(ready.iter().map(String::as_str));
        git_fine(caller, &args, &checkout)?;
    }
    Ok(moved)
}

fn tree(caller: &Caller, path: &Path, start: &str, changes: &Map<String, Value>) -> Result<String> {
    let file = text(&git_file(caller, path, "agent-index")?);
    let index = [("GIT_INDEX_FILE", file.as_str())];
    git_given(caller, &["read-tree", start], path, &index, None)?;
    stage(caller, path, changes, &index)?;
    git_given(caller, &["write-tree"], path, &index, None)
}

fn stage(caller: &Caller, folder: &Path, changes: &Map<String, Value>, index: &[(&str, &str)]) -> Result<()> {
    for (name, entry) in changes {
        let (mode, blob) = (entry[0].as_str().unwrap_or(""), entry[1].as_str().unwrap_or(""));
        let info = format!("{mode},{blob},{name}");
        let args: &[&str] = if blob.is_empty() { &["update-index", "--force-remove", "--", name] } else { &["update-index", "--add", "--replace", "--cacheinfo", &info] };
        git_given(caller, args, folder, index, None)?;
    }
    Ok(())
}

/// The commits of this task on main, oldest first.
pub fn landed(repo: &Repo, task: &Value, since: Option<f64>) -> Result<Vec<String>> {
    let since = format!("--since=@{}", since.unwrap_or_else(|| task.num("added")) as i64);
    let grep = format!("--grep=^Task: {}$", task.id());
    let found = git(repo.caller, &["log", "--reverse", "--format=%h", &grep, &since, &repo.main], &repo.home)?;
    Ok(found.split_whitespace().map(String::from).collect())
}

fn landed_files(repo: &Repo, commits: &[String]) -> Result<BTreeSet<String>> {
    let mut found = BTreeSet::new();
    for commit in commits {
        found.extend(names(repo.caller, &["show", "--format=", "--name-only", commit], &repo.home)?);
    }
    Ok(found)
}

/// The work is on main. The judge is next.
pub fn finish(repo: &Repo, was: &Value, path: &Path, message: &str, shown: &Value, left: Option<&[String]>, head: &str) -> Result<()> {
    let caller = repo.caller;
    let key = was.id();
    let done = repo.change(|book| {
        // Corrected in the moment when it landed. That is still to do.
        if moved_on(book, was)? && find(book, key)?.str("state") != "dropped" {
            let commits = landed(repo, was, None)?;
            find_mut(book, key)?["landed"] = commits.into();
            return Ok(None);
        }
        let mut task = find(book, key)?.clone();
        let dropped = task.str("state") == "dropped"; // In the moment when it landed.
        let commits = landed(repo, &task, None)?;
        let files = landed_files(repo, &commits)?;
        task["kept"] = "".into();
        let kept_apart = repo.home.join("left-out").join(key.to_string());
        let made = task.strs("made");
        let mut left_out: BTreeSet<String> = made
            .iter()
            .copied()
            .chain(task.strs("rewrote"))
            .filter(|each| {
                // A submodule leaves a patch.
                path.join(named(each)).exists() && made.contains(each) || kept_apart.join(named(each)).exists() || kept_apart.join(named(&format!("{each}.patch"))).exists()
            })
            .map(String::from)
            .collect();
        left_out.retain(|name| !files.contains(name));
        let mut left_out: Vec<String> = left_out.into_iter().collect();
        if task.is("skipped") {
            let ignored = ignored(caller, path)?;
            left_out.extend(task.strs("skipped").into_iter().filter(|name| ignored.iter().any(|each| each == name)).map(String::from));
        }
        let head = if head.is_empty() { git(caller, &["rev-parse", "HEAD"], path)? } else { head.to_string() };
        release(repo, &mut task)?;
        if repairing(book, &task) {
            book["known"] = json!({}); // What it repaired must not pass as an old problem when it comes back.
        }
        let changed: Vec<String> = files.iter().cloned().collect();
        let changes_checks: BTreeSet<String> = checking_files(repo, &changed)?.into_iter().collect();
        let seen = task.is("passed") || flow(&task).look == "none" && !commits.is_empty() && changes_checks.is_empty();
        task["state"] = if dropped { "dropped" } else if seen { "accepted" } else { "judging" }.into();
        task["see"] = "".into();
        task["left_out"] = left_out.iter().take(20).cloned().collect::<Vec<_>>().into();
        task["empty"] = landed(repo, &task, Some(last_start(&task)))?.is_empty().into();
        task["left"] = match left {
            Some(left) => left.iter().take(20).cloned().collect::<Vec<_>>().into(),
            None => task.list("left").to_vec().into(),
        };
        task["files"] = json!([]);
        task["blobs"] = json!({});
        task["rewrote"] = json!([]);
        task["after"] = shown.clone();
        task["message"] = message.into();
        task["seen"] = now().into();
        task["landed"] = commits.clone().into();
        task["made"] = json!([]);
        task["told_made"] = json!([]);
        task["finished"] = "".into();
        task["check_changed"] = changes_checks.into_iter().collect::<Vec<_>>().into();
        if seen && !dropped {
            task["told"] = false.into();
            task["closed"] = now().into();
            task["issues"] = json!([]);
            task["still"] = json!([]);
        }
        if let Some(fields) = task.as_object_mut() {
            for name in ["live", "handed", "ignored", "skipped", "stashes"] {
                fields.shift_remove(name);
            }
        }
        let unchecked = task.str("unchecked").to_string();
        *find_mut(book, key)? = task;
        page(repo, book)?;
        Ok(Some((dropped, seen, commits, left_out, head, unchecked)))
    })?;
    let Some((dropped, seen, commits, left_out, head, unchecked)) = done else { return Ok(()) };
    let branch = format!("agent-work/{key}");
    let tip = git_said(caller, &["rev-parse", "-q", "--verify", &format!("refs/heads/{branch}")], &repo.home)?;
    if tip == head {
        git_fine(caller, &["branch", "-D", &branch], &repo.home)?;
    } else if !tip.is_empty() {
        let late = unused(caller, &format!("{branch}-late"), &repo.home)?;
        git_fine(caller, &["branch", "-m", &branch, &late], &repo.home)?;
        let files = names(caller, &["diff", "--name-only", &head, &tip], &repo.home)?;
        caller.say(format!("NOT on {}: files that changed while `done` was running. They are on branch {late}: {}", repo.main, short(&files.join(", "), 300)));
    }
    let landed_as = if commits.is_empty() { "no files changed".to_string() } else { commits.join(" ") };
    let then = if dropped {
        let undo: Vec<&str> = commits.iter().rev().map(String::as_str).collect();
        format!("But the user dropped it at that moment. Say so in your report. Unwanted there too? agent task add \"Undo {}\" --as rework", undo.join(" "))
    } else if seen {
        "It is done.".into()
    } else {
        "The judge looks at it later.".into()
    };
    caller.say(format!("Task {key} is on {}: {landed_as}. {then}", repo.main));
    if !left_out.is_empty() {
        caller.say(format!(
            "Not on {}, as git ignores them, or as they were written while the check or proof ran: {}. The last kind is in {}",
            repo.main,
            short(&left_out.join(", "), 300),
            repo.home.join("left-out").join(key.to_string()).display()
        ));
    }
    if !unchecked.is_empty() {
        caller.say(unchecked);
    }
    Ok(())
}

// ---------------------------------------------------------------- waiting for people

/// What in the main checkout must be saved or finished first: file names, and what git is still busy with.
pub fn in_the_way(repo: &Repo, files: &[String]) -> Result<(Vec<String>, String)> {
    let caller = repo.caller;
    let Some(checkout) = repo.checkout() else { return Ok((Vec::new(), String::new())) };
    let unsaved: BTreeSet<String> = dirty(caller, &checkout, &[])?.into_iter().collect();
    let mut tracked: BTreeSet<String> = if files.is_empty() { BTreeSet::new() } else { names(caller, &["ls-files"], &checkout)?.into_iter().collect() };
    let operation = unfinished(caller, &checkout)?;
    let mut busy = if operation.is_empty() { String::new() } else { format!("a {operation} is half done") };
    if busy.is_empty() {
        let lock = git_file(caller, &checkout, "index.lock")?;
        if lock.exists() {
            busy = format!("git is busy there, or was cut off and left {}", text(&lock));
        }
    }
    if !tracked.is_empty() && git_said(caller, &["config", "core.ignorecase"], &checkout)? == "true" {
        let lower: BTreeSet<String> = tracked.iter().map(|each| each.to_lowercase()).collect();
        tracked.extend(files.iter().filter(|name| lower.contains(&name.to_lowercase())).cloned());
    }
    // A link becomes a folder.
    let replaced = |name: &str| named(name).ancestors().skip(1).any(|each| tracked.contains(&text(each)) && checkout.join(each).is_symlink());
    let mut waits = Vec::new();
    for name in files {
        if unsaved.contains(name) || !tracked.contains(name) && !replaced(name) && in_use(caller, &checkout, name)? {
            waits.push(name.clone());
        }
    }
    Ok((waits, busy))
}

/// Whether something git does not know is where a new file must go.
fn in_use(caller: &Caller, folder: &Path, name: &str) -> Result<bool> {
    let file = folder.join(named(name));
    if file.is_dir() && !file.is_symlink() {
        return Ok(!names(caller, &["ls-files", "--others", "--", name], folder)?.is_empty());
    }
    Ok(fs::symlink_metadata(file).is_ok())
}

/// `time.sleep`, which a signal to stop ends.
fn pause(milliseconds: i32) -> Result<()> {
    let mut signal = libc::pollfd { fd: super::signal_fd(), events: libc::POLLIN, revents: 0 };
    unsafe { libc::poll(&mut signal, 1, milliseconds) };
    super::stopped()
}

/// The files that are unsaved in the main checkout, but already exactly what this task makes of them. Nothing else may be in the way.
fn wait_for_people(repo: &Repo, task: &Value, message: &str, live: &[String], files: &[String], moving: bool) -> Result<Vec<String>> {
    let caller = repo.caller;
    let path = repo.slot(task.text("slot"));
    let mut same: Vec<String> = Vec::new();
    let (mut waits, mut busy) = (Vec::new(), String::new());
    for _ in 0..20 {
        // Another git command usually needs only a moment.
        (waits, busy) = in_the_way(repo, files)?;
        if let (false, Some(checkout)) = (waits.is_empty(), repo.checkout()) {
            let here = blobs(caller, &checkout, &waits)?;
            same.clear();
            for name in &waits {
                let handed = task.get("handed").and_then(|handed| handed.get(name)).is_some();
                if handed || here.get(name) == Some(&json!(saved(caller, &path, name)?)) {
                    same.push(name.clone());
                }
            }
            waits.retain(|name| !same.contains(name));
        }
        if !waits.is_empty() || !busy.starts_with("git is busy") {
            break;
        }
        pause(250)?;
    }
    if !waits.is_empty() || !busy.is_empty() {
        if !moving {
            // Maybe it is another task that is landing right now.
            let _main = repo.lock("main", "", Some(task))?;
            return wait_for_people(repo, task, message, live, files, true);
        }
        hold(repo, task, message, live, &waits, &busy)?;
    }
    Ok(same)
}

/// [mode, object] of a file in the copy's last commit, like `blobs`.
pub fn saved(caller: &Caller, path: &Path, name: &str) -> Result<[String; 2]> {
    let line = git(caller, &["ls-tree", "HEAD", "--", name], path)?;
    let mut words = line.split_whitespace();
    Ok(match (words.next(), words.nth(1)) {
        (Some(mode), Some(object)) => [mode.to_string(), object.to_string()],
        _ => [String::new(), String::new()],
    })
}

/// Keep finished work until people have saved theirs. It continues by itself after that.
fn hold(repo: &Repo, task: &Value, message: &str, live: &[String], waits: &[String], why: &str) -> Result<()> {
    let checkout = repo.checkout().unwrap_or_default();
    let reason = if waits.is_empty() {
        format!("{} is not ready: {why}", text(&checkout))
    } else {
        format!("{} has unsaved edits in: {}", text(&checkout), waits.iter().take(10).cloned().collect::<Vec<_>>().join(", "))
    };
    repo.change(|book| {
        event(book, "main has edits", json!({"task": task.id()}));
        put_back(repo, book, task, "held", None, json!({"finished": message, "files": live, "waits": waits, "reason": reason}))
    })?;
    stop(format!("{reason}\nThat is someone else's work: do not touch it. Yours is finished and kept, and lands when that is committed or put back. Report and stop."))
}
