//! Sets up the apps (see `agent harness hooks`): the hooks with the guard and no way to the user's screen, Claude's
//! settings, the skills and the rules. All of it is in the program, so a machine needs nothing else.

use crate::guard;
use crate::json::{self, Value};
use agent_base::provider::{Provider, ALL, WRITTEN};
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
"attribution": {"commit": "", "pr": ""}, "autoCompactWindow": 333000, "env": {"CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH": "2"}}"#;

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

pub use agent_base::provider::t3_antigravity;

/// The user's folder of this app.
fn folder_of(app: Provider) -> PathBuf {
    app.own_folder(&guard::home())
}

/// Gives such a folder the user's hooks, as `config/hooks.json` there. A file or a link that is there stays.
pub fn link_t3(home: &Path, settings: &Path) -> std::io::Result<bool> {
    let app = Provider::Google;
    let (ours, config) = (app.hook_file(&app.own_folder(home)), settings.join("config"));
    if !ours.is_file() || !config.is_dir() {
        return Ok(false);
    }
    match std::os::unix::fs::symlink(ours, config.join("hooks.json")) {
        Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        done => done.map(|()| true),
    }
}

/// A path as one word of a shell, quoted only where it needs it.
fn word(path: &str) -> String {
    if path.chars().all(|c| c.is_alphanumeric() || !c.is_ascii() || "/._-+,:@%=~".contains(c)) {
        path.into()
    } else {
        format!("'{}'", path.replace('\'', "'\\''"))
    }
}

/// The program of a guard line that names a whole path: the line is that path and `harness guard`, and nothing else.
fn whole_path(line: &str) -> Option<PathBuf> {
    let said = line.strip_suffix(" harness guard")?;
    let path = said.strip_prefix('\'').and_then(|said| said.strip_suffix('\'')).map_or_else(|| said.into(), |quoted| quoted.replace("'\\''", "'"));
    (word(&path) == said && path.starts_with('/') && path.ends_with("/agent")).then(|| path.into())
}

fn command(hook: &Value) -> Option<&str> {
    hook.get("command").and_then(Value::str).and_then(|line| std::str::from_utf8(line).ok())
}

/// A guard hook of ours, with the bare line or a whole path.
fn guards(hook: &Value) -> bool {
    command(hook).is_some_and(|line| line == GUARD || whole_path(line).is_some())
}

/// How well a line of ours works here, nothing for one that does not. The bare one works where `agent` on PATH is this
/// program (`found`), or where it is the line to have; a whole path where it leads to this program.
fn rank(held: &str, found: bool, line: &str) -> u8 {
    let this = std::env::current_exe().and_then(fs::canonicalize).ok();
    match whole_path(held) {
        Some(path) if this.is_some() && fs::canonicalize(&path).ok() == this => 2 - u8::from(found),
        Some(_) => 0,
        None if held != GUARD => 0,
        None if found => 2,
        None => u8::from(line == GUARD),
    }
}

/// The one line to have, where these hooks are there: one of ours that works stays as it is, else it is `line`.
fn kept<'a>(hooks: impl DoubleEndedIterator<Item = &'a Value>, found: bool, line: &str) -> String {
    let held = hooks.filter_map(command).map(|held| (rank(held, found, line), held)).filter(|(rank, _)| *rank > 0);
    // The first of the best.
    held.rev().max_by_key(|(rank, _)| *rank).map_or(line, |(_, held)| held).to_string()
}

/// The hooks of all these groups.
fn all(groups: &[Value]) -> impl DoubleEndedIterator<Item = &Value> {
    groups.iter().filter_map(inside).flatten()
}

/// Codex and Antigravity ask the same guard. Codex asks the user to trust a hook once, by its text and place: so nothing
/// is taken from its list, and where a hook of ours works for all tools, nothing changes. `line` is the one to have.
fn guard_the_others(found: bool, line: &str) -> Done {
    {
        let file = Provider::Codex.hook_file(&folder_of(Provider::Codex));
        let mut settings = read(&file)?;
        let mut hooks = settings.get("hooks").cloned().unwrap_or(Value::Obj(Vec::new()));
        let Value::Obj(_) = hooks else { return strange(&file) };
        let Value::Arr(mut groups) = hooks.get("PreToolUse").cloned().unwrap_or(Value::Arr(Vec::new())) else { return strange(&file) };
        if groups.iter().any(|group| inside(group).is_none()) {
            return strange(&file);
        }
        // One that is for some tools only guards too little, and is left as it is.
        let wide = |group: &Value| matches!(group.get("matcher").and_then(Value::str), None | Some(b"" | b"*" | b".*"));
        let works = groups.iter().filter(|group| wide(group)).filter_map(inside).flatten().filter_map(command).any(|held| rank(held, found, line) > 0);
        if !works {
            // The first of ours gets the right line, where it is. None there: one more at the end.
            let mut placed = false;
            for group in groups.iter_mut().filter(|group| wide(group)) {
                let Some(Value::Arr(mut list)) = group.get("hooks").cloned() else { continue };
                if let Some(first) = list.iter_mut().find(|each| !placed && guards(each)) {
                    first.set("command", Value::text(line));
                    placed = true;
                    group.set("hooks", Value::Arr(list));
                }
            }
            if !placed {
                groups.push(Value::object([("hooks", Value::Arr(vec![hook(line)]))]));
            }
            hooks.set("PreToolUse", Value::Arr(groups));
            settings.set("hooks", hooks);
            write(&file, &settings)?;
            println!("Codex runs it only after you opened Codex once and trusted it with /hooks.");
        }
    }
    {
        let file = Provider::Google.hook_file(&folder_of(Provider::Google));
        let mut settings = read(&file)?;
        let held = match settings.get("agent-harness").and_then(|held| held.get("PreToolUse")) {
            Some(Value::Arr(groups)) => groups.as_slice(),
            _ => &[],
        };
        let line = kept(all(held), found, line);
        let group = Value::object([("matcher", Value::text(".*")), ("hooks", Value::Arr(vec![hook(&line)]))]);
        // Before each call of the model too, where alone a paused agent's turn can end. Its form there has no matcher.
        let ours = Value::object([("PreToolUse", Value::Arr(vec![group])), ("PreInvocation", Value::Arr(vec![hook(&line)]))]);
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

/// The user wants long sessions made short at 300,000 tokens. Claude does it about 33,000 below its window, so 333000
/// above means this too. Only the 150,000 that one version set by itself is replaced: any other size is the user's.
const CODEX_LIMIT: &str = "model_auto_compact_token_limit = 300000";
/// Codex never waits longer than 90 % of what it takes a model to hold, 272,000 for some that hold far more, and lowers
/// this again to what each model can.
const CODEX_WINDOW: &str = "model_context_window = 350000";
const CODEX_WRONG: &str = "model_auto_compact_token_limit = 150000";

fn claude(line: &str) -> Done {
    let file = Provider::Claude.hook_file(&folder_of(Provider::Claude));
    let mut settings = read(&file)?;
    let was = settings.clone();
    if settings.get("autoCompactWindow").is_some_and(|held| held.same(&json::parse(b"183000").expect("a number"))) {
        settings.set("autoCompactWindow", json::parse(b"333000").expect("a number"));
    }
    add(&mut settings, &json::parse(SETTINGS.as_bytes()).expect("written above"));
    // Every tool: a paused worker ends at any.
    // At the start of a session the guard speaks only after the conversation was shortened.
    let wanted = [("PreToolUse", vec![line]), ("SessionStart", vec![NO_SCREEN, line])].map(|(event, lines)| {
        (event, Value::object([("hooks", Value::Arr(lines.into_iter().map(hook).collect()))]))
    });
    let mut there = Vec::new();
    let mut hooks = Value::Obj(Vec::new());
    match settings.get("hooks") {
        Some(Value::Obj(events)) => {
            for (event, groups) in events {
                let Value::Arr(groups) = groups else { return strange(&file) };
                let mut kept = Vec::new();
                for group in groups {
                    let Some(held) = inside(group) else { return strange(&file) };
                    if held.iter().any(|each| !matches!(each, Value::Obj(_)) || !matches!(each.get("command"), None | Some(Value::Str(_)))) {
                        return strange(&file);
                    }
                    let theirs: Vec<Value> = held.iter().filter(|each| !guards(each) && !command(each).is_some_and(|held| ours(held.as_bytes()))).cloned().collect();
                    // Only ours goes: what the user put beside it stays, with the group's matcher.
                    let exact = wanted.iter().find(|(name, ours)| event.as_slice() == name.as_bytes() && group.same(ours) && !there.contains(name));
                    if let Some((name, _)) = exact {
                        // Where it is, so the file stays as it is when nothing else is to do.
                        there.push(*name);
                        kept.push(group.clone());
                    } else if theirs.len() == held.len() {
                        kept.push(group.clone());
                    } else if !theirs.is_empty() {
                        let mut group = group.clone();
                        group.set("hooks", Value::Arr(theirs));
                        kept.push(group);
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
    for (event, ours) in wanted.into_iter().filter(|(event, _)| !there.contains(event)) {
        let mut groups = match hooks.get(event) {
            Some(Value::Arr(groups)) => groups.clone(),
            _ => Vec::new(),
        };
        groups.push(ours);
        hooks.set(event, Value::Arr(groups));
    }
    settings.set("hooks", hooks);
    if settings.same(&was) {
        return Some(());
    }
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
    for app in ALL {
        let apps = app.skills(&guard::home(), &folder_of(app));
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
    let whole = named.map_or_else(String::new, |program| format!("\n- PATH does not find `agent` here: write `{program}` for it."));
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

/// Set up the apps. What others put there stays, and what an older version put there goes. `command` is "agent", or for
/// `here` the path of the program; `found`: `agent` on PATH is this program. Where it is not, `here` names the path in all
/// apps and their rules.
pub fn install(command: &str, found: bool) -> i32 {
    let here = command != "agent";
    let claudes = if here { format!("{} harness guard", word(command)) } else { GUARD.into() };
    let whole = here && !found;
    let line = if whole { claudes.clone() } else { GUARD.into() };
    let named = whole.then(|| word(command));
    let named = named.as_deref();
    // Every app gets all of it, also one that was never used here: one setup is all that a cloud machine gets.
    let mut done: Vec<Done> = ALL.iter().map(|&app| told(&folder_of(app), fs::create_dir_all(folder_of(app)))).collect();
    done.push(skills(&folder()));
    let config = folder_of(Provider::Codex).join("config.toml");
    done.push(keep_off_the_screen(&config).and_then(|()| set_up_codex(&config)).and_then(|()| guard_the_others(found, &line)));
    done.push(claude(&claudes));
    done.extend(ALL.iter().map(|&app| rules(&folder_of(app).join(app.rules_file()), named)));
    done.extend(ALL.iter().map(|&app| scout(app, &folder_of(app))));
    i32::from(done.contains(&None))
}

/// Every call of Codex's web tool carries this, so little is read back. What the user said about it stays.
fn web_search_low(old: &str, new: &mut String) {
    let mut table = "";
    let theirs = old.lines().map(str::trim).any(|line| {
        if line.starts_with('[') {
            table = line;
        }
        // Set already, or written in a way after which the table cannot be opened.
        line.starts_with("[tools.web_search") || line.starts_with("tools.") || line.starts_with("tools =") || table == "[tools]" && line.starts_with("web_search")
    });
    if !theirs {
        let gap = if new.ends_with('\n') { "" } else { "\n" };
        new.push_str(&format!("{gap}\n[tools.web_search]\ncontext_size = \"low\"\n"));
    }
}

/// The harness's scout. A definition of the user's under that name stays, and so does all that belongs to it.
fn scout(app: Provider, folder: &Path) -> Done {
    let ours = |file: &Path| match fs::read_to_string(file) {
        Ok(text) => text.contains(WRITTEN),
        Err(why) => why.kind() == std::io::ErrorKind::NotFound,
    };
    if !ours(&app.scout_file(folder)) {
        return Some(());
    }
    for (file, text) in app.scout_files(folder) {
        if ours(&file) && !fs::read(&file).is_ok_and(|held| held == text.as_bytes()) {
            put(&file, &text)?;
        }
    }
    Some(())
}

/// What Claude's settings say, in Codex's words, where the user has said nothing: when a long session is made short and
/// how deep a helper starts helpers. Codex 0.180.0 has no key that leaves the attribution off.
fn set_up_codex(file: &Path) -> Done {
    let old = if file.exists() { told(file, fs::read_to_string(file))? } else { String::new() };
    let mut new = old.clone();
    if !old.contains("model_auto_compact_token_limit") {
        new.insert_str(0, &format!("{CODEX_LIMIT}\n"));
    }
    // Only above the first table: one in a table of the user's is theirs.
    for line in old.split_inclusive('\n').take_while(|line| !line.trim_start().starts_with('[')) {
        if line.trim_end() == CODEX_WRONG {
            new = new.replacen(line.trim_end(), CODEX_LIMIT, 1);
        }
    }
    if !old.contains("model_context_window") {
        let top = new.find("\n[").unwrap_or(new.len());
        if let Some(at) = new[..top].find(CODEX_LIMIT) {
            new.insert_str(at + CODEX_LIMIT.len(), &format!("\n{CODEX_WINDOW}"));
        }
    }
    // A table that is written by dotted names elsewhere cannot be opened again.
    if !old.contains("max_depth") && !old.lines().any(|line| line.trim_start().starts_with("agents.") || line.trim_start().starts_with("agents =")) {
        match new.find("\n[agents]\n") {
            Some(at) => new.insert_str(at + "\n[agents]\n".len(), "max_depth = 2\n"),
            None => {
                let gap = if new.ends_with('\n') { "" } else { "\n" };
                new.push_str(&format!("{gap}\n[agents]\nmax_depth = 2\n"));
            }
        }
    }
    web_search_low(&old, &mut new);
    if new == old {
        return Some(());
    }
    put(file, &new)
}
