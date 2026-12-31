//! One that looks around for long, or reads several files, by itself is told to send a scout, once, and then ever less often. Looking around is most
//! of what agents do, a small model does it for a twentieth of the price, and what it read stays out of the dear one's
//! context. The rules said so all along, and hardly any agent did it.

use super::project::{caches, real, sha1};
use super::{deny, join, models, translate, Call};
use crate::json::{self, Value};
use crate::room::NOTES;
use regex::Regex;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

/// Rounds of looking around before the first word about it, and half as many files. Calls made side by side are one round.
const ROUNDS: u32 = 6;
const SIDE_BY_SIDE: Duration = Duration::from_millis(1500);
/// After this the agent is at something else.
pub(super) const LATER: Duration = Duration::from_secs(30 * 60);
const DAY: Duration = Duration::from_secs(24 * 3600);

const LOOKS: [&str; 5] = ["\"Read\"", "\"Grep\"", "\"Glob\"", "\"WebFetch\"", "\"WebSearch\""];
const ENDS: [&str; 9] = ["\"Edit\"", "\"Write\"", "\"NotebookEdit\"", "\"apply_patch\"", "\"Agent\"", "\"Task\"", "\"spawn_agent\"", "delegate_task", "agent task"];

static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)'[^']*'|"(?:\\.|[^"\\])*""#).unwrap());
static LOOK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:\S*/)?agent (?:files|find|outline|read)\b|^git (?:-C \S+ )?(?:log|show|diff|blame|grep)\b").unwrap());
static BESIDE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:cd|awk|jq|echo|printf|ls|wc|sort|uniq|true|pwd)\b|^$").unwrap());

/// The files that an `agent read` or `outline` names, without their ranges.
fn files(command: &str) -> Vec<String> {
    let mut found = Vec::new();
    for part in command.split([';', '&', '|', '\n']).map(str::trim).filter(|part| LOOK.is_match(part)) {
        let mut words = part.split_whitespace().skip(1);
        if !matches!(words.next(), Some("read" | "outline")) {
            continue;
        }
        let range = |word: &str| word.bytes().all(|c| c.is_ascii_digit() || c == b'-');
        let names = words.map(|word| word.trim_matches(['\'', '"'])).filter(|word| !word.starts_with(['-', '>', '2']) && !range(word));
        found.extend(names.map(|name| name.rsplit_once(':').filter(|(_, end)| range(end)).map_or(name, |(name, _)| name).to_string()));
    }
    found
}

/// Whether a command only looks around. One that also builds or tests is work.
fn only_looks(command: &str) -> bool {
    let bare = QUOTED.replace_all(command, "_");
    let mut looks = false;
    for part in bare.split([';', '&', '|', '\n']).map(str::trim) {
        if LOOK.is_match(part) {
            looks = true;
        } else if !BESIDE.is_match(part) {
            return false;
        }
    }
    looks
}

/// The answer to a call that is one round too many, or nothing.
pub(super) fn sent(input: &[u8]) -> Option<i32> {
    let holds = |each: &&str| memchr::memmem::find(input, each.as_bytes()).is_some();
    let commands = [" files", " find", " outline", " read", "git "];
    if !LOOKS.iter().any(|each| holds(&each)) && !ENDS.iter().any(|each| holds(&each)) && !commands.iter().any(|each| holds(&each)) {
        return None;
    }
    let said = json::parse(input).filter(|said| matches!(said, Value::Obj(_)) && said.get("toolCall").is_none())?;
    let Call { given, app } = translate(said)?;
    if given.get("agent_id").is_some_and(Value::truthy) {
        return None; // A helper itself.
    }
    let text = |from: &Value, key: &str| from.get(key).and_then(Value::str).map(|text| String::from_utf8_lossy(text).into_owned());
    let what = given.get("tool_input")?;
    let mut read = Vec::new();
    let looks = match text(&given, "tool_name")?.as_str() {
        "Read" | "Grep" | "Glob" | "WebFetch" | "WebSearch" => {
            read.extend(text(what, "file_path").or_else(|| text(what, "url")));
            true
        }
        "Bash" => {
            let command = text(what, "command")?;
            if !only_looks(&command) {
                return None;
            }
            read = files(&command);
            true
        }
        "Edit" | "Write" | "NotebookEdit" | "apply_patch" | "Agent" | "Task" | "spawn_agent" => false,
        name if name.ends_with("delegate_task") => false,
        _ => return None,
    };
    // A helper of Codex comes with its parent's session, but with notes of its own.
    let session = text(&given, "transcript_path").filter(|_| app == "codex").or_else(|| text(&given, "session_id"))?;
    let folder = join(&real(&caches()), &format!("{NOTES}/looks"));
    let note = folder.join(sha1(session.as_bytes()).iter().map(|word| format!("{word:08x}")).collect::<String>());
    let age = fs::metadata(&note).and_then(|found| found.modified()).ok().map(|at| at.elapsed().unwrap_or_default());
    let held = fs::read_to_string(&note).ok().filter(|_| age.is_some_and(|age| age < LATER));
    let mut held = held.iter().flat_map(|held| held.split(' ')).map(|word| word.parse::<u32>().unwrap_or(0));
    let (mut rounds, mut limit) = (held.next().unwrap_or(0), held.next().unwrap_or(0).max(ROUNDS));
    let mut seen: BTreeSet<u32> = held.collect();
    seen.extend(read.iter().map(|name| sha1(name.as_bytes())[0]));
    if !looks {
        rounds = 0;
        seen.clear();
    } else if rounds == 0 || age.is_none_or(|age| age > SIDE_BY_SIDE) {
        rounds += 1;
    }
    if age.is_none() {
        let _ = fs::create_dir_all(&folder);
        tidy(&folder);
    }
    let much = rounds > limit || seen.len() > limit as usize / 2;
    if much {
        (rounds, limit) = (0, limit.saturating_mul(2));
        seen.clear();
    }
    let seen: String = seen.iter().map(|each| format!(" {each}")).collect();
    fs::write(&note, format!("{rounds} {limit}{seen}")).ok()?; // Else it would be told each time.
    if !much || models::is_scout(&given, app) {
        return None;
    }
    let how = if app == "codex" { "spawn_agent, agent_type `explorer`, fork_turns \"none\"" } else { "Agent, subagent_type `Explore`" };
    Some(deny(app, format!("Not run: a scout is far cheaper than looking around or reading several files yourself. Send one with all your questions, answers as FILE:LINE: {how}. Only what you change or judge, read yourself: for that, run this again.").as_bytes()))
}

pub(super) fn tidy(folder: &Path) {
    for each in fs::read_dir(folder).into_iter().flatten().flatten() {
        let old = each.metadata().and_then(|found| found.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age > DAY));
        if old {
            let _ = fs::remove_file(each.path());
        }
    }
}
