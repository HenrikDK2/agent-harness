//! `agent task` and `agent usage`: the bundles of wishes and the work on them, and the repository.

pub use agent_base::sys;

pub mod command;
mod flow;
#[path = "repo/repo.rs"]
mod repo;
#[path = "repo/copies.rs"]
pub mod copies;
#[path = "repo/landing.rs"]
mod landing;
#[path = "work/checks.rs"]
pub mod checks;
#[path = "work/group.rs"]
mod group;
#[path = "list/setup.rs"]
mod setup;
#[path = "list/slim.rs"]
mod slim;
#[path = "list/usage.rs"]
mod usage;
#[path = "list/who.rs"]
mod who;

pub use command::*;
pub use flow::{again, begin};
