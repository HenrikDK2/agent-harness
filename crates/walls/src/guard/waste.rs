//! What costs too much where agents work side by side: an optimized build, and all tests of a long project at once. Only
//! as far as the own arguments of the build tool say so surely. Compiler flags are not looked at: many projects optimize
//! their dependencies in the quick build. Other tools, and builds that a project's own settings make, pass.

use crate::task::checks::long;
use crate::{guard, room, rules};
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

pub const OPTIMIZED: &str = "quick builds only: the optimized one is made at a release";

const TOOLS: [&str; 14] = ["cargo", "cmake", "meson", "ninja", "make", "zig", "swift", "dotnet", "go", "pytest", "py.test", "npm", "pnpm", "yarn"];

/// Which build or test a command is, as `cargo test` or `pytest`, or nothing.
fn verb_of(words: &[String]) -> String {
    let Some((tool, args)) = words.split_first() else { return String::new() };
    let verbs: &[&str] = match tool.as_str() {
        "pytest" | "py.test" => return "pytest".into(),
        "make" | "ninja" => return tool.clone(),
        "cmake" => return if words.iter().any(|word| word == "--build") { "cmake --build".into() } else { "cmake".into() },
        "cargo" => &["build", "b", "test", "t", "run", "r", "bench", "check", "clippy", "nextest", "rustc"],
        "go" => &["build", "test", "run"],
        "meson" => &["setup", "compile", "test"],
        "zig" => &["build", "build-exe", "build-lib", "test"],
        "swift" | "dotnet" | "npm" | "pnpm" | "yarn" => &["build", "test", "run"],
        _ => return String::new(),
    };
    let found = args.iter().find(|each| !each.starts_with(['-', '+']) && verbs.contains(&each.as_str()));
    found.map_or_else(String::new, |found| format!("{tool} {found}"))
}

/// Whether this command, as words with the tool first, makes an optimized build.
fn optimized(words: &[String]) -> bool {
    let Some((tool, all)) = words.split_first() else { return false };
    let args = &all[..all.iter().position(|each| each == "--").unwrap_or(all.len())];
    let pair = |name: &str, value: &str| args.windows(2).any(|two| two[0] == name && two[1] == value);
    let said = |name: &str, value: &str| pair(name, value) || args.iter().any(|each| each.split_once('=') == Some((name, value)));
    let has = |word: &str| args.iter().any(|each| each == word);
    let whole = verb_of(words);
    let verb = whole.rsplit(' ').next().unwrap_or_default();
    let kinds = ["Release", "RelWithDebInfo", "MinSizeRel"];
    match tool.as_str() {
        "cargo" => {
            !matches!(verb, "check" | "clippy" | "")
                && (verb == "bench" || has("--release") || has("-r") || said(if verb == "nextest" { "--cargo-profile" } else { "--profile" }, "release"))
        }
        "cmake" => {
            let sets = |each: &String| {
                kinds.iter().any(|kind| {
                    let typed = each.strip_suffix(kind).and_then(|rest| rest.strip_suffix('=')).and_then(|rest| rest.rsplit_once("CMAKE_BUILD_TYPE"));
                    typed.is_some_and(|(_, of)| of.is_empty() || of.strip_prefix(':').is_some_and(|word| !word.is_empty() && word.chars().all(guard::is_word)))
                })
            };
            args.iter().any(sets) || kinds.iter().any(|kind| pair("--config", kind))
        }
        "meson" => has("-Dbuildtype=release") || said("--buildtype", "release"),
        "zig" => {
            args.iter().any(|each| each.starts_with("-Doptimize=Release") || each.starts_with("--release"))
                || ["ReleaseFast", "ReleaseSafe", "ReleaseSmall"].iter().any(|kind| pair("-O", kind))
        }
        "swift" | "dotnet" => !verb.is_empty() && ["-c", "--configuration"].iter().any(|name| said(name, "release") || said(name, "Release")),
        _ => false,
    }
}

/// Whether this command, run at the top of a project, runs all its tests: it chooses no package, file or name.
fn all_tests(words: &[String], at: &Path) -> bool {
    let verb = verb_of(words);
    let pytest = verb == "pytest";
    let (args, chosen, with_value): (&[String], &[&str], &[&str]) = match verb.as_str() {
        "cargo test" | "cargo t" | "cargo nextest" => {
            let name = verb.rsplit(' ').next().unwrap_or_default();
            let mut args = words.iter().position(|each| each == name).map_or(&words[..0], |found| &words[found + 1..]);
            if name == "nextest" {
                if args.first().is_none_or(|first| first != "run") {
                    return false;
                }
                args = &args[1..];
            }
            (
                args,
                &["-p", "--package", "--lib", "--bin", "--bins", "--test", "--example", "--doc", "--no-run", "--list", "--help", "-h", "-E"],
                &["-j", "--jobs", "-F", "--features", "--target", "--target-dir", "--color", "--message-format", "--profile", "--test-threads"],
            )
        }
        "pytest" => (
            words.get(1..).unwrap_or_default(),
            &["-k", "-m", "--lf", "--last-failed", "--co", "--collect-only", "--help", "-h", "--version", "--pyargs"],
            &["-n", "-p", "-c", "-o", "-W", "--tb", "--maxfail", "--timeout", "--durations"],
        ),
        _ => {
            return verb == "go test" && words.iter().any(|each| each == "./...") && !words.iter().any(|each| ["-run", "-list", "-bench"].iter().any(|flag| each.starts_with(flag)));
        }
    };
    let mut value = "";
    for each in args {
        let (name, given) = each.split_once('=').unwrap_or((each, ""));
        if value == "--manifest-path" || name == "--manifest-path" && !given.is_empty() {
            // Only a member's manifest chooses a package.
            let file = if given.is_empty() { each.as_str() } else { given };
            if !fs::read_to_string(at.join(file)).is_ok_and(|said| said.contains("[workspace]")) {
                return false;
            }
            value = "";
        } else if !value.is_empty() {
            value = "";
        } else if chosen.contains(&name) || each.starts_with("-p") && !pytest || !each.starts_with('-') {
            return false;
        } else if with_value.contains(&each.as_str()) || each == "--manifest-path" {
            value = each;
        }
    }
    true
}

/// How long the project's check usually takes, as the harness has seen it. Nothing when it never ran.
fn check_seconds(gitdir: &Path) -> f64 {
    let book: serde_json::Value = fs::read(gitdir.join("agent/tasks.json")).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
    let mut times: Vec<f64> = book["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|each| each["kind"] == "check" && !matches!(each["code"].as_i64(), Some(126 | 127)))
        .filter_map(|each| each["seconds"].as_f64())
        .collect();
    times.sort_by(f64::total_cmp);
    let last = &times[times.len().saturating_sub(9)..];
    last.get(last.len() / 2).copied().unwrap_or(0.0)
}

/// One sentence when this process, as `room::plain` gives its words, makes an optimized build or, with `tests`, runs all
/// tests of a long project. `top` is the top of the copy that it counts for.
pub fn sentence(words: &[String], at: &Path, top: &Path, gitdir: &Path, tests: bool) -> Option<String> {
    let shown = || words.join(" ").chars().take(80).collect::<String>();
    if optimized(words) {
        return Some(format!("`{}` makes an optimized build, and there are {OPTIMIZED}. Run it without that.", shown()));
    }
    if tests && at == top && all_tests(words, at) {
        let took = check_seconds(gitdir);
        if took >= long() {
            return Some(format!("`{}` runs all tests, which takes about {:.0} min here. Test only what you changed: name a package, a file or a test.", shown(), took / 60.0));
        }
    }
    None
}

/// The words of a process and the folder it is in.
fn running(pid: i32) -> Option<(PathBuf, Vec<String>)> {
    let at = fs::read_link(format!("/proc/{pid}/cwd")).ok()?;
    let line = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let line = line.strip_suffix(&[0])?;
    Some((at, line.split(|&c| c == 0).map(|word| String::from_utf8_lossy(word).into_owned()).collect()))
}

/// What runs below this process, and itself, in the copy at `top`.
pub fn below(pid: i32, top: &Path, gitdir: &Path, tests: bool) -> Option<String> {
    let mut pids = room::all_below(pid);
    pids.insert(0, pid);
    pids.into_iter().filter_map(running).filter(|(at, _)| at.starts_with(top)).find_map(|(at, words)| sentence(&room::plain(&words, &at, &[top]), &at, top, gitdir, tests))
}

// ---------------------------------------------------------------- a project that is not under agent task

/// Of the repository around a folder: its top, its shared .git, and whether it is a linked copy and not the main checkout.
fn copy_of(folder: &Path) -> (PathBuf, PathBuf, bool) {
    let mut at = guard::real(folder);
    while at != Path::new("/") && !at.join(".git").exists() {
        at.pop();
    }
    let dot = at.join(".git");
    let linked = fs::read_to_string(&dot).ok().and_then(|link| {
        let own = at.join(link.split_once("gitdir: ").map_or("", |found| found.1).trim());
        let common = fs::read_to_string(own.join("commondir")).ok();
        // Without one it is a submodule.
        Some(common.map_or((own.clone(), false), |common| (guard::real(&own.join(common.trim())), true)))
    });
    match linked {
        Some((common, linked)) => (at, common, linked),
        None => (at, dot, false),
    }
}

/// Another copy of this repository in which a build or test runs now. Servers, as `cargo run` starts them, do not count.
fn busy(common: &Path, top: &Path) -> Option<PathBuf> {
    let builds = ["build", "b", "test", "t", "bench", "check", "clippy", "compile", "nextest", "pytest", "make", "ninja", "--build"];
    let pids = fs::read_dir("/proc").ok()?.flatten().filter_map(|each| each.file_name().to_str()?.parse().ok());
    pids.filter_map(running).find_map(|(at, words)| {
        let verb = verb_of(&room::plain(&words, &at, &[]));
        if !builds.contains(&verb.rsplit(' ').next().unwrap_or_default()) {
            return None;
        }
        let other = copy_of(&at);
        (other.1 == common && other.0 != top).then_some(other.0)
    })
}

/// Whether a build tool is named at all.
fn names_a_tool(command: &str) -> bool {
    let part = |c: char| guard::is_word(c) || c == '.' || c == '-';
    command.split(|c| !part(c)).any(|word| TOOLS.contains(&word))
}

/// For a project that is not under `agent task`: why a build or test in a linked copy is refused, or nothing. The main
/// checkout is never refused, and a fault here refuses nothing.
pub fn unmanaged(command: &str, cwd: &Path) -> Option<String> {
    if !names_a_tool(command) {
        return None;
    }
    let mut at = cwd.to_path_buf();
    for each in rules::commands(command, 0).ok()?.0 {
        let words: Vec<String> = rules::bare(&each).iter().map(|word| word.1.clone().unwrap_or_else(|| word.0.clone())).collect();
        if words.len() > 1 && words[0] == "cd" {
            at = match words[1].strip_prefix('~').filter(|rest| rest.is_empty() || rest.starts_with('/')) {
                Some(rest) => guard::home().join(rest.trim_start_matches('/')),
                None => at.join(OsStr::from_bytes(words[1].as_bytes())),
            };
            continue;
        }
        let (top, common, linked) = copy_of(&at);
        if !linked || words.is_empty() {
            continue;
        }
        let words = room::plain(&words, &at, &[&top]);
        if optimized(&words) {
            return Some(format!("Not run: {OPTIMIZED}. Run it without that."));
        }
        if !verb_of(&words).is_empty() {
            if let Some(other) = busy(&common, &top) {
                return Some(format!(
                    "Not run: a build or test already runs in another copy of this repository ({}), so several agents work on this project at once: put it under `agent task` first (`agent task init`), or let one agent build for all.",
                    other.display()
                ));
            }
        }
    }
    None
}
