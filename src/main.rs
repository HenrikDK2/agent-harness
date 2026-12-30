//! `agent`: one program that is the client, the daemon and, where no daemon can be, both.

mod apps;
mod client;
mod daemon;
mod guard;
mod harness;
mod hooks;
mod io;
mod json;
mod lookup;
mod room;
mod rules;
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
        b"read" => lookup(args),
        b"outline" => lookup(args),
        b"task" => room::door(args).unwrap_or_else(|| old(args)),
        b"room" => room::main(&args[1..]),
        b"usage" => old(args),
        b"harness" => harness::run(args),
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

/// The parts that are not rewritten yet run as before, through the old entry script: the door of the closed room and
/// the checks in front of the guard are there, and must not be passed by. This goes with the last of them.
fn old(args: &[Vec<u8>]) -> i32 {
    use std::ffi::OsString;
    use std::process::Command;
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
