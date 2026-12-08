---
name: google-3d-tiles-and-gers-registry
description: >-
  Run and debug Phase 1/1B Google Photorealistic 3D Tiles ingestion via Cesium
  ion Asset 2275207 (gibraltar tiles inspect/fetch/merge/verify) and Phase 2
  multi-source GERS entity conflation into SQLite data/gibraltar_world.db
  (gibraltar entities ingest/conflate/report). Use when fetching 3D tiles,
  tuning texture atlases, debugging geoid/CRS alignment, or working with
  Overture Maps, OSM, and Microsoft ML Building Footprints.
---

# Google Photorealistic 3D Tiles (Phase 1/1B) & GERS Entity Registry (Phase 2)

Use this skill for Cesium ion 3D Tiles ingestion, coordinate/geoid math, offline Blender chunk atlas packing, and Overture Maps / OSM / Microsoft Global ML Buildings conflation into `data/gibraltar_world.db`.

## 1. Standard CLI Workflows

```bash
# Ensure CESIUM_ION_TOKEN is configured in gitignored .env (chmod 600; never read or log it)
CARGO_BUILD_JOBS=4 cargo build --locked --release -p gibraltar_cli

# Phase 1: Metadata-only LOD histogram -> Finest-leaf fetch with DEM ocean culling -> Verify vs IGN DEM
./target/release/gibraltar tiles inspect --max-geometric-error 0.0 --land-buffer-m 200.0 --concurrency 16
./target/release/gibraltar tiles fetch   --max-geometric-error 0.0 --land-buffer-m 200.0 --concurrency 24
./target/release/gibraltar tiles verify

# Phase 1B: Offline native-res 16x8 (256x512) 4K atlas repack (0 Cesium API quota!)
./target/release/gibraltar tiles merge --atlas-px 4096 --max-tiles-per-atlas 128

# Phase 2: Ingest Overture 2026-11-18.0 + MS Buildings + Local 2026 OSM -> 3-tier GERS conflation -> Report
./target/release/gibraltar entities ingest   --scope gibraltar   # or --scope full24km
./target/release/gibraltar entities conflate --scope gibraltar   # or --scope full24km
./target/release/gibraltar entities report
```

## 2. Phase 1 / 1B Google 3D Tiles & Coordinate Invariants

- **Cesium ion Asset `2275207` Auth & Endpoint Quirks**:
  - Uses free Cesium ion Community tier (no Google Cloud billing required).
  - External asset endpoint nests the root URL at `ep["options"]["url"]` (not top-level `ep["url"]`).
  - Propagate Google's `key` (from `root.json`) AND `session` (from child `.json` sub-tilesets) to every descendant request. **Never** send the Cesium ion `Bearer` token to `tile.googleapis.com`.
- **Server-Side Draco-Decoded GLBs (Zero C++ Draco FFI)**:
  - All `17,749 / 17,749` Google 3D Tiles leaves arrive already Draco-decoded (`uncompressed f32 POSITION`, `TEXCOORD_0`, `KHR_materials_unlit`, 1 embedded JPEG, `0` `CESIUM_RTC`). The ~6.37M m ECEF offset and Y-up→Z-up rotation sit in `nodes[0].matrix`.
  - Note: ~3% of auxiliary multi-primitive tiles omit `TEXCOORD_0`; decoders must tolerate optional UVs.
- **Deterministic Geometry-Hashed Cache (`spatial_tile_id`)**:
  - Google embeds ephemeral session tokens inside `.glb` URL path segments, breaking URL-hash caching across sessions (`0%` reuse). `gibraltar_cesium::cache` hashes quantized ECEF `boundingVolume` (`* 10` rounded to `i64`) + quantized `geometricError` (`* 1000` rounded to `i64`) with SHA-256.
- **Traversal & Bounds Traps**:
  - **No `REPLACE` fallback**: Never emit a coarse `REPLACE` parent tile when no child intersects the bbox (caused a half-continent outlier at `Local Z = [-3.81M, +2.46M] m`).
  - **Exact per-vertex AABB**: Never transform the 8 corners of an ECEF-aligned accessor `min`/`max` box into local UTM (inflated bounds to `±330 m`). Compute bounds from actual transformed `f32` `POSITION` vertices.
  - **DEM land-buffer ocean culling**: Google subdivides flat open sea down to `ge = 2.0064 m`. Branches with `ge <= 500.0` whose bounds + `--land-buffer-m 200.0` have no IGN DEM cell `> 0.05 m` are pruned cleanly.
- **NGA EGM2008 5×5 Bilinear Geoid Grid (NOT EGM96!)**:
  - Google ECEF encodes ellipsoidal height $h$; IGN DEM uses orthometric MSL height $H = h - N$.
  - At Gibraltar, `EGM2008 = 43.2284 m` vs `EGM96 = 42.9116 m` (`0.317 m` difference), and $N$ tilts **`2.56 m`** across the Bay (`42.3621 m` SW → `44.9275 m` NE). `crates/gibraltar_core/src/coords/geoid.rs` embeds the exact 5×5 NGA `egm2008-1` grid.
  - Local `f64` Jacobian (`local_ecef_to_utm_jacobian`) cancels the `~6.37M m` ECEF translation before casting to `f32` (`< 3 mm` residual). Keep calibration offset at `(0.0, 0.0, 0.0)` so all WGS84 datasets align identically.
- **Native `16×8` `256×512` `4096×4096` Single-Atlas Packing (Phase 1B)**:
  - Leaving 17,749 separate materials causes Blender OOM on 31 GiB RAM.
  - Packing 651 steep-cliff tiles into one square `2048×2048` atlas crushes native `256×512` tiles to `70×70 px` (96.3% pixel loss).
  - Always pack with **`--atlas-px 4096 --max-tiles-per-atlas 128`** (`16×8` native `256×512` slots, zero resampling, `0.5 px` UV gutter, sorted by `(Z, X, path)`), producing **172 chunks** that open in Blender at **`4.38 GiB` RSS**.
  - glTF 2.0 UV `V = 0` is top-left (no vertical flip during atlas blitting).

## 3. Phase 2 GERS Entity Registry (`data/gibraltar_world.db`) Invariants

- **Overture Maps STAC & Anonymous HTTPS Range GeoParquet**:
  - Release configured in `gibraltar.toml` (`sources.overture_release = "2026-11-18.0"`).
  - STAC `collection.json` item `href`s are **full absolute HTTPS URLs** — do not prefix them with the collection base URL (causes HTTP 404).
  - `HttpRangeParquetReader` prefetches a `128 KB` footer and prunes row groups via Parquet `bbox` statistics directly over anonymous AWS S3 / Azure HTTPS (no `aws` CLI or `duckdb` needed).
- **Microsoft Global ML Buildings Coverage Caveat**:
  - Entire 24.58 km Bay sits in Bing QuadKey **`033113000`** (`ms_Spain_033113000.csv.gz`: `15,269` buildings in Spanish Bay towns, **`0` inside Gibraltar** due to country-boundary clipping). Overture covers Gibraltar (`2,673` OSM + `60` IGN España).
- **3-Tier Conflation Rules (`gibraltar_pipeline::entities`)**:
  - **Tier 1 (99.69% hit rate)**: Exact join against Overture `sources[].record_id` (`w<id>@ver` / `r<id>@ver`) preserving upstream 128-bit GERS UUIDs untouched.
  - **Tier 2**: `rstar` R*-tree + `geo` IoU (`>= 0.50`) or containment (`>= 0.75`) matching (`MS` check: `iou >= 0.35 || cov_ms >= 0.50`, `MS_MIN_NEW_AREA_M2 = 12.0`).
  - **Tier 3**: Deterministic UUIDv5 minting under `IdAuthority` namespaces (`OsmFallback`, `MicrosoftFallback`, `ProceduralVegetation`, `ProceduralProp`, `ManualCustom`), logging ambiguities in `conflation_conflicts`.
- **SQLite Schema Scale Design**:
  - WAL mode, `WITHOUT ROWID` tables (`entities`, `geometries`, `provenance`) keyed by 16-byte `BLOB` `entity_id` + packed `512 m` `cell_id` (`48×48 = 2,304` cells across 24.58 km) + compact little-endian `f64` binary `GeometryBlob` so 1.2M–2.0M entities stream per cell under `~2 GB` RAM.
  - Known baseline (`--scope gibraltar`): `8,820` Phase 2 entities (`2,737` buildings, `51` 100%-linked `BuildingPart`s, `112` tunnels, `0` conflicts), growing to `64,374` entities after Phase 3 decomposition.

## 4. Reference Pointers

- Full coordinate & geoid spec: `documentation/architecture/coordinate_systems_and_transforms.md`
- Complete CLI flags & benchmarks: `documentation/reference/cli_and_commands.md`, `documentation/reference/decisions_and_benchmarks.md`
