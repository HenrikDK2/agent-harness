//! One that looks around for long, or reads several files, by itself is told to send a scout, once, and then ever less often. Looking around is most
//! of what agents do, a small model does it for a twentieth of the price, and what it read stays out of the dear one's
//! context. The rules said so all along, and hardly any agent did it.

use super::project::{caches, real, sha1};
use super::{codex_web, deny, home, join, models, translate, Call};
use crate::json::{self, Value};
use crate::room::NOTES;
use agent_base::provider::{Provider, SCOUT, SCOUT_ROUNDS, WRITTEN};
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

const LOOKS: [&str; 9] = ["\"Read\"", "\"Grep\"", "\"Glob\"", "\"WebFetch\"", "\"WebSearch\"", "\"view_file\"", "\"read_file\"", "\"search_web\"", "\"read_url_content\""];
const ENDS: [&str; 12] = ["\"Edit\"", "\"Write\"", "\"NotebookEdit\"", "\"apply_patch\"", "\"write_file\"", "\"edit_file\"", "\"Agent\"", "\"Task\"", "\"spawn_agent\"", "\"invoke_subagent\"", "delegate_task", "agent task"];

static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)'[^']*'|"(?:\\.|[^"\\])*""#).unwrap());
static LOOK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:\S*/)?agent (?:files|find|outline|read)\b|^git (?:-C \S+ )?(?:log|show|diff|blame|grep)\b").unwrap());
static BESIDE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:cd|awk|jq|echo|printf|ls|wc|sort|uniq|true|pwd)\b|^$").unwrap());
static GIT_STATUS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^git (?:-C \S+ )?status\b").unwrap());

/// Whether it asks a search engine. To open a page that is known already is reading, which Codex does with the same tool.
fn searches(tool: &str, what: &Value, app: Provider) -> bool {
    tool == "WebSearch" && (app != Provider::Codex || codex_web::searches(what))
}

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

/// What an awk program or its options can write or start with.
static AWK_ACTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"system\s*\(|getline|printf?\b[^;}\n]*(?:>|\|[^|])|@|\s-[^Fv\s]|\s--").unwrap());
static DISCARDED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"2>&1|(?:[12&])?>>?\s*/dev/null\b").unwrap());

/// The command with all that is quoted or escaped blanked, byte for byte. Nothing where a part of it runs inside another.
fn unquoted(command: &str) -> Option<String> {
    let (mut bare, mut quote, mut escaped) = (command.as_bytes().to_vec(), 0, false);
    for (at, &c) in command.as_bytes().iter().enumerate() {
        if quote != b'\'' && !escaped && (c == b'`' || command.as_bytes()[at..].starts_with(b"$(")) {
            return None;
        }
        let inside = quote != 0 || escaped;
        match c {
            _ if escaped => escaped = false,
            b'\\' if quote != b'\'' => escaped = true,
            b'\'' | b'"' if quote == 0 => quote = c,
            c if c == quote => quote = 0,
            _ => {}
        }
        if inside || matches!(c, b'\'' | b'"' | b'\\') {
            bare[at] = b'_';
        }
    }
    (quote == 0).then(|| String::from_utf8_lossy(&bare).into_owned())
}

/// Whether a scout may run this: only what looks, joined by pipes, with nothing written and nothing else started.
fn may_scout(command: &str) -> bool {
    let Some(bare) = unquoted(command) else { return false };
    let mut bare = bare.into_bytes();
    // What is thrown away is blanked too, so that no part of it counts as a redirect or splits the command.
    for found in DISCARDED.find_iter(&String::from_utf8_lossy(&bare).into_owned()) {
        bare[found.range()].fill(b' ');
    }
    if bare.contains(&b'>') || bare.windows(2).any(|pair| pair == b"<<" || pair == b"<(") {
        return false;
    }
    let mut start = 0;
    bare.split(|c| matches!(c, b';' | b'&' | b'|' | b'\n' | b'(' | b')')).all(|part| {
        let raw = &command[start..start + part.len()];
        start += part.len() + 1;
        let part = String::from_utf8_lossy(part);
        let part = part.trim();
        if !(LOOK.is_match(part) || BESIDE.is_match(part) || GIT_STATUS.is_match(part)) {
            return false;
        }
        let mut words = raw.split_whitespace().map(|word| word.trim_matches(['\'', '"']));
        let program = words.next().unwrap_or_default();
        match program {
            "awk" => !AWK_ACTS.is_match(raw),
            "sort" => !words.any(|word| word.starts_with("--o") || word.starts_with("--co") || word.starts_with('-') && !word.starts_with("--") && word.contains('o')),
            // Its second file is written.
            "uniq" => words.filter(|word| !word.starts_with('-') && word.parse::<u32>().is_err() && !word.is_empty()).count() < 2,
            "git" => !words.any(|word| word.starts_with("--output") || word.starts_with("--open-files") || word.starts_with("-O")),
            _ => true,
        }
    })
}

/// The harness's scout only looks, and not for ever. What a user defines under that name is left to itself.
pub(super) fn held(input: &[u8]) -> Option<i32> {
    let holds = |needle: &str| memchr::memmem::find(input, needle.as_bytes()).is_some();
    if !holds("\"agent_type\"") || !holds("\"scout\"") {
        return None;
    }
    let said = json::parse(input).filter(|said| matches!(said, Value::Obj(_)))?;
    let Call { given, app } = translate(said)?;
    let text = |from: &Value, key: &str| from.get(key).and_then(Value::str).map(|text| String::from_utf8_lossy(text).into_owned());
    if text(&given, "agent_type")? != SCOUT {
        return None;
    }
    let ours = |file: &Path| fs::read_to_string(file).is_ok_and(|text| text.contains(WRITTEN));
    let home = home();
    let cwd = text(&given, "cwd").unwrap_or_default();
    let projects = Path::new(&cwd).ancestors().take_while(|folder| *folder != home).map(|folder| app.scout_file(&folder.join(app.folder_names().0)));
    if !ours(&app.scout_file(&app.own_folder(&home))) || app == Provider::Claude && !cwd.is_empty() && projects.into_iter().any(|file| file.exists() && !ours(&file)) {
        return None;
    }
    let what = given.get("tool_input");
    let may = match text(&given, "tool_name")?.as_str() {
        "Read" | "Grep" | "Glob" | "WebFetch" | "WebSearch" | "view_image" | "write_stdin" | "StructuredOutput" => true,
        "Bash" => what.and_then(|what| text(what, "command")).is_some_and(|command| may_scout(&command)),
        _ => false,
    };
    let id = text(&given, "agent_id").or_else(|| text(&given, "session_id"))?;
    let folder = join(&real(&caches()), &format!("{NOTES}/looks"));
    let note = folder.join(sha1(format!("{SCOUT} {id}").as_bytes()).iter().map(|word| format!("{word:08x}")).collect::<String>());
    let age = fs::metadata(&note).and_then(|found| found.modified()).ok().map(|at| at.elapsed().unwrap_or_default());
    let mut rounds: u32 = fs::read_to_string(&note).ok().and_then(|held| held.parse().ok()).unwrap_or(0);
    if age.is_none() {
        let _ = fs::create_dir_all(&folder);
        tidy(&folder);
    }
    rounds += u32::from(age.is_none_or(|age| age > SIDE_BY_SIDE));
    let _ = fs::write(&note, rounds.to_string());
    let why: &[u8] = match () {
        () if rounds > SCOUT_ROUNDS => b"Stop looking: answer now with what you have.",
        () if !may => b"Not run: a scout only looks: agent files/find/outline/read, git log/show/diff/blame/status, jq, awk, ls, wc, sort, uniq, in pipes.",
        () => return None,
    };
    Some(deny(app, why))
}

/// The answer to a call that is one round too many, or nothing.
pub(super) fn sent(input: &[u8]) -> Option<i32> {
    let holds = |each: &&str| memchr::memmem::find(input, each.as_bytes()).is_some();
    let commands = [" files", " find", " outline", " read", "git "];
    if !LOOKS.iter().chain(&codex_web::QUOTED).any(|each| holds(&each)) && !ENDS.iter().any(|each| holds(&each)) && !commands.iter().any(|each| holds(&each)) {
        return None;
    }
    let said = json::parse(input).filter(|said| matches!(said, Value::Obj(_)))?;
    let Call { given, app } = translate(said)?;
    if given.get("agent_id").is_some_and(Value::truthy) {
        return None; // A helper itself.
    }
    let text = |from: &Value, key: &str| from.get(key).and_then(Value::str).map(|text| String::from_utf8_lossy(text).into_owned());
    let what = given.get("tool_input")?;
    let tool = text(&given, "tool_name")?;
    // Not counted: each search brings pages of text, and the first is seldom the last.
    if searches(&tool, what, app) && !models::is_scout(&given, app) {
        return Some(deny(app, format!("Not run: only a scout searches the web. Send one with all your questions, answers with links: {}. A page you know already you may open yourself.", app.send_a_scout()).as_bytes()));
    }
    let mut read = Vec::new();
    let looks = match tool.as_str() {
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
    if !much || models::is_scout(&given, app) {
        return None;
    }
    Some(deny(app, format!("Not run: a scout is far cheaper than looking around or reading several files yourself. Send one with all your questions, answers as FILE:LINE: {}. Only what you change or judge, read yourself: for that, run this again.", app.send_a_scout()).as_bytes()))
}

pub(super) fn tidy(folder: &Path) {
    for each in fs::read_dir(folder).into_iter().flatten().flatten() {
        let old = each.metadata().and_then(|found| found.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age > DAY));
        if old {
            let _ = fs::remove_file(each.path());
        }
    }
}
