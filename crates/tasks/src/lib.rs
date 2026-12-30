//! `agent task` and `agent usage`. The list and what its manager does, the work on one task, and the repository.

#![allow(dead_code, unused_variables)]

pub use agent_base::sys;
pub use agent_walls::{room, waste};

pub mod command;
#[path = "work/builder.rs"]
pub mod builder;
#[path = "work/checks.rs"]
pub mod checks;
#[path = "repo/copies.rs"]
pub mod copies;
#[path = "list/judge.rs"]
pub mod judge;
#[path = "repo/landing.rs"]
pub mod landing;
#[path = "list/manager.rs"]
pub mod manager;
#[path = "work/outlive.rs"]
pub mod outlive;
#[path = "list/problems.rs"]
pub mod problems;
#[path = "work/real.rs"]
pub mod real;
#[path = "repo/repo.rs"]
pub mod repo;
#[path = "list/results.rs"]
pub mod results;
#[path = "list/setup.rs"]
pub mod setup;
#[path = "list/spent.rs"]
pub mod spent;
#[path = "list/usage.rs"]
pub mod usage;
#[path = "work/web.rs"]
pub mod web;
#[path = "work/worker.rs"]
pub mod worker;
#[path = "list/workflows.rs"]
pub mod workflows;

pub use command::*;
