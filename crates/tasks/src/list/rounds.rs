//! `agent usage rounds`: from the sessions of the last 14 days of all apps, how many calls of a model went on one lookup
//! each, one after another, and so how many the word about them (`guard/batch.rs`) can save. And how many calls of Codex's
//! web tool its hook has seen. It only reads.

use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::LazyLock;
use std::time::UNIX_EPOCH;

use agent_base::provider::{Provider, ALL};
use agent_walls::guard::batch::{lookup, step};
use memchr::memmem;
use regex::Regex;
use serde_json::Value;

use super::repo::{matching, now, Fields};
use super::spent::folders_of;
use super::Caller;

const SINCE: f64 = 14.0 * 86400.0;
/// The words a threshold could have.
const AT: [usize; 3] = [2, 3, 4];

static CODE_COMMAND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\bcmd["']?\s*:\s*("(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`[^`]*`)"#).unwrap());

#[derive(Default)]
struct Sum {
    sessions: u64,
    rounds: u64,
    /// Rounds of one lookup, and those of them that come after one in the same stretch.
    single: u64,
    follow: u64,
    /// For each of `AT`: stretches that are told, and the rounds after the word that one step would have done.
    told: [u64; 3],
    saved: [u64; 3],
    tokens: u64,
}

/// One session, round by round: the lookup of each where it did nothing else.
struct Session {
    stretch: Option<(u32, u8, bool)>,
    rounds: u64,
    read: u64,
}

impl Session {
    fn end(&mut self, sum: &mut Sum) {
        let Some((count, ..)) = self.stretch.take() else { return };
        let count = count as usize;
        sum.follow += count.saturating_sub(1) as u64;
        for (at, &threshold) in AT.iter().enumerate() {
            if count >= threshold {
                sum.told[at] += 1;
                sum.saved[at] += (count - threshold).saturating_sub(1) as u64;
            }
        }
    }

    /// `calls`: the command of each tool call of the round, nothing for another tool.
    fn round(&mut self, calls: &[Option<String>], sum: &mut Sum) {
        if calls.is_empty() {
            return;
        }
        self.rounds += 1;
        let rank = match calls {
            [Some(command)] => lookup(command),
            _ => None,
        };
        let Some(rank) = rank else { return self.end(sum) };
        sum.single += 1;
        let next = step(self.stretch, rank);
        // A closer look starts anew.
        if self.stretch.is_some_and(|held| rank > held.1) {
            self.end(sum);
        }
        self.stretch = Some(next);
    }
}

/// The command that the program in `exec` runs, where it calls one tool; more calls than one are side by side already.
fn of_code(code: &str) -> Vec<Option<String>> {
    let calls = code.matches("tools.").count();
    let command = CODE_COMMAND.captures(code).map(|found| found[1][1..found[1].len() - 1].replace("\\\"", "\""));
    if calls == 1 { vec![command] } else { vec![None; calls.max(1)] }
}

fn measure(app: Provider, file: &Path, sum: &mut Sum) -> Option<()> {
    let mut session = Session { stretch: None, rounds: 0, read: 0 };
    let (mut calls, mut message) = (Vec::new(), Value::Null);
    let mut measured = 0u64;
    for line in BufReader::new(File::open(file).ok()?).split(b'\n') {
        let line = line.ok()?;
        let holds = |words: &str| memmem::find(&line, words.as_bytes()).is_some();
        let worth = match app {
            Provider::Claude => holds("\"assistant\""),
            Provider::Codex => holds("\"token_count\"") || holds("_call\""),
            Provider::Google => holds("\"PLANNER_RESPONSE\""),
        };
        let Some(entry) = worth.then(|| serde_json::from_slice::<Value>(&line).ok()).flatten() else { continue };
        match app {
            Provider::Claude => {
                if entry.str("type") != "assistant" {
                    continue;
                }
                // One call of the model is written as several lines.
                if entry["message"]["id"] != message {
                    session.round(&std::mem::take(&mut calls), sum);
                    message = entry["message"]["id"].clone();
                    let usage = &entry["message"]["usage"];
                    let part = |name: &str| usage[name].as_u64().unwrap_or(0);
                    session.read += part("input_tokens") + part("cache_creation_input_tokens") + part("cache_read_input_tokens");
                    measured += 1;
                }
                for block in entry["message"].list("content").iter().filter(|block| block.str("type") == "tool_use") {
                    calls.push((block.str("name") == "Bash").then(|| block["input"].str("command").to_string()));
                }
            }
            Provider::Codex => {
                let payload = &entry["payload"];
                match payload.str("type") {
                    "token_count" => {
                        if let Some(read) = payload["info"]["last_token_usage"]["input_tokens"].as_u64() {
                            session.round(&std::mem::take(&mut calls), sum);
                            session.read += read;
                            measured += 1;
                        }
                    }
                    "custom_tool_call" if payload.str("name") == "exec" => calls.extend(of_code(payload.str("input"))),
                    "function_call" | "custom_tool_call" => {
                        let given: Value = serde_json::from_str(payload.str("arguments")).unwrap_or_default();
                        calls.push(Some(given.str("cmd").to_string()).filter(|command| !command.is_empty()));
                    }
                    _ => {}
                }
            }
            Provider::Google => {
                let part = |name: &str| entry[name].as_u64().unwrap_or(0);
                session.read += part("input_tokens") + part("cache_read_tokens");
                measured += 1;
                for call in entry.list("tool_calls") {
                    // The app writes each argument as JSON in a text.
                    let said = call["args"].str("CommandLine");
                    let said = serde_json::from_str::<String>(said).unwrap_or_else(|_| said.to_string());
                    calls.push((call.str("name") == "run_command").then_some(said));
                }
                session.round(&std::mem::take(&mut calls), sum);
            }
        }
    }
    session.round(&calls, sum);
    session.end(sum);
    if session.rounds > 0 {
        sum.sessions += 1;
        sum.rounds += session.rounds;
        sum.tokens += session.read / measured.max(1);
    }
    Some(())
}

pub fn report(caller: &Caller) -> Vec<String> {
    let mut lines = vec!["One lookup to a call of the model, sessions of the last 14 days:".to_string()];
    for app in ALL {
        let mut sum = Sum::default();
        for pattern in app.all_transcripts() {
            for file in folders_of(caller, app).iter().flat_map(|folder| matching(folder, &pattern)) {
                let new = fs::metadata(&file).and_then(|about| about.modified()).ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok());
                if new.is_some_and(|at| at.as_secs_f64() > now() - SINCE) {
                    measure(app, &file, &mut sum);
                }
            }
        }
        lines.push(format!("{}: {} sessions, {} rounds, {} of them one lookup, {} right after one", app.name(), sum.sessions, sum.rounds, sum.single, sum.follow));
        let context = sum.tokens / sum.sessions.max(1);
        for (at, threshold) in AT.iter().enumerate() {
            lines.push(format!("  told after {threshold}: {} stretches, {} rounds less, about {} million tokens not read again", sum.told[at], sum.saved[at], sum.saved[at] * context / 1_000_000));
        }
    }
    let cache = caller.var_os("XDG_CACHE_HOME").filter(|folder| !folder.is_empty()).map_or_else(|| caller.home().join(".cache"), Into::into);
    let seen = fs::metadata(cache.join(agent_walls::room::NOTES).join("web-seen-codex")).map_or(0, |about| about.len());
    lines.push(format!("Calls of Codex's web tool that its hook has seen: {seen}"));
    lines
}
