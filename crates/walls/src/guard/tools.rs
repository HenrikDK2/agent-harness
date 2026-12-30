//! The check for each tool: what a command, a patch or an edit by the app itself may not do.
//! Here are the bounds that no agent may pass, whatever it was told, and that the closed room cannot stop.

use super::left_out::{direct, ignored};
use super::project::{book, caches, checkout_of, child, listed, parent, thread};
use super::shell::refuse_command;
use super::{bytes, join, real};
use crate::json::Value;
use crate::room::NOTES;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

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
        _ => None,
    }
}

/// Whether this is the `.agent.toml` of a checkout whose work goes through `agent task`.
fn settings_of_a_checkout(file: &Path) -> bool {
    let folder = real(&parent(file));
    file.file_name() == Some(OsStr::new(".agent.toml")) && checkout_of(&folder, &real(&caches().join("agent-harness"))) == Some(folder)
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
