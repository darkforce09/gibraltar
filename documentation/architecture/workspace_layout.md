**Status:** live

# Workspace Layout

## Repository Zones

| Path | Git Status | Responsibility |
|---|---|---|
| `/crates/` | Tracked | Production Rust crates organized by boundary role (`foundation` → `app`) |
| `/tools/` | Tracked | Repository governance (`xtask`) — zero dependency on application crates |
| `/native/` | Tracked (except `build/`) | Native C++20 geometry workers (`cgal_ksr`) |
| `/scripts/blender/` | Tracked | Blender-embedded (`bpy`/`bmesh`/`A3OB`) scripts driven by `_config.py` |
| `/assets/p3d/` | Tracked (`binary`) | Authored Arma 3 MLOD `.p3d` assets & archetypes |
| `/documentation/` | Tracked | Live standards, architecture, runbooks, and auto-generated code map |
| `/data/` | Gitignored | Downloaded geospatial sources, 24 km & 49 km exports, SQLite DB, Phase 3 outputs |
| `/build/` | Gitignored | Generated Arma 3 `src/`, `bin/`, `placements_custom.json`, and `@gibraltar/` |
| `/blend/` | Gitignored | Working Blender `.blend` scenes |
| `/.gibraltar/tmp/` | Gitignored | Repo-contained automated test & task temporary scratch |
| `/.workstation/` | Gitignored (except `README.md`) | Machine-local experiments (`experiments/cyprus_poc/`) and benchmark reports |

## Crate Dependency Graph

```text
gibraltar_cli (app)
  ├─► gibraltar_pipeline (pipeline)
  │     ├─► gibraltar_arma (arma) ────┐
  │     ├─► gibraltar_cesium (io) ────┼─► gibraltar_spatial (domain)
  │     ├─► gibraltar_ingest (io) ────┘
  │     └─► gibraltar_db (storage)
  └─► gibraltar_core (foundation)  ◄── depended on by all layers above

xtask (repo-tool)  [isolated: only regex + walkdir]
```

See [`/documentation/standards/crate_boundary_rules.md`](/documentation/standards/crate_boundary_rules.md) for enforced firewall rules and [`/documentation/architecture/code_map.md`](/documentation/architecture/code_map.md) for the complete module listing.
