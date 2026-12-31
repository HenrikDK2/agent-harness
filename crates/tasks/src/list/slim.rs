//! A second Claude entry in T3 Code's settings, for workers only, which leaves out the tools and lists they never use.
//! It is added once, beside the user's own, and from then on it is the user's: never added again, and changed only once,
//! where it still holds the words of an earlier version that kept workers from sending scouts.
//! The settings can hold secrets, so nothing of them is printed or noted.

use serde_json::{json, Map, Value};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use super::Caller;

pub(crate) const NAME: &str = "claudeWorker";
const USUAL: &str = "claudeAgent";
const ARGS: &str = "--disallowedTools=AskUserQuestion,ScheduleWakeup,ReportFindings,ListAgents,Skill --disable-slash-commands";
const NO_SCOUTS: &str = "--disallowedTools=Agent,AskUserQuestion,";
const SCOUTS: &str = "--disallowedTools=AskUserQuestion,";
const LESS: [&str; 2] = ["CLAUDE_CODE_DISABLE_AUTO_MEMORY", "CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS"];
/// What an entry of the known form can have.
const FORM: [&str; 7] = ["driver", "displayName", "accentColor", "environment", "enabled", "usageAccess", "config"];

fn settings(caller: &Caller) -> PathBuf {
    caller.home().join(".t3/userdata/settings.json")
}

fn usable(entry: &Value) -> bool {
    entry["driver"] == USUAL && entry.get("enabled").is_none_or(|on| on == &Value::Bool(true))
}

/// Whether Claude's workers can be started on it.
pub(crate) fn on(caller: &Caller) -> bool {
    let read = || serde_json::from_slice::<Value>(&fs::read(settings(caller)).ok()?).ok();
    read().is_some_and(|said| usable(&said["providerInstances"][NAME]))
}

/// The new entry, with all of the usual one that decides which program runs and who is signed in. None where that
/// cannot be taken over as it is.
fn entry(usual: &Value) -> Option<Value> {
    if !usable(usual) || usual.as_object()?.keys().any(|key| !FORM.contains(&key.as_str())) {
        return None;
    }
    let mut environment = match usual.get("environment") {
        Some(found) => found.as_array()?.clone(),
        None => Vec::new(),
    };
    for each in &environment {
        // A sensitive value is kept elsewhere, under the name of its own entry: a copy would have none.
        let plain = each["name"].is_string() && each["value"].is_string() && each["sensitive"] == false;
        if !plain || each.as_object()?.keys().any(|key| !["name", "value", "sensitive"].contains(&key.as_str())) {
            return None;
        }
    }
    for name in LESS {
        if !environment.iter().any(|each| each["name"] == name) {
            environment.push(json!({"name": name, "value": "1", "sensitive": false}));
        }
    }
    let mut config: Map<String, Value> = match usual.get("config") {
        Some(found) => found.as_object()?.clone(),
        None => Map::new(),
    };
    if config.get("enabled").is_some_and(|on| on != &Value::Bool(true)) {
        return None;
    }
    let own = match config.get("launchArgs") {
        Some(found) => found.as_str()?.trim(),
        None => "",
    };
    // A second list of refused tools would take the place of theirs, and after `--` nothing is an option.
    if own.split_whitespace().any(|word| word == "--" || word.starts_with("--disallowed")) {
        return None;
    }
    let args = if own.is_empty() { ARGS.to_string() } else { format!("{own} {ARGS}") };
    config.insert("launchArgs".into(), args.into());
    Some(json!({"driver": USUAL, "displayName": "Claude worker", "enabled": true, "usageAccess": "allowed", "environment": environment, "config": config}))
}

/// Puts `new` in the place of the file, with its rights, unless it is no longer what was read.
fn swap(file: &Path, read: &[u8], new: &[u8], before: impl FnOnce() -> io::Result<()>) -> io::Result<bool> {
    let found = fs::symlink_metadata(file)?;
    // A link stays what it is, and another's file stays theirs.
    if !found.file_type().is_file() || found.nlink() != 1 || found.uid() != unsafe { libc::geteuid() } {
        return Ok(false);
    }
    let beside = file.with_extension(format!("json.agent-{}", std::process::id()));
    let mut out = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&beside)?;
    let done = (|| {
        out.write_all(new)?;
        out.set_permissions(fs::Permissions::from_mode(found.mode() & 0o7777))?;
        out.sync_all()?;
        before()?;
        if fs::read(file)? != read {
            return Ok(false);
        }
        fs::rename(&beside, file).map(|()| true)
    })();
    if !matches!(done, Ok(true)) {
        let _ = fs::remove_file(&beside);
    }
    done
}

/// For a lead in T3. What goes wrong is tried again the next time, and nothing is said.
pub(crate) fn add(caller: &Caller) {
    let _ = try_add(caller);
}

fn try_add(caller: &Caller) -> Option<()> {
    if caller.var("T3CODE_THREAD_ID").is_empty() || !caller.var("AGENT_ID").is_empty() || caller.var_os("AGENT_ROOM").is_some() {
        return None;
    }
    let added = caller.home().join(".local/state/agent-harness/t3-worker");
    let freed = added.with_file_name("t3-worker-scouts");
    if added.exists() && freed.exists() {
        return None;
    }
    let file = settings(caller);
    if !fs::symlink_metadata(&file).ok()?.file_type().is_file() {
        return None;
    }
    let read = fs::read(&file).ok()?;
    let mut said: Value = serde_json::from_slice(&read).ok()?;
    let all = said.get_mut("providerInstances")?.as_object_mut()?;
    fs::create_dir_all(added.parent()?).ok()?;
    if let Some(entry) = all.get_mut(NAME) {
        // It is there already: removed later, it stays away.
        File::create(&added).ok()?;
        let old = entry["config"]["launchArgs"].as_str().filter(|args| args.contains(NO_SCOUTS));
        let Some(new) = old.map(|args| args.replace(NO_SCOUTS, SCOUTS)) else { return File::create(&freed).ok().map(drop) };
        entry["config"]["launchArgs"] = new.into();
        return write(&file, &read, &said, &freed);
    }
    if added.exists() {
        return None;
    }
    let usual = all.get(USUAL)?;
    let own = ["config", "environment"].iter().any(|key| usual.get(*key).is_some());
    if !own && !crate::usage::signed_in(caller, "Claude") {
        return None;
    }
    let new = entry(usual)?;
    all.insert(NAME.into(), new);
    write(&file, &read, &said, &added)
}

/// The settings as they are now, and a note that it was done, so that it never is again.
fn write(file: &Path, read: &[u8], said: &Value, note: &Path) -> Option<()> {
    let mut text = serde_json::to_vec_pretty(said).ok()?;
    if read.ends_with(b"\n") {
        text.push(b'\n');
    }
    // Noted before it is there, so it is never added twice; and only by one of two leads at once.
    let mut noted = false;
    let done = swap(file, read, &text, || {
        File::options().write(true).create_new(true).open(note)?;
        noted = true;
        Ok(())
    });
    if noted && !matches!(done, Ok(true)) {
        let _ = fs::remove_file(note);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_changed_meanwhile_is_left_as_it_is() {
        let folder = std::env::temp_dir().join(format!("agent-slim-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("settings.json");
        fs::write(&file, "old").unwrap();
        assert!(!swap(&file, b"old", b"new", || fs::write(&file, "theirs")).unwrap());
        assert_eq!(fs::read_to_string(&file).unwrap(), "theirs");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        assert!(swap(&file, b"theirs", b"new", || Ok(())).unwrap());
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
        fs::remove_file(&file).unwrap();
        fs::remove_dir(&folder).unwrap();
    }
}
