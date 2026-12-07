# Workspace Crates

Production Rust crates layered by `[package.metadata.boundary] role` (enforced by `cargo xtask check laws`):

| Crate | Role | Purpose |
|---|---|---|
| [`gibraltar_core`](/crates/gibraltar_core/README.md) | `foundation` | Config (`gibraltar.toml`, `.env`), workspace paths, projections (`EPSG:25830`/`3857`/ECEF/EGM96), ECS types |
| [`gibraltar_db`](/crates/gibraltar_db/README.md) | `storage` | SQLite + R*-tree canonical world registry (`gibraltar_world.db`) and binary geometry codecs |
| [`gibraltar_spatial`](/crates/gibraltar_spatial/README.md) | `domain` | Pure-Rust DEM/GeoTIFF processing, GLB alignment/clipping/merging, CGAL KSR I/O, facade stamping, scene decomposition |
| [`gibraltar_arma`](/crates/gibraltar_arma/README.md) | `arma` | Arma 3 HDR satellite layers, `.rvmat`/configs, road shapefiles, streaming `8WVR`/`OPRW v25`, external toolchain wrappers |
| [`gibraltar_cesium`](/crates/gibraltar_cesium/README.md) | `io` | Async Cesium ion / Google Photorealistic 3D Tiles API client, traversal, and atomic disk cache |
| [`gibraltar_ingest`](/crates/gibraltar_ingest/README.md) | `io` | Overture Maps GeoParquet, Microsoft ML Buildings, OSM v0.6/Overpass, and IGN/Copernicus/Esri/PNOA downloaders |
| [`gibraltar_pipeline`](/crates/gibraltar_pipeline/README.md) | `pipeline` | Headless `bevy_ecs` schedules, 24 km & 49.15 km build stages, WRP benchmarks, and Blender script runner |
| [`gibraltar_cli`](/crates/gibraltar_cli/README.md) | `app` | Unified `gibraltar` CLI binary exposing all pipeline stages |
