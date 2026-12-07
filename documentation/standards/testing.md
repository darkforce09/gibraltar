**Status:** live

# Testing Standards

## Test Organization & Reachability

- Prefer dedicated `tests.rs` modules next to each leaf module (wired via `#[cfg(test)] mod tests;`) rather than growing production files past 500 lines.
- Test files are capped at 1,000 lines (`file-length` law) and must be referenced by a `mod ...;` declaration in their parent module (`test-file-reachability` law).
- Every `xtask` static law must have unit coverage in [`/tools/xtask/src/laws/tests.rs`](/tools/xtask/src/laws/tests.rs) asserting rejection of invalid synthetic fixtures.

## Repo-Contained Temporary Directories

- Automated tests must never write temporary files into `/tmp` or user home directories.
- Create temporary test directories inside `.gibraltar/tmp/` (using `WorkspacePaths::ensure_tmp_dir()` or `tempfile::Builder::new().tempdir_in("<repo>/.gibraltar/tmp")`).

## Execution & Concurrency

- Always run tests with bounded parallelism to prevent workstation thermal/RAM saturation:

```bash
CARGO_BUILD_JOBS=4 RUST_TEST_THREADS=4 cargo xtask check test
```

- Full local verification before opening a PR runs `fmt`, `clippy`, `test`, all 11 `laws`, and `code-map`:

```bash
CARGO_BUILD_JOBS=4 RUST_TEST_THREADS=4 cargo xtask check all
```
