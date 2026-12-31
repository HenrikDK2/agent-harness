//! Proofs and their pictures.

use regex::Regex;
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

/// A picture's name in a text, whatever the case of the letters. Python's `IMAGE`.
pub const IMAGE: &str = r#"(?i)[^\s'"()<>=\[\]]+\.(?:png|jpe?g|webp|gif|svg)\b"#;
pattern!(PICTURE, IMAGE);

// ---------------------------------------------------------------- proofs

/// Copies of the pictures a text names, so they stay as they were.
pub fn keep_pictures(repo: &Repo, text: &str, cwd: &Path, label: &str, fresh: &dyn Fn(&Path) -> bool) -> Result<Vec<String>> {
    let folder = repo.home.join("pictures");
    let mut kept = Vec::new();
    for name in once(PICTURE.find_iter(text).map(|found| found.as_str().to_string())) {
        let source = cwd.join(name.strip_prefix("file://").unwrap_or(&name));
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

/// What this proof would be about: the command, and the content of all that the task changed. Nothing when that cannot be told.
fn proof_of(repo: &Repo, task: &Value, cwd: &Path) -> Result<String> {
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
        let base = repo::git_fine(caller, &["merge-base", &repo.main, "HEAD"], cwd)?;
        let base = String::from_utf8_lossy(&base.stdout).trim().to_string();
        let mut add = vec!["add", "-A", "--", "."];
        add.extend(made.iter().map(String::as_str));
        if base.is_empty() || !repo::git_with(caller, &add, cwd, &env, None)?.status.success() {
            return Ok(None);
        }
        let changed = repo::git_with(caller, &["diff-index", "--cached", "--no-renames", &base], cwd, &env, None)?;
        if !changed.status.success() {
            return Err(Error::Fault(String::from_utf8_lossy(&changed.stderr).trim().to_string()));
        }
        Ok(Some(String::from_utf8_lossy(&changed.stdout).into_owned()))
    })();
    let _ = fs::remove_dir_all(&folder);
    let Some(changed) = changed? else { return Ok(String::new()) };
    let mut about = vec![task.str("proof").to_string()];
    about.extend(lines(changed.trim_end()).map(|line| line.split(' ').skip(1).step_by(2).collect::<Vec<_>>().join(" ")));
    Ok(repo::sha1(about.join("\n").as_bytes()))
}

/// The last run, {} if none.
pub fn last_proof(repo: &Repo, task: &Value) -> Value {
    let file = repo.home.join("logs").join(format!("{}-last.json", task.id()));
    fs::read(file).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_else(|| json!({}))
}

/// The result of the last run, when the same run would only cost time: it went well or takes long, and nothing changed since.
pub fn same_again(repo: &Repo, task: &Value, cwd: &Path) -> Result<Value> {
    let last = last_proof(repo, task);
    if last.get("about").is_some() && (last["shown"]["code"].as_i64() == Some(0) || last.num("seconds") >= long()) {
        let about = proof_of(repo, task, cwd)?;
        if !about.is_empty() && last.str("about") == about {
            return Ok(last);
        }
    }
    Ok(json!({}))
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
    let began = repo::now();
    let unseen: HashSet<String> = copies::ignored(caller, cwd)?.into_iter().collect();
    let mut stopped = false;
    let mut proof = || {
        let timeout = repo.config().timeout_minutes as f64;
        let minutes = if cut > 0.0 { timeout.min(cut / 60.0) } else { timeout };
        let log = repo.home.join("logs").join(format!("{name}.log"));
        // A repair of the check may have to run it all.
        let mut watch = |pid| {
            let why = wasting(repo, cwd, pid, !task.is("fault"));
            stopped |= why.is_some();
            why
        };
        run(caller, task.str("proof"), cwd, minutes, &log, id, Some(&mut watch))
    };
    let (code, text, seconds) = if own { remember_made(repo, task, cwd, &before, proof)? } else { proof()? };
    // A reference, or a picture of an earlier run, does not show how it is now. A picture that is itself the work does.
    let mut work = before;
    work.extend(repo::names(caller, &["diff", "--name-only", &repo.main], cwd)?);
    for made in task.strs("made") {
        work.remove(made);
    }
    let work: HashSet<PathBuf> = work.iter().map(|name| cwd.join(name)).collect();
    let fresh = |file: &Path| {
        let written = file.metadata().and_then(|found| found.modified()).ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok());
        written.is_some_and(|at| at.as_secs_f64() > began - 0.05) || work.contains(file)
    };
    let (lines, rest): (Vec<&str>, Vec<&str>) = text.lines().partition(|line| line.trim_start().starts_with("compare:"));
    let mut pictures = keep_pictures(repo, &format!("{} {}", rest.join("\n"), task.str("proof")), cwd, &name, &fresh)?;
    let (views, unproven) = match crate::outline::at(task) {
        Some(_) => crate::outline::compared(repo, task, cwd, &lines.join("\n"), began, &name)?,
        None => (Vec::new(), String::new()),
    };
    pictures.extend(views.iter().cloned());
    let shown = json!({"code": code, "text": copies::tail(&text, 12), "pictures": pictures, "views": views, "unproven": unproven});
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
        let about = proof_of(repo, &now, cwd)?;
        let file = repo.home.join("logs").join(format!("{id}-last.json"));
        fs::write(file, serde_json::to_vec(&json!({"about": about, "seconds": seconds, "shown": shown}))?)?;
    }
    Ok(shown)
}
