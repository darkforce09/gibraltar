**Status:** live

# Crate Boundary Rules

This workspace enforces a directed crate tier graph via `[package.metadata.boundary] role = "..."` in every member's `Cargo.toml`. Both `crate-tiers` and `dependency-firewalls` are checked by `cargo xtask check laws`.

## Role Tiers & Allowed Internal Dependencies

| Role | Crates | Allowed Workspace Dependencies |
|---|---|---|
| `foundation` | `gibraltar_core` | *(none)* |
| `storage` | `gibraltar_db` | `foundation` |
| `domain` | `gibraltar_spatial` | `foundation` |
| `arma` | `gibraltar_arma` | `foundation`, `domain` |
| `io` | `gibraltar_cesium`, `gibraltar_ingest` | `foundation`, `domain` |
| `pipeline` | `gibraltar_pipeline` | `foundation`, `storage`, `domain`, `arma`, `io` |
| `app` | `gibraltar_cli` | `foundation`, `storage`, `domain`, `arma`, `io`, `pipeline` |
| `repo-tool` | `xtask` | *(none)* |

## External Dependency Firewalls

### Banned Workspace-Wide
- `anyhow` — every library crate exposes structured `thiserror` error types.
- `memmap2` — all multi-GB rasters and `8WVR` files stream via buffered `std::fs::File` I/O (`#![forbid(unsafe_code)]`).
- `rkyv`, `redb` — SQLite (`rusqlite`) and JSON/binary codecs are the canonical storage formats.

### Role-Scoped Crates
| Dependency | Permitted Roles |
|---|---|
| `rusqlite` | `storage` |
| `reqwest` | `io` |
| `bevy_ecs` | `foundation`, `pipeline` |
| `clap` | `app` |
| `image` | `domain`, `arma` |
| `dotenvy` | `foundation` |
| `regex`, `walkdir` (and `tempfile` dev-dep) | only dependencies allowed in `repo-tool` (`xtask`) |
