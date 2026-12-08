---
name: gibraltar-rust-governance
description: >-
  Follow Gibraltar's 9-crate Rust 1.100.0 / Edition 2024 architecture, all 11
  cargo xtask check laws invariants, gibraltar.toml + EnvConfig rules, code-map
  regeneration, and Rust 1.100 / crate API quirks. Use whenever creating or
  modifying Rust crates, modules, Cargo.toml dependencies, CLI commands,
  documentation files, or resolving cargo xtask check all failures.
---

# Gibraltar Rust Workspace Governance & API Notes

Every commit and PR must pass `CARGO_BUILD_JOBS=4 RUST_TEST_THREADS=4 cargo xtask check all` cleanly. Always keep Cargo concurrency bounded (`CARGO_BUILD_JOBS=4 RUST_TEST_THREADS=4`) and never run two Cargo builds concurrently in the same workspace. Commit every verified iteration immediately (never stack a new task or refactor on top of a dirty tree; `cargo xtask check commit-scope` blocks mega-commits `> 12` non-generated files or `> 800` changed lines).

## 1. Mandatory Quality Gate & Code Map Commands

```bash
# Regenerate documentation/architecture/code_map.md after adding/removing/renaming .rs modules or //! headers
CARGO_BUILD_JOBS=4 cargo xtask code-map

# Full local gate (fmt -> clippy -D warnings -> test -> 11 laws -> code-map freshness)
CARGO_BUILD_JOBS=4 RUST_TEST_THREADS=4 cargo xtask check all

# Fast-iterate on specific static laws
CARGO_BUILD_JOBS=4 cargo xtask check laws --only crate-tiers file-length doc-links

# Verify staged diff stays within single-iteration scope ceiling (<= 12 files / <= 800 lines)
CARGO_BUILD_JOBS=4 cargo xtask check commit-scope

# Install .git/hooks/pre-commit (runs commit-scope, fmt, laws, code-map)
CARGO_BUILD_JOBS=4 cargo xtask install-hooks
```

## 2. All 11 `cargo xtask check laws` Invariants

1. **`crate-tiers`**: Every member declares `[package.metadata.boundary] role = "..."` with strictly downward dependencies:
   - `foundation` (`gibraltar_core`), `repo-tool` (`xtask`) → *(none)*
   - `storage` (`gibraltar_db`), `domain` (`gibraltar_spatial`) → `foundation`
   - `arma` (`gibraltar_arma`), `io` (`gibraltar_cesium`, `gibraltar_ingest`) → `foundation`, `domain`
   - `pipeline` (`gibraltar_pipeline`) → `foundation`, `storage`, `domain`, `arma`, `io`
   - `app` (`gibraltar_cli`) → all application tiers above
2. **`crate-anatomy`**: Inherit `version`, `edition`, `rust-version`, `license`, `publish` from workspace + `[lints] workspace = true` + non-empty `description`; declare `#![forbid(unsafe_code)]` at crate root; start every `.rs` file with a `//!` summary line.
3. **`dependency-firewalls`**:
   - **Banned workspace-wide**: `anyhow` (use `thiserror`), `memmap2` (use buffered streaming file I/O), `rkyv`, `redb`.
   - **Role-scoped**: `rusqlite` (`storage`), `reqwest` (`io`), `bevy_ecs` (`foundation`, `pipeline`), `clap` (`app`), `image` (`domain`, `arma`), `dotenvy` (`foundation`).
   - **`xtask` (`repo-tool`)**: strictly `regex` + `walkdir` (`tempfile` dev-only).
4. **`module-layout`**: Strict branch-vs-leaf `src/` folders. Any folder with non-`tests` subdirectories may contain only `mod.rs` (or `lib.rs`/`main.rs`/`error.rs` at `src/` root) plus subdirectories. No dual `foo.rs` + `foo/mod.rs`.
5. **`file-length`**: Production `.rs` files **`<= 500` lines**; test files (`tests.rs`, `*_tests.rs`, `tests/**`) **`<= 1,000` lines**.
6. **`folder-readme`**: Every zone root (`crates/`, `tools/`, `native/`, `scripts/`, `documentation/`), every `native/*` worker, every `documentation/*` subfolder, and every crate root requires `README.md` **`<= 80` lines**. Zero `.md` files inside any `src/`.
7. **`test-file-reachability`**: Every `tests.rs` / `*_tests.rs` under `src/` must be declared via `mod <stem>;` in its parent module.
8. **`central-env-config`**: `std::env::var`, `std::env::var_os`, and `dotenvy` are banned everywhere outside `crates/gibraltar_core/src/config/env.rs`. Never read, print, log, or commit `.env`.
9. **`no-duplicate-tooling`**: Python files may exist **only** in `scripts/blender/` with zero hardcoded machine paths (`/home/<user>`, `/var/home/<user>`, `C:\Users\`). C++ workers live in `native/`, never `tools/`.
10. **`no-tracked-data-files`**: Never track files under `data/`, `build/`, `blend/`, `.workstation/`, `.gibraltar/`, `.worktrees/` (except `.workstation/README.md`, `.worktrees/README.md`), `cyprus_poc/`, or data/binary extensions (`.npy`, `.tif`, `.tiff`, `.db*`, `.pbo`, `.wrp`, `.paa`, `.glb`, `.ply`, `.blend*`, `.f32`). Tracked MLOD `.p3d`s are explicitly allowed under `assets/p3d/`.
11. **`doc-links`**: Non-`README.md` files under `/documentation/` must use `snake_case.md` filenames and declare `**Status:** live` in their top 5 lines; all repo-absolute `](/...)` links in `AGENTS.md`, `README.md`, `ROADMAP.md`, and `/documentation/**/*.md` must resolve.

## 3. Configuration & Scratch Boundaries

- **Domain parameters** → `gibraltar.toml` (`ProjectConfig`), anchored by `.repository_root`.
- **Secrets & binary path overrides** → `.env` (`EnvConfig`, template `.env.example`, `SecretString` redacted debug).
- **Automated scratch / tests** → `.gibraltar/tmp/` via `WorkspacePaths::ensure_tmp_dir()` + `tempfile::tempdir_in(...)`. `std::env::temp_dir` is disallowed in `clippy.toml`.
- **Blender bridge** → `gibraltar_pipeline::blender::run_blender_script` writes `.gibraltar/tmp/blender_<task>.json` consumed by `scripts/blender/_config.py`.

## 4. Rust `1.100.0` (Edition `2024`) & Crate API Gotchas Hit in This Repo

- **`parquet 60.2.0` `MetadataFetch`**: Pass explicit reborrow `.load_and_finish(&mut *self, file_size)` (not a closure and not bare `self`).
- **`rusqlite 0.43.0`**: No `FromSql` for `usize`; query `r.get::<_, i64>(0)?.max(0) as usize`.
- **`rstar 0.14.0`**: `locate_in_envelope_intersecting(env)` takes `AABB` **by value**, not `&env`.
- **`geo 0.34.0`**: Use `Triangle::v1()/v2()/v3()` (tuple `.0/.1/.2` deprecated).
- **`reqwest 0.13.5` (minimal features)**: Workspace disables `form` feature; encode `application/x-www-form-urlencoded` bodies explicitly rather than calling `.form(...)`.
- **`serde_json` explicit `null` strings**: `#[serde(default)] field: String` fails on `"name": null`; use `Option<String>` with a `non_empty` helper for OSM/external JSONs.
- **Clap 4 digit-boundary kebab-case**: `Fetch24km` and `Dem49km` convert to `fetch24km`/`dem49km` without a hyphen before digits; add explicit `#[command(name = "fetch-24km")]` / `#[command(name = "dem-49km")]`.
- **Strict Rust `1.100.0` Clippy lints (`-D warnings`)**:
  - `unreachable_pub`: Use `pub(crate)` inside binary crates (`gibraltar_cli`) and `pub(super)` in private modules.
  - `clippy::chunks_exact_to_as_chunks`: Prefer `.as_chunks::<N>().0` over `.chunks_exact(N)`.
  - `clippy::collapsible_if`: Collapse nested `if` / `if let` using Edition 2024 `&& let` chains.
  - `is_multiple_of(n)` instead of `% n == 0`; `allow-unwrap-in-tests = true` in `clippy.toml`, zero `.unwrap()` in production code.
- **Subprocess piping**: Drain stdout and stderr on separate threads with wall-clock `try_wait()` polling (`ToolchainRunner::run_isolated_timed`) to prevent OS pipe buffer deadlocks on verbose tools (`rubin`, Wine `binarize_x64.exe`).
- **Blender script validation**: Always use `python3 -B` + `ast.parse` instead of `python3 -m py_compile` so `__pycache__` is never left behind.

## 5. Reference Pointers

- Crate boundaries: `documentation/standards/crate_boundary_rules.md`
- Code & doc rules: `documentation/standards/code_and_documentation.md`
- Auto-generated code map: `documentation/architecture/code_map.md`
