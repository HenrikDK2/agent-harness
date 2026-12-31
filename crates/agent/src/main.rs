//! `agent`: one program that is the client, the daemon and, where no daemon can be, both.

#[path = "daemon/apps.rs"]
mod apps;
#[path = "daemon/daemon.rs"]
mod daemon;
mod harness;

pub use agent_base::{io, sys};
pub use agent_client::client;
pub use agent_lookup::{self as lookup, USAGE};
pub use agent_tasks as task;
pub use agent_walls::{guard, hooks, room};

use std::os::unix::ffi::OsStringExt;

fn main() {
    agent_walls::set_above(agent_walls::Above {
        yourself: daemon::yourself,
        answer: daemon::answer,
        read_request: daemon::read_request,
        task: task::run,
        long: task::checks::long,
        crashed: |run, lines| task::problems::crashed(&task::Caller::own()?, run, lines),
        forget: |key| task::problems::forget(&task::Caller::own()?, key),
        again: task::again::again,
        screen: task::people::written,
    });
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
            b"outline" => Some("agent outline FILE...\n  Example: agent outline README.md src/main.rs"),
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
        b"task" => room::door(args).unwrap_or_else(|| task_here(args)),
        // Switching a provider writes where a room cannot: through its door.
        b"usage" if args.len() > 1 => room::door(args).unwrap_or_else(|| task_here(args)),
        b"usage" => task_here(args),
        b"room" => room::main(&args[1..]),
        b"__alone" => task::outlive::alone(&args[1..]),
        b"__away" => task::away_hook(&args[1..]),
        b"__titles" => {
            task::titles::run(&[args[1..].to_vec()]);
            0
        }
        // Without a daemon nobody looks, so there is nothing to tell.
        b"__leads" => 0,
        b"__disk" => task::Caller::own().map_or(0, |caller| task::copies::disk::run(&caller)),
        b"__watch" => task::Caller::own().map_or(0, |caller| if task::stuck::look(&caller) { 3 } else { 0 }),
        b"harness" => harness::run(args),
        // Pictures are the caller's own, and take memory a daemon should not keep.
        b"compare" => agent_compare::run(&args[1..]),
        b"layout" => agent_layout::command(&args[1..].iter().map(|arg| String::from_utf8_lossy(arg).into_owned()).collect::<Vec<_>>()),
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

/// `agent task` and `agent usage`: the daemon makes them, or where it cannot for this caller, this process.
fn task_here(args: &[Vec<u8>]) -> i32 {
    client::through_daemon(args).unwrap_or_else(|| task::run(args, std::process::id() as i32))
}
