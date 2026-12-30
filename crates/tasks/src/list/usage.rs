//! What each provider has left, and so which one works next.

use serde_json::{json, Map, Value};
use std::fs;
use std::io::{BufRead, Write};
use std::process::{Child, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use super::repo::{ascii, now, Fields};
use super::Caller;

/// Seconds. An older answer is asked for again, and a much older one no longer counts.
pub const FRESH: f64 = 5.0 * 60.0;
pub const OLD: f64 = 2.0 * 3600.0;
/// Percent of the five hours.
pub const RESTS: i64 = 10;

/// {name: {asked, at, week, hours (null: no such limit)}} for each provider that is used on this computer.
pub fn left(caller: &Caller) -> Value {
    let file = caller.home().join(".local/state/agent-harness/usage.json");
    let mut known: Map<String, Value> = fs::read(&file).ok().and_then(|said| serde_json::from_slice(&said).ok()).unwrap_or_default();
    let wanted: Vec<_> = ASKED.iter().filter(|(name, _, _)| signed_in(caller, name) && now() - known.get(*name).map_or(0.0, |each| each.num("asked")) > FRESH).collect();
    if !wanted.is_empty() {
        let answers: Vec<(String, Value)> = std::thread::scope(|scope| {
            let asked: Vec<_> = wanted
                .iter()
                .map(|(name, ask, _)| {
                    let old = known.get(*name).cloned().unwrap_or_else(|| json!({}));
                    scope.spawn(move || {
                        let mut new = old;
                        new["asked"] = now().into(); // One that does not answer is not asked again at once.
                        if let Some((Some(week), hours)) = ask(caller) {
                            new["at"] = now().into();
                            new["week"] = (week.round_ties_even() as i64).into();
                            new["hours"] = hours.map(|hours| hours.round_ties_even() as i64).into();
                            if let Some(new) = new.as_object_mut() {
                                new.shift_remove("failing");
                            }
                        } else if new.get("failing").is_none() {
                            new["failing"] = now().into(); // Since when it could not be read.
                        }
                        (name.to_string(), new)
                    })
                })
                .collect();
            asked.into_iter().filter_map(|answer| answer.join().ok()).collect()
        });
        known.extend(answers);
        if let Some(folder) = file.parent().filter(|folder| fs::create_dir_all(folder).is_ok()) {
            let new = folder.join(format!("usage.{}", std::process::id()));
            if fs::write(&new, spaced(&Value::Object(known.clone()))).is_ok() {
                let _ = fs::rename(&new, &file);
            }
        }
    }
    known.retain(|_, each| now() - each.num("at") < OLD);
    Value::Object(known)
}

pub fn codex_home(caller: &Caller) -> std::path::PathBuf {
    match caller.var_os("CODEX_HOME").filter(|folder| !folder.is_empty()) {
        Some(folder) => caller.folder.join(folder),
        None => caller.home().join(".codex"),
    }
}

/// Whether the app of this provider was ever used here.
pub fn signed_in(caller: &Caller, name: &str) -> bool {
    let moved = name == "Codex" && caller.var_os("CODEX_HOME").is_some_and(|folder| !folder.is_empty());
    ASKED.iter().any(|(each, _, sign)| *each == name && if moved { codex_home(caller).join("auth.json") } else { caller.home().join(sign) }.exists())
}

/// Whether the app of this provider asks the harness before its agents run a command, and can then run it. Without that, none of its workers can start.
pub fn guarded(caller: &Caller, name: &str) -> bool {
    unguarded(caller, name).is_empty()
}

/// Why not: "hook", as the app does not run the guard, or "asks", as the guard runs and has to refuse. Empty when all is well.
pub fn unguarded(caller: &Caller, name: &str) -> &'static str {
    let codex = codex_home(caller);
    let file = match name {
        "Claude" => caller.home().join(".claude/settings.json"),
        "Codex" => codex.join("hooks.json"),
        _ => caller.home().join(".gemini/config/hooks.json"),
    };
    let Ok(said) = fs::read_to_string(&file) else { return "hook" };
    if name != "Codex" {
        return if said.contains("harness guard") { "" } else { "hook" };
    }
    // Codex skips a hook until the user has trusted it, and notes that in its settings.
    let (Ok(settings), Ok(hooks)) = (fs::read_to_string(codex.join("config.toml")), serde_json::from_str::<Value>(&said)) else { return "hook" };
    let runs = hooks["hooks"].list("PreToolUse").iter().enumerate().any(|(group, each)| {
        each.list("hooks")
            .iter()
            .enumerate()
            .any(|(number, hook)| hook.str("command").contains("harness guard") && trusted(&settings, &format!("{}:pre_tool_use:{group}:{number}", file.display())))
    });
    if !runs {
        return "hook";
    }
    // The guard notes when it had to refuse a Codex that asks: its workers could run nothing. After an hour it is tried again.
    let caches = caller.var_os("XDG_CACHE_HOME").filter(|folder| !folder.is_empty()).map_or_else(|| caller.home().join(".cache"), |folder| caller.folder.join(folder));
    let lately = fs::metadata(caches.join("agent-harness/codex-asks")).and_then(|found| found.modified()).is_ok_and(|at| at.elapsed().map_or(true, |age| age.as_secs() < 3600));
    if lately { "asks" } else { "" }
}

/// The provider with the most left of its week. Empty when nobody knows.
pub fn best(caller: &Caller, known: &Value, but: &[&str]) -> String {
    let Some(known) = known.as_object() else { return String::new() };
    let some: Vec<(&String, &Value)> = known
        .iter()
        .filter(|(name, each)| !but.contains(&name.as_str()) && guarded(caller, name) && each.int("week") > 0 && each.get("hours").and_then(Value::as_i64) != Some(0))
        .collect();
    let rested: Vec<_> = some.iter().copied().filter(|(_, each)| each.get("hours").and_then(Value::as_i64).is_none_or(|hours| hours >= RESTS)).collect();
    let mut most: Option<(&String, &Value)> = None;
    for each in if rested.is_empty() { some } else { rested } {
        if most.is_none_or(|(_, most)| each.1.int("week") > most.int("week")) {
            most = Some(each);
        }
    }
    most.map(|(name, _)| name.clone()).unwrap_or_default()
}

/// "Claude", "Codex", "Google" or empty.
pub fn provider(model: &str) -> &'static str {
    let begins = |name: &&str| model.starts_with(name);
    match () {
        _ if begins(&"claude") => "Claude",
        _ if ["gpt", "codex"].iter().any(begins) => "Codex",
        _ if begins(&"gemini") => "Google",
        _ => "",
    }
}

pub fn told(known: &Value) -> String {
    let mut all: Vec<(&String, &Value)> = known.as_object().into_iter().flatten().collect();
    all.sort_by_key(|(_, each)| -each.int("week"));
    let each = |(name, each): &(&String, &Value)| {
        let hours = each.get("hours").and_then(Value::as_i64).map_or_else(String::new, |hours| format!(" and {hours}% of its 5 hours"));
        format!("{name} {}%{hours}", each.int("week"))
    };
    all.iter().map(each).collect::<Vec<_>>().join(", ")
}

/// `agent usage`.
pub fn main(caller: &Caller) -> i32 {
    let known = left(caller);
    let or = |text: String, other: &str| if text.is_empty() { other.into() } else { text };
    caller.say(format!("Use {}. Left of the week: {}", or(best(caller, &known, &[]), "any"), or(told(&known), "unknown")));
    0
}

// ---------------------------------------------------------------- asking them

/// Percent left of the week and of the five hours.
type Left = (Option<f64>, Option<f64>);
type Ask = fn(&Caller) -> Option<Left>;

/// How long one may take to answer.
const PATIENCE: Duration = Duration::from_secs(25);

const ASKED: [(&str, Ask, &str); 3] = [("Claude", claude, ".claude.json"), ("Codex", codex, ".codex/auth.json"), ("Google", google, ".gemini/antigravity-cli")];

/// Without the marks of the agent that runs this, or the program believes to be a part of it.
fn start(caller: &Caller, command: &[&str]) -> Option<Child> {
    let mut run = caller.command(command[0]);
    run.args(&command[1..]).current_dir(caller.home()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    for (name, _) in &caller.env {
        let text = name.to_string_lossy();
        if ["CLAUDE", "CODEX_THREAD", "T3CODE"].iter().any(|mark| text.starts_with(mark)) && !text.ends_with("_HOME") && text != "CLAUDE_CONFIG_DIR" {
            run.env_remove(name);
        }
    }
    run.spawn().ok()
}

/// What `answer` makes of what it prints, if that is there in time. The program is ended then.
fn hear<T: Send + 'static>(mut child: Child, given: &str, answer: impl FnOnce(&mut dyn BufRead) -> Option<T> + Send + 'static) -> Option<T> {
    let mut input = child.stdin.take();
    let mut output = std::io::BufReader::new(child.stdout.take()?);
    match &mut input {
        Some(pipe) if !given.is_empty() => drop(pipe.write_all(given.as_bytes())),
        _ => input = None,
    }
    let (said, heard) = mpsc::channel();
    // Left behind when a program of its own still holds the pipe.
    std::thread::spawn(move || said.send(answer(&mut output)));
    // Its input stays open: a server ends with it, before it has answered.
    let found = heard.recv_timeout(PATIENCE).ok().flatten();
    drop(input);
    let _ = child.kill();
    let _ = child.wait();
    found
}

fn all(output: &mut dyn BufRead) -> Option<String> {
    let mut said = String::new();
    output.read_to_string(&mut said).ok()?;
    Some(said)
}

fn claude(caller: &Caller) -> Option<Left> {
    let said = hear(start(caller, &["claude", "-p", "/usage", "--no-session-persistence", "--settings", r#"{"disableAllHooks":true}"#])?, "", all)?;
    let used = |name: &str| {
        let found = regex::Regex::new(&format!(r"(?im)^\W*current {name}[^:\n]*: *([\d.]+)% used")).ok()?;
        found.captures(&said)?[1].parse::<f64>().ok().map(|number| 100.0 - number)
    };
    Some((used(r"week \(all"), used("session")))
}

/// Its server answers for as long as it is spoken to, so it is stopped after the answer.
fn codex(caller: &Caller) -> Option<Left> {
    let lines = [
        json!({"id": 1, "method": "initialize", "params": {"clientInfo": {"name": "agent", "version": "1"}}}),
        json!({"method": "initialized"}),
        json!({"id": 2, "method": "account/rateLimits/read"}),
    ];
    let given: String = lines.iter().map(|line| format!("{line}\n")).collect();
    let limits = hear(start(caller, &["codex", "app-server"])?, &given, |output| {
        for line in output.lines() {
            let mut answer: Value = serde_json::from_str(&line.ok()?).ok()?;
            if answer["id"] == 2 {
                return Some(answer["result"]["rateLimits"].take());
            }
        }
        None
    })?;
    let windows: Vec<&Value> = ["primary", "secondary"].iter().filter_map(|name| limits.get(*name).filter(|window| window.is_object())).collect();
    let left = |long: bool| windows.iter().find(|each| (each.num("windowDurationMins") > 1440.0) == long).map(|each| 100.0 - each.num("usedPercent"));
    limits.is_object().then(|| (left(true), left(false)))
}

fn google(caller: &Caller) -> Option<Left> {
    let said: Value = serde_json::from_str(&hear(start(caller, &["agy", "--mode", "plan", "--output-format", "json", "-p", "/usage"])?, "", all)?).ok()?;
    let own = said["command"]["data"].list("groups").iter().find(|group| group.str("name").to_lowercase().contains("gemini"))?;
    let left = |window: &str| own.list("buckets").iter().rfind(|each| !each.is("disabled") && each.str("window") == window).map(|each| 100.0 * each.num("remaining_fraction"));
    Some((left("weekly"), left("5h")))
}

/// Whether Codex's settings hold a hash that the user has trusted for this hook. Only the two ways
/// such a table is written are read: its own heading, or one line under `[hooks.state]`.
fn trusted(settings: &str, key: &str) -> bool {
    let named = [format!("\"{key}\""), format!("'{key}'")];
    let hash = |line: &str| line.split_once("trusted_hash").and_then(|(_, rest)| rest.trim_start().strip_prefix('=')).is_some_and(|rest| !rest.trim_start().starts_with("\"\"") && !rest.trim().is_empty());
    let mut table = "";
    for line in settings.lines().map(str::trim) {
        if line.starts_with('[') {
            table = line;
        } else if table == "[hooks.state]" && named.iter().any(|name| line.starts_with(name.as_str())) && hash(line) {
            return true;
        } else if named.iter().any(|name| table == format!("[hooks.state.{name}]")) && hash(line) {
            return true;
        }
    }
    false
}

/// As `json.dumps` writes it on one line.
fn spaced(value: &Value) -> String {
    let compact = value.to_string();
    let mut out = String::with_capacity(compact.len() * 2);
    let (mut quoted, mut escape) = (false, false);
    for c in compact.chars() {
        out.push(c);
        if !quoted && matches!(c, ':' | ',') {
            out.push(' ');
        }
        quoted ^= c == '"' && !escape;
        escape = quoted && c == '\\' && !escape;
    }
    ascii(&out)
}
