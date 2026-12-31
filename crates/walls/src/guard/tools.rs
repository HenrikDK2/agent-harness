//! The check for each tool: what a command, a patch or an edit by the app itself may not do.
//! Here are the bounds that no agent may pass, whatever it was told, and that the closed room cannot stop.

use super::left_out::{direct, ignored};
use super::project::{book, caches, checkout_of, child, listed, parent, thread};
use super::shell::refuse_command;
use super::{bytes, join, real};
use crate::json::Value;
use crate::room::NOTES;
use agent_base::provider::Provider;
use std::ffi::OsStr;
use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// The app's own read tool is noted like `agent read`.
pub(super) fn note_read(given: &Value) {
    if given.get("tool_name").and_then(Value::str) != Some(b"Read") {
        return;
    }
    let Some(what) = given.get("tool_input") else { return };
    let Some(file) = what.get("file_path").and_then(Value::str) else { return };
    let count = |name: &str| match what.get(name) {
        Some(Value::Int(raw)) => raw.parse::<u64>().ok(),
        _ => None,
    };
    let cwd = given.get("cwd").and_then(Value::str).unwrap_or(b".");
    let file = child(&child(Path::new("."), cwd), file);
    let from = count("offset").unwrap_or(1).max(1);
    let to = from.saturating_add(count("limit").unwrap_or(2000).clamp(1, 2000) - 1);
    if !file.as_os_str().as_bytes().windows(15).any(|part| part == b"/agent-harness/") {
        return;
    }
    // A range longer than the app gives, about 25,000 tokens, is refused by it: nobody saw those lines.
    let Ok(open) = fs::File::open(&file) else { return };
    let mut bytes = 0;
    for (at, line) in (1..).zip(BufReader::new(open).split(b'\n')).take_while(|(at, _)| *at <= to) {
        let Ok(line) = line else { return };
        if at >= from {
            bytes += line.len().min(2000) + 1;
        }
        if bytes > 90_000 {
            return;
        }
    }
    crate::lookup::notes::read(&file, from, to);
}

/// Why this tool call is refused, or nothing.
pub(super) fn refuse(given: &Value) -> Option<Vec<u8>> {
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
            let mut last = PathBuf::new();
            for line in patch.split(|&c| c == b'\n') {
                let Some((head, name)) = HEADS.iter().find_map(|head| Some((*head, line.strip_prefix(*head)?))).filter(|(_, name)| !name.is_empty()) else { continue };
                let file = child(&folder, name);
                // Without its settings the project's walls are gone, so only the user takes them away.
                let gone = match head {
                    b"*** Delete File: " => Some(&file),
                    b"*** Move to: " => Some(&last),
                    _ => None,
                };
                if gone.is_some_and(|gone| settings_of_a_checkout(gone)) {
                    return Some(b".agent.toml is the user's: it is not deleted or moved.".to_vec());
                }
                if let Some(why) = refuse_edit(&file, given)? {
                    return Some(why);
                }
                last = file;
            }
            None
        }
        b"Edit" | b"Write" => refuse_edit(&child(&folder, file("file_path")?), given)?,
        b"NotebookEdit" => refuse_edit(&child(&folder, file("notebook_path")?), given)?,
        tool => refuse_helper(Provider::of_helper_tool(std::str::from_utf8(tool).ok()?)?, what, &folder),
    }
}

/// Why the app does not start this helper of its own: in a main checkout with `.agent.toml`, also one without a list of
/// tasks yet, as in a fresh clone, a helper is sent to `agent task`. One that only looks something up is not, and a call
/// in a form that is not known here passes.
fn refuse_helper(app: Provider, what: &Value, folder: &Path) -> Option<Vec<u8>> {
    let folder = real(folder);
    let root = folder.ancestors().find(|each| join(each, ".git").exists())?;
    if folder.starts_with(real(&caches().join("agent-harness"))) || !join(root, ".git").is_dir() || !join(root, ".agent.toml").is_file() {
        return None;
    }
    let text = |from: &Value, name: &str| from.get(name).and_then(Value::str).map(<[u8]>::to_vec);
    // As words of their own: "subagent tasks" sends nobody there.
    let part = |c: Option<&u8>| c.is_some_and(|&c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-');
    // Where the whole path needs quotes, one closes between the two words.
    let sent = |prompt: &[u8]| {
        memchr::memmem::find_iter(prompt, b"agent").any(|at| {
            let rest = &prompt[at + 5..];
            let rest = rest.strip_prefix(b"'").or_else(|| rest.strip_prefix(b"\"")).unwrap_or(rest);
            !part(prompt[..at].last()) && rest.strip_prefix(b" task").is_some_and(|after| !part(after.first()))
        })
    };
    let looks = |kind: Option<Vec<u8>>| kind.is_some_and(|kind| app.look_kinds().iter().any(|each| each.as_bytes() == kind));
    let kept_back = match app {
        Provider::Codex => {
            let prompt = text(what, "message").or_else(|| match what.get("items") {
                Some(Value::Arr(items)) => Some(items.iter().filter_map(|item| text(item, "text")).collect::<Vec<_>>().join(&b' ')),
                _ => None,
            })?;
            // Codex's server can seal the message, which only it reads then: one long word of base64, in whatever form it
            // takes. A sealed text taken for a task would stop every worker of a Codex lead, which costs far more.
            let sealed = prompt.len() >= 100 && prompt.iter().all(|&c| c.is_ascii_alphanumeric() || b"+/-_=.".contains(&c));
            !prompt.is_empty() && !sealed && !sent(&prompt) && !looks(text(what, app.kind_field()))
        }
        Provider::Google => match what.get("Subagents") {
            Some(Value::Arr(helpers)) => helpers.iter().any(|each| text(each, "Prompt").is_some_and(|prompt| !sent(&prompt)) && !looks(text(each, app.kind_field()))),
            _ => false,
        },
        Provider::Claude => !sent(&text(what, "prompt")?) && !looks(text(what, app.kind_field())),
    };
    kept_back.then(|| b"Not started: this project's work goes through `agent task`. Run it first and do what it prints: it says how to start the workers.".to_vec())
}

/// Whether this is the `.agent.toml` of a checkout whose work goes through `agent task`.
fn settings_of_a_checkout(file: &Path) -> bool {
    let folder = real(&parent(file));
    file.file_name() == Some(OsStr::new(".agent.toml")) && checkout_of(&folder, &real(&caches().join("agent-harness"))) == Some(folder)
}

/// The first write of a screen file that is not in a worker's copy yet turns their task into a screen: what to tell
/// them. Only the name is looked at, until it is one that draws a screen.
pub(super) fn new_screen(given: &Value, projects: &[(PathBuf, PathBuf)]) -> Option<String> {
    let what = given.get("tool_input")?;
    let file = |name: &str| what.get(name).and_then(Value::str);
    let written: Vec<&[u8]> = match given.get("tool_name")?.str()? {
        b"Edit" | b"Write" => vec![file("file_path")?],
        b"apply_patch" => file("command")?.split(|&c| c == b'\n').filter_map(|line| line.strip_prefix(b"*** Add File: ")).collect(),
        _ => return None,
    };
    let folder = child(Path::new("."), given.get("cwd").and_then(Value::str).unwrap_or(b"."));
    for each in written {
        if !std::str::from_utf8(each).is_ok_and(|each| agent_base::ui::screen(each.rsplit('/').next().unwrap_or(""))) {
            continue;
        }
        let there = child(&folder, each);
        if there.exists() {
            continue;
        }
        // Its folders may not be there yet: resolved from the last one that is.
        let Some(held) = there.ancestors().find(|each| each.is_dir()) else { continue };
        let there = real(held).join(there.strip_prefix(held).ok()?);
        for (gitdir, slots) in projects {
            let Ok(inside) = there.strip_prefix(slots) else { continue };
            let mut parts = inside.components();
            let Some(slot) = parts.next().and_then(|part| part.as_os_str().to_str()?.parse::<i64>().ok()) else { continue };
            let Some(name) = parts.as_path().to_str() else { continue };
            if agent_base::ui::screen(name) && !ignored(&slots.join(slot.to_string()), name.as_bytes()) {
                if let Some(told) = crate::above::screen(gitdir, slot, name) {
                    return Some(told);
                }
            }
        }
    }
    None
}

/// Why this edit is refused. The outer nothing: it cannot be decided, and no other file of the same patch is looked at.
fn refuse_edit(file: &Path, given: &Value) -> Option<Option<Vec<u8>>> {
    // As in a room: these say which sessions are held, and whether there are walls at all.
    if real(file).components().any(|part| part.as_os_str() == NOTES) {
        return Some(Some(b"These notes keep the walls up. They are the harness's own, and no agent writes them.".to_vec()));
    }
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
