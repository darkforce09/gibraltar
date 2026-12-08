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

Install the local `.git/hooks/pre-commit` guard (runs the 4 fast checks in fail-fast order: `commit-scope`, `fmt`, `laws`, and `code-map`):

```bash
CARGO_BUILD_JOBS=4 cargo xtask install-hooks
```

`cargo xtask check commit-scope` enforces a balanced single-iteration ceiling (`<= 12` non-generated files and `<= 800` changed lines, soft warning at `8` files / `500` lines, excluding `Cargo.lock` and [`/documentation/architecture/code_map.md`](/documentation/architecture/code_map.md)) to prevent accidental mega-commits without impeding normal iteration speed (`GIBRALTAR_ALLOW_LARGE_COMMIT=1` for rare audited overrides).

## GitHub Actions CI & Remote Verification

Canonical public repository: `darkforce09/gibraltar`. [`.github/workflows/ci.yml`](/.github/workflows/ci.yml) triggers on `push` to `main` and `pull_request` across **`ubuntu-24.04`** and **`windows-2022`** (Rust `1.100.0`, `CARGO_BUILD_JOBS=4 RUST_TEST_THREADS=4`) in fail-fast order: `fmt` → `laws` → `code-map` → `clippy` → `test`.

After pushing, always confirm **both** OS matrix legs complete green (requires `gh` OAuth `'repo'` and `'workflow'` scopes):

```bash
gh run list --repo darkforce09/gibraltar --limit 3
gh run watch --repo darkforce09/gibraltar
# Inspect failure logs if any leg fails:
gh run view <run-id> --repo darkforce09/gibraltar --log-failed
```

## Collaborator Onboarding Quickstart

1. Clone `https://github.com/darkforce09/gibraltar.git` and install Rust `1.100.0` (auto-selected by [`/rust-toolchain.toml`](/rust-toolchain.toml)).
2. Copy [`/.env.example`](/.env.example) to `.env` (`chmod 600 .env`) and configure any local binary overrides or `CESIUM_ION_TOKEN`.
3. Install the git hook and run the full local gate:
   ```bash
   CARGO_BUILD_JOBS=4 cargo xtask install-hooks
   CARGO_BUILD_JOBS=4 RUST_TEST_THREADS=4 cargo xtask check all
   ```
