//! The workers' own copies of the code, and the branches that keep unfinished work.

#[path = "copies/branch.rs"]
mod branch;
#[path = "copies/live.rs"]
mod live;
#[path = "copies/modules.rs"]
mod modules;
#[path = "copies/disk.rs"]
pub mod disk;
#[path = "copies/slot.rs"]
mod slot;

pub use branch::*;
pub use live::*;
pub use modules::*;
pub use slot::*;
