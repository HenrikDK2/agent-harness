//! The walls: the room that a worker lives in, and the guard of its commands.

pub use agent_base::{io, json, sys};
pub use agent_client::client;
pub use agent_lookup as lookup;

mod above;
#[path = "guard/guard.rs"]
pub mod guard;
#[path = "guard/hooks.rs"]
pub mod hooks;
pub mod room;
#[path = "guard/rules.rs"]
pub mod rules;
#[path = "guard/waste.rs"]
pub mod waste;

pub use above::{set_above, Above};
use above::{daemon, task};
