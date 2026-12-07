//! Subprocess execution with bounded build and test concurrency (`CARGO_BUILD_JOBS=4`, `RUST_TEST_THREADS=4`).

use std::path::Path;
use std::process::Command;

/// Executes `program` with `args` in `root`, inheriting stdio and bounding Cargo parallelism.
pub(crate) fn run(root: &Path, program: &str, args: &[&str]) -> Result<u8, String> {
    let mut cmd = Command::new(program);
    cmd.current_dir(root)
        .args(args)
        .env("CARGO_BUILD_JOBS", "4")
        .env("RUST_TEST_THREADS", "4");

    let status = cmd
        .status()
        .map_err(|e| format!("spawning `{program} {}`: {e}", args.join(" ")))?;
    match status.code() {
        Some(0) => Ok(0),
        Some(_) => Ok(1),
        None => Err(format!("`{program}` terminated by signal")),
    }
}
