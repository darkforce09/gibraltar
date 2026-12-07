# `gibraltar_cesium` (`io`)

Async HTTP client, 3D Tileset traversal engine, and atomic disk cache for Cesium ion Google Photorealistic 3D Tiles.

## Contents

- `src/client/` — Authenticated Cesium ion endpoint resolver and concurrent tile fetcher with URL redaction.
- `src/traversal/` — Spatial frustum/bbox + optional DEM land-buffer culling across nested `tileset.json` hierarchies.
- `src/cache/` — Atomic disk cache (`data/source/google_3d_tiles/raw/`) preventing partial `.glb` writes.
- `src/error.rs` — Structured `CesiumError` (`thiserror`).
