//! What the walls need of the parts above them. The program names it before it does anything else.

use crate::lookup::Out;
use std::fs::File;
use std::io;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::OnceLock;

pub struct Above {
    pub yourself: fn(&UnixStream),
    pub answer: fn(&UnixStream, &Out, i32),
    pub read_request: fn(&UnixStream) -> Option<(Vec<Vec<u8>>, Vec<File>)>,
    pub task: fn(&[Vec<u8>], i32) -> i32,
    pub long: fn() -> f64,
    pub crashed: fn(&str, &[String]) -> io::Result<()>,
    pub forget: fn(&str) -> io::Result<()>,
    pub again: fn(&std::path::Path) -> Option<String>,
    /// A worker writes a new screen file (.git, their copy, its name there): what to tell them, once.
    pub screen: fn(&Path, i64, &str) -> Option<String>,
}

static ABOVE: OnceLock<Above> = OnceLock::new();

pub fn set_above(above: Above) {
    let _ = ABOVE.set(above);
}

fn above() -> &'static Above {
    ABOVE.get().expect("the program names the parts above")
}

// The names the files here call them by.
pub(crate) mod daemon {
    use super::{above, File, Out, UnixStream};

    pub fn yourself(stream: &UnixStream) {
        (above().yourself)(stream)
    }

    pub fn answer(stream: &UnixStream, out: &Out, code: i32) {
        (above().answer)(stream, out, code)
    }

    pub fn read_request(stream: &UnixStream) -> Option<(Vec<Vec<u8>>, Vec<File>)> {
        (above().read_request)(stream)
    }
}

pub(crate) fn screen(gitdir: &Path, slot: i64, name: &str) -> Option<String> {
    (above().screen)(gitdir, slot, name)
}

pub(crate) mod task {
    pub fn run(args: &[Vec<u8>], asker: i32) -> i32 {
        (super::above().task)(args, asker)
    }

    /// What an agent in this folder is told after its conversation was shortened.
    pub fn again(folder: &std::path::Path) -> Option<String> {
        (super::above().again)(folder)
    }

    /// The one whose place this process has taken. It is looked up where it is used.
    pub struct Caller;

    impl Caller {
        pub fn own() -> std::io::Result<Caller> {
            Ok(Caller)
        }
    }

    pub mod checks {
        pub fn long() -> f64 {
            (super::super::above().long)()
        }
    }

    pub mod problems {
        use super::{super::above, Caller};

        pub fn crashed(_: &Caller, run: &str, lines: &[String]) -> std::io::Result<()> {
            (above().crashed)(run, lines)
        }

        pub fn forget(_: &Caller, key: &str) -> std::io::Result<()> {
            (above().forget)(key)
        }
    }
}
