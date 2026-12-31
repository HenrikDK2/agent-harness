//! Sets up the apps (see `agent harness hooks`): the hooks with the guard and no way to the user's screen, Claude's
//! settings, the skills and the rules. All of it is in the program, so a machine needs nothing else.

use crate::guard;
use crate::json::{self, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// What an agent runs has no way to the user's screen, so it opens no window there. Drawing without a window still works.
const NO_SCREEN: &str = r#"[ -z "$CLAUDE_ENV_FILE" ] || echo "unset DISPLAY WAYLAND_DISPLAY" >> "$CLAUDE_ENV_FILE""#;

/// The line that Codex was asked to trust: it never changes.
const GUARD: &str = "agent harness guard";

const RULES: &str = include_str!("../../../../AGENTS.md");
/// Every folder of `skills/` (a test holds that none is missing).
const SKILLS: [(&str, &str); 4] = [
    ("goal-prompt", include_str!("../../../../skills/goal-prompt/SKILL.md")),
    ("grill-me", include_str!("../../../../skills/grill-me/SKILL.md")),
    ("handoff", include_str!("../../../../skills/handoff/SKILL.md")),
    ("wrap-up", include_str!("../../../../skills/wrap-up/SKILL.md")),
];
/// Claude's settings, where the user has said nothing about it.
const SETTINGS: &str = r#"{"skillListingMaxDescChars": 120, "disableClaudeAiConnectors": true, "enableArtifact": false, "enableWorkflows": false,
"attribution": {"commit": "", "pr": ""}, "autoCompactWindow": 400000, "env": {"CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH": "2"}}"#;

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

fn hook(line: &str) -> Value {
    Value::object([("type", Value::text("command")), ("command", Value::text(line)), ("timeout", Value::Int("10".into()))])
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

/// Where T3 Code keeps the settings folders of its Antigravity agents, one each, which `agy` gets as `GEMINI_HOME`.
pub fn t3_antigravity(home: &Path) -> PathBuf {
    home.join(".t3/userdata/providers/antigravity")
}

/// Gives such a folder the user's hooks, as `config/hooks.json` there. A file or a link that is there stays.
pub fn link_t3(home: &Path, settings: &Path) -> std::io::Result<bool> {
    let (ours, config) = (home.join(".gemini/config/hooks.json"), settings.join("config"));
    if !ours.is_file() || !config.is_dir() {
        return Ok(false);
    }
    match std::os::unix::fs::symlink(ours, config.join("hooks.json")) {
        Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        done => done.map(|()| true),
    }
}

/// Codex and Antigravity ask the same guard. Codex asks the user to trust a hook once, by its text and place: so the text
/// never changes where `agent` is on PATH, and it is never moved. Where it is not, `line` names the whole path.
fn guard_the_others(codex: &Path, line: &str) -> Done {
    if codex.is_dir() {
        let file = codex.join("hooks.json");
        let mut settings = read(&file)?;
        let mut hooks = settings.get("hooks").cloned().unwrap_or(Value::Obj(Vec::new()));
        let Value::Obj(_) = hooks else { return strange(&file) };
        let Value::Arr(mut groups) = hooks.get("PreToolUse").cloned().unwrap_or(Value::Arr(Vec::new())) else { return strange(&file) };
        let mut there = false;
        for group in &groups {
            let Some(held) = inside(group) else { return strange(&file) };
            there |= held.iter().filter_map(|each| each.get("command").and_then(Value::str)).any(|held| {
                // One with the whole path works also where the bare line would, and two would both act.
                held == line.as_bytes() || line == GUARD && held.ends_with(format!("/{GUARD}").as_bytes())
            });
        }
        if !there {
            // The bare line finds nothing here, so the whole path takes its place.
            let mut replaced = false;
            for group in &mut groups {
                let Some(Value::Arr(mut held)) = group.get("hooks").cloned() else { continue };
                for each in &mut held {
                    if line != GUARD && each.get("command").and_then(Value::str) == Some(GUARD.as_bytes()) {
                        each.set("command", Value::text(line));
                        replaced = true;
                    }
                }
                group.set("hooks", Value::Arr(held));
            }
            if !replaced {
                groups.push(Value::object([("hooks", Value::Arr(vec![hook(line)]))]));
            }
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
        let group = Value::object([("matcher", Value::text(".*")), ("hooks", Value::Arr(vec![hook(line)]))]);
        let ours = Value::object([("PreToolUse", Value::Arr(vec![group]))]);
        if !settings.get("agent-harness").is_some_and(|held| held.same(&ours)) {
            settings.set("agent-harness", ours);
            write(&file, &settings)?;
        }
    }
    let home = guard::home();
    for each in fs::read_dir(t3_antigravity(&home)).into_iter().flatten().flatten() {
        let file = each.path().join("config/hooks.json");
        if told(&file, link_t3(&home, &each.path()))? {
            println!("Hooks are in {}", file.display());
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
    add(&mut settings, &json::parse(SETTINGS.as_bytes()).expect("written above"));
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

/// What is not there yet is added. What the user said stays.
fn add(into: &mut Value, ours: &Value) {
    let (Value::Obj(into), Value::Obj(ours)) = (into, ours) else { return };
    for (name, value) in ours {
        match into.iter_mut().find(|(held, _)| held == name) {
            Some((_, held)) => add(held, value),
            None => into.push((name.clone(), value.clone())),
        }
    }
}

/// In one step, so no app reads half of it. A file that was there keeps its rights.
fn put(file: &Path, text: &str) -> Done {
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(".new");
    let new = file.with_file_name(name);
    let done = file.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::write(&new, text)).and_then(|()| {
        if let Ok(about) = fs::metadata(file) {
            fs::set_permissions(&new, about.permissions())?;
        }
        fs::rename(&new, file)
    });
    told(file, done)
}

/// Where the harness keeps what the apps read.
pub fn folder() -> PathBuf {
    let config = std::env::var_os("XDG_CONFIG_HOME").filter(|at| !at.is_empty()).map_or_else(|| guard::home().join(".config"), PathBuf::from);
    config.join("agent-harness")
}

/// The rules and skills in the harness's folder, and a link to each skill where the apps look. A folder that is a link is
/// looked after by someone else (Nix, `tests/ship`), and what the user has under the name of a skill stays.
fn skills(harness: &Path) -> Done {
    if !harness.is_symlink() {
        let files = SKILLS.iter().map(|(name, text)| (harness.join("skills").join(name).join("SKILL.md"), *text));
        for (file, text) in files.chain([(harness.join("AGENTS.md"), RULES)]) {
            if !fs::read(&file).is_ok_and(|held| held == text.as_bytes()) {
                put(&file, text)?;
            }
        }
    }
    for apps in [".agents/skills", ".claude/skills", ".gemini/config/skills"] {
        let apps = guard::home().join(apps);
        told(&apps, fs::create_dir_all(&apps))?;
        for (name, _) in SKILLS {
            let (link, to) = (apps.join(name), harness.join("skills").join(name));
            match fs::read_link(&link) {
                // Ours from before, or one that leads nowhere.
                Ok(old) if old != to && (old.starts_with(harness.join("skills")) || !link.exists()) => told(&link, fs::remove_file(&link))?,
                Ok(_) => continue,
                Err(_) if link.symlink_metadata().is_ok() => continue,
                Err(_) => {}
            }
            if to.is_dir() {
                told(&link, std::os::unix::fs::symlink(&to, &link))?;
            }
        }
    }
    Some(())
}

/// The rules in the file that an app reads for all projects, between two marks, beside what the user wrote there.
/// A link is someone else's to write.
fn rules(file: &Path, named: Option<&str>) -> Done {
    const BEGIN: &str = "<!-- agent-harness:begin -->";
    const END: &str = "<!-- agent-harness:end -->";
    let old = match fs::symlink_metadata(file) {
        Ok(about) if !about.is_file() => return Some(()),
        Ok(_) => told(file, fs::read_to_string(file))?,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(why) => return told(file, Err(why)),
    };
    let whole = named.map_or_else(String::new, |program| format!("\n- `agent` is not on PATH here: write `{program}` for it."));
    let block = format!("{BEGIN}\n{}{whole}\n{END}\n", RULES.trim());
    let new = match old.split_once(BEGIN).and_then(|(head, tail)| Some((head, tail.split_once(END)?.1))) {
        Some((head, rest)) => {
            let gap = if head.trim().is_empty() { "" } else { "\n\n" };
            format!("{}{gap}{block}{}", head.trim_end(), rest.trim_start_matches('\n'))
        }
        None if !old.trim().is_empty() => format!("{}\n\n{block}", old.trim_end()),
        None => block,
    };
    if new == old {
        return Some(());
    }
    put(file, &new)
}

/// Set up the apps. What others put there stays, and what an older version put there goes. `whole`: `command` is the path
/// of a program that is not on PATH, so all apps and their rules name it.
pub fn install(command: &str, whole: bool) -> i32 {
    let line = if whole { format!("{command} harness guard") } else { GUARD.into() };
    let named = whole.then_some(command);
    let codex = std::env::var_os("CODEX_HOME").filter(|at| !at.is_empty()).map_or_else(|| guard::home().join(".codex"), PathBuf::from);
    // In this order: an app gets its hooks where its folder is, and the skills make those of Claude and Gemini.
    let done = [
        skills(&folder()),
        keep_off_the_screen(&codex.join("config.toml")).and_then(|()| guard_the_others(&codex, &line)),
        claude(command),
        rules(&guard::home().join(".claude/CLAUDE.md"), named),
        rules(&guard::home().join(".gemini/GEMINI.md"), named),
        rules(&codex.join("AGENTS.md"), named),
    ];
    i32::from(done.contains(&None))
}
