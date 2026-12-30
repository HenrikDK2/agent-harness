//! The lookups: files, find, read, outline.

pub use agent_base::{io, sys};
pub mod lookup;

pub const USAGE: &str = "usage: agent CMD ...
  files [PATH...] [-u] [-g GLOB]
  read FILE [A-B] | read FILE:A-B OTHER:C-D
  find REGEX [PATH...] [-i -F -w -l -u -C N -g GLOB]
  outline FILE...
  task                 work without supervision: what to do now
  usage                what each provider has left, and which one to use now
  harness guard
  harness check [DIR]
  harness doctor";
