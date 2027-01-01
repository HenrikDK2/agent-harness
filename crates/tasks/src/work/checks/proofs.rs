//! Proofs and their pictures.

use regex::{Captures, Regex};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashSet};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::UNIX_EPOCH;
use crate::repo::{self, Fields, Repo};
use crate::{copies, Error, Result};
use super::*;

/// Asked once a try: pictures that are all after as they were before show nothing of the work. Not of work whose aim is that.
pub fn same_pictures(repo: &Repo, task: &Value, shown: &Value) -> Result<Option<String>> {
    let (before, after) = (task["before"].strs("pictures"), shown.strs("pictures"));
    let same = |(one, other): (&&str, &&str)| matches!((fs::read(one), fs::read(other)), (Ok(one), Ok(other)) if one == other);
    if ["speed", "refactor", "rework"].contains(&crate::workflows::kind(task).as_ref()) || before.is_empty() || before.len() != after.len() || !before.iter().zip(&after).all(same) {
        return Ok(None);
    }
    if !crate::people::once(repo, &format!("same {} {}", task.id(), crate::claim::last_try(task)["at"]))? {
        return Ok(None);
    }
    Ok(Some(format!(
        "You changed files, yet each picture after is byte for byte the one before:\n  {}\nMake the proof show the change: agent task proof {} \"COMMAND\", then `done` again. Meant to look the same? Run the same `done` again.",
        after.join("\n  "),
        task.id()
    )))
}

/// A picture's name in a text, whatever the case of the letters. Python's `IMAGE`.
pub const IMAGE: &str = r#"(?i)[^\s'"()<>=\[\]]+\.(?:png|jpe?g|webp|gif|svg)\b"#;
pattern!(PICTURE, IMAGE);

// ---------------------------------------------------------------- proofs

/// Copies of the pictures a text names, so they stay as they were.
pub fn keep_pictures(repo: &Repo, text: &str, cwd: &Path, label: &str, fresh: &dyn Fn(&Path) -> bool) -> Result<Vec<String>> {
    let named = once(PICTURE.find_iter(text).map(|found| found.as_str().to_string()));
    keep_files(repo, named.iter().map(|name| cwd.join(name.strip_prefix("file://").unwrap_or(name))), label, fresh)
}

fn keep_files(repo: &Repo, sources: impl Iterator<Item = PathBuf>, label: &str, fresh: &dyn Fn(&Path) -> bool) -> Result<Vec<String>> {
    let folder = repo.home.join("pictures");
    let mut kept = Vec::new();
    for source in sources {
        let Ok(found) = source.metadata() else { continue };
        if found.is_file() && fresh(&source) && kept.len() < 6 && found.len() < 30_000_000 {
            fs::create_dir_all(&folder)?;
            let end = source.extension().map_or(String::new(), |end| format!(".{}", end.to_string_lossy().to_lowercase()));
            let target = folder.join(format!("{label}-{}{end}", kept.len() + 1));
            io::copy(&mut File::open(&source)?, &mut File::create(&target)?)?;
            kept.push(target.to_string_lossy().into_owned());
        }
    }
    Ok(kept)
}

/// Those of an earlier run that had more pictures than this one would pass for its own.
fn forget_rest(repo: &Repo, label: &str, kept: usize) {
    for file in fs::read_dir(repo.home.join("pictures")).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        let number = name.strip_prefix(label).and_then(|rest| rest.strip_prefix('-')?.split('.').next()?.parse::<usize>().ok());
        if number.is_some_and(|number| number > kept) {
            let _ = fs::remove_file(file.path());
        }
    }
}

/// Whether a picture that a run printed and did not make still shows how it is: the run made it once, here, and no file of
/// the project changed since. Nothing for a reference: one that git knows, or from elsewhere.
fn still_shows(repo: &Repo, task: &Value, cwd: &Path) -> Result<impl Fn(&Path) -> Option<bool>> {
    let caller = repo.caller;
    let tracked: HashSet<PathBuf> = repo::names(caller, &["ls-files"], cwd)?.iter().map(|name| cwd.join(name)).collect();
    let changed = repo::names(caller, &["diff", "--name-only", &repo.main], cwd)?;
    let written = |file: &Path| file.symlink_metadata().and_then(|found| found.modified()).ok();
    // Of one that is gone, its folder tells when.
    let at = |file: PathBuf| written(&file).or_else(|| file.ancestors().skip(1).find_map(written));
    let newest = tracked.iter().cloned().chain(changed.iter().map(|name| cwd.join(name))).filter_map(at).max();
    let places = [Some(cwd.to_path_buf()), task.is("slot").then(|| repo.scratch(task.text("slot")))];
    let places: Vec<PathBuf> = places.into_iter().flatten().filter_map(|each| each.canonicalize().ok()).collect();
    Ok(move |file: &Path| {
        let inside = file.canonicalize().is_ok_and(|file| places.iter().any(|place| file.starts_with(place)));
        (inside && !tracked.contains(file)).then(|| written(file) > newest)
    })
}

/// Whether this file is another worker's: in a copy or scratch folder that is not this one's, or a kept picture of
/// another task. A proof that searched all of them once took a picture that somebody else made meanwhile for its own.
fn of_another(repo: &Repo, task: &Value, cwd: &Path) -> impl Fn(&Path) -> bool {
    let whole = |path: PathBuf| path.canonicalize().unwrap_or(path);
    let mut own = vec![cwd.to_path_buf()];
    own.extend(cwd.file_name().map(|name| repo.scratch(name.to_string_lossy())));
    if task.is("slot") {
        own.extend([repo.slot(task.text("slot")), repo.scratch(task.text("slot"))]);
    }
    let own: Vec<PathBuf> = own.into_iter().map(whole).collect();
    let (all, kept, mine) = (whole(repo.slots.clone()), whole(repo.home.join("pictures")), format!("{}-", task.id()));
    move |file| {
        let Ok(file) = file.canonicalize() else { return false };
        file.starts_with(&all) && !own.iter().any(|each| file.starts_with(each))
            || file.parent() == Some(&kept) && !file.file_name().is_some_and(|name| name.to_string_lossy().starts_with(&mine))
    }
}

/// The pictures in the folders that a text names, two levels down at most. A whole project, build or home folder, and
/// one that holds any of these, is never searched.
fn in_named_folders(repo: &Repo, text: &str, cwd: &Path) -> Vec<PathBuf> {
    let mut whole = vec![cwd.to_path_buf(), repo.slots.clone(), repo.slot("build"), repo.slot("base"), repo.caller.home(), PathBuf::from("/tmp")];
    whole.extend(repo.checkout());
    let whole: Vec<PathBuf> = whole.iter().map(|each| each.canonicalize().unwrap_or_else(|_| each.clone())).collect();
    let words = text.split(|c: char| c.is_whitespace() || "'\"`=()<>[]{},;:|&".contains(c)).map(|word| word.trim_end_matches('.'));
    let folders = once(words.filter(|word| !word.is_empty()).filter_map(|word| cwd.join(word).canonicalize().ok().filter(|path| path.is_dir())).map(|path| path.to_string_lossy().into_owned()));
    let mut found = Vec::new();
    for folder in folders.iter().map(Path::new) {
        let built = folder.file_name().is_some_and(|name| ["target", "build", "node_modules", ".git"].iter().any(|each| name == *each));
        if built || folder.join(".git").exists() || folder.join("CACHEDIR.TAG").exists() || whole.iter().any(|each| each.starts_with(folder)) {
            continue;
        }
        let mut open = vec![(folder.to_path_buf(), 1)];
        let mut left = 2000;
        while let Some((next, level)) = open.pop() {
            for entry in fs::read_dir(next).into_iter().flatten().flatten().take(left) {
                left -= 1;
                let path = entry.path();
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    if level < 2 {
                        open.push((path, level + 1));
                    }
                } else if PICTURE.is_match(&entry.file_name().to_string_lossy()) {
                    found.push(path);
                }
            }
        }
    }
    found.sort();
    found
}

/// What this proof would be about: the command, and the content of all that the task changed. Nothing when that cannot be told.
fn proof_files(repo: &Repo, task: &Value, cwd: &Path, whole: bool) -> Result<String> {
    let caller = repo.caller;
    let top = caller.var_os("TMPDIR").map_or_else(|| PathBuf::from("/tmp"), PathBuf::from);
    let mut folder = top.join("agent-index-XXXXXX").into_os_string().into_encoded_bytes();
    folder.push(0);
    if unsafe { libc::mkdtemp(folder.as_mut_ptr().cast()) }.is_null() {
        return Err(io::Error::last_os_error().into());
    }
    folder.pop();
    let folder = PathBuf::from(<OsString as std::os::unix::ffi::OsStringExt>::from_vec(folder));
    let changed = (|| -> Result<Option<String>> {
        let index = folder.join("index");
        let held = repo::git_file(caller, cwd, "index")?;
        if held.exists() {
            fs::copy(held, &index)?;
        }
        let index = index.to_string_lossy();
        let env = [("GIT_INDEX_FILE", &*index)];
        let made: Vec<String> = task.strs("made").iter().map(|name| format!(":(exclude,literal){name}")).collect();
        let mut add = vec!["add", "-A", "--", "."];
        add.extend(made.iter().map(String::as_str));
        if !repo::git_with(caller, &add, cwd, &env, None)?.status.success() {
            return Ok(None);
        }
        if whole {
            let tree = repo::git_with(caller, &["write-tree"], cwd, &env, None)?;
            return Ok(tree.status.success().then(|| String::from_utf8_lossy(&tree.stdout).trim().to_string()));
        }
        let base = repo::git_fine(caller, &["merge-base", &repo.main, "HEAD"], cwd)?;
        let base = String::from_utf8_lossy(&base.stdout);
        if base.trim().is_empty() {
            return Ok(None);
        }
        let changed = repo::git_with(caller, &["diff-index", "--cached", "--no-renames", base.trim()], cwd, &env, None)?;
        if !changed.status.success() {
            return Err(Error::Fault(String::from_utf8_lossy(&changed.stderr).trim().to_string()));
        }
        let changed = String::from_utf8_lossy(&changed.stdout);
        let mut about = vec![task.str("proof").to_string()];
        about.extend(lines(changed.trim_end()).map(|line| line.split(' ').skip(1).step_by(2).collect::<Vec<_>>().join(" ")));
        Ok(Some(repo::sha1(about.join("\n").as_bytes())))
    })();
    let _ = fs::remove_dir_all(&folder);
    Ok(changed?.unwrap_or_default())
}

fn proof_key(tree: &str, command: &str) -> String {
    if tree.is_empty() { String::new() } else { repo::sha1(format!("{tree}\n{command}").as_bytes()) }
}

pub fn good_is_proof(task: &Value) -> bool {
    crate::workflows::good_now(task).any(|(_, line)| crate::faults::command(line) == Some(task.str("proof")))
}

fn proof_of(repo: &Repo, task: &Value, cwd: &Path, good: bool) -> Result<String> {
    let files = proof_files(repo, task, cwd, good)?;
    Ok(if good { proof_key(&files, task.str("proof")) } else { files })
}

/// The last run, {} if none.
pub fn last_proof(repo: &Repo, task: &Value) -> Value {
    let file = repo.home.join("logs").join(format!("{}-last.json", task.id()));
    fs::read(file).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_else(|| json!({}))
}

/// The result of the last run, when the same run would only cost time: it went well or takes long, and nothing changed since.
pub fn same_again(repo: &Repo, task: &Value, cwd: &Path) -> Result<Value> {
    let last = last_proof(repo, task);
    let good = good_is_proof(task);
    if last.get("about").is_some() && (last["shown"]["code"].as_i64() == Some(0) || last.num("seconds") >= long()) {
        let about = proof_of(repo, task, cwd, good)?;
        if !about.is_empty() && last.str("about") == about {
            return Ok(last);
        }
    }
    Ok(json!({}))
}

/// The saved command as it is for this copy: one written in another names that copy and its scratch folder, which are
/// not this one's, and closed here.
pub fn in_this_copy(repo: &Repo, proof: &str, cwd: &Path) -> Result<String> {
    let (Some(name), true) = (cwd.file_name(), cwd.parent() == Some(&repo.slots)) else { return Ok(proof.into()) };
    let other = format!(r"{}/(scratch-)?(?:\d+|base|build)([^\w.-]|$)", regex::escape(&repo.slots.to_string_lossy()));
    let other = Regex::new(&other).map_err(|why| Error::Fault(why.to_string()))?;
    let scratch = repo.scratch(name.to_string_lossy());
    if other.captures_iter(proof).any(|found| found.get(1).is_some()) {
        fs::create_dir_all(&scratch)?;
    }
    Ok(other.replace_all(proof, |found: &Captures| format!("{}{}", if found.get(1).is_some() { &scratch } else { cwd }.display(), &found[2])).into_owned())
}

fn run_proof(repo: &Repo, task: &Value, cwd: &Path, command: &str, name: &str, cut: f64, stopped: &mut bool) -> Result<(i32, String, f64)> {
    let timeout = repo.config().timeout_minutes as f64;
    let minutes = if cut > 0.0 { timeout.min(cut / 60.0) } else { timeout };
    let log = repo.home.join("logs").join(format!("{name}.log"));
    let mut watch = |pid| {
        let why = wasting(repo, cwd, pid, !task.is("fault"));
        *stopped |= why.is_some();
        why
    };
    run(repo.caller, command, cwd, minutes, &log, task.id(), Some(&mut watch))
}

fn good_cache(repo: &Repo, id: i64) -> PathBuf {
    repo.home.join("logs").join(format!("{id}-good.json"))
}

fn good_passes(path: &Path) -> BTreeSet<String> {
    fs::read(path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

fn save_good(path: &Path, passes: &BTreeSet<String>) -> Result<()> {
    let new = path.with_extension("tmp");
    fs::write(&new, serde_json::to_vec(passes)?)?;
    fs::rename(new, path)?;
    Ok(())
}

/// Run exit-code checks in the worker copy before it is handed in.
pub fn check_good(repo: &Repo, task: &Value, cwd: &Path) -> Result<()> {
    let commands: Vec<_> = crate::workflows::good_now(task).filter_map(|(number, line)| Some((number, line, crate::faults::command(line)?))).collect();
    if commands.is_empty() {
        return Ok(());
    }
    let id = task.id();
    let tree = proof_files(repo, task, cwd, true)?;
    let last = last_proof(repo, task);
    let cache = good_cache(repo, id);
    let mut passes = good_passes(&cache);
    let mut added = false;
    let mut failed = Vec::new();
    let mut seen: std::collections::HashMap<&str, Value> = std::collections::HashMap::new();
    for (number, line, command) in commands {
        let about = proof_key(&tree, command);
        let shown = if let Some(shown) = seen.get(command) {
            shown.clone()
        } else if !about.is_empty() && (passes.contains(&about) || last.str("about") == about && last["shown"]["code"].as_i64() == Some(0)) {
            json!({"code": 0})
        } else if command == task.str("proof") {
            take_proof(repo, task, cwd, &format!("good-{number}"), true, 0.0)?
        } else {
            let before = repo::dirty(repo.caller, cwd, &[])?.into_iter().collect();
            let command = in_this_copy(repo, command, cwd)?;
            let mut stopped = false;
            let label = format!("{id}-good-{number}");
            let (code, text, _) = remember_made(repo, task, cwd, &before, false, || run_proof(repo, task, cwd, &command, &label, 0.0, &mut stopped))?;
            let wrote = rewritten(repo.caller, cwd, &before)?;
            if !wrote.is_empty() {
                copies::set_apart(repo, task, cwd, &wrote)?;
            }
            json!({"code": code, "text": copies::tail(&text, 12)})
        };
        if shown.int("code") != 0 {
            failed.push(format!("  good {number}: {line} (exit {})\n{}", shown.int("code"), shown.str("text")));
        } else if !about.is_empty() {
            added |= passes.insert(about);
        }
        seen.insert(command, shown);
    }
    if added {
        save_good(&cache, &passes)?;
    }
    if failed.is_empty() {
        Ok(())
    } else {
        crate::stop(format!("Good checks failed:\n{}\nFix them and hand in again.", failed.join("\n")))
    }
}

/// Run the proof: {code, text, pictures}. Files it creates are remembered, so `done` leaves them out of the work.
/// `cut`: seconds after which it is stopped, 0 for none. Opens the list, so not inside `change`.
pub fn take_proof(repo: &Repo, task: &Value, cwd: &Path, label: &str, again: bool, cut: f64) -> Result<Value> {
    let caller = repo.caller;
    let id = task.id();
    let name = format!("{id}-{label}");
    if !again {
        let last = same_again(repo, task, cwd)?;
        // One from before views were compared says nothing about them.
        if last.is("shown") && (!crate::outline::gated(task) || last["shown"].get("views").is_some()) {
            let mut shown = last["shown"].clone();
            let views: Vec<String> = shown.strs("views").iter().map(|each| each.to_string()).collect();
            let rest: Vec<&str> = shown.strs("pictures").into_iter().filter(|each| !views.iter().any(|view| view == each)).collect();
            let mut kept = keep_pictures(repo, &rest.join(" "), cwd, &name, &|_| true)?;
            kept.extend(views);
            shown["pictures"] = json!(kept);
            return Ok(shown);
        }
    }
    let before: BTreeSet<String> = repo::dirty(caller, cwd, &[])?.into_iter().collect();
    let own = task.is("slot") && cwd == repo.slot(task.text("slot"));
    let good = own && good_is_proof(task);
    let start = if good { proof_of(repo, task, cwd, true)? } else { String::new() };
    let began = repo::now();
    let command = in_this_copy(repo, task.str("proof"), cwd)?;
    let unseen: HashSet<String> = copies::ignored(caller, cwd)?.into_iter().collect();
    let mut stopped = false;
    let mut proof = || run_proof(repo, task, cwd, &command, &name, cut, &mut stopped);
    let (code, text, seconds) = if own { remember_made(repo, task, cwd, &before, label != "after", proof)? } else { proof()? };
    // A reference, or a picture of an earlier run, does not show how it is now. A picture that is itself the work does.
    let mut work = before;
    work.extend(repo::names(caller, &["diff", "--name-only", &repo.main], cwd)?);
    for made in task.strs("made") {
        work.remove(made);
    }
    let work: HashSet<PathBuf> = work.iter().map(|name| cwd.join(name)).collect();
    let made_now = |file: &Path| {
        let written = file.metadata().and_then(|found| found.modified()).ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok());
        written.is_some_and(|at| at.as_secs_f64() > began - 0.05)
    };
    let fresh = |file: &Path| made_now(file) || work.contains(file);
    let (lines, rest): (Vec<&str>, Vec<&str>) = text.lines().partition(|line| line.trim_start().starts_with("compare:"));
    let said = format!("{} {command}", rest.join("\n"));
    let others = of_another(repo, task, cwd);
    let printed = once(PICTURE.find_iter(&said).map(|found| found.as_str().to_string()));
    let printed: Vec<PathBuf> = printed.iter().map(|name| cwd.join(name.strip_prefix("file://").unwrap_or(name))).filter(|file| file.is_file() && !others(file)).collect();
    let (mut printed, old): (Vec<PathBuf>, Vec<PathBuf>) = printed.into_iter().partition(|file| fresh(file));
    let mut left_out = String::new();
    if !old.is_empty() {
        let shows = still_shows(repo, task, cwd)?;
        let mut stale = Vec::new();
        for file in old {
            match shows(&file) {
                Some(true) => printed.push(file),
                Some(false) => stale.push(file.display().to_string()),
                None => {}
            }
        }
        if !stale.is_empty() {
            left_out = format!("\nNot kept, as the code is newer. Make them anew: {}", stale.join(" "));
        }
    }
    // A printed one is not taken a second time for lying in a named folder. Of a folder only what this run made counts.
    let seen: HashSet<PathBuf> = printed.iter().filter_map(|file| file.canonicalize().ok()).collect();
    let inside = in_named_folders(repo, &said, cwd).into_iter().filter(|file| !seen.contains(file) && made_now(file) && !others(file));
    let mut pictures = keep_files(repo, printed.into_iter().chain(inside), &name, &|_| true)?;
    forget_rest(repo, &name, pictures.len());
    let (views, unproven) = match crate::outline::at(task) {
        Some(_) => crate::outline::compared(repo, task, cwd, &lines.join("\n"), began, &name)?,
        None => (Vec::new(), String::new()),
    };
    pictures.extend(views.iter().cloned());
    let shown = json!({"code": code, "text": copies::tail(&text, 12) + &left_out, "pictures": pictures, "views": views, "unproven": unproven, "measures": crate::measure::said_numbers(&text)});
    if cwd == repo.slot("build") {
        // The next proof there may not lean on this one. A build cache may stay.
        for name in copies::ignored(caller, cwd)?.iter().filter(|name| !unseen.contains(*name)) {
            if !cwd.join(name).join("CACHEDIR.TAG").exists() {
                copies::remove(&cwd.join(name));
            }
        }
    }
    // A measurement takes long on purpose.
    if cut == 0.0 && !stopped && code != TIMED_OUT && !CANNOT_RUN.contains(&code) && task.str("kind") != "speed" {
        repo.change(|book| {
            repo::event(book, "proof", json!({"seconds": seconds}));
            Ok(())
        })?;
    }
    if own && code != TIMED_OUT {
        // A run that was cut off tells nothing about the whole.
        let mut now = task.clone();
        now["made"] = repo::find(&repo.read()?, id)?.get("made").cloned().unwrap_or_else(|| json!([]));
        let mut about = proof_of(repo, &now, cwd, good)?;
        if good && (stopped || about != start) {
            about.clear();
        }
        if good && !about.is_empty() && code == 0 {
            let cache = good_cache(repo, id);
            let mut passes = good_passes(&cache);
            if passes.insert(about.clone()) {
                save_good(&cache, &passes)?;
            }
        }
        let file = repo.home.join("logs").join(format!("{id}-last.json"));
        fs::write(file, serde_json::to_vec(&json!({"about": about, "seconds": seconds, "shown": shown}))?)?;
    }
    Ok(shown)
}
