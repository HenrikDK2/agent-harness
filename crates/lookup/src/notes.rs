//! Which lines a worker has read of the files in its copy. A refactor counts a file as gone through only when its
//! worker read all of it, so `agent read` and the guard note it here, and the worker writes nothing.

use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

/// The file of the notes, in the folder of what the worker tries out: it goes when the task does.
pub const NOTES: &str = ".reads";

/// Lines `from` to `to` of this file were shown. Only a file in a worker's copy, `agent-harness/PROJECT/SLOT/...`, counts.
pub fn read(path: &Path, from: u64, to: u64) {
    let mut whole = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => drop(whole.pop()),
            Component::CurDir => {}
            part => whole.push(part),
        }
    }
    let parts: Vec<_> = whole.components().map(|part| part.as_os_str()).collect();
    let Some(at) = parts.iter().rposition(|part| *part == "agent-harness") else { return };
    let (Some(project), Some(slot)) = (parts.get(at + 1), parts.get(at + 2).and_then(|slot| slot.to_str())) else { return };
    if to < from || slot.is_empty() || !slot.bytes().all(|c| c.is_ascii_digit()) || parts.len() < at + 4 {
        return;
    }
    let mut folder: PathBuf = parts[..=at].iter().collect();
    folder.push(project);
    folder.push(format!("scratch-{slot}"));
    let name: PathBuf = parts[at + 3..].iter().collect();
    let mut line = name.as_os_str().as_bytes().to_vec();
    line.extend_from_slice(format!("\t{from}\t{to}\n").as_bytes());
    // Without the folder there is no task to note it for.
    let Ok(mut file) = OpenOptions::new().create(true).append(true).open(folder.join(NOTES)) else { return };
    let _ = file.write_all(&line);
}
