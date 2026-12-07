**Status:** live

# Testing & CI Runbook

## Full Local Gate

Run the exact gate executed by [`/.github/workflows/ci.yml`](/.github/workflows/ci.yml):

```bash
CARGO_BUILD_JOBS=4 RUST_TEST_THREADS=4 cargo xtask check all
```

This executes in order and stops on first failure:
1. `cargo xtask check fmt` (`cargo fmt --all -- --check`)
2. `cargo xtask check clippy` (`cargo clippy --locked --all-targets --workspace -- -D warnings`)
3. `cargo xtask check test` (`cargo test --locked --workspace`)
4. `cargo xtask check laws` (all 11 static repository laws)
5. `cargo xtask check code-map` (verifies [`/documentation/architecture/code_map.md`](/documentation/architecture/code_map.md) matches disk)

## Targeting Individual Static Laws

```bash
CARGO_BUILD_JOBS=4 cargo xtask check laws --only crate-tiers dependency-firewalls
```

## Regenerating the Code Map

Whenever Rust source files or `//!` module summaries change:

```bash
CARGO_BUILD_JOBS=4 cargo xtask code-map
```

## Pre-Commit Hook

Install the local `.git/hooks/pre-commit` guard (runs `fmt`, `laws`, and `code-map`):

```bash
CARGO_BUILD_JOBS=4 cargo xtask install-hooks
```
