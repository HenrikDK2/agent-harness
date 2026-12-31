//! The text an agent wrote beside its commands, counted from the file its own app writes. Nobody reads that text.
//! Only what was written since the task began is read, and nothing is guessed: an app without such a file is left out.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::UNIX_EPOCH;

use agent_base::provider::{Provider, Role, ALL, ROLES};
use memchr::memmem;
use regex::Regex;
use serde_json::{json, Value};

use super::repo::{days, matching, now, sessions, Fields};
use super::Caller;

const BLOCK: u64 = 256 * 1024;
static STAMP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+)-(\d+)-(\d+)T(\d+):(\d+):(\d+(?:\.\d+)?)(?:Z|([+-])(\d\d):?(\d\d))?$").expect("written here"));

/// The seconds of `2026-01-31T12:34:56.789Z`, or with `+01:00` in place of `Z`.
fn seconds(said: &str) -> Option<f64> {
    let found = STAMP.captures(said)?;
    let part = |at: usize| found.get(at).and_then(|part| part.as_str().parse::<i64>().ok()).unwrap_or(0);
    let offset = (part(8) * 3600 + part(9) * 60) * if found.get(7).is_some_and(|sign| sign.as_str() == "-") { -1 } else { 1 };
    let whole = days(part(1), part(2), part(3)) * 86400 + part(4) * 3600 + part(5) * 60 - offset;
    Some(whole as f64 + found[6].parse::<f64>().ok()?)
}

pub(crate) fn entry(line: &[u8]) -> Option<(f64, Value)> {
    let entry: Value = serde_json::from_slice(line).ok()?;
    // agy calls it `created_at`.
    Some((seconds(entry.get("timestamp").or_else(|| entry.get("created_at"))?.as_str()?)?, entry))
}

/// The end of a session file, back to a line older than this time. Read from the end, so an old session costs
/// no more than a new one.
pub(crate) fn written_since(file: &Path, since: f64) -> io::Result<Vec<u8>> {
    let notes = File::open(file)?;
    let mut start = notes.metadata()?.len();
    let mut data = Vec::new();
    while start > 0 {
        // Each time as much again as is there, so a long session is not copied block by block.
        let step = BLOCK.max(data.len() as u64).min(start);
        start -= step;
        let mut piece = vec![0; step as usize];
        notes.read_exact_at(&mut piece, start)?;
        piece.append(&mut data);
        data = piece;
        // The first line of this piece may be cut, so the second one tells.
        let mut first = data.splitn(3, |&c| c == b'\n').skip(1);
        if let (Some(line), Some(_)) = (first.next(), first.next()) {
            if entry(line).is_some_and(|(at, _)| at < since) {
                break;
            }
        }
    }
    Ok(data)
}

/// Tokens of text beside the commands, counted as four characters to a token.
pub fn spent(file: &Path, since: f64) -> io::Result<usize> {
    let data = written_since(file, since)?;
    // `Working.` is what a worker may say, so it is no talk.
    let talk = |each: &&Value| each.str("text").trim().trim_end_matches('.') != "Working";
    let length = |parts: &[Value], only_text: bool| parts.iter().filter(|each| !only_text || each.str("type") == "text").filter(talk).map(|each| each.str("text").chars().count()).sum::<usize>();
    let mut text = 0;
    // What an agent said has its app's word for it, so nothing else (most of a session) is read as JSON.
    let own = [memmem::Finder::new("\"assistant\""), memmem::Finder::new("\"PLANNER_RESPONSE\"")];
    for (_, entry) in data.split(|&c| c == b'\n').filter(|line| own.iter().any(|word| word.find(line).is_some())).filter_map(entry).filter(|(at, _)| *at >= since) {
        let (message, payload) = (&entry["message"], &entry["payload"]);
        if entry.str("type") == "assistant" && message.is_object() {
            text += length(message.list("content"), true); // Claude
        } else if payload.str("type") == "message" && payload.str("role") == "assistant" {
            text += length(payload.list("content"), false); // Codex
        } else if entry.str("type") == "PLANNER_RESPONSE" {
            let said = entry.str("content");
            text += if said.trim().trim_end_matches('.') == "Working" { 0 } else { said.chars().count() }; // Google
        }
    }
    Ok(text / 4)
}

// ---------------------------------------------------------------- what each role carries

/// Sessions older than this are forgotten, and no more than so many are kept.
const KEPT: f64 = 14.0 * 86400.0;
const MOST: usize = 2000;
/// What `agent usage` reads anew at the most; a release reads all.
pub const SOME: u64 = 32 * 1024 * 1024;

fn carried(home: &Path) -> PathBuf {
    home.join(".local/state/agent-harness/carried.json")
}

/// Only numbers, and names of models and tools: nothing of what was said.
fn kept(home: &Path) -> Value {
    fs::read(carried(home)).ok().and_then(|text| serde_json::from_slice(&text).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}))
}

fn keep(home: &Path, state: &mut Value) -> io::Result<()> {
    let mut floor = None;
    if let Some(all) = state["sessions"].as_object_mut() {
        let at = |each: &Value| each["at"].as_f64().unwrap_or(0.0);
        all.retain(|_, each| at(each) > now() - KEPT);
        let mut dated: Vec<(f64, String)> = all.iter().map(|(key, each)| (at(each), key.clone())).collect();
        dated.sort_by(|one, other| one.0.total_cmp(&other.0));
        for (at, key) in dated.iter().take(dated.len().saturating_sub(MOST)) {
            all.remove(key);
            // What was dropped for want of room is not read all over again.
            floor = Some(*at);
        }
    }
    if let Some(floor) = floor {
        state["floor"] = floor.into();
    }
    let file = carried(home);
    let new = file.with_extension(format!("{}.new", std::process::id()));
    fs::create_dir_all(file.parent().unwrap_or(home))?;
    fs::write(&new, state.to_string())?;
    fs::rename(new, file)
}

fn count(record: &mut Value, name: &str, more: u64) {
    record[name] = (record[name].as_u64().unwrap_or(0) + more).into();
}

/// One call of the model: what it read, and how much of that from the cache.
fn round(record: &mut Value, read: u64, cached: u64) {
    if record["rounds"].as_u64().unwrap_or(0) == 0 {
        record["start"] = read.into();
    }
    count(record, "rounds", 1);
    count(record, "read", read);
    count(record, "cached", cached);
    record["largest"] = record["largest"].as_u64().unwrap_or(0).max(read).into();
}

/// What a tool call of this session says about its role.
fn told_role(record: &mut Value, command: &str) {
    for (words, flag) in [(&["agent task add "][..], "lead"), (&["agent task pass ", "agent task fail "], "judged"), (&["agent task done "], "handed")] {
        if words.iter().any(|words| command.contains(words)) {
            record[flag] = true.into();
        }
    }
}

fn used(record: &mut Value, name: &str) {
    if !name.is_empty() {
        count(&mut record["used"], name, 1);
    }
}

/// One line of a session's file, in the words of its app.
fn add(record: &mut Value, app: Provider, line: &[u8]) {
    let holds = |words: &str| memmem::find(line, words.as_bytes()).is_some();
    let worth = match app {
        Provider::Claude => holds("\"assistant\"") || holds("\"prompt_snapshot\""),
        Provider::Codex => ["\"token_count\"", "\"additional_tools\"", "\"turn_context\"", "_call\"", "\"session_meta\""].iter().any(|words| holds(words)),
        Provider::Google => holds("\"PLANNER_RESPONSE\""),
    };
    let Some(entry) = worth.then(|| serde_json::from_slice::<Value>(line).ok()).flatten() else { return };
    match app {
        Provider::Claude => {
            for tool in entry["attachment"].list("tools") {
                record["given"][tool.str("name")] = tool.to_string().len().into();
            }
            let message = &entry["message"];
            if entry.str("type") != "assistant" || !message.is_object() {
                return;
            }
            let usage = &message["usage"];
            // One call of the model is written as several lines, each with the same numbers.
            if usage.is_object() && record["last"] != message["id"] {
                record["last"] = message["id"].clone();
                let part = |name: &str| usage[name].as_u64().unwrap_or(0);
                round(record, part("input_tokens") + part("cache_creation_input_tokens") + part("cache_read_input_tokens"), part("cache_read_input_tokens"));
                if !message.str("model").starts_with('<') {
                    record["model"] = message["model"].clone();
                }
            }
            for block in message.list("content").iter().filter(|block| block.str("type") == "tool_use") {
                used(record, block.str("name"));
                told_role(record, block["input"].str("command"));
            }
        }
        Provider::Codex => {
            let payload = &entry["payload"];
            match (entry.str("type"), payload.str("type")) {
                ("session_meta", _) => {
                    let helper = &payload["source"]["subagent"]["thread_spawn"];
                    if helper.is_object() {
                        let kind = [helper.str("agent_role"), helper.str("agent_path")].concat();
                        record["helper"] = if kind.contains("scout") || kind.contains("explore") { Role::Scout.name() } else { Role::Helper.name() }.into();
                    }
                }
                ("turn_context", _) => record["model"] = payload["model"].clone(),
                (_, "token_count") => {
                    let usage = &payload["info"]["last_token_usage"];
                    let total = &payload["info"]["total_token_usage"]["total_tokens"];
                    // Said again when a session goes on.
                    if usage.is_object() && record["last"] != *total {
                        record["last"] = total.clone();
                        round(record, usage["input_tokens"].as_u64().unwrap_or(0), usage["cached_input_tokens"].as_u64().unwrap_or(0));
                    }
                }
                (_, "additional_tools") => {
                    for tool in payload.list("tools") {
                        let name = Some(tool.str("name")).filter(|name| !name.is_empty()).unwrap_or(tool.str("type"));
                        record["given"][name] = tool.to_string().len().into();
                    }
                }
                (_, "function_call" | "custom_tool_call") => {
                    // What `exec` runs counts for the group that was given.
                    used(record, if payload.str("namespace").is_empty() { "functions" } else { payload.str("namespace") });
                    told_role(record, if payload.str("input").is_empty() { payload.str("arguments") } else { payload.str("input") });
                }
                _ => {}
            }
        }
        Provider::Google => {
            // `input_tokens` is what was read beside the cache.
            let part = |name: &str| entry[name].as_u64().unwrap_or(0);
            round(record, part("input_tokens") + part("cache_read_tokens"), part("cache_read_tokens"));
            if !entry.str("model").is_empty() {
                record["model"] = entry["model"].clone();
            }
            for call in entry.list("tool_calls") {
                used(record, call.str("name"));
                told_role(record, call["args"].str("CommandLine"));
            }
        }
    }
}

/// Read what a session's file holds beyond what was read before.
fn measure(state: &mut Value, app: Provider, file: &Path, budget: &mut u64) -> Option<()> {
    // The names of a session, and of nothing in it.
    let part = |from: &Path| from.file_stem().map(|name| name.to_string_lossy().into_owned());
    let key = match app {
        Provider::Google => file.ancestors().nth(3).and_then(part)?,
        Provider::Claude | Provider::Codex => part(file)?,
    };
    let about = fs::metadata(file).ok()?;
    let changed = about.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs_f64();
    let mut record = state["sessions"].get(&key).cloned().unwrap_or_else(|| json!({"app": app.app()}));
    let done = record["offset"].as_u64().unwrap_or(0);
    if changed < now() - KEPT || changed <= state["floor"].as_f64().unwrap_or(0.0) || about.len() <= done || *budget == 0 {
        return None;
    }
    let mut data = vec![0; (about.len() - done).min(*budget) as usize];
    File::open(file).ok()?.read_exact_at(&mut data, done).ok()?;
    let whole = data.iter().rposition(|&c| c == b'\n')? + 1;
    *budget = budget.saturating_sub(whole as u64);
    for line in data[..whole].split(|&c| c == b'\n') {
        add(&mut record, app, line);
    }
    if app == Provider::Claude && record["helper"].is_null() && key.starts_with("agent-") {
        let meta: Value = serde_json::from_slice(&fs::read(file.with_extension("meta.json")).unwrap_or_default()).unwrap_or_default();
        record["helper"] = if app.scout_kinds().contains(&meta.str("agentType")) { Role::Scout.name() } else { Role::Helper.name() }.into();
    }
    record["offset"] = (done + whole as u64).into();
    record["at"] = changed.into();
    state["sessions"][key] = record;
    Some(())
}

pub(super) fn folders_of(caller: &Caller, app: Provider) -> Vec<PathBuf> {
    app.session_folders(&caller.home(), caller.var_os(app.folder_names().1).map(Into::into))
}

/// At a hand-in or a judgement: this session and its helpers.
pub fn note(caller: &Caller) {
    let mut state = kept(&caller.home());
    // In the caller's time, so only so much: what is left is read the next time.
    let mut budget = SOME;
    for (app, session) in sessions(caller) {
        for pattern in app.transcripts(session, "") {
            for file in folders_of(caller, app).iter().flat_map(|folder| matching(folder, &pattern)) {
                measure(&mut state, app, &file, &mut budget);
            }
        }
    }
    if budget < SOME {
        let _ = keep(&caller.home(), &mut state);
    }
}

/// Every session of every app, as far as `budget` bytes of new text go.
fn sweep(caller: &Caller, state: &mut Value, mut budget: u64) {
    for app in ALL {
        for pattern in app.all_transcripts() {
            for file in folders_of(caller, app).iter().flat_map(|folder| matching(folder, &pattern)) {
                measure(state, app, &file, &mut budget);
            }
        }
    }
}

fn role_of(record: &Value) -> Option<Role> {
    let helper = ROLES.into_iter().find(|role| role.name() == record.str("helper"));
    if helper == Some(Role::Scout) {
        return helper;
    }
    // A helper that hands in or judges is a worker or a judge. One that is none of these is the user's own chat.
    let did = [("lead", Role::Lead), ("judged", Role::Judge), ("handed", Role::Worker)].into_iter().find(|(flag, _)| record.is(flag)).map(|(_, role)| role);
    did.or(helper)
}

/// One kind of waste, with its tokens a day.
pub struct Waste {
    key: String,
    what: String,
    full: f64,
    cached: f64,
}

impl Waste {
    /// A token from the cache costs about a tenth of one that is read anew.
    fn weight(&self) -> f64 {
        self.full + self.cached / 10.0
    }

    /// The line, with the change since `before`.
    fn line(&self, before: Option<f64>) -> String {
        let percent = before.filter(|before| *before > 0.0).map(|before| ((self.weight() / before - 1.0) * 100.0).round() as i64);
        let change = percent.map_or_else(String::new, |percent| if percent == 0 { " (as at the last release)".into() } else { format!(" ({percent:+} % since the last release)") });
        format!("{}. {} full + {} cached tokens a day{change}.", self.what, short(self.full), short(self.cached))
    }
}

fn short(tokens: f64) -> String {
    match tokens {
        t if t >= 1e6 => format!("{:.1}M", t / 1e6),
        t if t >= 1e3 => format!("{:.0}k", t / 1e3),
        t => format!("{t:.0}"),
    }
}

fn middle(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

/// The waste in these sessions, the largest first.
fn wastes(state: &Value) -> Vec<Waste> {
    let all: Vec<&Value> = state["sessions"].as_object().into_iter().flat_map(|all| all.values()).filter(|each| each.num("rounds") > 0.0).collect();
    let oldest = all.iter().map(|each| each.num("at")).fold(now(), f64::min);
    let days = ((now() - oldest) / 86400.0).clamp(1.0, 14.0);
    let mut found = Vec::new();
    for app in ALL {
        for role in ROLES {
            let mut mine: Vec<&&Value> = all.iter().filter(|each| each.str("app") == app.app() && role_of(each) == Some(role)).collect();
            if mine.is_empty() {
                continue;
            }
            mine.sort_by(|one, other| other.num("at").total_cmp(&one.num("at")));
            let profile = app.profile(role);
            let (who, n) = (format!("{} {}", app.name(), role.name()), mine.len() as f64);
            let rounds = middle(mine.iter().map(|each| each.num("rounds")).collect());
            let start = middle(mine.iter().map(|each| each.num("start")).filter(|start| *start > 0.0).collect());
            // What stands at the start is read once in full, and from the cache in every round after.
            let carried = |tokens: f64| (tokens * n / days, tokens * (rounds - 1.0).max(0.0) * n / days);
            let mut note = |key: &str, what: String, (full, cached): (f64, f64)| found.push(Waste { key: format!("{who} {key}"), what: format!("{who}: {what}"), full, cached });
            // One or two sessions say nothing about a role.
            if n >= 3.0 && start > f64::from(profile.start) {
                let over = start - f64::from(profile.start);
                note("start", format!("starts with {}, budget {}; end it: give it less at start", short(start), short(profile.start.into())), carried(over));
            }
            let last = &mine[..mine.len().min(30)];
            let called: BTreeSet<&String> = last.iter().filter_map(|each| each["used"].as_object()).flat_map(|used| used.keys()).collect();
            let given: BTreeMap<&String, f64> = last.iter().filter_map(|each| each["given"].as_object()).flatten().map(|(name, size)| (name, size.as_f64().unwrap_or(0.0))).collect();
            let unused: Vec<(&String, f64)> = given.into_iter().filter(|(name, _)| !called.contains(name)).collect();
            if last.len() >= 5 && !unused.is_empty() {
                let tokens = unused.iter().map(|(_, size)| size / 4.0).sum();
                let mut names: Vec<(&String, f64)> = unused.clone();
                names.sort_by(|one, other| other.1.total_cmp(&one.1));
                let shown = names.iter().take(3).map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(", ");
                let more = if names.len() > 3 { format!(" +{}", names.len() - 3) } else { String::new() };
                // Where the profile drops the largest of them already, these sessions were started without it.
                let dropped = names.first().is_some_and(|(name, _)| profile.drops.contains(&name.as_str()) || role == Role::Scout && !profile.tools.contains(&name.as_str()));
                let fix = if dropped { "start it with its profile, which leaves them out" } else { "drop them in its profile" };
                note("tools", format!("carries {shown}{more}, unused in {} sessions; end it: {fix}", last.len()), carried(tokens));
            }
            if n >= 3.0 && rounds > f64::from(profile.rounds) * 1.5 {
                let each = middle(mine.iter().map(|each| each.num("read") / each.num("rounds")).collect());
                let (read, cached): (f64, f64) = mine.iter().fold((0.0, 0.0), |(read, cached), one| (read + one.num("read"), cached + one.num("cached")));
                let part = if read > 0.0 { cached / read } else { 0.0 };
                let over = (rounds - f64::from(profile.rounds)) * each * n / days;
                note("rounds", format!("takes {rounds:.0} rounds, budget {}; end it: smaller tasks, look-ups side by side", profile.rounds), (over * (1.0 - part), over * part));
            }
        }
    }
    found.sort_by(|one, other| other.weight().total_cmp(&one.weight()));
    found
}

/// The harness's own concern: shown to the user, and to agents that work on the harness itself.
pub fn concerns(caller: &Caller) -> bool {
    let agent = ALL.into_iter().any(|app| !caller.var(app.agent_var()).is_empty());
    !agent || caller.folder.ancestors().any(|folder| folder.join("crates/base/src/provider.rs").is_file())
}

/// The lines of the largest wastes. At a release (`release`) all is read, the change since the last one is told, and
/// these are kept for the next.
pub fn largest(caller: &Caller, most: usize, release: bool) -> Vec<String> {
    let mut state = kept(&caller.home());
    sweep(caller, &mut state, if release { u64::MAX } else { SOME });
    let found = wastes(&state);
    let lines = found.iter().take(most).map(|waste| waste.line(state["released"][&waste.key].as_f64())).collect();
    if release {
        state["released"] = found.iter().map(|waste| (waste.key.clone(), Value::from(waste.weight()))).collect::<serde_json::Map<_, _>>().into();
    }
    let _ = keep(&caller.home(), &mut state);
    lines
}

/// What the harness puts before each role of each app, for a release to hold against the one before.
pub fn starts() -> Value {
    let rules = include_str!("../../../../AGENTS.md");
    let mut all = serde_json::Map::new();
    for app in ALL {
        for role in ROLES {
            let profile = app.profile(role);
            all.insert(format!("{} {}", app.name(), role.name()), json!({"bytes": app.start_text(role, rules), "tools": profile.tools, "drops": profile.drops, "why": profile.grown}));
        }
    }
    all.into()
}
