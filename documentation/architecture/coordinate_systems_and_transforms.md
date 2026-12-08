**Status:** live

# Coordinate Systems & Asset Transform Contract

Authoritative specification of every projected frame, geoid datum, heightfield Y-orientation, satellite tile boundary, and GLB/P3D transform convention across the Gibraltar pipeline. All frame constants are declared in [`/gibraltar.toml`](/gibraltar.toml) and implemented in [`/crates/gibraltar_core/src/coords/mod.rs`](/crates/gibraltar_core/src/coords/mod.rs).

---

## 1. Geodetic & Projected Frame Chain

1. **Source 3D Photogrammetry (Google 3D Tiles via Cesium ion `Asset 2275207`)**:
   - Encoded in **WGS84 ECEF (`EPSG:4978`)** (`a = 6,378,137.0 m`, `f = 1 / 298.257223563`) with **ellipsoidal height $h$**.
   - Node matrix `nodes[0].matrix` holds both the ~`6.37M m` ECEF translation and glTF Y-up → ECEF Z-up rotation.
2. **Vertical Datum — NGA `EGM2008` 5×5 Bilinear Geoid Grid (NOT `EGM96`)**:
   - Spanish IGN `Elevacion25830_5` DEM uses **orthometric MSL height** ($H = h - N$).
   - At Gibraltar (`36.1408°N, -5.3536°W`), `EGM2008 = 43.2284 m` vs. `EGM96 = 42.9116 m` (`0.317 m` delta).
   - Across the 24.58 km Bay (`lat ∈ [36.05, 36.30]`, `lon ∈ [-5.56, -5.28]`), $N$ tilts **`2.56 m`** from **`42.3621 m`** (SW) to **`44.9275 m`** (NE). [`/crates/gibraltar_core/src/coords/geoid.rs`](/crates/gibraltar_core/src/coords/geoid.rs) embeds the exact 5×5 NGA `egm2008-1` bilinear grid so the sea plane remains level (`-0.20 m` median across Gibraltar sea tiles).
3. **Projected UTM Frame — ETRS89 / UTM Zone 30N (`EPSG:25830`)**:
   - GRS80 ellipsoid (`a = 6,378,137.0 m`, `f = 1 / 298.257222101`), central meridian `-3.0°`, scale factor `k0 = 0.9996`, false easting `500,000.0 m`.
   - Pure-Rust 4th-order Krüger/Karney Transverse Mercator achieves `< 1 mm` round-trip accuracy with zero `libproj` FFI.
   - Per-tile `f64` Jacobian (`local_ecef_to_utm_jacobian`) cancels the `~6.37M m` ECEF translation in `f64` *before* casting to `f32` glTF vertices (`< 3 mm` residual across 200 m tiles).
   - **Alignment policy:** Keep `(x, y, z)` calibration offset locked at **`(0.0, 0.0, 0.0)`** so all WGS84 sources (Google 3D Tiles, Overture, OSM, Microsoft ML Buildings, Esri) align identically (absorbing the `~0.6–0.7 m` ETRS89(1989)↔WGS84(2026) Iberian tectonic drift consistently).

---

## 2. Local Map Frames & Axis Conventions

| Space | Origin (`EPSG:25830`) | Extent & Grid | Axis Order | Used By |
|---|---|---|---|---|
| **24.58 km Core-Local (Z-up)** | `E = 270,000.0`, `N = 3,993,500.0` | `24,576 m` (`8192² @ 3.0 m`) | `(X = E, Y = N, Z = Elev)` | Core DEM, OSM JSON, Google 3D Tiles, `gibraltar_world.db`, Phase 3 outputs, **canonical `blend/gibraltar_24km.blend`** |
| **49.15 km World-Local (Z-up)** | `E = 255,504.0`, `N = 3,968,924.0` | `49,152 m` (`16384² @ 3.0 m`) | `(X = E, Y = N, Z = Elev)` | `gibraltar_49km_su.f32`, 13×13 layers, outer Overture buildings, `world_space: true` placements |
| **Arma 3 WRP (`8WVR`/`OPRW`)** | Same as 49.15 km World | `49,152 m` (`16384² @ 3.0 m`) | **`(X = E, Y = Elev, Z = N)`** | `gibraltar.wrp`, `build/placements_custom.json` |
| **Arma 3 Roads (`roads.shp`)** | 49.15 km World + `+200,000 m` E | 2D draped polylines | `(X = E_world + 200000, Y = N_world)` | `data/roads/roads.shp`, `roadslib.cfg` |
| **glTF 2.0 (`.glb`)** | Local OBB or Core-Local | Metric metres | `(X = E, Y = Elev, Z = -N)` | Phase 1/3 `.glb` files (`V = 0` top-left UV origin; no vertical flip) |

### Exact Core ↔ 49.15 km Conversion
- `world_x = core_x + 14496.0` (`+4,832` exact 3.0 m cells)
- `world_y = core_y + 24576.0` (`+8,192` exact 3.0 m cells)
- In Blender (which stays in **Core-Local space**), the full 49.15 km Strait spans `X ∈ [-14496.0, +34656.0]`, `Y ∈ [-24576.0, +24576.0]`.

---

## 3. Heightfield Memory Layouts (Opposite Y-Axes!)

| File | Dimensions & Dtype | Y-Axis Ordering | Indexing Formula (`cell = 3.0 m`) |
|---|---|---|---|
| `data/export_24km/gibraltar_24km_dem.npy` | `8192 × 8192` `f32` | **North-down** (row `0` = North) | `row = (24576.0 - core_y) / 3.0`, `col = core_x / 3.0` |
| `data/export_49km/gibraltar_49km_su.f32` | `16384 × 16384` `<f4` (`1.0 GiB`) | **South-up** (row `0` = South) | `row = world_y / 3.0`, `col = world_x / 3.0` |

---

## 4. `ImageryTiler` 13×13 Satellite Layer Geometry (49.15 km)

Implemented in [`/crates/gibraltar_arma/src/imagery/layers.rs`](/crates/gibraltar_arma/src/imagery/layers.rs) and consumed by [`/scripts/blender/import_world_24km.py`](/scripts/blender/import_world_24km.py):

- `extent = 49,152.0 m`, `land_range = 1024` → `layer_cell_m = 48.0 m`.
- `sat_res_m = 2.0 m`, `tile_size_px = 2048` (`4,096 m`), `landgrid_cells_per_tile = 80` → `step_px = 1920` (`3,840 m`), `overlap_px = 128` (`half_overlap = 64 px = 128 m`), `13 × 13 = 169` tiles (`s_{tx:03}_{ty:03}_lco.png`).
- Full image extent of tile `(tx, ty)` in 49.15 km World-Local metres:
  - `img_wx0 = tx * 3840.0 - 128.0`
  - `img_wy_north = 49152.0 - (ty * 3840.0 - 128.0)`
  - `img_wy_south = img_wy_north - 4096.0`
- **Zero-overlap Blender ring:** `48.0 m` quad spacing divides `3840 m` (`80`), `14496 m` (`302`), `24576 m` (`512`), and `49152 m` (`1024`) evenly, leaving `133` outer ring tiles with zero gap and zero Z-fighting against the `24.58 km` core.

---

## 5. GLB, Metadata & Arma 3 P3D Transform Contracts

| Asset Family | Native Origin Inside File | Placement / Yaw Source of Truth | Arma 3 WRP Placement Rule |
|---|---|---|---|
| **Phase 3 Cliffs** (`cliff_*.glb` + `.meta.json`) | **`world_origin_zup` already baked into GLB object `location`** | `.meta.json` key `"world_origin_zup"` (NOT `"origin_local_utm"`) | `preview_phase3.py` imports untouched; `export_mod_p3ds.py` zeros `vis.location = (0,0,0)` before P3D export; WRP places at `origin + core_shift` (`autocenter=0`). |
| **Stage 3 Hero Facades** (`bldg_*_facade.glb` + `.facade.json`) | **Local `(0, 0, 0)`**, `rot = (0, 0, 0)` on OBB axes | Nested **`meta["world_transform"]`**: `obb_cx`, `obb_cy`, `ground_z_m`, `yaw_deg` | `preview_phase3.py` applies `location` + `yaw_deg`; `export_mod_p3ds.py` **bakes `yaw_deg` into P3D vertices** and writes `yaw_deg: 0.0` in `placements_custom.json` (`autocenter=0`). |
| **Authored P3Ds** (`assets/p3d/buildings/bldg_*.p3d`) | **Local `(0, 0, 0)`** on OBB axes | `gibraltar_world.db` (`entities` OBB + `entity_assets` offsets) | Same as heroes: `export_mod_p3ds.py` bakes `yaw_deg` into exported P3D; `preview_phase3.py` applies `obb_yaw_deg`. |
| **49.15 km Instanced Mockup Archetypes** (`arch_{s}x{l}_h{h}_c{v}.p3d`) | **Roof-anchored `(0, 0, 0)`**, `Z ∈ [-ht, 0]`, `Roadway` at `Z = 0`, `autocenter = 0` | `build/placements_custom.json` with **`world_space: true`**, **`scale = 1.0`** | Places at `Y = z_ground_top + h` (buries base below downhill slope) with clockwise `8WVR` yaw `wrp_yaw_deg = (-deg(eff_yaw)) % 360` and bypasses `(+14496, +24576)` core shift in [`/crates/gibraltar_pipeline/src/mod_build/placement.rs`](/crates/gibraltar_pipeline/src/mod_build/placement.rs). |
| **Vanilla Trees** (`a3\plants_f\*.p3d`) | Model bounding center (`autocenter=1`) | `gibraltar.toml` `[world_49km.biomes.*]` | WRP `Y = ground_z + bounding_center_y_m * scale`. |
