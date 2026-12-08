**Status:** live

# Code and Documentation Standards

All rules below are checked statically by `cargo xtask check laws` and `cargo xtask check code-map`.

## Rust Code Standards

- **Memory safety**: Every crate entrypoint (`src/lib.rs` / `src/main.rs`) declares `#![forbid(unsafe_code)]`.
- **Module docs**: Every `.rs` file starts with a concise top-level `//!` summary line. `cargo xtask code-map` extracts these lines to keep [`/documentation/architecture/code_map.md`](/documentation/architecture/code_map.md) synchronized.
- **Strict branch-vs-leaf module layout**: Any directory under `src/` that contains non-`tests` module subdirectories is a *branch* folder and may contain only `mod.rs` (plus `lib.rs`, `main.rs`, `error.rs` at `src/` root) and subdirectories. Loose sibling `.rs` files and dual `foo.rs` + `foo/mod.rs` layouts are forbidden.
- **File length caps**: Production `.rs` files `<= 500` lines; test files (`tests.rs`, `*_tests.rs`, or `tests/**`) `<= 1,000` lines.
- **Centralized environment config**: Only [`/crates/gibraltar_core/src/config/env.rs`](/crates/gibraltar_core/src/config/env.rs) may call `std::env::var`, `std::env::var_os`, or `dotenvy`. All domain config belongs in [`/gibraltar.toml`](/gibraltar.toml).
- **Formatting & lints**: `rustfmt.toml`, `clippy.toml`, and workspace `[workspace.lints]` apply uniformly; `cargo clippy --locked --all-targets --workspace -- -D warnings` must pass with zero warnings.

## Python & Native Tooling Boundaries

- **Blender-only Python**: Python files may exist only inside `/scripts/blender/` for Blender-embedded `bpy` / `bmesh` / `Arma3ObjectBuilder` tasks. All standalone data fetching, terrain/WRP building, and benchmarking belong in Rust crates.
- **Zero hardcoded machine paths**: Blender scripts load workspace paths and parameters through `/scripts/blender/_config.py` (`.repository_root` + `gibraltar.toml` or `--config <json>`).
- **Native C++ workers**: C++ geometry workers (e.g. CGAL 6.2 KSR) live under `/native/<worker>/`, never `/tools/`.

## Documentation Standards

- **Folder READMEs**: Every zone root (`crates/`, `tools/`, `native/`, `scripts/`, `documentation/` and its sub-areas) and every crate/native member has a concise `README.md` (`<= 80` lines). No `.md` files inside any `src/`.
- **Live docs**: Non-README files under `/documentation/` use `snake_case.md` naming, declare `**Status:** live` at the top, and use repository-absolute `/...` links validated by `doc-links`.

## Git Commit Discipline

- **Commit every verified iteration**: Commit each working iteration immediately after verification so `git bisect` isolates regressions cleanly; never begin a refactor on top of uncommitted edits or bundle unrelated features into one commit.
- **Pre-commit scope guardrail**: `cargo xtask check commit-scope` (installed via `cargo xtask install-hooks`) enforces **`<= 12` non-generated files** and **`<= 800` changed lines** per commit (soft warning above `8` files / `500` lines; excludes `Cargo.lock` and [`/documentation/architecture/code_map.md`](/documentation/architecture/code_map.md); override `GIBRALTAR_ALLOW_LARGE_COMMIT=1` only for rare unavoidable single-iteration imports/rewrites).
