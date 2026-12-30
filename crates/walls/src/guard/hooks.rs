//! Puts the hooks into the settings of the apps: the guard, and no way to the user's screen (see `agent harness hooks`).

use crate::guard;
use crate::json::{self, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// What an agent runs has no way to the user's screen, so it opens no window there. Drawing without a window still works.
const NO_SCREEN: &str = r#"[ -z "$CLAUDE_ENV_FILE" ] || echo "unset DISPLAY WAYLAND_DISPLAY" >> "$CLAUDE_ENV_FILE""#;

/// The line that Codex was asked to trust: it never changes.
const GUARD: &str = "agent harness guard";

/// Nothing: the reason is said.
type Done = Option<()>;

fn told<T>(file: &Path, done: std::io::Result<T>) -> Option<T> {
    done.map_err(|why| eprintln!("agent harness hooks: {}: {why}", file.display())).ok()
}

fn strange<T>(file: &Path) -> Option<T> {
    eprintln!("agent harness hooks: {}: not what the app writes, so nothing is changed in it", file.display());
    None
}

fn read(file: &Path) -> Option<Value> {
    let empty = Value::Obj(Vec::new());
    if !file.exists() {
        return Some(empty);
    }
    let text = told(file, fs::read_to_string(file))?;
    if text.trim().is_empty() {
        return Some(empty);
    }
    match json::parse(text.as_bytes()) {
        Some(settings @ Value::Obj(_)) => Some(settings),
        _ => strange(file),
    }
}

fn write(file: &Path, settings: &Value) -> Done {
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(".new");
    let new = file.with_file_name(name);
    let mut text = json::dump(settings, true);
    text.push(b'\n');
    told(file, fs::write(&new, text).and_then(|()| fs::rename(&new, file)))?;
    println!("Hooks are in {}", file.display());
    Some(())
}

/// Codex has a setting for it. One that the user wrote stays.
fn keep_off_the_screen(file: &Path) -> Done {
    let text = if file.exists() { told(file, fs::read_to_string(file))? } else { String::new() };
    if file.parent().is_some_and(Path::is_dir) && !text.contains("shell_environment_policy") {
        let gap = if text.ends_with('\n') || text.is_empty() { "" } else { "\n" };
        let add = format!("{gap}\n# No windows on the user's screen.\n[shell_environment_policy]\nexclude = [\"DISPLAY\", \"WAYLAND_DISPLAY\"]\n");
        told(file, fs::OpenOptions::new().append(true).create(true).open(file).and_then(|mut out| out.write_all(add.as_bytes())))?;
        println!("Codex opens no windows: {}", file.display());
    }
    Some(())
}

fn hook() -> Value {
    Value::object([("type", Value::text("command")), ("command", Value::text(GUARD)), ("timeout", Value::Int("10".into()))])
}

/// The hooks of one group, where it is a group.
fn inside(group: &Value) -> Option<&[Value]> {
    let Value::Obj(_) = group else { return None };
    match group.get("hooks") {
        Some(Value::Arr(hooks)) => Some(hooks),
        None => Some(&[]),
        _ => None,
    }
}

/// Codex and Antigravity ask the same guard. Codex asks the user to trust a hook once, by its text and place: so the text never changes and it is never moved.
fn guard_the_others(codex: &Path) -> Done {
    if codex.is_dir() {
        let file = codex.join("hooks.json");
        let mut settings = read(&file)?;
        let mut hooks = settings.get("hooks").cloned().unwrap_or(Value::Obj(Vec::new()));
        let Value::Obj(_) = hooks else { return strange(&file) };
        let Value::Arr(mut groups) = hooks.get("PreToolUse").cloned().unwrap_or(Value::Arr(Vec::new())) else { return strange(&file) };
        let mut there = false;
        for group in &groups {
            let Some(held) = inside(group) else { return strange(&file) };
            there |= held.iter().any(|each| each.get("command").and_then(Value::str) == Some(GUARD.as_bytes()));
        }
        if !there {
            groups.push(Value::object([("hooks", Value::Arr(vec![hook()]))]));
            hooks.set("PreToolUse", Value::Arr(groups));
            settings.set("hooks", hooks);
            write(&file, &settings)?;
            println!("Codex runs it only after you opened Codex once and trusted it with /hooks.");
        }
    }
    let google = guard::home().join(".gemini/config");
    if google.is_dir() {
        let file = google.join("hooks.json");
        let mut settings = read(&file)?;
        let group = Value::object([("matcher", Value::text(".*")), ("hooks", Value::Arr(vec![hook()]))]);
        let ours = Value::object([("PreToolUse", Value::Arr(vec![group]))]);
        if !settings.get("agent-harness").is_some_and(|held| held.same(&ours)) {
            settings.set("agent-harness", ours);
            write(&file, &settings)?;
        }
    }
    Some(())
}

/// Whether an older version, or this one, put this hook there.
fn ours(command: &[u8]) -> bool {
    let text = String::from_utf8_lossy(command);
    let part = |c: char| c.is_alphanumeric() || c == '_';
    text == NO_SCREEN
        || text.match_indices("agent harness ").any(|(at, found)| !text[..at].chars().next_back().is_some_and(part) && text[at + found.len()..].chars().next().is_some_and(part))
}

fn claude(command: &str) -> Done {
    let file = guard::home().join(".claude/settings.json");
    if !file.parent().is_some_and(Path::is_dir) {
        return Some(());
    }
    let mut settings = read(&file)?;
    let mut hooks = Value::Obj(Vec::new());
    match settings.get("hooks") {
        Some(Value::Obj(events)) => {
            for (event, groups) in events {
                let Value::Arr(groups) = groups else { return strange(&file) };
                let mut kept = Vec::new();
                for group in groups {
                    let Some(held) = inside(group) else { return strange(&file) };
                    let mut old = false;
                    for each in held {
                        let Value::Obj(_) = each else { return strange(&file) };
                        match each.get("command") {
                            Some(Value::Str(line)) => old |= ours(line),
                            None => {}
                            _ => return strange(&file),
                        }
                    }
                    if !old {
                        kept.push(group.clone());
                    }
                }
                if let (false, Value::Obj(pairs)) = (kept.is_empty(), &mut hooks) {
                    pairs.push((event.clone(), Value::Arr(kept)));
                }
            }
        }
        None => {}
        _ => return strange(&file),
    }
    // Every tool: a paused worker ends at any.
    for (event, line) in [("PreToolUse", format!("{command} harness guard")), ("SessionStart", NO_SCREEN.to_string())] {
        let entry = Value::object([("type", Value::text("command")), ("command", Value::text(line)), ("timeout", Value::Int("10".into()))]);
        let mut groups = match hooks.get(event) {
            Some(Value::Arr(groups)) => groups.clone(),
            _ => Vec::new(),
        };
        groups.push(Value::object([("hooks", Value::Arr(vec![entry]))]));
        hooks.set(event, Value::Arr(groups));
    }
    settings.set("hooks", hooks);
    write(&file, &settings)
}

/// Put the hooks into the settings of the apps. What others put there stays, and what an older version put there goes.
pub fn install(command: &str) -> i32 {
    let codex = std::env::var_os("CODEX_HOME").filter(|at| !at.is_empty()).map_or_else(|| guard::home().join(".codex"), PathBuf::from);
    let done = keep_off_the_screen(&codex.join("config.toml")).and_then(|()| guard_the_others(&codex)).and_then(|()| claude(command));
    i32::from(done.is_none())
}
