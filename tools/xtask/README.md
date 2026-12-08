# `xtask` (`repo-tool`)

Repository governance, static law checker, code-map generator, and CI runner invoked via the `.cargo/config.toml` alias `cargo xtask`. Depends only on `regex` and `walkdir` (`tempfile` in dev-dependencies) with zero application crate dependencies.

## Commands

```bash
cargo xtask check all                     # fmt, clippy, test, laws, code-map
cargo xtask check commit-scope            # staged diff single-iteration ceiling (<= 12 files / 800 lines)
cargo xtask check laws [--only <law>...]  # run all or selected static laws
cargo xtask code-map                      # regenerate /documentation/architecture/code_map.md
cargo xtask install-hooks                 # install .git/hooks/pre-commit
```
