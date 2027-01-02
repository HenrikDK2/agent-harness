//! The room: what an agent of a project under `agent task` runs, runs where the computer itself says no, however the
//! command is written. Read-only there: the main checkout and what decides about main. Not there: the screen, and what
//! starts programs outside. `agent task` alone runs outside, for whoever made the room.
//!
//!   agent room run GITDIR AGENT COMMAND   what the guard makes of an agent's command
//!   agent room only GITDIR COMMAND              a proof or a check
//!
//! `run` is the process that the app started. It moves into the room itself, and under it a keeper takes the last step
//! (a user namespace that cannot undo the mounts, Landlock) and runs the shell. The daemon knows it and runs its
//! `agent task`. A daemon that dies changes nothing about the walls or the exit code: `run` looks for the next one. Where no daemon can be, `run` stays outside and does the daemon's part for its one command.

mod door;
mod left;
mod mounts;
mod places;
mod pointers;
mod processes;
mod runner;
mod settings;
mod supervisor;
mod walls;
mod who;
mod words;

pub use door::{ASKER, GONE, door, serve_task};
pub use left::end_left;
pub use processes::all_below;
pub use runner::{forget, main};
pub use walls::{NOTES, UNWALLED, throwaway, walls, walls_file, walls_missed};
pub use words::{parts, plain, toml_string};
pub use who::{walled, below_this, made_a_room, registers, room_of};

/// The file that says which copy this agent works in, for as long as it does.
pub fn copy_note(gitdir: &std::path::Path, thread: &str, agent: &str) -> std::path::PathBuf {
    let who: String = format!("{thread}:{agent}").chars().map(|c| if c.is_ascii_alphanumeric() || "-_:".contains(c) { c } else { '_' }).collect();
    gitdir.join("agent/workers").join(who)
}
