# Blender Scripts

Python in this repository is strictly limited to Blender-embedded (`bpy` / `bmesh` / `Arma3ObjectBuilder`) workflows inside `/scripts/blender/`. All standalone data ingestion, terrain/WRP building, and benchmarking live in Rust (`gibraltar` CLI).

## Modules under `/scripts/blender/`

- `_config.py` — Shared `.repository_root` + `gibraltar.toml` / `--config <json>` loader (zero hardcoded paths).
- `export_mod_p3ds.py` — Headless multi-LOD MLOD `.p3d` exporter and `placements_custom.json` writer.
- `author_building.py` — Per-building OBB authoring harness & Blender 3D View N-panel.
- `import_world_24km.py` — 24.58 km DEM, HD satellite, 3D tunnels, and OSM scene importer.
- `import_google_3d_tiles.py` — Aligned Google 3D Tiles chunk importer.
- `preview_phase3.py` — Phase 3 cliffs, tree canopy markers, linear infra, and authored buildings preview sync.
- `compare_ksr.py` / `compare_facades.py` — Side-by-side Stage 2 KSR & Stage 3 facade visual comparison scenes.
- `eden_camera_nav.py` — Arma 3 Eden Editor-style planar camera navigation add-on (`Shift + ~`).

Launch via `gibraltar blender <subcommand>`. See [`/documentation/runbooks/blender_authoring.md`](/documentation/runbooks/blender_authoring.md).
