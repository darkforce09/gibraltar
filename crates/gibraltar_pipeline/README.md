# `gibraltar_pipeline` (`pipeline`)

Headless `bevy_ecs` schedules and multi-stage orchestration connecting ingestion, storage, spatial geometry, Arma 3 packaging, and Blender scripting.

## Contents

- `src/base_data/` — Base 24.58 km OSM, DEM (slope-preserving + reclamation + runway deck), Esri z16/z19 satellite, and `manifest.json` builder.
- `src/world/` — Phase 1 `bevy_ecs` schedule for Google 3D Tiles alignment and Blender chunk packing.
- `src/entities/` — Phase 2 `bevy_ecs` 3-tier GERS conflation schedule persisting to `gibraltar_world.db`.
- `src/phase3/` — Phase 3 `bevy_ecs` schedules: `clip/`, `reconstruct/` (CGAL KSR), `facade/`, and `decompose/`.
- `src/mod_build/` — 49.15 km Strait of Gibraltar `@gibraltar` mod builder (`dem_49km`, `layers`, `roads`, `configs`, `placement`, `binarize_and_pack`) and `bench_wrp`.
- `src/blender/` — Repo-contained JSON config emitter and Blender task launcher.
- `src/verify/` — Offline alignment QA report comparing aligned 3D tiles against the IGN DEM.
