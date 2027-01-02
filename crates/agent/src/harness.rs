//! `agent harness`: the guard, the check before a task ends, the look at the installation, and the hooks.

use crate::{guard, hooks};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const USAGE: &str = "usage: agent harness <command> [args]

commands:
  agent harness guard
  agent harness check [DIR]
  agent harness doctor
  agent harness hooks                                       set up the apps: hooks, settings, skills, rules
";

/// `args` as `agent` got them, from "harness" on.
pub fn run(args: &[Vec<u8>]) -> i32 {
    let Some(command) = args.get(1) else {
        print!("{USAGE}");
        return 0;
    };
    let rest = &args[2..];
    let help = rest.first().is_some_and(|word| word == b"-h" || word == b"--help");
    match command.as_slice() {
        b"-h" | b"--help" | b"help" => {
            print!("{USAGE}");
            0
        }
        b"guard" if rest.is_empty() => guard::run(),
        b"guard" if help => {
            println!("usage: agent harness guard  (reads PreToolUse JSON from stdin)");
            0
        }
        b"guard" => guard::all(),
        b"check" if help => {
            println!("usage: agent harness check [DIR]");
            0
        }
        b"check" => check(rest.first().map_or(b".", Vec::as_slice)),
        b"doctor" if help => {
            println!("usage: agent harness doctor");
            0
        }
        b"doctor" => doctor(),
        b"hooks" => {
            let here = rest.iter().any(|word| word == b"here");
            let found = on_path("agent").and_then(|found| std::fs::canonicalize(found).ok()) == std::fs::canonicalize(program()).ok();
            hooks::install(&if here { program().display().to_string() } else { "agent".into() }, found)
        }
        other => {
            eprintln!("agent harness: unknown command: {}", String::from_utf8_lossy(other));
            eprint!("{USAGE}");
            2
        }
    }
}

/// The file of this program, also when a newer one has taken its place.
fn program() -> PathBuf {
    let found = std::env::current_exe().unwrap_or_default();
    let bytes = found.as_os_str().as_bytes();
    PathBuf::from(OsStr::from_bytes(bytes.strip_suffix(b" (deleted)").unwrap_or(bytes)))
}

fn may_run(file: &Path) -> bool {
    unsafe { libc::access(crate::sys::path(file).as_ptr(), libc::X_OK) == 0 }
}

fn on_path(name: &str) -> Option<PathBuf> {
    let folders = std::env::var_os("PATH").unwrap_or_else(|| "/bin:/usr/bin".into());
    // A relative or empty entry holds in one folder only.
    std::env::split_paths(&folders).filter(|folder| folder.is_absolute()).map(|folder| folder.join(name)).find(|file| may_run(file) && !file.is_dir())
}

fn doctor() -> i32 {
    let root = program().parent().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_default();
    // Beside the program in the repository, else where `hooks` put them.
    let rules = [&root, &hooks::folder()].iter().any(|folder| folder.join("AGENTS.md").is_file());
    let runs = may_run(&program());
    println!("harness root: {}", root.display());
    println!("AGENTS.md:    {}", if rules { "ok" } else { "MISSING" });
    println!("bin/agent:    {}", if runs { "ok" } else { "NOT EXECUTABLE" });
    println!("PATH agent:   {}", on_path("agent").map_or_else(|| "(not on PATH)".into(), |file| file.display().to_string()));
    println!("ripgrep:      {}", on_path("rg").map_or_else(|| "(missing; using grep/find fallback)".into(), |file| file.display().to_string()));
    // Inside a room they are there, and no second one can be tried.
    let walls = std::env::var_os("AGENT_ROOM").is_some() || crate::room::walls();
    println!("walls:        {}", if walls { "ok" } else { "none: this computer cannot make them, so commands run without them" });
    if !walls && crate::room::walls_missed() {
        println!("WARNING:      {}", crate::room::UNWALLED);
    }
    i32::from(!(rules && runs))
}

/// The lines of a text as `str.splitlines` of Python cuts them, after its reading of `\r\n` and `\r` as line ends.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split_inclusive(['\n', '\r', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}'])
        .map(|line| line.strip_suffix(['\n', '\r', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}']).unwrap_or(line))
}

/// What a look at the new lines of a working tree finds. It asks git, as the diff that decides what lands is git's.
struct Check<'a> {
    target: &'a OsStr,
    a_test: regex::Regex,
    /// How many tests there are more than before.
    tests: i64,
    env_key: regex::Regex,
    invented: regex::Regex,
    /// Whether HEAD holds a name, once asked.
    held: HashMap<String, bool>,
    issues: Vec<String>,
}

impl Check<'_> {
    fn known(&mut self, name: &str) -> bool {
        let target = self.target;
        *self.held.entry(name.to_string()).or_insert_with(|| {
            Command::new("git").arg("-C").arg(target).args(["grep", "-q", name, "HEAD"]).output().is_ok_and(|done| done.status.success())
        })
    }

    fn line(&mut self, file: &str, added: &str) {
        if file.contains("test") && added.contains("time.sleep") {
            self.issues.push(format!("wall-clock time.sleep added in {file} (inject deterministic clock)"));
        }
        let keys: Vec<String> = self.env_key.captures_iter(added).filter_map(|found| found.iter().skip(1).flatten().next().map(|key| key.as_str().to_string())).collect();
        for key in keys {
            if !self.known(&key) {
                self.issues.push(format!("newly invented env var '{key}' in {file} (not in HEAD) — if missing from repo spec, remove it and output BLOCKED: <missing>"));
            }
        }
        if let Some(name) = self.invented.captures(added).and_then(|found| found.get(1)).map(|name| name.as_str().to_string()) {
            if !self.known(&name) {
                self.issues.push(format!("newly invented config constant '{name}' in {file} (not in HEAD) — if missing from repo spec, remove it and output BLOCKED: <missing>"));
            }
        }
    }
}

/// New tests in one change. More cases go into a test that has their setup: many small ones each pay for it again.
const NEW_TESTS: i64 = 2;
/// A line that begins a test, in Rust, Python and JavaScript.
const A_TEST: &str = r"^\s*(?:#\[(?:\w+::)*(?:test|rstest)\b|(?:async\s+)?def test[A-Z_]|(?:it|test)(?:\(\s*['\x22`]|\.(?:only|each|skip|concurrent)\b))";

/// Deterministic pre-finish check on a git working tree.
fn check(target: &[u8]) -> i32 {
    let target = OsStr::from_bytes(target);
    let git = |args: &[&str]| Command::new("git").arg("-C").arg(target).args(args).output();
    let status = match git(&["status", "--short"]) {
        Ok(status) => status,
        Err(why) => {
            eprintln!("agent: git: {why}");
            return 1;
        }
    };
    if !status.status.success() {
        eprintln!("harness check: not a git repo (skipping)");
        return 0;
    }
    let key = r#"['"]([A-Z][A-Z0-9_]{2,})['"]|([A-Z][A-Z0-9_]{2,})"#;
    let env_key = format!(r"os\.(?:getenv|environ\.get)\(\s*(?:{key})|os\.environ\[\s*(?:{key})\s*\]");
    let invented = r"^\s*([A-Z][A-Z0-9_]*(?:SECRET|HMAC|SIGNING|API_KEY|AUTH_TOKEN)[A-Z0-9_]*)\s*=";
    let (Ok(env_key), Ok(invented), Ok(a_test)) = (regex::Regex::new(&env_key), regex::Regex::new(invented), regex::Regex::new(A_TEST)) else { return 1 };
    let mut found = Check { target, a_test, tests: 0, env_key, invented, held: HashMap::new(), issues: Vec::new() };
    let mut untracked = Vec::new();
    let status = String::from_utf8_lossy(&status.stdout);
    for line in lines(&status) {
        let Some(file) = line.strip_prefix("?? ") else { continue };
        let file = file.trim();
        if ["bench", "scratch", "tmp"].iter().any(|word| file.to_lowercase().contains(word)) {
            found.issues.push(format!("remove temporary untracked file: {file}"));
        } else if file.ends_with(".py") && !file.contains("__pycache__") {
            untracked.push(file);
        }
    }

    // Against the last commit, as what is staged counts too. Before the first commit there is none.
    let diff = git(&["diff", "HEAD", "-U0"]).ok().filter(|diff| diff.status.success()).map_or_else(|| git(&["diff", "-U0"]), Ok);
    let diff = diff.map(|diff| diff.stdout).unwrap_or_default();
    let diff = String::from_utf8_lossy(&diff);
    let mut current = "";
    let mut added: Vec<(&str, Vec<&str>)> = Vec::new();
    let mut places = HashMap::new();
    for line in lines(&diff) {
        if let Some(file) = line.strip_prefix("+++ b/") {
            current = file;
        } else if let Some(text) = line.strip_prefix('+').filter(|_| !line.starts_with("+++")) {
            let at = *places.entry(current).or_insert_with(|| {
                added.push((current, Vec::new()));
                added.len() - 1
            });
            added[at].1.push(text);
            found.tests += i64::from(found.a_test.is_match(text));
        } else if let Some(text) = line.strip_prefix('-').filter(|_| !line.starts_with("---")) {
            found.tests -= i64::from(found.a_test.is_match(text));
        }
    }
    for (file, lines) in added {
        for line in lines {
            found.line(file, line);
        }
    }

    for file in untracked {
        let full = Path::new(target).join(file);
        let mut text = Vec::new();
        if full.is_file() && std::fs::File::open(&full).and_then(|mut open| open.read_to_end(&mut text)).is_ok() {
            for line in String::from_utf8_lossy(&text).split_inclusive(['\n', '\r']) {
                found.line(file, line);
            }
        }
    }

    // In new files, also those in new folders.
    let new = git(&["ls-files", "-o", "--exclude-standard", "-z", "--", "*.py", "*.rs", "*.js", "*.mjs", "*.jsx", "*.ts", "*.tsx"]).map(|new| new.stdout).unwrap_or_default();
    for file in new.split(|&c| c == 0).filter(|file| !file.is_empty()) {
        let text = std::fs::read(Path::new(target).join(OsStr::from_bytes(file))).unwrap_or_default();
        found.tests += String::from_utf8_lossy(&text).lines().filter(|line| found.a_test.is_match(line)).count() as i64;
    }
    if found.tests > NEW_TESTS {
        found.issues.push(format!("{} new tests, more than {NEW_TESTS}: add the cases to a test that has the setup already, or make them one flow", found.tests));
    }

    if found.issues.is_empty() {
        println!("harness check: ok");
        return 0;
    }
    for issue in found.issues {
        eprintln!("harness check FAIL: {issue}");
    }
    1
}
