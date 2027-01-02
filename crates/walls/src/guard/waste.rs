//! What costs too much where agents work side by side: an optimized build, and all tests of a long project at once. Only
//! as far as the own arguments of the build tool say so surely. Compiler flags are not looked at: many projects optimize
//! their dependencies in the quick build. Other tools, and builds that a project's own settings make, pass.

use crate::json::{self, Value};
use crate::{guard, room, rules};
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// Seconds. All tests that take this long are not for trying things out.
const LONG: f64 = 120.0;
/// So many tests in one package are not for trying things out either.
const MANY: usize = 100;
/// So many modules are named at most.
const NAMED: usize = 8;
const OPTIMIZED: &str = "quick builds only: the optimized one is made at a release";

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
    let book = fs::read(gitdir.join("agent/tasks.json")).ok().and_then(|text| json::parse(&text));
    let number = |from: &Value, name: &str| match from.get(name) {
        Some(Value::Null) | None => None,
        Some(value) => String::from_utf8_lossy(&json::dump(value, false)).parse::<f64>().ok(),
    };
    let Some(Value::Arr(events)) = book.as_ref().and_then(|book| book.get("events")) else { return 0.0 };
    let checks = events.iter().filter(|each| each.get("kind").and_then(Value::str) == Some(b"check") && !matches!(number(each, "code"), Some(126.0 | 127.0)));
    let mut times: Vec<f64> = checks.filter_map(|each| number(each, "seconds")).collect();
    times.sort_by(f64::total_cmp);
    let last = &times[times.len().saturating_sub(9)..];
    last.get(last.len() / 2).copied().unwrap_or(0.0)
}

/// The build tool behind the project's own scripts that run it, as in `bin/run cargo test`; else the words as they are.
fn behind(words: &[String]) -> &[String] {
    let tool = |word: &String| TOOLS.contains(&word.rsplit('/').next().unwrap_or_default());
    let at = words.iter().position(|word| tool(word) || !word.contains('/') && !word.starts_with('-'));
    at.filter(|&at| tool(&words[at])).map_or(words, |at| &words[at..])
}

/// Whether this compiles or runs compiled tests, so that it waits for its turn (`agent_base::turn`). What only starts a program does not:
/// that can run for hours. Nor does one that also hands in: the check takes a turn of its own, and would wait for this one.
pub fn heavy(command: &str) -> bool {
    !guard::checks(command) && compiles(command, false)
}

/// The same for what a worker may not run in its copy, as the builder does it: here also all that starts a program it first
/// compiles, and the tests and builds of tools that compile nothing.
pub fn for_the_builder(command: &str) -> bool {
    compiles(command, true)
}

fn compiles(command: &str, all_tools: bool) -> bool {
    if !names_a_tool(command) {
        return false;
    }
    let verbs = ["build", "b", "test", "t", "bench", "check", "clippy", "nextest", "rustc", "compile", "--build", "make", "ninja", "build-exe", "build-lib"];
    rules::commands(command, 0).is_ok_and(|(all, _)| {
        all.iter().any(|each| {
            let words: Vec<String> = rules::without_wrappers(rules::bare(each)).iter().map(|word| word.1.clone().unwrap_or_else(|| word.0.clone())).collect();
            let mut words = behind(&words).to_vec();
            if let Some(tool) = words.first_mut() {
                *tool = tool.rsplit('/').next().unwrap_or_default().into();
            }
            let asks = words.iter().any(|word| ["--help", "--version", "--list"].contains(&word.as_str()));
            let light = matches!(words.first().map(String::as_str), None | Some("npm" | "pnpm" | "yarn" | "pytest" | "py.test"));
            let verb = verb_of(&words);
            let verb = verb.rsplit(' ').next().unwrap_or_default();
            if all_tools && !asks && (light && !words.is_empty()) {
                // A script of theirs says by its name what it is: `npm run dev` goes on for hours.
                return verb == "pytest" || words.iter().skip(1).any(|word| ["test", "build"].iter().any(|what| word.split(':').next() == Some(what)));
            }
            !asks && !light && (verbs.contains(&verb) || all_tools && matches!(verb, "run" | "r"))
        })
    })
}

/// The same for a whole command that the builder is asked for, in the folder `at`.
pub fn wasteful(command: &str, at: &Path, top: &Path, gitdir: &Path) -> Option<String> {
    let (all, _) = rules::commands(command, 0).ok()?;
    if let Some(why) = super::shell::shared_pile(command) {
        return Some(why.into());
    }
    all.iter().find_map(|each| {
        let mut words: Vec<String> = rules::without_wrappers(rules::bare(each)).iter().map(|word| word.1.clone().unwrap_or_else(|| word.0.clone())).collect();
        if let Some(tool) = words.first_mut().filter(|tool| TOOLS.contains(&tool.rsplit('/').next().unwrap_or_default())) {
            *tool = tool.rsplit('/').next().unwrap_or_default().into();
        }
        sentence(&words, at, top, gitdir)
    })
}

/// The first program that a plain script starts, and the folder it does that in, where it is surely not there: a build tool
/// that is nowhere on `search`, or a file by its path. What could be otherwise counts as there.
pub fn absent(command: &str, at: &Path, search: &OsStr) -> Option<(String, PathBuf)> {
    let (all, plain) = rules::commands(command, 0).ok()?;
    if !plain || ["||", "PATH=", "alias", "source"].iter().any(|word| command.contains(word)) {
        return None;
    }
    let mut at = at.to_path_buf();
    for each in &all {
        let words = rules::bare(each);
        let program = words.first()?.1.as_deref()?;
        if program == "cd" {
            if command.contains('|') {
                return None; // There it holds for its own part only.
            }
            at.push(words.get(1).filter(|_| words.len() == 2)?.1.as_deref().filter(|to| !to.starts_with(['-', '~']) && !to.contains(".."))?);
            if !at.is_dir() {
                return None;
            }
            continue;
        }
        let gone = if program.contains('/') {
            !program.starts_with(['/', '~']) && fs::symlink_metadata(at.join(program)).is_err()
        } else {
            TOOLS.contains(&program) && !std::env::split_paths(search).any(|folder| at.join(folder).join(program).is_file())
        };
        return gone.then(|| (program.to_string(), at));
    }
    None
}

/// The build tool that a command names.
pub fn tool_in(command: &str) -> Option<&'static str> {
    let part = |c: char| guard::is_word(c) || c == '.' || c == '-';
    command.split(|c| !part(c)).find_map(|word| TOOLS.into_iter().find(|tool| *tool == word))
}

/// One sentence when this process, as `room::plain` gives its words, makes an optimized build or runs all
/// tests of a long project. `top` is the top of the copy that it counts for.
pub fn sentence(words: &[String], at: &Path, top: &Path, gitdir: &Path) -> Option<String> {
    let words = behind(words);
    let shown = || words.join(" ").chars().take(80).collect::<String>();
    if optimized(words) {
        return Some(format!("`{}` makes an optimized build, and there are {OPTIMIZED}. Run it without that.", shown()));
    }
    if at == top && all_tests(words, at) {
        let took = check_seconds(gitdir);
        if took >= LONG {
            return Some(format!("`{}` runs all tests, which takes about {:.0} min here. Test only what you changed: name a package, a file or a test.", shown(), took / 60.0));
        }
    }
    None
}

/// What git prints there, or nothing.
fn git(at: &Path, args: &[&str]) -> Option<String> {
    let run = std::process::Command::new("git").arg("-C").arg(at).args(args).output().ok()?;
    run.status.success().then(|| String::from_utf8_lossy(&run.stdout).into_owned())
}

/// The package that a `cargo test` in this copy runs all tests of, and the words before its name for the test program.
fn whole_package(words: &[String], at: &Path, top: &Path) -> Option<(String, PathBuf)> {
    let verb = verb_of(words);
    if !matches!(verb.as_str(), "cargo test" | "cargo t" | "cargo nextest") {
        return None;
    }
    let name = verb.rsplit(' ').next().unwrap_or_default();
    let mut args = words.iter().skip_while(|word| *word != name).skip(1).peekable();
    if name == "nextest" && args.next().is_none_or(|first| first != "run") {
        return None;
    }
    let mut package = None;
    while let Some(word) = args.next() {
        let (option, given) = word.split_once('=').map_or((word.as_str(), None), |(option, given)| (option, Some(given.to_string())));
        match option {
            "-p" | "--package" => package = given.or_else(|| args.next().cloned()),
            "--test" | "--bin" | "--bins" | "--example" | "--examples" | "--doc" | "--no-run" | "--list" | "--help" | "-h" | "-E" | "--workspace" | "--all" => return None,
            "-j" | "--jobs" | "-F" | "--features" | "--target" | "--target-dir" | "--color" | "--message-format" | "--profile" | "--cargo-profile" | "--manifest-path" | "--test-threads" | "--skip" | "--config-file" | "--retries" | "--status-level" | "--final-status-level" | "--failure-output" | "--success-output" => {
                if given.is_none() {
                    args.next();
                }
            }
            _ if option.starts_with('-') => {}
            _ => return None, // The name of a test.
        }
    }
    let Some(package) = package else {
        let said = fs::read_to_string(at.join("Cargo.toml")).ok()?;
        let name = said.split("[package]").nth(1)?.lines().find_map(|line| line.trim().strip_prefix("name")?.trim_start().strip_prefix('='))?;
        return Some((name.trim().trim_matches('"').into(), at.to_path_buf()));
    };
    let manifests = git(top, &["grep", "-l", "--untracked", "-E", &format!("^name *= *\"{}\"", package.replace(|c: char| !guard::is_word(c) && c != '-', ".")), "--", "*Cargo.toml"])?;
    let folder = top.join(manifests.lines().next()?).parent()?.to_path_buf();
    Some((package, folder))
}

/// The tests of a package that the changes in this copy touch, as the ends of `cargo test -p PACKAGE ...`.
fn touched(folder: &Path, top: &Path, checkout: &Path) -> Option<Vec<String>> {
    let main = git(checkout, &["rev-parse", "HEAD"])?;
    let inside = format!("{}/", folder.strip_prefix(top).ok()?.to_str()?);
    let mut files: Vec<String> = git(top, &["diff", "--name-only", "--merge-base", main.trim()])?.lines().map(String::from).collect();
    files.extend(git(top, &["ls-files", "-o", "--exclude-standard"])?.lines().map(String::from));
    let (mut modules, mut programs) = (Vec::new(), Vec::new());
    let mut all: Vec<String> = Vec::new();
    for file in files.iter().filter(|file| inside == "/" || file.starts_with(&inside)) {
        if file.ends_with(".rs") {
            all.push(file.clone());
        } else if let Some(name) = Path::new(file).file_name().and_then(OsStr::to_str) {
            // Such as a shader: who reads it by its name.
            all.extend(git(folder, &["grep", "-l", "--full-name", "-F", name, "--", "*.rs"]).unwrap_or_default().lines().map(String::from));
        }
    }
    for file in &all {
        let file = file.strip_prefix(&inside).unwrap_or(file).trim_end_matches(".rs");
        if let Some(rest) = file.strip_prefix("src/") {
            let module = rest.trim_end_matches("/mod").trim_end_matches("/tests").replace('/', "::");
            if !matches!(module.as_str(), "lib" | "main" | "mod") && !modules.contains(&module) {
                modules.push(module);
            }
        } else if let Some(program) = file.strip_prefix("tests/").and_then(|rest| rest.split('/').next()).map(|name| format!("--test {name}")) {
            if !programs.contains(&program) {
                programs.push(program);
            }
        }
    }
    modules.truncate(NAMED);
    programs.truncate(NAMED);
    let inner = (!modules.is_empty()).then(|| format!("--lib -- {}", modules.join(" ")));
    let outer = (!programs.is_empty()).then(|| programs.join(" "));
    Some(inner.into_iter().chain(outer).collect())
}

/// Why all tests of a large package are not run in a worker's copy: the hand-in does that once.
fn whole_tests(words: &[String], at: &Path, top: &Path, checkout: &Path) -> Option<String> {
    let (package, folder) = whole_package(behind(words), at, top)?;
    let count: usize = git(&folder, &["grep", "-c", "--untracked", "-E", r"#\[(tokio::)?test", "--", "*.rs"])?.lines().filter_map(|line| line.rsplit(':').next()?.parse::<usize>().ok()).sum();
    if count < MANY {
        return None;
    }
    let ends = touched(&folder, top, checkout)?;
    let yours = if ends.is_empty() {
        "Name the tests that show your change works.".into()
    } else {
        format!("What you changed, with the same words in front: {}", ends.iter().map(|end| format!("cargo test -p {package} {end}")).collect::<Vec<_>>().join("   and   "))
    };
    Some(format!("Not run: these are all {count} tests of `{package}`, and `agent task done` runs them once, for all of your work. {yours}"))
}

/// The words of a process and the folder it is in.
fn running(pid: i32) -> Option<(PathBuf, Vec<String>)> {
    let at = fs::read_link(format!("/proc/{pid}/cwd")).ok()?;
    let line = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let line = line.strip_suffix(&[0])?;
    Some((at, line.split(|&c| c == 0).map(|word| String::from_utf8_lossy(word).into_owned()).collect()))
}

/// Whether these commands, run in a worker's copy, are all that the project's check is made of.
fn whole_check(ran: &[Vec<String>], top: &Path, checkout: &Path) -> Option<String> {
    let said = room::toml_string(&fs::read_to_string(checkout.join(".agent.toml")).ok()?, "check")?;
    let (whole, files) = said.split_once("{files}").map_or((said.as_str(), false), |(whole, _)| (whole, true));
    let wanted = room::parts(whole);
    let same = |part: &Vec<String>| {
        let part = room::plain(part, top, &[top]);
        ran.iter().any(|ran| *ran == part || files && ran.starts_with(&part))
    };
    (!wanted.is_empty() && wanted.iter().all(same))
        .then(|| format!("Not run: `{}` is the project's whole check. `agent task done` runs it once, for all of your work, so try only what you changed: one test, one package, one page.", whole.trim()))
}

/// Why a command in a worker's copy, or of a helper in the checkout, is refused: it costs too much, or `done` does it anyway.
pub fn managed(command: &str, cwd: &Path, projects: &[(PathBuf, PathBuf)], helper: bool) -> Option<String> {
    let mut at = guard::real(cwd);
    for (gitdir, slots) in projects {
        let checkout = gitdir.parent()?;
        let mut ran = Vec::new();
        let mut copy = None;
        for each in rules::commands(command, 0).ok()?.0 {
            let words: Vec<String> = rules::bare(&each).iter().map(|word| word.1.clone().unwrap_or_else(|| word.0.clone())).collect();
            if words.len() > 1 && words[0] == "cd" {
                at = guard::real(&at.join(&words[1]));
                continue;
            }
            let slot = at.strip_prefix(slots).ok().and_then(|rest| rest.components().next()).map(|first| slots.join(first));
            let Some(top) = slot.clone().or_else(|| (helper && at.starts_with(checkout)).then(|| checkout.to_path_buf())) else { continue };
            let words = room::plain(&words, &at, &[&top, checkout]);
            if let Some(why) = sentence(&words, &at, &top, gitdir) {
                return Some(format!("Not run: {why}"));
            }
            if slot.is_some() {
                if let Some(why) = whole_tests(&words, &at, &top, checkout) {
                    return Some(why);
                }
                copy = slot;
                ran.push(words);
            }
        }
        if let Some(why) = copy.and_then(|top| whole_check(&ran, &top, checkout)) {
            return Some(why);
        }
    }
    None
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
    tool_in(command).is_some()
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
