//! The line to the daemon: every part that asks it something goes through here.

pub use agent_base::{io, sys};
pub use agent_lookup as lookup;

pub mod client;
