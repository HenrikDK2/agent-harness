//! Who looks things up: only a scout searches the web, and one that reads many files by itself is told once to send scouts,
//! then ever less often. A small model reads for a fraction of the price, and what it read stays out of the dear one's
//! context. Words in the rules alone did not do it. Workers and reviewers read what they change or judge, so they are not told.

use super::project::{caches, delegated, looks_itself, real, sha1};
use super::{deny, join, models, translate, Call};
use crate::json::{self, Value};
use crate::room::NOTES;
use agent_base::provider::Provider;
use regex::Regex;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

/// Files and pages read before the first word about it, and rounds of looking around. Calls made side by side are one round.
const FILES: u32 = 5;
const ROUNDS: u32 = 2 * FILES;
const SIDE_BY_SIDE: Duration = Duration::from_millis(1500);
/// After this the agent is at something else.
const LATER: Duration = Duration::from_secs(30 * 60);
const DAY: Duration = Duration::from_secs(24 * 3600);

/// Codex's web tool, in the ways its versions write it. To open a page that is known already is no search.
const CODEX_WEB: [&str; 3] = ["webrun", "web__run", "web.run"];
/// The words without which no call is looked at any further.
const SEEN: [&str; 29] = [
    "\"Read\"", "\"Grep\"", "\"Glob\"", "\"WebFetch\"", "\"WebSearch\"", "\"view_file\"", "\"read_file\"", "\"search_web\"", "\"read_url_content\"", "\"webrun\"", "\"web__run\"", "\"web.run\"",
    "agent files", "agent find", "agent outline", "agent read", "git ",
    "\"Edit\"", "\"Write\"", "\"NotebookEdit\"", "\"apply_patch\"", "\"write_file\"", "\"edit_file\"", "\"Agent\"", "\"Task\"", "spawn_agent\"", "\"invoke_subagent\"", "delegate_task", "agent task",
];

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
    let parts: Vec<&str> = bare.split([';', '&', '|', '\n']).map(str::trim).collect();
    parts.iter().any(|part| LOOK.is_match(part)) && parts.iter().all(|part| LOOK.is_match(part) || BESIDE.is_match(part))
}

fn text(from: &Value, key: &str) -> Option<String> {
    from.get(key).and_then(Value::str).map(|text| String::from_utf8_lossy(text).into_owned())
}

/// The refusal of a search by another than a scout, or of one look too many. Else nothing.
pub(super) fn sent(input: &[u8]) -> Option<i32> {
    if !SEEN.iter().any(|each| memchr::memmem::find(input, each.as_bytes()).is_some()) {
        return None;
    }
    let Call { given, app } = translate(json::parse(input).filter(|said| matches!(said, Value::Obj(_)))?)?;
    if given.get("agent_id").is_some_and(Value::truthy) {
        return None; // A helper itself.
    }
    let what = given.get("tool_input")?;
    let tool = text(&given, "tool_name")?;
    let codex_web = CODEX_WEB.contains(&tool.as_str());
    // The app may hand it over as text.
    let searches = if codex_web { what.str().map_or_else(|| what.get("search_query").is_some_and(Value::truthy), |said| memchr::memmem::find(said, b"search_query").is_some()) } else { tool == "WebSearch" };
    // Not counted: each search brings pages of text, and the first is seldom the last. A thread sent to look it up may.
    if searches && !delegated() && !models::is_scout(&given, app) {
        return Some(deny(app, format!("Not run: only scouts search the web. Send one for each separate topic, at most 4, all at once, and ask for answers with links: {}. A page you know already you may open yourself.", app.send_a_scout()).as_bytes()));
    }
    let mut read = Vec::new();
    let looks = match tool.as_str() {
        _ if codex_web => true,
        "Read" | "Grep" | "Glob" | "WebFetch" => {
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
        "Edit" | "Write" | "NotebookEdit" | "apply_patch" => false,
        name if Provider::of_helper_tool(name).is_some() || name.ends_with("delegate_task") => false,
        _ => return None,
    };
    // A helper of Codex comes with its parent's session, but with notes of its own.
    let session = text(&given, "transcript_path").filter(|_| app == Provider::Codex).or_else(|| text(&given, "session_id"))?;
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
    let cwd = text(&given, "cwd").map(PathBuf::from).into_iter().chain(std::env::current_dir().ok());
    if !much || models::is_scout(&given, app) || looks_itself(cwd, session.as_bytes()) {
        return None;
    }
    Some(deny(app, format!("Not run: you have read much yourself, and scouts do it far cheaper. Send one for each separate topic, at most 4, all at once, answers as FILE:LINE: {}. Only what you change or judge, read yourself: for that, run this again.", app.send_a_scout()).as_bytes()))
}

fn tidy(folder: &Path) {
    for each in fs::read_dir(folder).into_iter().flatten().flatten() {
        let old = each.metadata().and_then(|found| found.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age > DAY));
        if old {
            let _ = fs::remove_file(each.path());
        }
    }
}
