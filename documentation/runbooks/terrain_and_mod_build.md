**Status:** live

# Terrain & Mod Build Runbook

All terrain parameters, URLs, biomes, road classes, and keyplaces are configured in [`/gibraltar.toml`](/gibraltar.toml). Run commands from the repository root with `CARGO_BUILD_JOBS=4`.

## Phase 0 — Base 24.58 km Core Data

```bash
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- data fetch-24km
```

Outputs `data/export_24km/{gibraltar_24km_dem.npy, gibraltar_24km_osm.json, manifest.json, sat_tiles/, sat_tiles_hd/}`.

## Phases 1–3 — Photogrammetry, GERS Conflation & Reconstruction

```bash
# Phase 1: Google Photorealistic 3D Tiles (requires CESIUM_ION_TOKEN in .env)
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- tiles fetch
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- tiles verify

# Phase 2: Canonical GERS SQLite registry (`data/gibraltar_world.db`)
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- entities conflate
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- entities report

# Phase 3: Per-building clip, CGAL KSR reconstruction, facade stamping, and scene decomposition
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- buildings clip
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- buildings reconstruct --benchmark-5
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- buildings facades --benchmark-5
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- scene decompose
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- scene report
```

## Phase 4 — Export P3Ds & Build `@gibraltar` (49.15 km)

```bash
# 1. Export custom MLOD P3Ds + build/placements_custom.json via Blender + A3OB
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- blender export-p3ds

# 2. Build full 49.15 km mod (or run individual stages: dem-49km, layers, roads, configs, wrp, pack)
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- mod build --link-arma3
```

## Synthetic WRP Binarization Benchmark

```bash
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- mod bench-wrp --max-tiers 2
```

Reports are written to `.workstation/scratch/benchmarks/bench_wrp_8192_report.md` and `.json`.
