//! `agent`: one program that is the client, the daemon and, where no daemon can be, both.

mod client;
mod daemon;
mod io;
mod lookup;
mod room;
mod sys;

use std::os::unix::ffi::OsStringExt;
use std::os::unix::process::CommandExt;

pub const USAGE: &str = "usage: agent CMD ...
  files [PATH...] [-u] [-g GLOB]
  read FILE [A-B] | read FILE:A-B OTHER:C-D
  find REGEX [PATH...] [-i -F -w -l -u -C N -g GLOB]
  outline FILE...
  task                 work without supervision: what to do now
  usage                what each provider has left, and which one to use now
  harness guard
  harness check [DIR]
  harness doctor";

fn main() {
    sys::standard_files();
    sys::default_sigpipe();
    let args: Vec<Vec<u8>> = std::env::args_os().skip(1).map(|a| a.into_vec()).collect();
    if args.first().map(Vec::as_slice) == Some(b"__daemon") {
        daemon::main(&args[1..]);
    }
    std::process::exit(command(&args));
}

fn usage(to_error: bool) {
    if to_error {
        eprintln!("{USAGE}");
    } else {
        println!("{USAGE}");
    }
}

/// Where a command goes: one line each. The daemon calls this too, in a process of its own for the caller.
pub fn command(args: &[Vec<u8>]) -> i32 {
    let cmd = args.first().map(Vec::as_slice).unwrap_or_default();
    if args.len() == 2 && (args[1] == b"-h" || args[1] == b"--help") {
        let help = match cmd {
            b"files" => Some("agent files [PATH...] [-u] [-g GLOB]\n  Example: agent files src/ -g '*.py'"),
            b"find" => Some("agent find REGEX [PATH...] [-i -F -w -l -u -C N -g GLOB]\n  Example: agent find -e TODO -e FIXME src/"),
            b"outline" => Some("agent outline FILE...\n  Example: agent outline README.md lib/harness.py"),
            _ => None,
        };
        if let Some(help) = help {
            println!("{help}");
            return 0;
        }
    }
    match cmd {
        b"find" => lookup(args),
        b"files" => lookup(args),
        b"read" => old(args),
        b"outline" => old(args),
        b"task" => room::door(args).unwrap_or_else(|| old(args)),
        b"room" => room::main(&args[1..]),
        b"usage" => old(args),
        b"harness" => old(args),
        b"-h" | b"--help" | b"help" => {
            usage(false);
            0
        }
        b"" => {
            usage(true);
            2
        }
        _ => {
            eprintln!("agent: unknown command: {}", String::from_utf8_lossy(cmd));
            usage(true);
            2
        }
    }
}

/// A lookup: the daemon makes it, or where it cannot for this caller, this process.
fn lookup(args: &[Vec<u8>]) -> i32 {
    // These name something else in every process.
    let own = args[1..].iter().any(|a| [&b"/proc/"[..], b"/dev/", b"/sys/"].iter().any(|top| a.starts_with(top)));
    let served = if own { None } else { client::through_daemon(args) };
    served.unwrap_or_else(|| lookup::local(args))
}

/// The parts that are not rewritten yet run as before. This goes with the last of them.
fn old(args: &[Vec<u8>]) -> i32 {
    use std::ffi::OsString;
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};
    let root = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.parent()?.to_path_buf())).unwrap_or_default();
    let rest: Vec<OsString> = args[1..].iter().map(|a| OsString::from_vec(a.clone())).collect();
    let mut python = Command::new("python3");
    match args[0].as_slice() {
        b"task" => {
            let env = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
            let cache = env("XDG_CACHE_HOME").or_else(|| env("HOME").map(|home| home + "/.cache"));
            match cache {
                Some(cache) => python.args(["-IS", "-X", &format!("pycache_prefix={cache}/agent-harness-python")]),
                None => python.arg("-ISB"),
            };
            python.arg(root.join("lib/task")).args(rest);
        }
        b"usage" => {
            python.arg("-ISB").arg(root.join("lib/task/usage.py"));
        }
        b"harness" => {
            python.arg("-ISB").arg(root.join("lib/harness.py")).args(&rest);
            if args.len() == 2 && args[1] == b"guard" {
                // This runs before every shell command, so Python starts only for a word the guard knows.
                let mut input = Vec::new();
                let _ = std::io::stdin().read_to_end(&mut input);
                while input.last() == Some(&b'\n') {
                    input.pop();
                }
                if !known_word(&input) && !roomed(&input) {
                    return 0;
                }
                input.push(b'\n');
                let Ok(mut child) = python.stdin(Stdio::piped()).spawn() else { return 1 };
                if let Some(mut pipe) = child.stdin.take() {
                    let _ = pipe.write_all(&input);
                }
                return child.wait().ok().and_then(|status| status.code()).unwrap_or(1);
            }
        }
        _ => {
            let why = Command::new("sh").arg(root.join("lib/agent.sh")).arg(OsString::from_vec(args[0].clone())).args(rest).exec();
            eprintln!("agent: sh: {why}");
            return 127;
        }
    }
    let why = python.exec();
    eprintln!("agent: python3: {why}");
    127
}

/// Whether the guard has to see this for the closed room: a command of a project under `agent task`, or any tool call
/// while a project is paused. As lib/agent.sh has it, until the guard is rewritten.
fn roomed(input: &[u8]) -> bool {
    let set = |name| std::env::var_os(name).filter(|value| !value.is_empty()).map(std::path::PathBuf::from);
    let cache = set("XDG_CACHE_HOME").or_else(|| set("HOME").map(|home| home.join(".cache")));
    let paused = cache.and_then(|cache| std::fs::read_dir(cache.join("agent-harness")).ok());
    if paused.into_iter().flatten().flatten().any(|project| project.path().join("paused").exists()) {
        return true;
    }
    let said = String::from_utf8_lossy(input);
    if !said.contains("\"Bash\"") && !said.contains("\"run_command\"") {
        return false;
    }
    let cwd = said.split_once("\"cwd\":").and_then(|(_, rest)| rest.split('"').nth(1)).map(std::path::PathBuf::from);
    let folders = [set("CLAUDE_PROJECT_DIR"), cwd, std::env::current_dir().ok()];
    folders.into_iter().flatten().any(|folder| folder.ancestors().find(|at| at.join(".git").exists()).is_some_and(|at| at.join(".git/agent/tasks.json").is_file()))
}

fn known_word(input: &[u8]) -> bool {
    const WORDS: [&str; 18] = ["grep", "egrep", "fgrep", "rg", "ag", "ack", "cat", "head", "tail", "nl", "bat", "batcat", "sed", "gsed", "python", "python3", "git", "rm"];
    let part = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let holds = |needle: &[u8]| input.windows(needle.len()).any(|w| w == needle);
    WORDS.iter().any(|word| {
        let word = word.as_bytes();
        input.windows(word.len()).enumerate().any(|(at, w)| {
            w == word
                && at > 0
                && input.get(at + word.len()).is_some_and(|&c| !part(c))
                && (!part(input[at - 1]) || ((word == b"rm" || word == b"git") && at >= 2 && &input[at - 2..at] == b"\\n"))
        })
    }) || holds(b"/agent-harness/")
        || holds(b"\"Edit\"")
        || holds(b"\"Write\"")
        || holds(b"\"NotebookEdit\"")
        || holds(b"\"apply_patch\"")
        || holds(b"\"write_file\"")
        || holds(b"\"edit_file\"")
}
