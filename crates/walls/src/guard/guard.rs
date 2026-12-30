//! `agent harness guard`, the PreToolUse hook of each app: refuse what is out of bounds, end a worker while paused,
//! and put a project's commands into the closed room. It runs before every tool call, so it starts no program.
//!
//! What it cannot decide before it knows the project (broken input) it lets through. In a project, any fault of its own
//! refuses the call, so that no command runs without the walls.

use crate::json::{self, Value};
use crate::lookup::{gitindex, view::View};
use crate::{client, room, rules, sys, waste};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{Read, Seek, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

const PAUSED: &str = "Paused. End your turn.";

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

/// `agent harness guard` as the app calls it. Only a call with a word to look at goes on, to the daemon where there is one.
pub fn run(args: &[Vec<u8>]) -> i32 {
    // The daemon's own process for this caller: there the input is what `run` left.
    if std::env::args_os().nth(1).is_some_and(|word| word == "__daemon") {
        return serve();
    }
    let mut input = stdin();
    if !needed(&input) {
        return 0;
    }
    input.push(b'\n');
    // Held in memory as its input, so that it can be read again when no daemon answers.
    let kept = memory_file().and_then(|mut file| {
        file.write_all(&input)?;
        file.rewind()?;
        sys::check(unsafe { libc::dup2(file.as_raw_fd(), 0) })?;
        Ok(file)
    });
    let Ok(mut kept) = kept else { return decide(&input) };
    client::through_daemon(args).unwrap_or_else(|| {
        let _ = kept.rewind();
        serve()
    })
}

fn memory_file() -> std::io::Result<File> {
    let fd = sys::check(unsafe { libc::syscall(libc::SYS_memfd_create, c"guard".as_ptr(), libc::MFD_CLOEXEC) } as i32)?;
    Ok(unsafe { std::os::fd::FromRawFd::from_raw_fd(fd) })
}

/// The guard in the daemon, or here after it gave no answer.
fn serve() -> i32 {
    let mut input = stdin();
    input.push(b'\n');
    decide(&input)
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
        || ["/agent-harness/", "\"Edit\"", "\"Write\"", "\"NotebookEdit\"", "\"apply_patch\"", "\"write_file\"", "\"edit_file\""].iter().any(|each| holds(each))
        // The build tools: in a project without `agent task` too.
        || ["cargo", "cmake", "meson", "ninja", "make", "zig build", "swift ", "dotnet ", "go ", "pytest", "py.test", "npm ", "pnpm ", "yarn "].iter().any(|each| holds(each))
        || roomed(input)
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
    let project = std::env::var_os("CLAUDE_PROJECT_DIR").unwrap_or_default();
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
    let project = cwd.and_then(|cwd| found_project(given.get("session_id"), &cwd, command.unwrap_or_default()));
    bash && matches!(project, Some(Some(_)))
}

// ---------------------------------------------------------------- the hook

fn say(stream: i32, text: &[u8]) {
    let line = [text, b"\n"].concat();
    let _ = match stream {
        1 => std::io::stdout().write_all(&line).and_then(|()| std::io::stdout().flush()),
        _ => std::io::stderr().write_all(&line),
    };
}

/// What the app said, in the words of Claude Code, and which app it is.
struct Call {
    given: Value,
    app: &'static str,
}

fn translate(said: Value) -> Option<Call> {
    let app = if said.get("turn_id").is_some() { "codex" } else { "claude" };
    let Some(call) = said.get("toolCall").filter(|call| call.truthy()) else { return Some(Call { given: said, app }) };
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
            _ => name,
        },
        _ => name,
    };
    let field = |from: &Value, name: &str| from.get(name).cloned().unwrap_or(Value::text(""));
    let cwd = [what.get("Cwd"), said.get("cwd")].into_iter().flatten().find(|value| value.truthy()).cloned().unwrap_or(Value::text(""));
    let top = said.get("rootConversationId").cloned().unwrap_or(Value::Null);
    let own = said.get("conversationId").cloned().unwrap_or(Value::Null);
    let mut given = Value::object([
        ("tool_name", name),
        ("tool_input", Value::object([("command", field(what, "CommandLine")), ("file_path", field(what, "Path"))])),
        ("cwd", cwd),
        ("session_id", top.clone()),
    ]);
    if !own.same(&top) {
        given.set("agent_id", own);
    }
    Some(Call { given, app: "agy" })
}

fn deny(app: &str, why: &[u8]) -> i32 {
    // Antigravity goes on after a failed hook, so there a refusal is an answer.
    if app == "agy" {
        say(1, &json::dump(&Value::object([("decision", Value::text("deny")), ("reason", Value::text(why))]), false));
        return 0;
    }
    say(2, why);
    2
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

/// Nothing: it cannot be decided, so the call goes through.
fn judge(raw: &[u8]) -> Option<i32> {
    // Bytes that are no UTF-8 still say which project it is, and in a project they are refused.
    let readable = String::from_utf8_lossy(raw);
    let broken = matches!(readable, std::borrow::Cow::Owned(_));
    let said @ Value::Obj(_) = json::parse(readable.as_bytes())? else { return None };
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
    let project = found_project(given.get("session_id"), &cwd, command.unwrap_or_default())?;

    if let Some((gitdir, slots)) = &project {
        // In a project no fault lets the call through, not even a crash.
        std::panic::set_hook(Box::new(move |panic| {
            // Only the place: what a panic says can hold the command.
            let place = panic.location().map(|at| format!("{}:{}", at.file(), at.line())).unwrap_or_default();
            unsafe { libc::_exit(faulted(app, "panic", place)) }
        }));
        if broken {
            return Some(fault(app, "UnicodeError"));
        }
        let Some(paused) = paused(gitdir, slots, &given, &cwd) else { return Some(fault(app, "ValueError")) };
        if paused {
            if app == "claude" {
                say(1, &json::dump(&Value::object([("continue", Value::Bool(false)), ("stopReason", Value::text(PAUSED))]), false));
                return Some(0);
            }
            return Some(deny(app, PAUSED.as_bytes()));
        }
    }
    if touches(raw) {
        if let Some(why) = refuse(&given) {
            return Some(deny(app, &why));
        }
    }
    let Some(command) = command else {
        return (bash && project.is_some()).then(|| fault(app, "TypeError"));
    };
    let text = String::from_utf8_lossy(command);
    if let Some(why) = raw_reader(&text) {
        return Some(deny(app, why.as_bytes()));
    }
    if broken {
        return None;
    }
    if project.is_none() {
        if let Some(why) = waste::unmanaged(&text, &cwd) {
            return Some(deny(app, why.as_bytes()));
        }
    }
    let (gitdir, _) = project?;
    if text.chars().all(is_space) {
        return None;
    }
    // Codex takes a changed command only with "allow". Where it may still ask the user, that would answer for them.
    let mut asks = !matches!(given.get("permission_mode"), None | Some(Value::Null)) && given.get("permission_mode").and_then(Value::str) != Some(b"bypassPermissions");
    if app == "codex" {
        asks = asks && !rules::codex_never_asks(&given);
        rules::note_codex_asks(asks, &cache_folder());
        if asks {
            return Some(deny(app, b"Not run: Codex may ask the user about a command here, which this project's walls would swallow, so run Codex without such questions (T3 Code with full access, or `codex -s danger-full-access -a never`)."));
        }
    }
    // The app only sees the room around the command, so what it refuses or asks about by itself is judged here, of the command itself.
    let above = std::env::var_os("CLAUDE_PROJECT_DIR").filter(|folder| !folder.is_empty()).map_or_else(|| parent(&gitdir), PathBuf::from);
    let mut ruled = None;
    if app == "codex" {
        match rules::codex(&text, &above) {
            Ok(Some(why)) => return Some(deny(app, why.as_bytes())),
            Ok(None) => {}
            Err(kind) => return Some(fault(app, kind)),
        }
    } else {
        match rules::users(app, &text, &above) {
            Ok(Some(("deny", rule))) => return Some(deny(app, format!("Not run: your settings deny this command (`{rule}`).").as_bytes())),
            Ok(Some((_, rule))) => {
                ruled = Some([format!("Your rule `{rule}` asks about: ").as_bytes(), command].concat());
                asks = true;
            }
            Ok(None) => {}
            Err(kind) => return Some(fault(app, kind)),
        }
    }
    Some(wrap(&given, what, app, &gitdir, command, asks, ruled).unwrap_or_else(|| fault(app, "UnicodeError")))
}

/// A project's command never runs without walls because the guard broke.
#[track_caller]
fn fault(app: &str, kind: &str) -> i32 {
    let at = std::panic::Location::caller();
    faulted(app, kind, format!("{}:{}", at.file(), at.line()))
}

/// The user hears of it: where it happened and which kind, never the command.
fn faulted(app: &str, kind: &str, place: String) -> i32 {
    if let Ok(caller) = crate::task::Caller::own() {
        let _ = crate::task::problems::crashed(&caller, "agent harness guard", &[place, kind.into()]);
    }
    deny(app, format!("Not run: the harness's guard failed here ({kind}), and this project's commands run only behind its walls. Tell the user.").as_bytes())
}

fn cache_folder() -> PathBuf {
    path(&[bytes(&real(&caches())), b"/agent-harness"].concat())
}

/// The project of a call, as `project_of` gives it. The folder may be anywhere, so `cd /tmp` or a `workdir` takes no
/// walls away: the folder's project, or else one that the command names by path, or else the one that the session began in.
#[allow(clippy::type_complexity)]
fn found_project(session: Option<&Value>, cwd: &Path, command: &[u8]) -> Option<Option<(PathBuf, PathBuf)>> {
    let session = session.filter(|session| session.truthy());
    let began = session.map(|session| {
        let name = session.str().map(<[u8]>::to_vec).unwrap_or_else(|| json::dump(session, false));
        let name: String = sha1(&name).iter().map(|word| format!("{word:08x}")).collect();
        join(&cache_folder(), &format!("began/{name}"))
    });
    let folder = std::env::var_os("CLAUDE_PROJECT_DIR").map(PathBuf::from);
    if let Some((gitdir, slots)) = project_of([folder, Some(cwd.to_path_buf())].into_iter().flatten())? {
        if let Some(began) = began.filter(|began| !began.exists()) {
            let _ = began.parent().map(fs::create_dir_all);
            let _ = fs::write(&began, [bytes(&gitdir), b"\n", bytes(&slots)].concat());
        }
        return Some(Some((gitdir, slots)));
    }
    if let Some(found) = project_of(rules::named(command, cwd))? {
        return Some(Some(found));
    }
    let noted = began.and_then(|began| fs::read(began).ok()).and_then(|note| {
        let mut lines = note.split(|&c| c == b'\n');
        let found = (path(lines.next()?), path(lines.next()?));
        lines.next().is_none().then_some(found)
    });
    Some(noted.filter(|(gitdir, _)| join(gitdir, "agent/tasks.json").is_file()))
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
fn wrap(given: &Value, what: &Value, app: &str, gitdir: &Path, command: &[u8], asks: bool, ruled: Option<Vec<u8>>) -> Option<i32> {
    let agent = given.get("agent_id").and_then(Value::str).filter(|id| String::from_utf8_lossy(id).chars().all(|c| is_word(c) || c == '-')).unwrap_or_default();
    let program = std::env::current_exe().ok()?;
    let program = bytes(&program);
    let program = program.strip_suffix(b" (deleted)").unwrap_or(program);
    let room = shell_join(&[program, b"room", b"run", bytes(gitdir), agent, command]);
    // The room is a process of its own: the names of this shell go in on file 3, and the folder it ended in comes back on
    // file 4. Nothing here may look dangerous to an app: it removes nothing and writes over nothing.
    let new = [
        b"{ __agent_at=$(\n".as_slice(),
        &room,
        b" 3<<__agent_names 4>&1 1>&5 5>&-\n$({ alias -L 2>/dev/null || alias; typeset -f; } 2>/dev/null)\n__agent_names\n); } 5>&1\n__agent=$?; [ -n \"$__agent_at\" ] && cd -- \"$__agent_at\"; (exit $__agent)",
    ]
    .concat();
    // An app reads its answer as text: bytes that are none would reach the shell as another command.
    std::str::from_utf8(&new).ok()?;
    let answer = if app == "agy" {
        let decision = if ruled.is_some() { "force_ask" } else { "allow" };
        Value::object([("decision", Value::text(decision)), ("overwrite", Value::object([("CommandLine", Value::text(new))]))])
    } else {
        // "allow" would answer for the user, so where Claude asks them it keeps asking.
        let mut updated = what.clone();
        updated.set("command", Value::text(new));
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

/// As `shlex.join`.
pub fn shell_join(words: &[&[u8]]) -> Vec<u8> {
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

// ---------------------------------------------------------------- projects and paths

/// As `os.path.realpath`: links are followed as far as there is something, the rest is taken as written.
pub fn real(file: &Path) -> PathBuf {
    let mut left: Vec<Vec<u8>> = bytes(file).split(|&c| c == b'/').rev().map(<[u8]>::to_vec).collect();
    let mut done: Vec<u8> = if file.is_absolute() { Vec::new() } else { std::env::current_dir().map(|at| at.into_os_string().into_vec()).unwrap_or_default() };
    if done == b"/" {
        done.clear();
    }
    let mut links = 0;
    while let Some(part) = left.pop() {
        match part.as_slice() {
            b"" | b"." => {}
            b".." => done.truncate(memchr::memrchr(b'/', &done).unwrap_or(0)),
            _ => {
                let next = [&done, b"/".as_slice(), &part].concat();
                match fs::read_link(path(&next)) {
                    Ok(target) if links < 40 => {
                        links += 1;
                        if target.is_absolute() {
                            done.clear();
                        }
                        left.extend(bytes(&target).split(|&c| c == b'/').rev().map(<[u8]>::to_vec));
                    }
                    _ => done = next,
                }
            }
        }
    }
    if done.is_empty() {
        done.push(b'/');
    }
    path(&done)
}

/// As joining two paths of `pathlib`: "." and doubled slashes go, ".." stays.
fn child(folder: &Path, name: &[u8]) -> PathBuf {
    let whole = if name.first() == Some(&b'/') { name.to_vec() } else { [bytes(folder), b"/", name].concat() };
    let parts: Vec<&[u8]> = whole.split(|&c| c == b'/').filter(|part| !part.is_empty() && *part != b".").collect();
    let mut out = if whole.first() == Some(&b'/') { b"/".to_vec() } else { Vec::new() };
    out.extend(parts.join(&b'/'));
    if out.is_empty() {
        out.push(b'.');
    }
    path(&out)
}

/// As `Path.parent`: the last part off, as written.
fn parent(file: &Path) -> PathBuf {
    let text = bytes(file);
    match memchr::memrchr(b'/', text) {
        Some(0) => path(b"/"),
        Some(cut) => path(&text[..cut]),
        None => path(b"."),
    }
}

fn caches() -> PathBuf {
    env("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".cache"))
}

/// The .git of the project under `agent task` around one of these folders, the checkout or a worker's copy, and the folder of its copies.
/// The outer nothing: a copy that cannot be read, so nothing can be decided.
#[allow(clippy::type_complexity)]
fn project_of(folders: impl IntoIterator<Item = PathBuf>) -> Option<Option<(PathBuf, PathBuf)>> {
    let mut cache = None;
    for folder in folders {
        if folder.as_os_str().is_empty() {
            continue;
        }
        let mut at = real(&folder);
        while at != Path::new("/") && !join(&at, ".git").exists() {
            at = parent(&at);
        }
        if at == Path::new("/") {
            continue;
        }
        let cache = cache.get_or_insert_with(|| [bytes(&real(&caches())), b"/agent-harness/"].concat());
        let mut gitdir = join(&at, ".git");
        if bytes(&at).starts_with(cache) && gitdir.is_file() {
            let link = fs::read(&gitdir).ok()?;
            let named = memchr::memmem::find(&link, b"gitdir: ").map_or(&link[..0], |cut| link[cut + 8..].trim_ascii());
            gitdir = parent(&parent(&real(&child(&at, named))));
        } else if !join(&at, ".agent.toml").is_file() {
            continue;
        }
        if join(&gitdir, "agent/tasks.json").is_file() {
            let whole = bytes(&gitdir);
            let top = match whole.strip_suffix(b"/.git") {
                Some(top) => top,
                None => whole.strip_suffix(b".git").unwrap_or(whole),
            };
            let name = top.rsplit(|&c| c == b'/').next().unwrap_or_default();
            let slots = path(&[cache, name, format!("-{:08x}", sha1(whole)[0]).as_bytes()].concat());
            return Some(Some((gitdir, slots)));
        }
    }
    Some(None)
}

/// The SHA-1; its first four bytes name the folder of a project's copies.
fn sha1(text: &[u8]) -> [u32; 5] {
    let mut state: [u32; 5] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0];
    let mut data = text.to_vec();
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&(text.len() as u64 * 8).to_be_bytes());
    for block in data.chunks_exact(64) {
        let mut words = [0u32; 80];
        for (word, four) in words.iter_mut().zip(block.chunks_exact(4)) {
            *word = u32::from_be_bytes([four[0], four[1], four[2], four[3]]);
        }
        for at in 16..80 {
            words[at] = (words[at - 3] ^ words[at - 8] ^ words[at - 14] ^ words[at - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = state;
        for (at, &word) in words.iter().enumerate() {
            let (mixed, constant) = match at {
                0..=19 => ((b & c) | (!b & d), 0x5a827999),
                20..=39 => (b ^ c ^ d, 0x6ed9eba1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc),
                _ => (b ^ c ^ d, 0xca62c1d6),
            };
            let next = a.rotate_left(5).wrapping_add(mixed).wrapping_add(e).wrapping_add(constant).wrapping_add(word);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, next);
        }
        for (held, new) in state.iter_mut().zip([a, b, c, d, e]) {
            *held = held.wrapping_add(new);
        }
    }
    state
}

fn book(file: &Path) -> Option<Value> {
    json::parse(&fs::read(file).ok()?)
}

fn thread() -> Vec<u8> {
    std::env::var_os("T3CODE_THREAD_ID").unwrap_or_default().into_vec()
}

fn listed(list: Option<&Value>, item: &Value) -> bool {
    match list {
        Some(Value::Arr(items)) => items.iter().any(|each| each.same(item)),
        Some(Value::Str(text)) => item.str().is_some_and(|word| word.is_empty() || memchr::memmem::find(text, word).is_some()),
        _ => false,
    }
}

/// Whether a pause ends this agent here: a worker whose task it stopped, or one that stands in a copy. Never the manager.
/// Nothing: the list cannot be read.
fn paused(gitdir: &Path, slots: &Path, given: &Value, cwd: &Path) -> Option<bool> {
    if !join(slots, "paused").exists() {
        return Some(false);
    }
    let book @ Value::Obj(_) = book(&join(gitdir, "agent/tasks.json"))? else { return None };
    let mut who = thread();
    if let Some(agent) = given.get("agent_id").filter(|value| value.truthy()) {
        who.push(b':');
        who.extend_from_slice(&agent.str().map(<[u8]>::to_vec).unwrap_or_else(|| json::dump(agent, false)));
    }
    let manager = !who.is_empty() && book.get("manager").and_then(Value::str) == Some(&who);
    if manager || !book.get("paused").is_some_and(Value::truthy) {
        return Some(false);
    }
    let stopped = !who.is_empty() && listed(book.get("stopped"), &Value::text(&who));
    Some(stopped || bytes(&real(cwd)).starts_with(&[bytes(slots), b"/"].concat()))
}

// ---------------------------------------------------------------- reading files by hand

/// `str.isspace` of Python, and `\s` of its patterns.
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// `\w` of Python's patterns.
pub fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn ends_word(rest: &str) -> bool {
    !rest.chars().next().is_some_and(is_word)
}

/// Where `word` stands with no letter before it.
fn starts<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    text.match_indices(word).map(|(at, _)| at).filter(|&at| ends_word_before(&text[..at]))
}

fn ends_word_before(before: &str) -> bool {
    !before.chars().next_back().is_some_and(is_word)
}

fn has_word(text: &str, word: &str) -> bool {
    starts(text, word).any(|at| ends_word(&text[at + word.len()..]))
}

fn python_reads(code: &str) -> bool {
    ["os.walk", "glob.glob", "inspect.getsource"].iter().any(|name| starts(code, name).next().is_some())
        || starts(code, "open").any(|at| code[at + 4..].trim_start_matches(is_space).starts_with('('))
}

/// The words of a command as `shlex.split` takes them. Nothing where a quote or a backslash is left open.
pub fn split(command: &str) -> Option<Vec<String>> {
    let blank = |c: char| matches!(c, ' ' | '\t' | '\r' | '\n');
    let mut words = Vec::new();
    let mut rest = command.chars();
    while let Some(first) = rest.by_ref().find(|&c| !blank(c)) {
        let mut word = String::new();
        let mut next = Some(first);
        while let Some(c) = next.filter(|&c| !blank(c)) {
            match c {
                '\'' => loop {
                    match rest.next()? {
                        '\'' => break,
                        c => word.push(c),
                    }
                },
                '"' => loop {
                    match rest.next()? {
                        '"' => break,
                        '\\' => {
                            let c = rest.next()?;
                            if c != '"' && c != '\\' {
                                word.push('\\');
                            }
                            word.push(c);
                        }
                        c => word.push(c),
                    }
                },
                '\\' => word.push(rest.next()?),
                c => word.push(c),
            }
            next = rest.next();
        }
        words.push(word);
    }
    Some(words)
}

/// The commands between `&&`, `||` and `;`.
fn segments(command: &str) -> Vec<&str> {
    let text = command.as_bytes();
    let mut found = Vec::new();
    let (mut from, mut at) = (0, 0);
    while at < text.len() {
        let size = match text[at..] {
            [b'&', b'&', ..] | [b'|', b'|', ..] => 2,
            [b';', ..] => 1,
            _ => 0,
        };
        if size == 0 {
            at += 1;
            continue;
        }
        let part = command[from..at].trim_end_matches(is_space);
        found.push(if from > 0 { part.trim_start_matches(is_space) } else { part });
        at += size;
        from = at;
    }
    let last = &command[from..];
    found.push(if from > 0 { last.trim_start_matches(is_space) } else { last });
    found
}

/// Why a command that reads or searches files by hand is refused, or nothing.
pub fn raw_reader(command: &str) -> Option<String> {
    let known = WORDS.iter().any(|&word| word != "git" && word != "rm" && has_word(command, word));
    if !known || command.contains(['>', '<', '`', '\n']) || command.contains("$(") {
        return None;
    }
    let inline = ["python", "python3"].iter().any(|name| {
        starts(command, name).any(|at| {
            let rest = &command[at + name.len()..];
            ends_word(rest) && rest.match_indices("-c").any(|(at, _)| ends_word(&rest[at + 2..]))
        })
    });
    if inline && python_reads(command) {
        return Some("Use 'agent files/find/read' instead of Python file/source readers.".into());
    }
    for segment in segments(command) {
        if segment.is_empty() || segment.contains('|') {
            continue;
        }
        let Some(words) = split(segment) else { continue };
        let assigns = |word: &String| {
            let Some((key, _)) = word.split_once('=') else { return false };
            !word.starts_with('-') && key.starts_with(|c: char| c.is_alphabetic() || c == '_') && key.chars().all(|c| c.is_alphanumeric() || c == '_')
        };
        let at = words.iter().take_while(|word| assigns(word)).count();
        let Some(program) = words.get(at) else { continue };
        let program = program.rsplit('/').next().unwrap_or_default();
        let rest = &words[at + 1..];
        let flag = |letters: &[char]| rest.iter().any(|word| word.starts_with('-') && !word.starts_with("--") && word.contains(letters));
        match program {
            "git" => {
                let mut at = 0;
                while at < rest.len() {
                    if (rest[at] == "-C" || rest[at] == "-c") && at + 1 < rest.len() {
                        at += 2;
                    } else if rest[at].starts_with('-') {
                        at += 1;
                    } else {
                        break;
                    }
                }
                if rest.get(at).is_some_and(|word| word == "grep") {
                    return Some("Use 'agent find REGEX [PATH...]' instead of raw 'git grep'.".into());
                }
            }
            "grep" | "egrep" | "fgrep" | "rg" | "ag" | "ack" => return Some(format!("Use 'agent find REGEX [PATH...]' instead of raw '{program}'.")),
            "cat" | "head" | "tail" | "nl" | "bat" | "batcat" => {
                let follows = program == "tail" && (rest.iter().any(|word| word == "--follow") || flag(&['f', 'F']));
                if !follows {
                    return Some(format!("Use 'agent read FILE [START-END]' (or 'agent outline FILE') instead of raw '{program}'."));
                }
            }
            "python" | "python3" => {
                let code = rest.iter().position(|word| word == "-c").and_then(|at| rest.get(at + 1));
                if code.is_some_and(|code| python_reads(code)) {
                    return Some("Use 'agent files/find/read' instead of Python file/source readers.".into());
                }
            }
            "sed" | "gsed" => {
                let quiet = rest.iter().any(|word| word == "--quiet" || word == "--silent") || flag(&['n']);
                let writes = rest.iter().any(|word| word.starts_with("-i") || word.starts_with("--in-place"));
                if quiet && !writes {
                    return Some(format!("Use 'agent read FILE START-END' instead of raw '{program} -n'."));
                }
            }
            _ => {}
        }
    }
    None
}

// ---------------------------------------------------------------- bounds
// What no agent may do, whatever it was told, and what the closed room cannot stop: an edit by the app itself, what
// leaves the computer, and what git may still throw away.

/// Why this tool call is refused, or nothing.
fn refuse(given: &Value) -> Option<Vec<u8>> {
    let what = given.get("tool_input")?;
    let cwd = match given.get("cwd").filter(|value| value.truthy()) {
        Some(value) => value.str()?,
        None => b".",
    };
    let folder = child(Path::new("."), cwd);
    let file = |name: &str| what.get(name).and_then(Value::str);
    match given.get("tool_name")?.str()? {
        b"Bash" => refuse_command(&String::from_utf8_lossy(file("command")?), &folder),
        b"apply_patch" => {
            // Codex edits with this, outside any room.
            let patch = file("command")?;
            const HEADS: [&[u8]; 4] = [b"*** Add File: ", b"*** Update File: ", b"*** Delete File: ", b"*** Move to: "];
            for line in patch.split(|&c| c == b'\n') {
                let Some(name) = HEADS.iter().find_map(|head| line.strip_prefix(*head)).filter(|name| !name.is_empty()) else { continue };
                if let Some(why) = refuse_edit(&child(&folder, name), given)? {
                    return Some(why);
                }
            }
            None
        }
        b"Edit" | b"Write" => refuse_edit(&child(&folder, file("file_path")?), given)?,
        b"NotebookEdit" => refuse_edit(&child(&folder, file("notebook_path")?), given)?,
        _ => None,
    }
}

/// The main checkout around this path when its work goes through `agent task`, else nothing. The copies of workers are no main checkout.
fn checkout_of(folder: &Path, copies: &Path) -> Option<PathBuf> {
    if folder != copies && folder.starts_with(copies) {
        return None;
    }
    let root = folder.ancestors().find(|each| join(each, ".git").exists())?;
    (join(root, ".git/agent/tasks.json").is_file() && join(root, ".agent.toml").is_file()).then(|| root.to_path_buf())
}

/// In a worker's copy: nothing of what the user wants only the feel of is matched or copied.
fn in_a_copy(command: &str, folder: &Path, copies: &Path) -> Option<Vec<u8>> {
    let top = folder.ancestors().find(|each| {
        let number = each.file_name().is_some_and(|name| name.as_bytes().iter().all(u8::is_ascii_digit));
        number && *each != copies && each.starts_with(copies)
    })?;
    let link = fs::read(join(top, ".git")).ok()?;
    let named = &link[memchr::memmem::find(&link, b"gitdir: ")? + 8..];
    let named = named[..memchr::memmem::find(named, b"gitdir: ").unwrap_or(named.len())].trim_ascii();
    let book = book(&join(&parent(&parent(&child(Path::new("."), named))), "agent/tasks.json"))?;
    let names: Vec<&[u8]> = match book.get("feel")? {
        Value::Obj(pairs) => pairs.iter().map(|(name, _)| name.as_slice()).collect(),
        Value::Arr(items) => items.iter().filter_map(Value::str).collect(),
        _ => return None,
    };
    if keeps(command) {
        return None;
    }
    let feel: Vec<&[u8]> = names.into_iter().filter(|name| name.is_empty() || memchr::memmem::find(command.as_bytes(), name).is_some()).collect();
    if feel.is_empty() {
        return None;
    }
    let feel = feel.join(b", ".as_slice());
    Some([b"The user wants only the feel of ".as_slice(), &feel, b": nobody matches, compares with or copies it. The words of your task say what it has to be like."].concat())
}

/// Whether the command only saves or moves files with git.
fn keeps(command: &str) -> bool {
    let mut rest = command.trim_start_matches(is_space);
    if let Some(after) = rest.strip_prefix("cd ") {
        let cut = after.find(is_space).unwrap_or(after.len());
        if let Some(after) = after[cut..].strip_prefix(" && ").filter(|_| cut > 0) {
            rest = after;
        }
    }
    let Some(rest) = rest.strip_prefix("git ") else { return false };
    ["add", "rm", "mv", "commit"].iter().any(|verb| rest.strip_prefix(verb).is_some_and(ends_word))
}

/// The folder that a command begins with going to.
fn goes_to(command: &str) -> Option<&str> {
    let rest = command.trim_start_matches(is_space).strip_prefix("cd")?;
    let target = rest.trim_start_matches(is_space);
    if target.len() == rest.len() {
        return None;
    }
    let cut = target.find(|c| is_space(c) || matches!(c, ';' | '&' | '|')).unwrap_or(target.len());
    (cut > 0).then(|| &target[..cut])
}

/// Whether a word is "-", letters, and among them one of these.
fn short_flag(word: &str, letters: &[char]) -> bool {
    word.strip_prefix('-').is_some_and(|rest| rest.chars().take_while(|&c| is_word(c)).any(|c| letters.contains(&c)))
}

/// Whether the command takes this name from `mktemp`.
fn made_here(command: &str, name: &str) -> bool {
    command.char_indices().any(|(at, _)| {
        let before = command[..at].chars().next_back().is_some_and(is_word);
        let after = command[at..].chars().next().is_some_and(is_word);
        before != after
            && command[at..].strip_prefix(name).and_then(|rest| rest.strip_prefix('=')).is_some_and(|rest| rest.strip_prefix('"').unwrap_or(rest).starts_with("$(mktemp"))
    })
}

/// Each `git` or `rm` that a command begins a part with, up to the end of that part. A part begins the command, follows
/// `;`, `&`, `|`, `(` or a line end, or follows `then`, `do` or `else`; names set for it may stand in front.
/// Written out, as a pattern takes longer to build than the whole guard takes.
fn begins(command: &str) -> Vec<&str> {
    let spaces = |at: usize| command.len() - at - command[at..].trim_start_matches(is_space).len();
    // The part that begins after `at`: where it starts and ends.
    let part = |mut at: usize| {
        at += spaces(at);
        loop {
            let rest = &command[at..];
            let name = rest.find(|c| !is_word(c)).unwrap_or(rest.len());
            if !rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') || !rest[name..].starts_with('=') {
                break;
            }
            let value = rest.find(is_space)?;
            at += value + spaces(at + value);
        }
        let rest = &command[at..];
        let word = ["git", "rm"].into_iter().find(|word| rest.strip_prefix(word).is_some_and(|after| after.starts_with(is_space)))?;
        let after = at + word.len() + command[at + word.len()..].chars().next()?.len_utf8();
        let end = command[after..].find([';', '&', '|', '\n', ')']).map_or(command.len(), |end| after + end);
        Some((at, end))
    };
    let mut found = Vec::new();
    let mut from = 0;
    for (at, c) in command.char_indices() {
        if at < from {
            continue;
        }
        let mut next = if at == 0 { part(0) } else { None };
        if next.is_none() && matches!(c, ';' | '&' | '|' | '\n' | '(') {
            next = part(at + 1);
        }
        if next.is_none() && ends_word_before(&command[..at]) {
            let keyword = ["then", "do", "else"].into_iter().find(|word| command[at..].strip_prefix(word).is_some_and(|after| after.starts_with(is_space)));
            next = keyword.and_then(|word| part(at + word.len()));
        }
        if let Some((start, end)) = next {
            found.push(&command[start..end]);
            from = end;
        }
    }
    found
}

/// Why this command is refused, or nothing.
pub fn refuse_command(command: &str, folder: &Path) -> Option<Vec<u8>> {
    let copies = real(&caches().join("agent-harness"));
    let into = goes_to(command).map(|to| child(folder, to.trim_matches(['\'', '"']).as_bytes()));
    if let Some(why) = in_a_copy(command, &real(into.as_deref().unwrap_or(folder)), &copies) {
        return Some(why);
    }
    for found in begins(command) {
        let Some(mut words) = split(found) else { continue };
        if words.first().is_some_and(|word| word == "rm") {
            let wide: Vec<&str> = words[1..].iter().map(String::as_str).filter(|word| !word.starts_with('-') && (word.contains(['*', '?']) || word.starts_with('$'))).collect();
            let own = wide.iter().all(|word| {
                let name = word.trim_matches(['$', '{', '}']).split('/').next().unwrap_or_default().trim_matches('}');
                made_here(command, name)
            });
            if !wide.is_empty() && !own && words.iter().any(|word| short_flag(word, &['r', 'R']) || word.starts_with("--recursive")) {
                return Some(format!("Never `rm -r` on a wildcard or a variable ({}): one wrong value deletes everything. Look at what is there, then name each folder.", wide.join(" ")).into_bytes());
            }
            continue;
        }
        let mut at = folder.to_path_buf();
        while words.len() > 1 && words[1].starts_with('-') {
            if words[1] == "-C" && words.len() > 2 {
                at = child(folder, words[2].as_bytes());
            }
            let end = if words[1] == "-C" || words[1] == "-c" { 3 } else { 2 };
            words.drain(1..end.min(words.len()));
        }
        let verb = words.get(1).map_or("", String::as_str);
        let rest = &words[words.len().min(2)..];
        let any = |test: &dyn Fn(&str) -> bool| rest.iter().any(|word| test(word));
        let forced = |word: &str| short_flag(word, &['f']) || word.starts_with("--force");
        if verb == "push" && any(&|word| forced(word) || word.starts_with('+')) {
            return Some(b"Never a forced push: it deletes what others pushed. Bring in what is there and push normally.".to_vec());
        }
        if checkout_of(&real(&at), &copies).is_none() {
            continue;
        }
        let has = |name: &str| any(&|word| word == name);
        // The files are read-only in the room, but what is stashed is not.
        if verb == "stash" && rest.first().is_some_and(|word| word == "drop" || word == "clear") {
            return Some(format!("`git stash {}` here throws away saved work of the user and of others. Leave it, and work in your own copy: agent task", rest[0]).into_bytes());
        }
        let wipes = match verb {
            "stash" => rest.first().is_none_or(|word| word != "list" && word != "show"),
            "reset" => has("--hard"),
            "clean" => any(&forced),
            "checkout" => has(".") || has("-f") || has("--force"),
            "restore" => has(".") && !has("--staged"),
            _ => false,
        };
        // Elsewhere the files cannot be written at all.
        if wipes && !room::walls() {
            return Some(format!("`git {verb}` here takes away unsaved work of the user and of others. Name the one file that is yours, or work in your own copy: agent task").into_bytes());
        }
    }
    None
}

/// Why this edit is refused. The outer nothing: it cannot be decided, and no other file of the same patch is looked at.
fn refuse_edit(file: &Path, given: &Value) -> Option<Option<Vec<u8>>> {
    let copies = real(&caches().join("agent-harness"));
    let Some(root) = checkout_of(&real(&parent(file)), &copies) else { return Some(None) };
    if file.file_name() == Some(OsStr::new(".agent.toml")) {
        return Some(None);
    }
    let book = book(&join(&root, ".git/agent/tasks.json"))?;
    let resolved = real(file);
    let name = bytes(resolved.strip_prefix(&root).ok()?);
    let name = if name.is_empty() { b".".as_slice() } else { name };
    // An agent that cannot start others is manager and worker at once.
    let me = thread();
    let mut works = false;
    match book.get("tasks")? {
        Value::Arr(tasks) => {
            for task in tasks {
                if task.get("state")?.str() != Some(b"running") {
                    continue;
                }
                let Value::Arr(tries) = task.get("tries")? else { return None };
                let who = tries.last()?.get("who")?.str();
                if who == Some(b"") || who == Some(&me) {
                    works = true;
                    break;
                }
            }
        }
        Value::Obj(tasks) if tasks.is_empty() => {}
        _ => return None,
    }
    let session = given.get("session_id").unwrap_or(&Value::Null);
    if listed(book.get("sessions"), session) && !given.get("agent_id").is_some_and(Value::truthy) && !works {
        return Some(Some(b"You are the manager, so you edit nothing in this project. Write down what is wanted and let a worker do it: agent task add \"...\" --as KIND, then: agent task".to_vec()));
    }
    let direct = direct(&fs::read_to_string(join(&root, ".agent.toml")).ok()?)?;
    if direct.iter().any(|start| name.starts_with(start.as_bytes())) || ignored(&root, name) {
        return Some(None);
    }
    Some(Some([b"This is the user's own checkout. Edit ".as_slice(), name, b" in your copy, which `agent task start ID` made for you. You have no task? Then: agent task"].concat()))
}

// ---------------------------------------------------------------- what git ignores

fn rules(file: &Path) -> Option<Gitignore> {
    let text = fs::read(file).ok()?;
    let mut builder = GitignoreBuilder::new("");
    for line in text.split(|&c| c == b'\n') {
        if let Ok(line) = std::str::from_utf8(line.strip_suffix(b"\r").unwrap_or(line)) {
            let _ = builder.add_line(None, line.strip_prefix('\u{feff}').unwrap_or(line));
        }
    }
    builder.build().ok().filter(|built| !built.is_empty())
}

/// `core.excludesFile` as the last of git's settings files names it, else git's own place for it.
fn excludes_file(root: &Path) -> Option<PathBuf> {
    let home = home();
    let config = env("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config"));
    let expand = |value: &str| value.strip_prefix("~/").map_or_else(|| PathBuf::from(value), |rest| home.join(rest));
    let mut left = vec![join(root, ".git/config")];
    match env("GIT_CONFIG_GLOBAL") {
        Some(named) => left.push(named.into()),
        None => left.extend([home.join(".gitconfig"), config.join("git/config")]),
    }
    left.push("/etc/gitconfig".into());
    // The last of this list is read first, and a later value replaces an earlier one.
    let mut named = None;
    let mut read = 0;
    while let Some(file) = left.pop() {
        read += 1;
        let Ok(text) = fs::read_to_string(&file) else { continue };
        let mut section = String::new();
        let mut included = Vec::new();
        for line in text.lines().map(str::trim) {
            if let Some(header) = line.strip_prefix('[') {
                section = header.split([']', ' ']).next().unwrap_or_default().to_ascii_lowercase();
                continue;
            }
            let Some((key, value)) = line.split_once('=') else { continue };
            let (key, value) = (key.trim().to_ascii_lowercase(), value.trim().trim_matches('"'));
            match (section.as_str(), key.as_str()) {
                ("core", "excludesfile") => named = Some(expand(value)),
                ("include", "path") if read < 20 => included.push(file.parent().unwrap_or(Path::new("/")).join(expand(value))),
                _ => {}
            }
        }
        left.extend(included.into_iter().rev());
    }
    Some(named.unwrap_or_else(|| config.join("git/ignore")))
}

/// What `git check-ignore -q NAME` says: a path that git does not track and that its rules leave out.
fn ignored(root: &Path, name: &[u8]) -> bool {
    let inside = |held: &[u8], path: &[u8]| path.len() > held.len() && path.starts_with(held) && path[held.len()] == b'/';
    let mut tracked = false;
    if let Some(index) = View::own().read(bytes(&join(root, ".git/index"))) {
        gitindex::entries(&index, |entry| tracked |= entry.path == name || inside(name, entry.path) || inside(entry.path, name));
    }
    if tracked {
        return false;
    }
    let parts: Vec<&[u8]> = name.split(|&c| c == b'/').collect();
    let mut folders: Vec<Option<Gitignore>> = Vec::with_capacity(parts.len());
    let below = [rules(&join(root, ".git/info/exclude")), excludes_file(root).and_then(|file| rules(&root.join(file)))];
    for end in 1..=parts.len() {
        let folder = parts[..end - 1].join(&b'/');
        folders.push(rules(&root.join(path(&folder)).join(".gitignore")));
        let folder = end < parts.len() || root.join(path(name)).is_dir();
        let nearest = folders.iter().enumerate().rev().filter_map(|(from, rules)| Some((from, rules.as_ref()?)));
        let found = nearest.chain(below.iter().flatten().map(|rules| (0, rules))).find_map(|(from, rules)| {
            let found = rules.matched(path(&parts[from..end].join(&b'/')), folder);
            (!found.is_none()).then(|| found.is_ignore())
        });
        // Nothing below a folder that is left out can be taken back.
        if found == Some(true) {
            return true;
        }
    }
    false
}

// ---------------------------------------------------------------- .agent.toml

/// The value of `direct` at the top of a TOML file, as the starts of names. Nothing where the file is not TOML:
/// the whole text is walked through, as a broken file means that nothing is decided by it.
fn direct(text: &str) -> Option<Vec<String>> {
    let mut reader = Toml { rest: text };
    let mut found = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut top = true;
    loop {
        reader.blank(true);
        if reader.rest.is_empty() {
            return Some(found);
        }
        if reader.eat("[") {
            let twice = reader.eat("[");
            reader.key()?;
            if !reader.eat("]") || (twice && !reader.eat("]")) {
                return None;
            }
            top = false;
        } else {
            let key = reader.key()?;
            if !reader.eat("=") {
                return None;
            }
            let value = reader.value(0)?;
            if top {
                if seen.contains(&key) {
                    return None;
                }
                if key == "direct" {
                    found = match value {
                        Item::Text(text) => text.chars().map(String::from).collect(),
                        Item::List(items) => items.into_iter().map(|item| if let Item::Text(text) = item { Some(text) } else { None }).collect::<Option<_>>()?,
                        Item::Other => return None,
                    };
                }
                seen.push(key);
            }
        }
        reader.blank(false);
        if !reader.rest.is_empty() && !reader.eat("\n") && !reader.eat("\r\n") {
            return None;
        }
    }
}

enum Item {
    Text(String),
    List(Vec<Item>),
    Other,
}

struct Toml<'a> {
    rest: &'a str,
}

impl Toml<'_> {
    fn eat(&mut self, word: &str) -> bool {
        let found = self.rest.strip_prefix(word);
        if let Some(rest) = found {
            self.rest = rest;
        }
        found.is_some()
    }

    /// Spaces and comments, and with `lines` also line ends.
    fn blank(&mut self, lines: bool) {
        loop {
            self.rest = self.rest.trim_start_matches([' ', '\t']);
            if self.rest.starts_with('#') {
                self.rest = &self.rest[self.rest.find('\n').unwrap_or(self.rest.len())..];
            }
            if !(lines && (self.eat("\n") || self.eat("\r\n"))) {
                return;
            }
        }
    }

    fn key(&mut self) -> Option<String> {
        let mut whole = String::new();
        loop {
            self.blank(false);
            if self.rest.starts_with(['"', '\'']) {
                whole.push_str(&self.string()?);
            } else {
                let size = self.rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-').unwrap_or(self.rest.len());
                if size == 0 {
                    return None;
                }
                whole.push_str(&self.rest[..size]);
                self.rest = &self.rest[size..];
            }
            self.blank(false);
            if !self.eat(".") {
                return Some(whole);
            }
            whole.push('.');
        }
    }

    fn string(&mut self) -> Option<String> {
        let end = ["\"\"\"", "'''", "\"", "'"].into_iter().find(|end| self.eat(end))?;
        let (plain, long) = (end.starts_with('\''), end.len() == 3);
        if long {
            let _ = self.eat("\n") || self.eat("\r\n");
        }
        let mut text = String::new();
        loop {
            if self.eat(end) {
                return Some(text);
            }
            let mut letters = self.rest.chars();
            let mut c = letters.next()?;
            if c == '\n' && !long {
                return None;
            }
            if c == '\\' && !plain {
                c = match letters.next()? {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    'b' => '\x08',
                    'f' => '\x0c',
                    c @ ('"' | '\\') => c,
                    size @ ('u' | 'U') => {
                        let digits: String = letters.by_ref().take(if size == 'u' { 4 } else { 8 }).collect();
                        char::from_u32(u32::from_str_radix(&digits, 16).ok()?)?
                    }
                    ' ' | '\t' | '\r' | '\n' if long => {
                        self.rest = letters.as_str().trim_start_matches([' ', '\t', '\r', '\n']);
                        continue;
                    }
                    _ => return None,
                };
            }
            text.push(c);
            self.rest = letters.as_str();
        }
    }

    fn value(&mut self, depth: usize) -> Option<Item> {
        self.blank(false);
        if self.rest.starts_with(['"', '\'']) {
            return self.string().map(Item::Text);
        }
        if depth > 50 {
            return None;
        }
        if self.eat("[") {
            let mut items = Vec::new();
            loop {
                self.blank(true);
                if self.eat("]") {
                    return Some(Item::List(items));
                }
                items.push(self.value(depth + 1)?);
                self.blank(true);
                if !self.eat(",") && !self.rest.starts_with(']') {
                    return None;
                }
            }
        }
        if self.eat("{") {
            loop {
                self.blank(false);
                if self.eat("}") {
                    return Some(Item::Other);
                }
                self.key()?;
                if !self.eat("=") {
                    return None;
                }
                self.value(depth + 1)?;
                self.blank(false);
                if !self.eat(",") && !self.rest.starts_with('}') {
                    return None;
                }
            }
        }
        let size = self.rest.find(['\n', ',', ']', '}', '#']).unwrap_or(self.rest.len());
        let word = self.rest[..size].trim_end();
        let number = word.trim_start_matches(['+', '-']);
        let known = matches!(word, "true" | "false") || matches!(number, "inf" | "nan") || (number.starts_with(|c: char| c.is_ascii_digit()) && number.chars().all(|c| c.is_ascii_hexdigit() || "xob_.:+-TZtz ".contains(c)));
        self.rest = &self.rest[size..];
        known.then_some(Item::Other)
    }
}
