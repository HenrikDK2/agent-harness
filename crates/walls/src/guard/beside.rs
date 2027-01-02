//! Where what a project keeps outside git lives, and that no agent makes anything new beside a project. This guards
//! against carelessness, not attack: what cannot be read here for sure passes, as a false refusal costs more.
//! Not done in the closed room: a read-only parent with each neighbour bound into it would break saving them by a
//! rename, and a project in the home folder would lose all of it.

use super::project::{book, caches, parent, sha1, thread};
use crate::rules::{bare, commands_and_outputs, Word};
use super::{bytes, home, join, real};
use crate::json::{self, Value};
use crate::room::NOTES;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

/// How long the same call again still counts as the answer to a refusal.
const LATER: Duration = Duration::from_secs(30 * 60);
/// Notes older than this go.
const DAY: Duration = Duration::from_secs(24 * 3600);

/// `$XDG_DATA_HOME/agent-harness/<Project>`, one folder in it for each task. Another project of the same name, whose
/// mark stands there, gets a folder of its own.
pub fn folder(data: Option<OsString>, home: &Path, gitdir: &Path) -> PathBuf {
    let data = data.map(PathBuf::from).filter(|data| data.is_absolute()).unwrap_or_else(|| home.join(".local/share"));
    let mut name = match gitdir.file_name() {
        Some(last) if last == ".git" => gitdir.parent().and_then(Path::file_name),
        _ => gitdir.file_stem(),
    }
    .unwrap_or_else(|| OsStr::new("project"))
    .to_os_string();
    let base = data.join("agent-harness");
    let marked = fs::read(base.join(&name).join(MARK));
    if marked.is_ok_and(|other| other != bytes(gitdir) && Path::new(OsStr::from_bytes(&other)).is_dir()) {
        name.push(format!("-{:08x}", sha1(bytes(gitdir))[0]));
    }
    base.join(name)
}

/// In a project's folder: whose it is.
pub const MARK: &str = ".repo";

/// Why this call is refused: it would make something new beside one of these projects.
pub(super) fn refuse(given: &Value, projects: &[(PathBuf, PathBuf)], cwd: &Path) -> Option<Vec<u8>> {
    if projects.is_empty() {
        return None;
    }
    let what = given.get("tool_input")?;
    let file = |name: &str| what.get(name).and_then(Value::str).map(|path| absolute(cwd, Path::new(OsStr::from_bytes(path))));
    let made: Vec<PathBuf> = match given.get("tool_name")?.str()? {
        b"Bash" => created(&String::from_utf8_lossy(what.get("command")?.str()?), cwd, 0),
        b"Edit" | b"Write" => file("file_path").into_iter().collect(),
        b"NotebookEdit" => file("notebook_path").into_iter().collect(),
        b"apply_patch" => what
            .get("command")?
            .str()?
            .split(|&c| c == b'\n')
            .filter_map(|line| line.strip_prefix(b"*** Add File: ").or_else(|| line.strip_prefix(b"*** Move to: ")))
            .map(|name| absolute(cwd, Path::new(OsStr::from_bytes(name))))
            .collect(),
        _ => return None,
    };
    if made.is_empty() {
        return None;
    }
    let made: Vec<PathBuf> = made.iter().map(|path| resolved(path)).collect();
    for (gitdir, slots) in projects {
        let Some(around) = beside(gitdir) else { continue };
        let root = real(&parent(gitdir));
        let new = made.iter().any(|path| {
            let Some(Component::Normal(first)) = path.strip_prefix(&around).ok().and_then(|rest| rest.components().next()) else { return false };
            let entry = around.join(first);
            entry != root && fs::symlink_metadata(&entry).is_err()
        });
        if new {
            let data = std::env::var_os("XDG_DATA_HOME");
            let keep = folder(data, &home(), gitdir).join(task(gitdir, slots, cwd));
            if !first_time(given, &made) {
                return None;
            }
            return Some(format!("Not made: nothing new goes beside the project, so put it in {}/ instead. The user wants it exactly there? Run it again.", keep.display()).into_bytes());
        }
    }
    None
}

/// Whether this agent makes this call for the first time: the same one again passes, as the user may want a clone or
/// a new name exactly there. Where that cannot be noted it passes too, or it would be refused each time.
fn first_time(given: &Value, made: &[PathBuf]) -> bool {
    let part = |name: &str| given.get(name).map_or_else(Vec::new, |value| json::dump(value, false));
    // What an edit writes may differ the second time, and so may what an app says of a command.
    let call = match given.get("tool_input").and_then(|what| what.get("command")) {
        Some(command) if given.get("tool_name").and_then(Value::str) == Some(b"Bash") => json::dump(command, false),
        _ => made.iter().flat_map(|path| [bytes(path), b"\n"].concat()).collect(),
    };
    let name: String = sha1(&[part("session_id"), part("agent_id"), call].concat()).iter().map(|word| format!("{word:08x}")).collect();
    let notes = join(&real(&caches()), &format!("{NOTES}/beside"));
    let note = notes.join(name);
    let age = fs::metadata(&note).and_then(|found| found.modified()).ok().and_then(|at| at.elapsed().ok());
    if age.is_some_and(|age| age < LATER) {
        return false;
    }
    let _ = fs::create_dir_all(&notes);
    tidy(&notes);
    fs::write(note, "").is_ok()
}

/// The folder that the project's checkout lies in, where that is one to keep clean: not the home folder or above it,
/// not the folder for passing files, and not inside another repository, whose own work that is.
fn beside(gitdir: &Path) -> Option<PathBuf> {
    if gitdir.file_name() != Some(OsStr::new(".git")) {
        return None;
    }
    let around = real(&parent(&parent(gitdir)));
    let home = real(&home());
    let passing = [Path::new("/tmp").to_path_buf(), Path::new("/var/tmp").to_path_buf(), real(&std::env::temp_dir())];
    if home.starts_with(&around) || passing.contains(&around) || around.ancestors().take_while(|&each| each != home).any(|each| join(each, ".git").exists()) {
        return None;
    }
    Some(around)
}

/// The ID of the task that this agent works on, or a word that says to fill it in.
fn task(gitdir: &Path, slots: &Path, cwd: &Path) -> String {
    let slot = real(cwd).strip_prefix(real(slots)).ok().and_then(|rest| rest.components().next().map(|first| bytes(first.as_os_str().as_ref()).to_vec()));
    let me = thread();
    let tasks = book(&join(gitdir, "agent/tasks.json"));
    let found = tasks.as_ref().and_then(|book| match book.get("tasks") {
        Some(Value::Arr(tasks)) => tasks.iter().find(|task| {
            task.get("state").and_then(Value::str) == Some(b"running")
                && match &slot {
                    Some(slot) => task.get("slot").is_some_and(|it| json::dump(it, false) == *slot),
                    None => {
                        let who = match task.get("tries") {
                            Some(Value::Arr(tries)) => tries.last().and_then(|last| last.get("who")).and_then(Value::str),
                            _ => None,
                        };
                        !me.is_empty() && who == Some(&me)
                    }
                }
        }),
        _ => None,
    });
    found.and_then(|task| task.get("id")).map_or("TASK-ID".into(), |id| String::from_utf8_lossy(&json::dump(id, false)).into_owned())
}

/// Without `.` and `..`, taken as words.
fn absolute(cwd: &Path, path: &Path) -> PathBuf {
    let mut all = PathBuf::new();
    for part in cwd.join(path).components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => drop(all.pop()),
            part => all.push(part),
        }
    }
    all
}

/// With the links of what is there already followed.
fn resolved(path: &Path) -> PathBuf {
    for above in path.ancestors() {
        if let Ok(real) = fs::canonicalize(above) {
            return path.strip_prefix(above).map_or_else(|_| path.to_path_buf(), |rest| if rest.as_os_str().is_empty() { real.clone() } else { real.join(rest) });
        }
    }
    path.to_path_buf()
}

/// The path that a word of a script names, as far as it can be told: cut before the first part that the shell makes.
fn named(word: &Word, cwd: Option<&Path>) -> Option<PathBuf> {
    let text = match &word.1 {
        Some(said) => said.clone(),
        None => {
            let raw = word.0.trim_matches('"');
            let after = ["~", "$HOME", "${HOME}"].iter().find_map(|start| raw.strip_prefix(start).filter(|rest| rest.is_empty() || rest.starts_with('/')));
            match after {
                Some(rest) => format!("{}{rest}", home().to_str()?),
                None => raw.to_string(),
            }
        }
    };
    let mut known = PathBuf::new();
    let mut cut = false;
    for part in Path::new(&text).components() {
        if word.1.is_none() && part.as_os_str().to_str().is_some_and(|part| part.contains(['$', '`', '*', '?', '[', '{', '"', '\'', '\\', '~'])) {
            cut = true;
            break;
        }
        known.push(part);
    }
    if known.as_os_str().is_empty() && cut {
        return None;
    }
    if known.is_absolute() {
        Some(absolute(Path::new("/"), &known))
    } else {
        cwd.map(|cwd| absolute(cwd, &known))
    }
}

/// The arguments that are no options, where these options take the next word as their value.
fn plain<'a>(words: &'a [Word], valued: &[&str]) -> Vec<&'a Word> {
    let mut found = Vec::new();
    let mut rest = words.iter();
    let mut options = true;
    while let Some(word) = rest.next() {
        if options && word.0 == "--" {
            options = false;
        } else if options && word.0.len() > 1 && word.0.starts_with('-') {
            if valued.contains(&word.0.as_str()) {
                rest.next();
            }
        } else {
            found.push(word);
        }
    }
    found
}

/// The word behind one of these options, also joined to it.
fn value(words: &[Word], options: &[&str]) -> Option<Word> {
    words.iter().enumerate().find_map(|(at, word)| {
        options.iter().find_map(|option| {
            if word.0 == *option {
                return words.get(at + 1).cloned();
            }
            let rest = word.0.strip_prefix(option)?;
            let rest = if option.starts_with("--") { rest.strip_prefix('=')? } else { rest };
            (!rest.is_empty()).then(|| (rest.to_string(), word.1.as_ref().and_then(|said| Some(said.strip_prefix(option)?.trim_start_matches('=').to_string()))))
        })
    })
}

/// What the commands of a script make, as far as the usual ones say it.
fn created(script: &str, cwd: &Path, depth: usize) -> Vec<PathBuf> {
    let Ok((commands, _, outputs)) = commands_and_outputs(script, 0) else { return Vec::new() };
    let mut made = Vec::new();
    let mut here = Some(cwd.to_path_buf());
    // In a subshell a `cd` ends with it, which the list of commands does not tell.
    let brackets = script.contains('(');
    for (number, command) in commands.iter().enumerate() {
        made.extend(outputs.iter().filter(|(at, _)| *at == number).filter_map(|(_, word)| named(word, here.as_deref())));
        let mut words = bare(command);
        // What only runs the command that follows.
        while let Some(first) = words.first() {
            if !matches!(first.0.as_str(), "nice" | "ionice" | "nohup" | "env" | "timeout" | "time" | "command" | "setsid") {
                break;
            }
            let mut skip = 1;
            while words.get(skip).is_some_and(|word| word.0.starts_with(['-']) || word.0.contains('=') || word.0.starts_with(|c: char| c.is_ascii_digit())) {
                skip += if matches!(words[skip].0.as_str(), "-n" | "-c" | "-k" | "-s") { 2 } else { 1 };
            }
            words = words.get(skip..).unwrap_or_default();
        }
        let Some((program, rest)) = words.split_first() else { continue };
        let program = program.0.rsplit('/').next().unwrap_or_default();
        let mut at = here.clone();
        let targets: Vec<Word> = match program {
            "cd" | "pushd" if brackets => {
                here = None;
                continue;
            }
            "cd" | "pushd" => {
                here = match plain(rest, &[]).first() {
                    Some(to) => named(to, here.as_deref()).filter(|_| to.1.is_some() || to.0.starts_with(['~', '$', '"'])),
                    None => Some(home()),
                };
                continue;
            }
            "mkdir" => plain(rest, &["-m", "--mode"]).into_iter().cloned().collect(),
            "touch" => plain(rest, &["-d", "-r", "-t", "--date", "--reference"]).into_iter().cloned().collect(),
            "tee" => plain(rest, &[]).into_iter().cloned().collect(),
            "cp" | "mv" | "ln" | "rsync" | "install" => {
                // For rsync `-t` keeps the times.
                let target: &[&str] = if program == "rsync" { &[] } else { &["-t", "--target-directory"] };
                let all = plain(rest, &[target, &["-m", "-o", "-g", "-S", "--suffix", "--exclude", "--include", "-e"]].concat());
                let into = value(rest, target);
                let last = into.or_else(|| (all.len() > 1).then(|| all.last().map(|&word| word.clone())).flatten());
                // `host:path` is on another computer.
                last.into_iter().filter(|word| !word.0.split('/').next().unwrap_or_default().contains(':')).collect()
            }
            "git" => {
                if let Some(folder) = value(rest, &["-C"]) {
                    at = named(&folder, here.as_deref());
                }
                let all = plain(rest, &["-C", "-c", "--git-dir", "--work-tree", "-b", "-B", "--branch", "--depth", "-o", "--origin", "--reference", "--reason"]);
                match all.iter().map(|word| word.0.as_str()).collect::<Vec<_>>().as_slice() {
                    ["clone", url] => {
                        let name = url.trim_matches(['"', '\'']).trim_end_matches('/').rsplit(['/', ':']).next().unwrap_or_default();
                        let name = name.strip_suffix(".git").unwrap_or(name).to_string();
                        vec![(name.clone(), Some(name))]
                    }
                    ["clone", _, ..] | ["init", _] => all.last().map(|&word| word.clone()).into_iter().collect(),
                    ["worktree", "add", _, ..] => vec![all[2].clone()],
                    ["bundle", "create", _, ..] => vec![all[2].clone()],
                    _ => Vec::new(),
                }
            }
            "tar" => {
                let mode = rest.first().map_or("", |word| word.0.as_str());
                let creates = mode == "--create" || !mode.starts_with("--") && mode.contains(['c', 'r', 'u']);
                let file = value(rest, &["-f", "--file"]).or_else(|| {
                    let bundled = !mode.starts_with("--") && mode.ends_with('f');
                    bundled.then(|| rest.get(1).cloned()).flatten()
                });
                file.filter(|word| creates && !word.0.contains(':')).into_iter().collect()
            }
            "zip" => plain(rest, &[]).first().map(|&word| word.clone()).into_iter().collect(),
            "7z" => plain(rest, &[]).get(1).map(|&word| word.clone()).into_iter().collect(),
            "unzip" => value(rest, &["-d"]).into_iter().collect(),
            "curl" => value(rest, &["-o", "--output"]).into_iter().collect(),
            "wget" => value(rest, &["-O", "--output-document", "-P", "--directory-prefix"]).into_iter().collect(),
            "bash" | "sh" | "zsh" | "fish" => {
                let script = rest.iter().position(|word| word.0 == "-c" || word.0 == "-lc").and_then(|at| rest.get(at + 1)?.1.clone());
                if let (Some(script), Some(here), true) = (&script, &here, depth < 3) {
                    made.extend(created(script, here, depth + 1));
                }
                Vec::new()
            }
            _ => Vec::new(),
        };
        made.extend(targets.iter().filter(|word| word.0 != "-").filter_map(|word| named(word, at.as_deref())));
    }
    made.extend(outputs.iter().filter(|(at, _)| *at >= commands.len()).filter_map(|(_, word)| named(word, here.as_deref())));
    made
}

fn tidy(folder: &Path) {
    for each in fs::read_dir(folder).into_iter().flatten().flatten() {
        let old = each.metadata().and_then(|found| found.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age > DAY));
        if old {
            let _ = fs::remove_file(each.path());
        }
    }
}
