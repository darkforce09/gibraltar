# `gibraltar_core` (`foundation`)

Zero-internal-dependency foundation crate shared by every production crate in the workspace.

## Contents

- `src/config/` — Declarative [`/gibraltar.toml`](/gibraltar.toml) loader (`ProjectConfig`), `.repository_root`-anchored [`WorkspacePaths`](/crates/gibraltar_core/src/config/paths.rs), and centralized [`EnvConfig`](/crates/gibraltar_core/src/config/env.rs) (the sole file allowed to read process environment variables or `.env`).
- `src/coords/` — Analytical WGS84 ECEF, ETRS89/UTM Zone 30N (`EPSG:25830`), Spherical Web Mercator (`EPSG:3857`), slippy tile math, and EGM96 geoid undulation.
- `src/ecs/` — Canonical `CanonicalEntityId` (GERS UUID / deterministic fallback), `CellKey`, `EntityKind`, `EntityScope`, and Phase 1–3 ECS components.
- `src/error.rs` — Structured `CoreError` (`thiserror`).
