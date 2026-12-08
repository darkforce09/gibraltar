**Status:** live

# Pipeline Architecture

All pipeline stages share a single projected coordinate system: **ETRS89 / UTM Zone 30N (`EPSG:25830`)** with declarative configuration in [`/gibraltar.toml`](/gibraltar.toml). See [`/documentation/architecture/coordinate_systems_and_transforms.md`](/documentation/architecture/coordinate_systems_and_transforms.md) for the complete geoid, DEM layout, `ImageryTiler`, and GLB/P3D transform contract.

## Coordinate Frames

1. **24.58 km HD Gibraltar Core (`8192 × 8192 @ 3.0 m`)**:
   - Origin: `E = 270,000 m`, `N = 3,993,500 m`, extent `24,576 m × 24,576 m`.
   - Subdivided into `4 × 4` outer tiles (`6,144 m`) and `16 × 16` HD sub-tiles (`1,536 m`), with 8 HD Gibraltar sub-tiles (`sr ∈ [3..6], sc ∈ [11..12]`) sampled at `0.25 m/px` (Esri z19).
2. **49.15 km Strait of Gibraltar World (`16384 × 16384 @ 3.0 m`)**:
   - Origin: `E = 255,504 m`, `N = 3,968,924 m`, extent `49,152 m × 49,152 m`.
   - Embeds 100% of the 24.58 km HD core at exact integer grid offset `(+14,496 m E = 4,832 cells, +24,576 m N = 8,192 cells)` with a 50-cell (`150 m`) feathered splice into Copernicus GLO-30 covering Tarifa, Ceuta, Jebel Musa, and Tangier Med.

## Multi-Phase Data Flow

1. **Base 24.58 km Data (`gibraltar data fetch-24km`)**:
   - `gibraltar_ingest::osm` fetches a 6×6 OSM v0.6 grid (with quad-split on HTTP 400), separates tunnels from surface roads, and exports `gibraltar_24km_osm.json`.
   - `gibraltar_spatial::dem` decodes IGN MDT05 WCS (or local MDT02 2 m) GeoTIFFs, bicubically resamples to `8192 × 8192`, applies slope-preserving smoothing, flood-fills the 2026 OSM coastline for reclamation lift, and grades the airport runway deck to `+7.5 m` for dry Kingsway Tunnel clearance.
   - `gibraltar_ingest::rasters` + `gibraltar_arma::imagery` reproject outer z16 & HD z19 Esri mosaics to `EPSG:25830`.
2. **Phase 1 — Google 3D Tiles (`gibraltar tiles fetch`)**:
   - `gibraltar_cesium` + `gibraltar_spatial::glb` + `gibraltar_pipeline::world` (`bevy_ecs`) traverse Cesium ion Asset `2275207`, transform tiles from WGS84 ECEF (`EPSG:4978`) + **NGA EGM2008 5×5 bilinear geoid grid** (`2.56 m` Bay tilt) to local `EPSG:25830`, and pack native-resolution `512 m` `16×8` (`256×512`) `4K` single-atlas Blender chunks.
3. **Phase 2 — GERS Entity Registry (`gibraltar entities conflate`)**:
   - `gibraltar_ingest` + `gibraltar_pipeline::entities` (`bevy_ecs`) perform 3-tier conflation (Overture Maps GERS → Tier-1 OSM ID join / Tier-2 R*-tree IoU → Tier-3 fallback + MS Buildings recovery) and persist to `data/gibraltar_world.db` (`gibraltar_db`).
4. **Phase 3 — Architectural Reconstruction & Decomposition (`gibraltar buildings ...`, `gibraltar scene decompose`)**:
   - Clips per-building GLBs rebased to rotating-calipers OBB frames, runs `/native/cgal_ksr` (CGAL 6.2 KSR) for watertight low-poly shells, projects wall orthophotos to stamp windows/doors/shutters/interior shells, strips road vehicles, clusters trees, segments linear infrastructure, and isolates `>55°` Rock cliffs.
5. **Phase 4 — Blender Export & Arma 3 Mod Build (`gibraltar blender export-p3ds`, `gibraltar mod build`)**:
   - Blender + Arma3ObjectBuilder exports multi-LOD MLOD `.p3d` models and `build/placements_custom.json`.
   - `gibraltar_arma` + `gibraltar_pipeline::mod_build` stream-write `gibraltar_49km_su.f32`, composite 13×13 cloud-free PNOA + Esri + HD satellite & 4-material surface layers (`.paa` via `hemtt`), compile core + Overpass Strait roads shapefiles, render `config.cpp`/`names.hpp`/`mod.cpp`, stream-write `gibraltar.wrp` (`8WVR`), binarize to `OPRW v25` via `rubin` with peak capping, and pack `@gibraltar/addons/*.pbo` via `armake2`.
