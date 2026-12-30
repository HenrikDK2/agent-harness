//! The walls: the client, the room and the guard.

pub use agent_base::{io, json, sys};
pub use agent_lookup::lookup;

pub mod client;
pub mod guard;
pub mod harness;
pub mod hooks;
pub mod room;
pub mod rules;

/// What the room needs of the parts above it. The program names them before it does anything else.
pub struct Above {
    pub yourself: fn(&UnixStream),
    pub answer: fn(&UnixStream, &lookup::Out, i32),
    pub read_request: fn(&UnixStream) -> Option<(Vec<Vec<u8>>, Vec<File>)>,
    pub task: fn(&[Vec<u8>], i32) -> i32,
}

static ABOVE: OnceLock<Above> = OnceLock::new();

pub fn set_above(above: Above) {
    let _ = ABOVE.set(above);
}

fn above() -> &'static Above {
    ABOVE.get().expect("main names the parts above")
}

// The names the room calls them by.
mod daemon {
    use super::{above, lookup::Out, File, UnixStream};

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

mod task {
    pub fn run(args: &[Vec<u8>], asker: i32) -> i32 {
        (super::above().task)(args, asker)
    }
}

use std::fs::File;
use std::os::unix::net::UnixStream;
use std::sync::OnceLock;
