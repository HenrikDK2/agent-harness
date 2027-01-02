//! Moving main to finished work, and the state of files in the main checkout.

use serde_json::{json, Map, Value};
use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::Output;

use crate::copies::{behind_link, git_given, git_said};
use crate::repo::{git, git_fine, path as named, Repo};
use crate::{Caller, Error, Result};

pub(crate) fn secret(name: &str) -> bool {
    let starts = [0].into_iter().chain(name.match_indices('/').map(|(at, _)| at + 1));
    let key = [".pem", ".p12", ".key"].iter().any(|end| name.ends_with(end));
    key || starts.map(|at| &name[at..]).any(|rest| {
        let env = rest == ".env" || rest.strip_prefix(".env.").is_some_and(|kind| !kind.starts_with("example") && !kind.starts_with("sample"));
        env || ["credentials.json", "id_rsa", "id_ed25519"].contains(&rest)
    })
}

// ---------------------------------------------------------------- files edited straight in the main checkout

/// {name: [mode, object]} of the files as they are now, stored in git. A deleted file has no object.
pub fn blobs(caller: &Caller, folder: &Path, files: &[String]) -> Result<Map<String, Value>> {
    let mut found = Map::new();
    for name in files {
        let file = folder.join(named(name));
        let entry = if behind_link(folder, name) {
            json!(["", ""])
        } else if file.is_symlink() {
            let to = fs::read_link(&file)?;
            json!(["120000", git_given(caller, &["hash-object", "-w", "--stdin"], folder, &[], Some(to.as_os_str().as_bytes()))?])
        } else if file.is_file() {
            let path = CString::new(file.as_os_str().as_bytes()).map_err(|why| Error::Fault(why.to_string()))?;
            let mode = if unsafe { libc::access(path.as_ptr(), libc::X_OK) } == 0 { "100755" } else { "100644" };
            json!([mode, git(caller, &["hash-object", "-w", "--", name], folder)?])
        } else {
            json!(["", ""])
        };
        found.insert(name.clone(), entry);
    }
    Ok(found)
}

/// Move main to this commit. `ready` are the files that already are in the main checkout as this makes them.
pub fn forward(repo: &Repo, path: &Path, commit: &str, base: &str, ready: &[String]) -> Result<Output> {
    let caller = repo.caller;
    let reference = format!("refs/heads/{}", repo.main);
    let update = |folder: &Path| git_fine(caller, &["update-ref", &reference, commit, base], folder);
    let Some(checkout) = repo.checkout() else { return update(&repo.home) };
    let mut changes = Map::new();
    for name in ready {
        let line = git(caller, &["ls-tree", commit, "--", name], path)?;
        let mut words = line.split_whitespace();
        let entry = match (words.next(), words.nth(1)) {
            // A folder where a file was: the file is gone.
            (Some(mode), Some(object)) if mode != "040000" => json!([mode, object]),
            _ => json!(["", ""]),
        };
        changes.insert(name.clone(), entry);
    }
    stage(caller, &checkout, &changes, &[])?; // Git then sees that the live files already are what main becomes.
    let written = git_said(caller, &["write-tree"], &checkout)?;
    if written == git(caller, &["rev-parse", &format!("{commit}^{{tree}}")], path)? {
        // No file is left to change.
        let moved = update(&checkout)?;
        if moved.status.success() {
            return Ok(moved);
        }
    }
    let moved = git_fine(caller, &["merge", "-q", "--ff-only", "--no-autostash", "--no-overwrite-ignore", commit], &checkout)?;
    if !moved.status.success() && !ready.is_empty() {
        let mut args = vec!["reset", "-q", "--"];
        args.extend(ready.iter().map(String::as_str));
        git_fine(caller, &args, &checkout)?;
    }
    Ok(moved)
}

fn stage(caller: &Caller, folder: &Path, changes: &Map<String, Value>, index: &[(&str, &str)]) -> Result<()> {
    for (name, entry) in changes {
        let (mode, blob) = (entry[0].as_str().unwrap_or(""), entry[1].as_str().unwrap_or(""));
        let info = format!("{mode},{blob},{name}");
        let args: &[&str] = if blob.is_empty() { &["update-index", "--force-remove", "--", name] } else { &["update-index", "--add", "--replace", "--cacheinfo", &info] };
        git_given(caller, args, folder, index, None)?;
    }
    Ok(())
}
