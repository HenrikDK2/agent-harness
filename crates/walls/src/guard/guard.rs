//! `agent harness guard`, the PreToolUse hook of each app: refuse what is out of bounds, end a worker while paused,
//! and put a project's commands into the closed room. It runs before every tool call, so it starts no program.
//!
//! What it cannot decide before it knows the project (broken input) it lets through. In a project, any fault of its own
//! refuses the call, so that no command runs without the walls.

use crate::json::{self, Value};
use crate::{rules, sys};
use agent_base::provider::{Provider, ALL};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

mod again;
mod beside;
mod left_out;
mod models;
mod project;
mod scout;
pub(crate) use project::settings_go;
mod shell;
mod tools;
mod waste;
pub use waste::{absent, for_the_builder, heavy, tool_in, wasteful};

pub use beside::{folder as kept_folder, MARK as KEPT_MARK};
pub use models::typed;
pub use project::real;
use project::{caches, parent, paused, project_of, sha1};
use shell::{raw_reader, read_instead};
use tools::{note_read, refuse};

/// With this every name of Codex's tool that starts a helper ends; the name of its group stands before it, such as
/// `collaboration.spawn_agent`, written in ways that differ between versions.
const SPAWN: &[u8] = b"spawn_agent";
/// The longest that Claude lets a background command run: 30 minutes where nothing is said.
const LONGEST: u64 = 7_200_000;
/// The longest that Claude lets one in the foreground run.
const WHOLE: u64 = 600_000;

const PAUSED: &str = "Paused. End your turn.";

/// Whether one of the tools with which an app starts a helper of its own stands in the input.
fn starts_a_helper(input: &[u8]) -> bool {
    let closes = |at: usize| input.get(at) == Some(&b'"');
    ALL.iter().flat_map(|each| each.helper_tools()).any(|tool| {
        memchr::memmem::find_iter(input, tool.as_bytes()).any(|at| at > 0 && input[at - 1] == b'"' && closes(at + tool.len()))
    }) || memchr::memmem::find_iter(input, SPAWN).any(|at| closes(at + SPAWN.len()))
}

/// The words that make the guard look. Most tool calls have none of them.
const WORDS: [&str; 18] = ["grep", "egrep", "fgrep", "rg", "ag", "ack", "cat", "head", "tail", "nl", "bat", "batcat", "sed", "gsed", "python", "python3", "git", "rm"];

fn env(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|value| !value.is_empty())
}

pub fn home() -> PathBuf {
    if let Some(home) = std::env::var_os("HOME") {
        return home.into();
    }
    let entry = unsafe { libc::getpwuid(sys::uid()) };
    if entry.is_null() {
        return "/".into();
    }
    PathBuf::from(OsStr::from_bytes(unsafe { std::ffi::CStr::from_ptr((*entry).pw_dir) }.to_bytes()))
}

fn path(bytes: &[u8]) -> PathBuf {
    PathBuf::from(OsStr::from_bytes(bytes))
}

fn bytes(path: &Path) -> &[u8] {
    path.as_os_str().as_bytes()
}

fn join(folder: &Path, name: &str) -> PathBuf {
    path(&[bytes(folder), b"/", name.as_bytes()].concat())
}

// ---------------------------------------------------------------- entry

/// `agent harness guard` as the app calls it. It decides in its own process: asking the daemon costs more than it saves.
pub fn run() -> i32 {
    let mut input = stdin();
    if let Some(told) = again::started(&input).or_else(|| invocation(&input)) {
        return told;
    }
    if let Some(told) = scout::sent(&input) {
        return told;
    }
    again::before_a_call(&input);
    let code = if needed(&input) {
        input.push(b'\n');
        decide(&input)
    } else {
        0
    };
    if code == 0 {
        again::say();
    }
    code
}

/// The input without the line ends at its end and without NULs, as a shell takes it.
fn stdin() -> Vec<u8> {
    let mut input = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut input);
    input.retain(|&c| c != 0);
    while input.last() == Some(&b'\n') {
        input.pop();
    }
    input
}

/// Whether anything can come of this call: a project is paused, a known word, or a command of a project under `agent task`.
fn needed(input: &[u8]) -> bool {
    let holds = |needle: &str| memchr::memmem::find(input, needle.as_bytes()).is_some();
    let part = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let word = |word: &str| {
        memchr::memmem::find_iter(input, word.as_bytes()).any(|at| {
            let after = input.get(at + word.len()).is_some_and(|&c| !part(c));
            let line = (word == "git" || word == "rm") && at >= 2 && &input[at - 2..at] == b"\\n";
            after && at > 0 && (!part(input[at - 1]) || line)
        })
    };
    any_paused()
        || WORDS.iter().any(|each| word(each))
        || ["/agent-harness/", "agent task", "\"Edit\"", "\"Write\"", "\"NotebookEdit\"", "\"apply_patch\"", "\"write_file\"", "\"edit_file\""].iter().any(|each| holds(each))
        || starts_a_helper(input)
        || models::TOOLS.iter().any(|each| holds(each))
        || holds("systemd-run")
        // The build tools: in a project without `agent task` too.
        || ["cargo", "cmake", "meson", "ninja", "make", "zig build", "swift ", "dotnet ", "go ", "pytest", "py.test", "npm ", "pnpm ", "yarn "].iter().any(|each| holds(each))
        || roomed(input)
        // What is no longer JSON goes to the guard, which tells of it.
        || input.first().is_some_and(|&c| c != b'{')
}

fn any_paused() -> bool {
    let cache = env("XDG_CACHE_HOME").unwrap_or_else(|| {
        let mut home = std::env::var_os("HOME").unwrap_or_default();
        home.push("/.cache");
        home
    });
    let Ok(projects) = fs::read_dir(Path::new(&cache).join("agent-harness")) else { return false };
    projects.flatten().any(|each| !each.file_name().as_bytes().starts_with(b".") && each.path().join("paused").exists())
}

/// Whether the command is one of a project under `agent task`, so that it has to run in the closed room. Any other call
/// in a project is only noted here as one where its session was.
fn roomed(input: &[u8]) -> bool {
    let find = |text: &[u8], needle: &[u8]| memchr::memmem::find(text, needle);
    let bash = find(input, b"\"Bash\"").is_some() || find(input, b"\"run_command\"").is_some();
    let said = find(input, b"\"cwd\":")
        .and_then(|at| memchr::memchr(b'"', &input[at + 6..]).map(|quote| &input[at + 6 + quote + 1..]))
        .unwrap_or(input);
    let said = &said[..memchr::memchr(b'"', said).unwrap_or(said.len())];
    let project = std::env::var_os(PROJECT_FOLDER).unwrap_or_default();
    let here = std::env::current_dir().unwrap_or_default();
    let found = [project.as_bytes(), said, bytes(&here)].into_iter().any(|folder| {
        let mut at = folder;
        while !at.is_empty() && !path(&[at, b"/.git"].concat()).exists() {
            at = &at[..memchr::memrchr(b'/', at).unwrap_or(0)];
        }
        !at.is_empty() && path(&[at, b"/.git/agent/tasks.json"].concat()).is_file()
    });
    if found && bash {
        return true;
    }
    if !found && !bash {
        return false;
    }
    // The folder is elsewhere, so the command or its session says which project; or this notes where the session is.
    let Some(Call { given, .. }) = json::parse(String::from_utf8_lossy(input).as_bytes()).filter(|said| matches!(said, Value::Obj(_))).and_then(translate) else { return false };
    let cwd = given.get("cwd").and_then(Value::str).filter(|cwd| !cwd.is_empty()).map(path).or_else(|| std::env::current_dir().ok());
    let command = given.get("tool_input").and_then(|what| what.get("command")).and_then(Value::str).filter(|_| bash);
    let projects = cwd.and_then(|cwd| found_projects(given.get("session_id"), &cwd, command.unwrap_or_default()));
    bash && projects.is_some_and(|projects| !projects.is_empty())
}

// ---------------------------------------------------------------- the hook

/// Before each call of a model, which only Google's app asks: there a paused worker's turn can end.
fn invocation(input: &[u8]) -> Option<i32> {
    memchr::memmem::find(input, b"\"invocationNum\"")?;
    let said = json::parse(input).filter(|said| matches!(said, Value::Obj(_)) && said.get("toolCall").is_none())?;
    said.get("invocationNum")?;
    let folder = said.get("cwd").and_then(Value::str).map(path).or_else(|| workspace(&said)).or_else(|| std::env::current_dir().ok())?;
    let own = said.get("conversationId").cloned().unwrap_or(Value::Null);
    let given = Value::object([("session_id", said.get("rootConversationId").cloned().unwrap_or(own.clone())), ("agent_id", own), ("tool_name", Value::text(""))]);
    let projects = any_paused().then(|| found_projects(given.get("session_id"), &folder, b"")).flatten().unwrap_or_default();
    let held = projects.iter().any(|(gitdir, slots)| paused(gitdir, slots, &given, &folder) == Some(true));
    let mut answer = Value::Obj(Vec::new());
    if held {
        answer.set("terminationBehavior", Value::text("terminate"));
    } else if let Some(told) = again::checkpoint(&said, &folder) {
        let step = Value::object([("systemMessage", Value::object([("systemMessage", Value::text(told))]))]);
        answer.set("injectSteps", Value::Arr(vec![step]));
    }
    say(1, &json::dump(&answer, false));
    Some(0)
}

/// The first folder that Google's app says it works in.
fn workspace(said: &Value) -> Option<PathBuf> {
    match said.get("workspacePaths") {
        Some(Value::Arr(folders)) => folders.first().and_then(Value::str).filter(|folder| !folder.is_empty()).map(path),
        _ => None,
    }
}

/// The folder that the session works on, as the app says it.
fn project_folder(given: Option<&Value>) -> Option<PathBuf> {
    let named = std::env::var_os(PROJECT_FOLDER).filter(|folder| !folder.is_empty()).map(PathBuf::from);
    named.or_else(|| given.and_then(|given| given.get("project_dir")).and_then(Value::str).map(path))
}

/// Claude Code says it in a variable.
const PROJECT_FOLDER: &str = "CLAUDE_PROJECT_DIR";

fn say(stream: i32, text: &[u8]) {
    let with = if stream == 1 { again::with(text) } else { None };
    let line = [with.as_deref().unwrap_or(text), b"\n"].concat();
    let _ = match stream {
        1 => std::io::stdout().write_all(&line).and_then(|()| std::io::stdout().flush()),
        _ => std::io::stderr().write_all(&line),
    };
}

/// What the app said, in the words of Claude Code, and which app it is.
struct Call {
    given: Value,
    app: Provider,
}

/// Codex alone names the turn.
fn speaker(said: &Value) -> Provider {
    if said.get("toolCall").is_some_and(Value::truthy) {
        Provider::Google
    } else if said.get("turn_id").is_some() {
        Provider::Codex
    } else {
        Provider::Claude
    }
}

/// agy's `read_file` and `view_file` name the path and the lines `Path` or `AbsolutePath`, `StartLine` and `EndLine`,
/// both ends counted. A number can come as words.
fn lines_read(what: &Value, input: &mut Value) {
    let number = |name: &str| match what.get(name)? {
        Value::Int(raw) => raw.parse::<u64>().ok(),
        Value::Str(word) => std::str::from_utf8(word).ok()?.trim_matches('"').parse().ok(),
        _ => None,
    };
    if let Some(path) = what.get("AbsolutePath").filter(|_| what.get("Path").is_none()) {
        input.set("file_path", path.clone());
    }
    let from = number("StartLine").unwrap_or(1).max(1);
    // One read shows 800 lines at most: no result in agy's own logs holds more.
    let count = number("EndLine").map_or(800, |to| (to + 1).saturating_sub(from).min(800));
    input.set("offset", Value::Int(from.to_string().into()));
    input.set("limit", Value::Int(count.to_string().into()));
}

fn translate(said: Value) -> Option<Call> {
    let app = speaker(&said);
    let Some(call) = said.get("toolCall").filter(|call| call.truthy()) else { return Some(Call { given: named(said), app }) };
    // Antigravity says the same in other words.
    let Value::Obj(_) = call else { return None };
    let none = Value::Obj(Vec::new());
    let what = call.get("args").unwrap_or(&none);
    let Value::Obj(_) = what else { return None };
    let name = call.get("name").cloned().unwrap_or(Value::Null);
    let name = match &name {
        Value::Arr(_) | Value::Obj(_) => return None,
        Value::Str(word) => match word.as_slice() {
            b"run_command" => Value::text("Bash"),
            b"write_file" => Value::text("Write"),
            b"edit_file" => Value::text("Edit"),
            b"view_file" | b"read_file" => Value::text("Read"),
            b"search_web" => Value::text("WebSearch"),
            b"read_url_content" => Value::text("WebFetch"),
            _ => name,
        },
        _ => name,
    };
    let field = |from: &Value, name: &str| from.get(name).cloned().unwrap_or(Value::text(""));
    let cwd = [what.get("Cwd"), said.get("cwd")].into_iter().flatten().find(|value| value.truthy()).cloned().unwrap_or(Value::text(""));
    let own = said.get("conversationId").cloned().unwrap_or(Value::Null);
    // Named only where the call is a helper's: else the conversation is the session.
    let top = said.get("rootConversationId").filter(|top| top.truthy()).cloned().unwrap_or(own.clone());
    let mut input = Value::object([("command", field(what, "CommandLine")), ("file_path", field(what, "Path"))]);
    // What it reads or searches for tells one look from another, however its app names the argument.
    if matches!(name.str(), Some(b"Read" | b"WebSearch" | b"WebFetch")) && input.get("file_path").is_none_or(|file| !file.truthy()) {
        input.set("file_path", Value::text(json::dump(what, false)));
    }
    if name.str() == Some(b"Read") {
        lines_read(what, &mut input);
    }
    if let Some(helpers) = what.get("Subagents") {
        input.set("Subagents", helpers.clone());
    }
    let mut given = Value::object([
        ("tool_name", name),
        ("tool_input", input),
        ("cwd", cwd),
        ("session_id", top.clone()),
    ]);
    if !own.same(&top) {
        given.set("agent_id", own);
    }
    // What the hook is told and no other app's is.
    for (from, to) in [("modelName", "model_name"), ("transcriptPath", "transcript_path"), ("lastUserInput", "last_words")] {
        if let Some(said) = said.get(from) {
            given.set(to, said.clone());
        }
    }
    if let Some(folder) = workspace(&said) {
        given.set("project_dir", Value::text(bytes(&folder)));
    }
    Some(Call { given, app })
}

/// The call with the name that the rules know. A tool of an MCP server is not Codex's own.
fn named(mut given: Value) -> Value {
    if given.get("tool_name").and_then(Value::str).is_some_and(|name| name.len() > SPAWN.len() && name.ends_with(SPAWN) && !name.starts_with(b"mcp__")) {
        given.set("tool_name", Value::text(SPAWN));
    }
    given
}

fn deny(app: Provider, why: &[u8]) -> i32 {
    match app {
        // Antigravity goes on after a failed hook, so there a refusal is an answer.
        Provider::Google => {
            say(1, &json::dump(&Value::object([("decision", Value::text("deny")), ("reason", Value::text(why))]), false));
            0
        }
        Provider::Claude | Provider::Codex => {
            say(2, why);
            2
        }
    }
}

/// The answer to one tool call.
fn decide(input: &[u8]) -> i32 {
    judge(input).unwrap_or(0)
}

/// `agent harness guard` with other words after it: whatever comes in is looked at, as it came.
pub fn all() -> i32 {
    let mut input = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut input);
    decide(&input)
}

/// Whether a command starts a unit of the user's systemd without saying which slice it goes to.
fn leaves_the_slice(command: &str) -> bool {
    if !command.contains("systemd-run") {
        return false;
    }
    let Ok((found, _)) = rules::commands(command, 0) else { return false };
    found.iter().any(|words| {
        let words: Vec<&str> = words.iter().map(|word| word.1.as_deref().unwrap_or(&word.0)).collect();
        let Some(at) = words.iter().position(|word| word.rsplit('/').next() == Some("systemd-run")) else { return false };
        // Its own options end at the first word of the command it starts; that one's do not count.
        let mut options = Vec::new();
        let mut rest = words[at + 1..].iter();
        while let Some(&word) = rest.next() {
            if word == "--" || !word.starts_with('-') {
                break;
            }
            options.push(word);
            if ["-p", "--property", "-u", "--unit", "-E", "--setenv", "--description", "--slice", "-M", "--machine", "--uid", "--gid", "--nice", "--working-directory"].contains(&word) {
                rest.next();
            }
        }
        options.contains(&"--user") && !options.iter().any(|word| *word == "--slice" || *word == "--slice-inherit" || word.starts_with("--slice="))
    })
}

/// Nothing: it cannot be decided, so the call goes through.
fn judge(raw: &[u8]) -> Option<i32> {
    // Bytes that are no UTF-8 still say which project it is, and in a project they are refused.
    let readable = String::from_utf8_lossy(raw);
    let broken = matches!(readable, std::borrow::Cow::Owned(_));
    let Some(said @ Value::Obj(_)) = json::parse(readable.as_bytes()) else { return unreadable(&readable) };
    note_blind(&said);
    let Call { given, app } = translate(said)?;
    let empty = Value::Obj(Vec::new());
    let cwd = match given.get("cwd").filter(|value| value.truthy()) {
        Some(value) => path(value.str()?),
        None => std::env::current_dir().ok()?,
    };
    let what = given.get("tool_input").filter(|value| value.truthy()).unwrap_or(&empty);
    let bash = given.get("tool_name").and_then(Value::str) == Some(b"Bash");
    let command = if bash {
        let Value::Obj(_) = what else { return None };
        what.get("command").and_then(Value::str)
    } else {
        None
    };
    let projects = found_projects(given.get("session_id"), &cwd, command.unwrap_or_default())?;
    note_seen(&given, app);

    if !projects.is_empty() {
        // In a project no fault lets the call through, not even a crash.
        std::panic::set_hook(Box::new(move |panic| {
            // Only the place: what a panic says can hold the command.
            let place = panic.location().map(|at| format!("{}:{}", at.file(), at.line())).unwrap_or_default();
            unsafe { libc::_exit(faulted(app, "panic", place)) }
        }));
        if broken {
            return Some(fault(app, "UnicodeError"));
        }
        let Some(paused) = projects.iter().map(|(gitdir, slots)| paused(gitdir, slots, &given, &cwd)).collect::<Option<Vec<_>>>() else { return Some(fault(app, "ValueError")) };
        if paused.contains(&true) {
            return Some(match app {
                Provider::Claude => {
                    say(1, &json::dump(&Value::object([("continue", Value::Bool(false)), ("stopReason", Value::text(PAUSED))]), false));
                    0
                }
                // Codex fails a hook that says `continue: false` here and runs the call; Google's turn ends at the next
                // call of its model, see `invocation`.
                Provider::Codex | Provider::Google => deny(app, PAUSED.as_bytes()),
            });
        }
    }
    if touches(raw) || starts_a_helper(raw) {
        if let Some(why) = refuse(&given) {
            return Some(deny(app, &why));
        }
    }
    if let Some(why) = beside::refuse(&given, &projects, &cwd) {
        return Some(deny(app, &why));
    }
    if let Some(verdict) = models::judge(&given, app) {
        return Some(swap(&given, app, verdict));
    }
    let Some(command) = command else {
        // Only here, so a read that is refused does not count.
        note_read(&given);
        return (bash && !projects.is_empty()).then(|| fault(app, "TypeError"));
    };
    let mut text = String::from_utf8_lossy(command);
    // Only where the command is changed anyway, to run in its room.
    let changed = if projects.is_empty() { None } else { read_instead(&text) };
    let command = changed.as_ref().map_or(command, |new| new.as_bytes());
    if let Some(new) = &changed {
        text = new.as_str().into();
    }
    if let Some(why) = raw_reader(&text) {
        return Some(deny(app, why.as_bytes()));
    }
    if broken {
        return None;
    }
    if leaves_the_slice(&text) {
        return Some(deny(app, b"Not run: `systemd-run --user` would leave the limits that agents run under and weigh as much as the user's own programs. Add --slice-inherit: systemd-run --user --slice-inherit ..."));
    }
    if projects.is_empty() {
        return waste::unmanaged(&text, &cwd).map(|why| deny(app, why.as_bytes()));
    }
    if text.chars().all(is_space) {
        return None;
    }
    if let Some(why) = waste::managed(&text, &cwd, &projects, given.get("agent_id").is_some_and(Value::truthy)) {
        return Some(deny(app, why.as_bytes()));
    }
    // Codex takes a changed command only with "allow". Where it may still ask the user, that would answer for them.
    let mut asks = models::asks_user(&given);
    if app == Provider::Codex {
        let quiet = if asks { rules::codex_never_asks(&given) } else { Some(false) };
        asks = asks && quiet != Some(true);
        rules::note_codex_asks(asks, quiet.is_none(), &cache_folder());
        if asks {
            return Some(deny(app, b"Not run: Codex may ask the user about a command here, which this project's walls would swallow, so run Codex without such questions (T3 Code with full access, or `codex -s danger-full-access -a never`)."));
        }
    }
    // The app only sees the room around the command, so what it refuses or asks about by itself is judged here, of the command itself.
    let above: Vec<PathBuf> = match project_folder(Some(&given)) {
        Some(folder) => vec![folder],
        None => projects.iter().map(|(gitdir, _)| parent(gitdir)).collect(),
    };
    let mut ruled = None;
    for above in &above {
        match app {
            Provider::Codex => match rules::codex(&text, above) {
                Ok(Some(why)) => return Some(deny(app, why.as_bytes())),
                Ok(None) => {}
                Err(kind) => return Some(fault(app, kind)),
            },
            Provider::Claude | Provider::Google => match rules::users(app, &text, above) {
                Ok(Some(("deny", rule))) => return Some(deny(app, format!("Not run: your settings deny this command (`{rule}`).").as_bytes())),
                Ok(Some((_, rule))) => {
                    ruled = Some([format!("Your rule `{rule}` asks about: ").as_bytes(), command].concat());
                    asks = true;
                }
                Ok(None) => {}
                Err(kind) => return Some(fault(app, kind)),
            },
        }
    }
    Some(wrap(&given, what, app, &projects, command, asks, ruled).unwrap_or_else(|| fault(app, "UnicodeError")))
}

/// The call with another model, or why it does not start.
fn swap(given: &Value, app: Provider, verdict: models::Verdict) -> i32 {
    let new = match verdict {
        models::Verdict::Deny(why) => return deny(app, why.as_bytes()),
        models::Verdict::Swap(new) => new,
    };
    if app == Provider::Codex && models::codex_may_ask(given) {
        let model = new.get("model").or_else(|| new.get("target").and_then(|target| target.get("model"))).or_else(|| new.get("modelSelection").and_then(|chosen| chosen.get("model")));
        let model = String::from_utf8_lossy(model.and_then(Value::str).unwrap_or(b"the middle one"));
        return deny(app, format!("Not started: use model {model}, effort medium.").as_bytes());
    }
    // As for commands: where Claude asks the user, it keeps asking. Its own helpers need no leave.
    let asks = app == Provider::Claude && given.get("tool_name").and_then(Value::str).is_some_and(|name| name.starts_with(b"mcp__")) && models::asks_user(given);
    let answer = match app {
        // Its hook changes the call's arguments, each top one as a whole.
        Provider::Google => Value::object([("decision", Value::text("allow")), ("overwrite", new)]),
        Provider::Claude | Provider::Codex => {
            let output = Value::object([("hookEventName", Value::text("PreToolUse")), ("permissionDecision", Value::text(if asks { "ask" } else { "allow" })), ("updatedInput", new)]);
            Value::object([("hookSpecificOutput", output)])
        }
    };
    say(1, &json::dump(&answer, false));
    0
}

/// Input in a form nobody here reads. In a project it is refused.
fn unreadable(raw: &str) -> Option<i32> {
    if raw.trim().is_empty() {
        return Some(0);
    }
    mark(&cache_folder().join("blind-app"), true);
    let cwd = std::env::current_dir().ok()?;
    found_projects(None, &cwd, b"").is_some_and(|projects| !projects.is_empty()).then(|| deny(Provider::Claude, b"Not run: the harness's guard cannot read what the app hands it, and this project's commands run only behind its walls. Tell the user."))
}

/// A note that is there or not.
fn mark(note: &Path, there: bool) {
    if there {
        let _ = note.parent().map(fs::create_dir_all);
        let _ = File::create(note);
    } else {
        let _ = fs::remove_file(note);
    }
}

/// Without these fields the guard lets everything through, and only this note tells of it. A later call that reads well takes it back.
fn note_blind(said: &Value) {
    let (app, blind) = match said.get("toolCall").filter(|call| call.truthy()) {
        Some(call) => {
            if call.get("name").and_then(Value::str) != Some(b"run_command") {
                return;
            }
            (speaker(said), call.get("args").and_then(|args| args.get("CommandLine")).is_none())
        }
        None => (speaker(said), said.get("tool_name").is_none()),
    };
    let app = if app == Provider::Google || said.get("session_id").is_some() { app.app() } else { "app" };
    let note = cache_folder().join(format!("blind-{app}"));
    if blind || note.exists() {
        mark(&note, blind);
    }
}

/// For `agent usage`: this app calls the guard, in this session too. A subagent of Codex has an ID of its own for its
/// commands, while the hook gets its parent's as the session: its own is at the end of the name of its session file.
fn note_seen(said: &Value, app: Provider) {
    let text = |key: &str| said.get(key).and_then(Value::str).and_then(|text| std::str::from_utf8(text).ok());
    let own = text("transcript_path").filter(|_| app == Provider::Codex).and_then(|path| {
        let path = path.strip_suffix(".jsonl")?;
        let id = path.get(path.len().checked_sub(36)?..)?;
        let uuid = id.bytes().enumerate().all(|(at, c)| if matches!(at, 8 | 13 | 18 | 23) { c == b'-' } else { matches!(c, b'0'..=b'9' | b'a'..=b'f') });
        uuid.then_some(id)
    });
    let sessions: Vec<&str> = text("session_id").into_iter().chain(own).filter(|key| key.chars().count() >= 8 && key.chars().all(|c| is_word(c) || c == '-')).collect();
    if sessions.is_empty() {
        return;
    }
    let cache = cache_folder();
    for session in sessions {
        mark(&cache.join(format!("seen-{session}")), true);
    }
    mark(&cache.join(format!("unseen-{}", app.app())), false);
}

/// A project's command never runs without walls because the guard broke.
#[track_caller]
fn fault(app: Provider, kind: &str) -> i32 {
    let at = std::panic::Location::caller();
    faulted(app, kind, format!("{}:{}", at.file(), at.line()))
}

/// Where it happened and which kind, never the command.
fn faulted(app: Provider, kind: &str, place: String) -> i32 {
    deny(app, format!("Not run: the harness's guard failed here ({kind} at {place}), and this project's commands run only behind its walls. Tell the user.").as_bytes())
}

fn cache_folder() -> PathBuf {
    path(&[bytes(&real(&caches())), b"/agent-harness"].concat())
}

/// The projects whose walls hold a call, each as `project_of` gives it: first the one that the session began in, then the
/// one of the call, if that is another. The folder may be anywhere, so `cd /tmp` or a `workdir` takes no walls away: the
/// call's is the folder's project, or else one that the command names by path. Nor does another project, which a session
/// could have made itself: its walls come on top. Where a session began is noted where no room and no edit can write.
fn found_projects(session: Option<&Value>, cwd: &Path, command: &[u8]) -> Option<Vec<(PathBuf, PathBuf)>> {
    let session = session.filter(|session| session.truthy());
    let began = session.map(|session| {
        let name = session.str().map(<[u8]>::to_vec).unwrap_or_else(|| json::dump(session, false));
        let name: String = sha1(&name).iter().map(|word| format!("{word:08x}")).collect();
        join(&real(&caches()), &format!("{}/began/{name}", crate::room::NOTES))
    });
    let noted = began.as_ref().and_then(|began| fs::read(began).ok()).and_then(|note| {
        let mut lines = note.split(|&c| c == b'\n');
        let found = (path(lines.next()?), path(lines.next()?));
        lines.next().is_none().then_some(found)
    });
    let folder = std::env::var_os(PROJECT_FOLDER).map(PathBuf::from);
    let mut here = project_of([folder, Some(cwd.to_path_buf())].into_iter().flatten())?;
    if let (Some((gitdir, slots)), Some(began)) = (&here, began.filter(|began| !began.exists())) {
        let _ = began.parent().map(fs::create_dir_all);
        let _ = fs::write(&began, [bytes(gitdir), b"\n", bytes(slots)].concat());
    }
    if here.is_none() {
        here = project_of(rules::named(command, cwd))?;
    }
    // Not asked for the checkout's `.agent.toml`: who runs already stays held, also when the user takes that away. The list
    // of tasks is main's own, and no room can write it.
    let noted = noted.filter(|(gitdir, _)| join(gitdir, "agent/tasks.json").is_file());
    let here = here.filter(|(gitdir, _)| noted.as_ref().is_none_or(|(first, _)| first != gitdir));
    Some(noted.into_iter().chain(here).collect())
}

/// Whether a file is edited, git or rm is run, or a copy is named: what the bounds are about.
fn touches(raw: &[u8]) -> bool {
    let text = String::from_utf8_lossy(raw);
    ["\"Edit\"", "\"Write\"", "\"NotebookEdit\"", "\"apply_patch\"", "\"write_file\"", "\"edit_file\"", "/agent-harness/"].iter().any(|each| text.contains(each))
        || ["git", "rm"].iter().any(|word| {
            text.match_indices(word).any(|(at, _)| {
                let after = !text[at + word.len()..].chars().next().is_some_and(is_word);
                after && (text[..at].ends_with("\\n") || !text[..at].chars().next_back().is_some_and(is_word))
            })
        })
}

/// The command as the closed room runs it, told to the app as a change of its call.
fn wrap(given: &Value, what: &Value, app: Provider, projects: &[(PathBuf, PathBuf)], command: &[u8], asks: bool, ruled: Option<Vec<u8>>) -> Option<i32> {
    let agent = given.get("agent_id").and_then(Value::str).filter(|id| String::from_utf8_lossy(id).chars().all(|c| is_word(c) || c == '-')).unwrap_or_default();
    let program = std::env::current_exe().ok()?;
    let program = bytes(&program);
    let program = program.strip_suffix(b" (deleted)").unwrap_or(program);
    let model = given.get("model_name").and_then(Value::str).filter(|name| !name.is_empty() && name.iter().all(|&c| c.is_ascii_alphanumeric() || b"._-".contains(&c)));
    // The room of the project where the session began is the outermost: what another one says opens nothing in it.
    let mut new = command.to_vec();
    for (gitdir, _) in projects.iter().rev() {
        let room = shell_join(&[program, b"room", b"run", bytes(gitdir), agent, &new]);
        new = around(&match model {
            Some(model) => [b"AGENT_MODEL=", model, b" ", &room].concat(),
            None => room,
        });
    }
    // An app reads its answer as text: bytes that are none would reach the shell as another command.
    std::str::from_utf8(&new).ok()?;
    let answer = if app == Provider::Google {
        let decision = if ruled.is_some() { "force_ask" } else { "allow" };
        Value::object([("decision", Value::text(decision)), ("overwrite", Value::object([("CommandLine", Value::text(new))]))])
    } else {
        // "allow" would answer for the user, so where Claude asks them it keeps asking.
        let mut updated = what.clone();
        updated.set("command", Value::text(new));
        waits_long(app, command, &mut updated);
        let mut output = Value::object([("hookEventName", Value::text("PreToolUse")), ("permissionDecision", Value::text(if asks { "ask" } else { "allow" }))]);
        if let Some(why) = ruled {
            output.set("permissionDecisionReason", Value::text(why));
        }
        output.set("updatedInput", updated);
        Value::object([("hookSpecificOutput", output)])
    };
    say(1, &json::dump(&answer, false));
    Some(0)
}

/// Claude ends a background command after 30 minutes, while `done` may stand in line for a check: one of these that is
/// there already stays as long as it may.
fn waits_long(app: Provider, command: &[u8], new: &mut Value) {
    let set = match new.get("timeout") {
        Some(Value::Int(raw)) => raw.parse().unwrap_or(0),
        _ => 0,
    };
    if app == Provider::Claude && set < LONGEST && new.get("run_in_background").is_some_and(Value::truthy) && std::str::from_utf8(command).is_ok_and(checks) {
        new.set("timeout", Value::Int(LONGEST.to_string()));
    }
    // One in the foreground waits as long as it can too. The builder goes on when it is ended.
    if app == Provider::Claude && set < WHOLE && !new.get("run_in_background").is_some_and(Value::truthy) && std::str::from_utf8(command).is_ok_and(|command| heavy(command) || checks(command)) {
        new.set("timeout", Value::Int(WHOLE.to_string()));
    }
}

/// Whether one of the commands in this one runs a project's check through `agent task`. Words in quotes are no call.
fn checks(command: &str) -> bool {
    let Ok((commands, _)) = rules::commands(command, 0) else { return false };
    commands.iter().any(|words| {
        let mut said = rules::without_wrappers(words).iter().map(|word| word.1.as_deref().unwrap_or(&word.0));
        let program = said.next().unwrap_or_default().trim_matches(['\'', '"']);
        program.rsplit('/').next() == Some("agent") && said.next() == Some("task") && matches!(said.next(), Some("build" | "done" | "stuck" | "pass" | "fail" | "land"))
    })
}

/// What the app's shell runs, with this command that makes a room in it.
fn around(room: &[u8]) -> Vec<u8> {
    // The room is a process of its own: the names of this shell go in on file 3, and the folder it ended in comes back on
    // file 4. Nothing here may look dangerous to an app: it removes nothing and writes over nothing.
    [
        b"{ __agent_at=$(\n".as_slice(),
        room,
        b" 3<<__agent_names 4>&1 1>&5 5>&-\n$({ alias -L 2>/dev/null || alias; typeset -f; } 2>/dev/null)\n__agent_names\n); } 5>&1\n__agent=$?; [ -n \"$__agent_at\" ] && cd -- \"$__agent_at\"; (exit $__agent)",
    ]
    .concat()
}

/// As `shlex.join`.
fn shell_join(words: &[&[u8]]) -> Vec<u8> {
    let safe = |word: &[u8]| !word.is_empty() && word.iter().all(|&c| c.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&c));
    let quoted: Vec<Vec<u8>> = words
        .iter()
        .map(|&word| {
            if safe(word) {
                return word.to_vec();
            }
            let parts: Vec<&[u8]> = word.split(|&c| c == b'\'').collect();
            [b"'".as_slice(), &parts.join(b"'\"'\"'".as_slice()), b"'"].concat()
        })
        .collect();
    quoted.join(&b' ')
}

// ---------------------------------------------------------------- letters

/// `str.isspace` of Python, and `\s` of its patterns.
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// `\w` of Python's patterns.
pub fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}
