//! The check for each tool: what a command, a patch or an edit by the app itself may not do.
//! Here are the bounds that no agent may pass, whatever it was told, and that the closed room cannot stop.

use super::left_out::{direct, ignored};
use super::project::{book, caches, checkout_of, child, parent};
use super::shell::refuse_command;
use super::{bytes, join, real};
use crate::json::Value;
use crate::room::NOTES;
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
                if let Some(why) = refuse_edit(&file)? {
                    return Some(why);
                }
                last = file;
            }
            None
        }
        b"Edit" | b"Write" => refuse_edit(&child(&folder, file("file_path")?))?,
        b"NotebookEdit" => refuse_edit(&child(&folder, file("notebook_path")?))?,
        _ => None,
    }
}

/// Whether this is the `.agent.toml` of a checkout whose work goes through `agent task`.
fn settings_of_a_checkout(file: &Path) -> bool {
    let folder = real(&parent(file));
    file.file_name() == Some(OsStr::new(".agent.toml")) && checkout_of(&folder, &real(&caches().join("agent-harness"))) == Some(folder)
}

/// Why this edit is refused. The outer nothing: it cannot be decided, and no other file of the same patch is looked at.
fn refuse_edit(file: &Path) -> Option<Option<Vec<u8>>> {
    // As in a room: these say which sessions are held, and whether there are walls at all.
    if real(file).components().any(|part| part.as_os_str() == NOTES) {
        return Some(Some(b"These notes keep the walls up. They are the harness's own, and no agent writes them.".to_vec()));
    }
    let copies = real(&caches().join("agent-harness"));
    let Some(root) = checkout_of(&real(&parent(file)), &copies) else { return Some(None) };
    if file.file_name() == Some(OsStr::new(".agent.toml")) {
        return Some(None);
    }
    book(&join(&root, ".git/agent/tasks.json"))?;
    let resolved = real(file);
    let name = bytes(resolved.strip_prefix(&root).ok()?);
    let name = if name.is_empty() { b".".as_slice() } else { name };
    let direct = direct(&fs::read_to_string(join(&root, ".agent.toml")).ok()?)?;
    if direct.iter().any(|start| name.starts_with(start.as_bytes())) || ignored(&root, name) {
        return Some(None);
    }
    Some(Some([b"This is the user's own checkout. Edit ".as_slice(), name, b" in your own copy. You have none? Something small: agent task quick \"WHAT\" makes one. Anything bigger: agent task add"].concat()))
}
