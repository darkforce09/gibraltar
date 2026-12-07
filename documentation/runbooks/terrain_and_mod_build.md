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

## Phase 4 — Export P3Ds, Build `@gibraltar` (49.15 km) & Unlisted Workshop Publish

```bash
# 1. Cache outer 49.15 km Strait buildings (Ceuta, Tarifa, Morocco) from Overture Maps
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- mod outer-buildings

# 2. Export custom MLOD P3Ds + full-map OBB building mockup cubes via Blender + A3OB
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- blender export-p3ds

# 3. Build full 49.15 km mod (or run individual stages: dem-49km, layers, roads, configs, wrp, pack)
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- mod build --link-arma3

# 4. Stage HEMTT workshop project, sign PBOs, and dry-run unlisted Steam Workshop publish
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- mod publish-prep

# 5. Publish unlisted to Steam Workshop (requires running logged-in Steam client)
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- mod publish

# 6. Rebuild full-fidelity 49.15 km Blender scene (`blend/gibraltar_24km.blend`)
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- blender import-world
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- blender import-tiles --background --blend-file blend/gibraltar_24km.blend
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- blender preview-phase3 --background --blend-file blend/gibraltar_24km.blend
```

## Synthetic WRP Binarization Benchmark

```bash
CARGO_BUILD_JOBS=4 cargo run --locked --release -p gibraltar_cli -- mod bench-wrp --max-tiers 2
```

Reports are written to `.workstation/scratch/benchmarks/bench_wrp_8192_report.md` and `.json`.
