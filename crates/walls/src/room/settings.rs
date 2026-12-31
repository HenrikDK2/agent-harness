//! The user's settings that could switch the walls off.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use super::mounts::lexical;
use super::places::{checkout_of, set, text};
use agent_base::provider::{Provider, ALL};

/// What git's settings in this file name: another file of settings, or a folder of hooks.
fn named_in(file: &Path) -> Vec<(bool, PathBuf)> {
    let mut found = Vec::new();
    let mut section = String::new();
    for line in text(file).lines() {
        let mut line = line.trim();
        if let Some((head, rest)) = line.strip_prefix('[').and_then(|line| line.split_once(']')) {
            section = head.split([' ', '"']).next().unwrap_or_default().to_lowercase();
            line = rest.trim();
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let key = key.trim().to_lowercase();
        let hooks = section == "core" && key == "hookspath";
        if !hooks && !(matches!(section.as_str(), "include" | "includeif") && key == "path") {
            continue;
        }
        let value = value.split([';', '#']).next().unwrap_or_default().trim().trim_matches('"');
        let path = match value.strip_prefix("~/") {
            Some(below) => PathBuf::from(set("HOME").unwrap_or_default()).join(below),
            // A folder of hooks that is not said from the top lies in the checkout.
            None if hooks && !value.starts_with('/') => continue,
            None => file.parent().unwrap_or(Path::new("/")).join(value),
        };
        found.push((hooks, path));
    }
    found
}

/// Made, empty, so that none inside can write it first. Only in a folder that is there.
fn make_sure(file: &Path) {
    if file.parent().is_some_and(Path::is_dir) && !file.is_symlink() {
        let said: &[u8] = if file.extension().is_some_and(|end| end == "json") { b"{}\n" } else { b"" };
        if let Ok(mut made) = OpenOptions::new().write(true).create_new(true).open(file) {
            let _ = made.write_all(said);
        }
    }
}

/// The files of the user that could switch the walls off: the hooks of the apps, the installed harness, and git's settings
/// for all projects, with what those include.
pub(super) fn switches(gitdir: &Path) -> Vec<PathBuf> {
    let home = PathBuf::from(set("HOME").unwrap_or_else(|| "/".into()));
    let config = set("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
    let mut apps: Vec<PathBuf> = Vec::new();
    for app in ALL {
        let (usual, variable) = app.folder_names();
        for folder in [Some(home.join(usual)), set(variable).map(PathBuf::from)].into_iter().flatten() {
            apps.extend(app.settings_files().iter().map(|name| folder.join(name)));
            // Codex takes rules for commands from each file in there.
            if app == Provider::Codex && folder.is_dir() {
                let rules = folder.join("rules");
                let _ = fs::create_dir_all(&rules);
                apps.push(rules);
            }
        }
    }
    // Problems of the harness: nobody inside hides or makes up one.
    let state = home.join(".local/state/agent-harness");
    for folder in [&config.join("git"), &state] {
        let _ = fs::create_dir_all(folder);
    }
    let mut own = vec![home.join(".gitconfig"), config.join("git/config")];
    own.extend(set("GIT_CONFIG_GLOBAL").map(PathBuf::from));
    apps.iter().chain(&own).for_each(|file| make_sure(file));
    let mut read: Vec<PathBuf> = own.clone();
    read.push(gitdir.join("config"));
    let mut next = 0;
    // The number is a bound for settings that include each other.
    while next < read.len() && next < 40 {
        for (hooks, path) in named_in(&read[next].clone()) {
            if hooks {
                let _ = fs::create_dir_all(&path);
                own.push(path);
            } else {
                // The checkout is read-only as it is, and gets no new file. Its `.git` is not.
                let plain = lexical(&path);
                if plain.starts_with(gitdir) || !checkout_of(gitdir).is_some_and(|top| plain.starts_with(top)) {
                    make_sure(&path);
                }
                own.push(path.clone());
                read.push(path);
            }
        }
        next += 1;
    }
    let installed = [home.join(".config/agent-harness"), config.join("agent-harness"), home.join(".local/bin/agent"), state];
    apps.into_iter().chain(own).chain(installed).collect()
}
