//! `agent task` and `agent usage`. The list and what its manager does, the work on one task, and the repository.

#![allow(dead_code, unused_variables)]

pub use agent_base::sys;
pub use agent_walls::{room, waste};

pub mod command;
#[path = "list/add.rs"]
pub(crate) mod add;
#[path = "work/again.rs"]
pub mod again;
#[path = "work/brief.rs"]
pub(crate) mod brief;
#[path = "work/climb.rs"]
pub(crate) mod climb;
#[path = "work/claim.rs"]
pub(crate) mod claim;
#[path = "list/control.rs"]
pub(crate) mod control;
#[path = "work/done.rs"]
pub(crate) mod done;
#[path = "work/give_back.rs"]
pub(crate) mod give_back;
#[path = "list/open.rs"]
pub(crate) mod open;
#[path = "work/proof.rs"]
pub(crate) mod proof;
#[path = "list/printed.rs"]
pub(crate) mod printed;
#[path = "list/kept.rs"]
pub(crate) mod kept;
#[path = "list/read.rs"]
pub(crate) mod read;
#[path = "list/refactor.rs"]
pub mod refactor;
#[path = "list/doubles.rs"]
pub mod doubles;
#[path = "list/unify.rs"]
mod unify;
#[path = "list/repair.rs"]
pub(crate) mod repair;
#[path = "list/people.rs"]
pub mod people;
#[path = "list/screen.rs"]
pub(crate) mod screen;
#[path = "list/slim.rs"]
pub(crate) mod slim;
#[path = "list/show.rs"]
pub(crate) mod show;
#[path = "work/start.rs"]
pub(crate) mod start;
#[path = "list/steps.rs"]
pub(crate) mod steps;
#[path = "list/wishes.rs"]
pub(crate) mod wishes;
#[path = "list/wrap.rs"]
pub(crate) mod wrap;

#[path = "list/titles.rs"]
pub mod titles;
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
#[path = "work/outlive.rs"]
pub mod outlive;
#[path = "list/problems.rs"]
pub mod problems;
#[path = "list/stuck.rs"]
pub mod stuck;
#[path = "work/outline.rs"]
pub mod outline;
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
#[path = "list/workflows.rs"]
pub mod workflows;

pub use command::*;
