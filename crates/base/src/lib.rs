//! What every other part stands on.

/// How T3 begins the name of a thread that another one started for a part of its work.
pub const DELEGATED: &str = "thread:delegated-task:";

pub mod io;
pub mod json;
pub mod models;
pub mod provider;
pub mod sys;
pub mod tmp;
pub mod turn;
pub mod ui;
