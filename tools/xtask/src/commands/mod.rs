//! Shared runner utilities for `cargo xtask` commands.

pub(crate) mod commit_scope;
pub(crate) mod git_hook;
pub(crate) mod process;
pub(crate) mod repo_paths;

#[cfg(test)]
mod tests;
