//! The repository, its settings, and the list of tasks on disk.
//!
//! The list and each task are `serde_json::Value`, keys in their order, so that what nobody here knows
//! stays. Read fields with `Fields`, write them as `task["state"] = "open".into()`.
//! To take a field away use `shift_remove`, which keeps the order.

#[path = "repo/facts.rs"]
mod facts;
#[path = "repo/git.rs"]
mod git;
#[path = "repo/settings.rs"]
mod settings;
#[path = "repo/store.rs"]
mod store;
#[path = "repo/tasks.rs"]
mod tasks;
#[path = "repo/listfile.rs"]
mod listfile;

pub use facts::*;
pub use git::*;
pub use settings::*;
pub use store::*;
pub use tasks::*;
pub use listfile::*;
