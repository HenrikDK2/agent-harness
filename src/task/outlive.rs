//! Proofs that go on without the worker.

use super::repo::Repo;
use super::{Args, Result};

/// Whether a run goes on, or ended with nobody there to read it.
pub fn pending(repo: &Repo, key: i64) -> bool {
    todo!()
}

/// True when the proof is done here. A failed one ends with `Error::Exit`.
pub fn attend(repo: &Repo, args: &Args) -> Result<bool> {
    todo!()
}

pub fn leave(repo: &Repo, key: i64) -> Result<()> {
    todo!()
}
