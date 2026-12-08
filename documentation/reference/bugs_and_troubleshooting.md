**Status:** live

# Bugs, Engine Traps & Troubleshooting Catalog

Master catalog of every significant crash, engine ceiling, visual artifact, alignment error, API quirk, and build trap discovered across the Gibraltar project history. Every entry records **Symptom → Root Cause → Exact Fix / Workaround**.

---

## 1. Arma 3 Engine, WRP, PBO, Lighting & Proton Launch

### 1.1 `8192²` / `16384²` Infinite Loading Screen Hang (`OPRW v25` `peaks` $O(N^2)$ Bug)
- **Symptom:** `arma3_x64.exe` freezes indefinitely (`11+ min`) on loading screen with `rvMain` pinned at `100%` CPU, `0` disk I/O, flat `VmRSS`, and nothing written to RPT after `sessionID`.
- **Root Cause:** `rubin` emits every raw 8-neighbor local heightfield maximum (`> 0 m`) into `OPRW v25` `peaks` (`77,806–109,093` peaks vs. Altis `9,700`). `arma3_x64.exe` runs an $O(N^2)$ pairwise Euclidean distance loop over `peaks` on `rvMain` (`77,806² ≈ 6.05 billion` pairs).
- **Exact Fix:** Run `cap_oprw_peaks` (integrated in [`/crates/gibraltar_arma/src/wrp/`](/crates/gibraltar_arma/README.md)) after `rubin` WRP binarization to thin peaks to **`250–350`** prominent summits (`>= 20 m`, `min_dist = 350–600 m`). Load time drops to **`18–21 s`**.

### 1.2 Hard `32768 × 32768` Engine Hang & `ru_bin` `u32` LZO Wrap
- **Symptom:** `32768²` heightfield (`4.0 GiB` raw `f32`) caused `rubin` to write a bogus 3-byte empty `heights` LZO block; even after splicing a valid 64-bit LZO1X block (`1.67 GiB` WRP), `arma3_x64.exe` decompressed to `24.05 GiB` RSS (`40.8 GiB` VmPeak) and hung permanently in `rvMain`.
- **Root Cause:** `ru_bin`'s `lzo::compress_bi` casts `src.len() as u32` (`2^32 → 0`), and `arma3_x64.exe` hits an engine wall at `32768²` (signed `int16` index wrap / `tx/lx = 32`). Uncompressed `32768²` `8WVR` (`4.005 GiB`) also overflows PBO's `uint32` size field.
- **Exact Fix:** Lock terrain grid to **`16384 × 16384`** (the verified maximum ceiling) with `land_range = 1024` (`ratio = 16`) and keep every `.pbo` under the signed 32-bit **`2.0 GiB`** `FileBank` ceiling.

### 1.3 `rubin` Fails on Layer `.rvmat` (`no usable layer mask`)
- **Symptom:** `error gibraltar.wrp: gibraltar\data\layers\p_000-000.rvmat: no usable layer mask (binarize crashes on this material)`.
- **Root Cause:** Layer RVMATs used `NormalMapDiffuse` / `NormalMapDiffuseAlpha`. `rubin` requires `vertex_shader == 0xd` (`"Terrain"`) to load `Stage1` surface mask `.paa`s.
- **Exact Fix:** Set `PixelShaderID = "TerrainX"; VertexShaderID = "Terrain";` on all terrain layer `.rvmat` files. (For synthetic WRP benchmarks without real layers, use an empty 1-entry texture table `n_tex = 1`.)

### 1.4 `hemtt utils paa convert` Fails Silently on Existing `.paa` Files
- **Symptom:** `PAA conversion failed` with empty stderr when regenerating `picturemap_ca.png`, `satout_ca.png`, or asset textures.
- **Root Cause:** `hemtt utils paa convert` refuses to overwrite pre-existing destination `.paa` files.
- **Exact Fix:** Delete the target `.paa` before running `hemtt utils paa convert`. In `mod pack`, convert all `.png`s under `build/src/gibraltar_assets/` to `.paa` before copying into `build/bin/gibraltar_assets/` so palette updates are never stale.

### 1.5 `rubin` Missing From `PATH` During `mod pack`
- **Symptom:** `gibraltar mod pack` exits `1`: `error: file I/O error at 'rubin': No such file or directory (os error 2)`.
- **Root Cause:** `rubin` is built from source outside `PATH` and `GIBRALTAR_RUBIN_BIN` was unset in `.env`.
- **Exact Fix:** Set `GIBRALTAR_RUBIN_BIN=/path/to/ru_bin/target/release/rubin` in `.env` (or pass in environment for one-off invocations).

### 1.6 False `PURCHASE` DLC Lock in Eden Editor Under Linux Proton
- **Symptom:** Custom `@gibraltar` world displays a white DLC icon / `PURCHASE` lock in Eden Editor; `steam -applaunch 107410` fails to launch.
- **Root Cause:** Launching `proton run "$ARMA3/arma3_x64.exe"` without `cd "$ARMA3"` and `SteamGameId=107410` causes `SteamAPI initialization failed`, making Eden treat custom worlds as unowned DLC.
- **Exact Fix:** Always `cd "$ARMA3"` and export **both** `SteamAppId=107410` and `SteamGameId=107410` alongside `STEAM_COMPAT_CLIENT_INSTALL_PATH` and `STEAM_COMPAT_DATA_PATH` using `GE-Proton11-7-arma/proton run`. Confirm `Detected number of DLCs: 24` in `.rpt`.

### 1.7 Tiled Checkerboard Water & Painted Ships Bleeding Through Ocean
- **Symptom:** Grid-like z-fighting artifacts on water and satellite-imaged cargo ships visible through waves.
- **Root Cause:** `20.9M` ocean DEM vertices sat at exact `Z = 0.00 m`, z-fighting with Arma 3's fixed `Z = 0.0` wave plane; Esri imagery contained ships over Bay water.
- **Exact Fix:** Compute smooth offshore bathymetry (`-0.8 m` shoreline → `-6.0 m @ 30 m` → `-45.0 m` offshore; zero sea vertices in `[-0.5, +0.05]`) and feather offshore satellite water (`> 12 m`) to uniform deep Mediterranean blue `(10, 24, 44)`.

### 1.8 Movement Stuttering in Eden Editor (Smooth When Stationary)
- **Symptom:** Severe frame hitches while moving camera/player; smooth when panning in place.
- **Root Cause:** Three compounding RPT errors: `464` `No more slot to add roadlink connection` overflows (from raw OSM `service`/`pedestrian`/`footway` lanes), single-LOD high-poly cliffs (`4,500` faces) & oversized `400 m` skyline cells (`50` PhysX boxes/cell), and `94` missing `Land_*` `CfgVehicles` classes (`house, config class missing`).
- **Exact Fix:** Filter roads strictly to drivable highway classes + RDP simplify (`1.2 m`), generate multi-tier LODs (`LOD1/3/8` heroes, `LOD1/4/12` `<= 2400f` cliffs, `200–250 m` mockup cells), and auto-generate a `Land_*` `CfgVehicles` class for every custom P3D (`94 → 0` missing classes; roadlink overflows dropped `88%`).

### 1.9 Overexposed / Washed-Out Daylight Lighting
- **Symptom:** Terrain, cliffs, and stucco buildings blow out blinding white under Arma 3 noon HDR exposure.
- **Root Cause:** Standard sRGB albedos (`85–95%` luminance) and `ambient/diffuse = 0.9, forcedDiffuse = 0.02` clip under Altis HDR auto-exposure.
- **Exact Fix:** Apply calibrated darkening: satellite layers `gain = 0.72, gamma = 1.12, saturation = 0.92`; terrain RVMAT `ambient/diffuse = 0.75, forcedDiffuse = 0.0`; P3D palettes `gain = 0.64, gamma = 1.15, max_v = 178`; cliffs `gain = 0.68, gamma = 1.12`.

### 1.10 Config Popups, `armake2` `1e30` Quirk, `binarize_x64.exe` & `rubin info` Quirks
- **`No grid info` / `Zoom3` string bug:** `armake2` rapifies `zoomMax = 1e30` as a string instead of a float → define `class Grid: Grid` with `Zoom1..Zoom3` and numeric `zoomMax = 1000000`.
- **`SecondaryAirports` startup popups:** Missing `ilsTaxiIn[]` / `ilsTaxiOff[]` causes blocking dialogs (`No entry ...ilsTaxiIn`) → always include empty `ilsTaxiIn[] = {}; ilsTaxiOff[] = {};`.
- **Wine `binarize_x64.exe` 0-byte silent exit:** Forward slashes (`Z:/...`) silently emit 0-byte `.wrp` → convert paths to Windows backslashes (`Z:\...`).
- **`rubin info` fails on vanilla Arma 3 P3Ds:** `unsupported ODOL version 73 (want 75)` → parse ODOL v73 `ModelInfo` header directly (offset `pos + 96` for `boundingCenter`).
- **Close-range clutter lag on oversized layer cells:** `224 m` layer cells (`@cyprus`) caused lag `< 100 m` AGL due to `CfgSurfaceCharacters` clutter density → keep standard `30–48 m` layer cells (`1024²` @ `48 m` on 49.15 km Gibraltar).
- **`tbd_mcp` live inspection traps:** `camSetTarget` takes AGL (convert via `ASLToAGL`); heavy `eval_sqf` loops time out in 3DEN (use `editor_inspect_zone`); MP missions need `start_mp_preview` + `lobby_continue`; under Linux Proton pass external `-mod=` directories using Windows `Z:\...` backslash paths (Unix `/...` paths are silently ignored by `arma3_x64.exe`).

### 1.11 Static WRP Building Scale, `a3ob_mass`, Yaw Sign & Noon-Sun Floating Optical Illusion
- **Non-1.0 WRP scale breaks collisions:** Static WRP `House_F` buildings **must** use `scale = 1.0`; non-uniform or scaled WRP building matrices corrupt PhysX `Geometry`/`Fire`/`Roadway` hulls. Use discrete 1:1 unscaled archetypes (`arch_{s}x{l}_h{h}_c{v}.p3d`) instead.
- **Explicit Geometry LOD mass:** Create `bm.verts.layers.float.new("a3ob_mass")` (`50000.0 / n_verts`) before exporting `Geometry` LOD via A3OB so `rubin` emits non-zero ODOL `mass` and `inv_inertia` for PhysX.
- **`8WVR` yaw convention:** `write_8wvr_from_raw_file` applies a clockwise Y-up matrix (`[cos, -sin; sin, cos]` on `(X, Z)`), so Blender CCW OBB angles map via `wrp_yaw_deg = (-math.degrees(eff_yaw)) % 360.0` (locked by unit test `wrp_8wvr_negative_yaw_matches_blender_ccw_obb_rotation`).
- **Solar-noon shadow optical illusion vs. real grounding check:** At Gibraltar's default June 24 `12:00` noon sun (`77.4°` elevation), high-altitude 3DEN screenshots can make crisp `ShadowVolume 0` bases on pale slopes look like floating gaps. Always verify true grounding programmatically via `boundingBoxReal` + `modelToWorldWorld` vs. `getTerrainHeightASL` at all 4 footprint corners (`6,462 / 6,462` `arch_*` grounded) and street-level screenshots. Note: pre-existing Stage-3 hero `Land_bldg_52b1fff5` (Prior Park School) still overhangs its steep downhill slope by `+7.81 m` until Stage-3 hero skirts are added.

### 1.12 Periodic `60–189 ms` Movement Hitches (`TexGen0` `uvSource = "worldPos"` → `lPGCl` / `lDGCJ`)
- **Symptom:** Moving continuously below `500 m` AGL at `TG = 2.6` (Ultra Terrain Detail) produces periodic `60–189 ms` frame spikes on every `LandGrid` cell boundary (`24 m`, `30 m`, or `48 m`), even with `0` buildings and `0` roads, while `TG >= 25.0`, `>= 500 m` AGL, or re-flying cached strips show `0` hitches.
- **Root Cause (Proven by `arma3profiling_x64.exe` + 5-Layer Diff + Single-Variable A/B):**
  - **NOT caused by `LandGrid` `cell = 48.0 m`, `16384²`, `ratio = 16`, `rubin`, or building P3Ds** (`gibraltar_8192_backup.pbo` with `cell = 48.0 m` ran at `421–455 FPS` with `0` periodic hitches).
  - Profiling with `arma3profiling_x64.exe` (`diag_captureSlowFrame`) isolated `94–99%` of every spike inside `rendr → lPGCl (Landscape::PrepareGroundClutter) → lDGCG → 160 × parallel job "tccci" / lDGCJ (Landscape::DoGroundClutterJob)` (`1,988.79 ms` total CPU across cores, `12.43 ms/job`, `128.26 ms` Main Thread wall stall).
  - Generated `data/layers/p_*.rvmat` files set `uvSource = "worldPos"` on `TexGen0` (for `Stage2..Stage10`). An earlier V2c script accidentally masked this via a Python `{{...}}` double-brace typo; fixing the braces in V3 and porting to Rust activated the `250×–435×` slower `worldPos` clutter evaluation path.
- **Exact Fix:** Reserve `uvSource = "worldPos"` strictly for `TexGen3` (`Stage0` satmap) and `TexGen4` (`Stage1` mask). Use `uvSource = "tex"` on `TexGen0` (`Stage2` CDT), `TexGen1` (`Stage3/5/7/9` `*_nopx.paa`), and `TexGen2` (`Stage4/6/8/10` `*_co.paa`) in [`/crates/gibraltar_arma/src/imagery/layers.rs`](/crates/gibraltar_arma/src/imagery/layers.rs) (locked by unit test `layer_rvmat_uses_tex_uv_source_for_detail_and_clutter_texgens` and auto-refreshed on cached-PAA runs in [`/crates/gibraltar_pipeline/src/mod_build/layers.rs`](/crates/gibraltar_pipeline/src/mod_build/layers.rs)). Single-variable A/B cut `lPGCl` **`256×`** (`128.26 ms → 0.50 ms`), `tccci` CPU **`435×`** (`1,988.79 ms → 4.57 ms`), and achieved **`430–452 FPS` with `0` spikes (`> 33 ms`)** across all 6 corridors on the full `49.15 km` (`16384² @ 3.0 m`, `cell = 48.0 m`) terrain.

---

## 2. Steam Workshop & HEMTT `1.24.0`

### 2.1 Preflight Fails With `No changelog entry found for version 0.1.0-<sha>`
- **Symptom:** `gibraltar mod publish-prep` fails: `Config error: Workshop preflight failed: - No changelog entry found for version 0.1.0-b5fc1c29`.
- **Root Cause:** Because `build/hemtt_workshop/` is inside the Git repo, HEMTT `1.24.0` appends an 8-character commit hash to `[version]`.
- **Exact Fix:** Set `git_hash = 0` under `[version]` in generated `.hemtt/project.toml` ([`/crates/gibraltar_pipeline/src/mod_build/publish.rs`](/crates/gibraltar_pipeline/src/mod_build/publish.rs)).

### 2.2 `hemtt publish --yes` Still Prompts on First-Time Item Creation
- **Symptom:** `gibraltar mod publish --yes` pauses on an interactive menu (`Create a new Workshop item` / `Input existing Workshop ID` / `Cancel`) when no `workshop/meta.cpp` exists yet.
- **Root Cause:** In `hemtt 1.24.0`, `--yes` skips only the final publish confirmation, not the initial new-item creation menu.
- **Exact Fix:** Confirm `Create a new Workshop item` once on initial publish; `run_hemtt_publish` automatically syncs `meta.cpp` back to tracked [`/workshop/meta.cpp`](/workshop/meta.cpp) (`publishedid = 3852441974`) so all subsequent updates run non-interactively.

### 2.3 `hemtt utils inspect` Rejects ODOL `.p3d` & Expected Benign Lint Warnings
- **`Unsupported file type`:** `hemtt utils inspect` cannot inspect binarized ODOL `.p3d`s; inspect packed archives via `hemtt utils pbo inspect <file.pbo>`.
- **Benign warnings during `publish-prep`/`publish`:** `warning[FNL]` on pre-rapified binary `.rvmat`s (expected with `--no-rap`) and `warning[INVALID-PBOPREFIX]` on explicit `$PBOPREFIX$` overrides (`gibraltar` / `gibraltar_assets` instead of `gibraltar\addons\...`). Verify true prefixes via `hemtt utils pbo inspect`.

---

## 3. Geospatial Data, Cesium / Google 3D Tiles & Overture / OSM

### 3.1 IGN PNOA Black Mask Over Gibraltar & Esri Clouds Over Spain
- **Symptom:** Spanish IGN PNOA WMS returns `[0, 0, 0]` black over British Gibraltar; Esri `z=16` has heavy white clouds over Sierra del Algarrobo (west Spain).
- **Root Cause:** Spanish IGN masks non-Spanish territory; Esri `z=16` base imagery is cloudy west of Algeciras Bay.
- **Exact Fix:** Composite cloud-free PNOA (`EPSG:25830`) where `24 < R+G+B < 750`, fall back to Esri elsewhere, and overlay the 8 cloud-free `0.25 m/px` (`z=19`) Esri HD Gibraltar sub-tiles.

### 3.2 Overpass API 406 / 429 / 502 / 504 Outages
- **Symptom:** Public Overpass mirrors frequently fail (`406`, `429`, `502`, `504`, or Unix socket HTML errors).
- **Root Cause:** Rate limiting, User-Agent rejection, and mirror instability.
- **Exact Fix:** Core 24.58 km ingestion uses the official OpenStreetMap API v0.6 (`/api/0.6/map.json`) over a `6×6` grid with custom `User-Agent` and recursive quad-splitting on HTTP 400 (50k-node limit). Outer Strait roads cache cleanly once Overpass succeeds (`gibraltar mod roads`).

### 3.3 Eastside Reclamation Underwater & Tunnels Draped Across Runway/Cliffs
- **Symptom:** 2022–2024 reclaimed Eastside peninsula & Hassan Centenary Terraces sat underwater at `Z = 0`; Kingsway Tunnel drew grey road ribbons across Runway 27.
- **Root Cause:** IGN MDT05 DEM predates reclamation; raw OSM ways mixed `tunnel=yes` / `layer < 0` into surface roads.
- **Exact Fix:** Flood-fill 2026 OSM coastline/buildings onto the DEM (lifting reclaimed land to `+2.8 m`), grade Runway 27 smoothly to `+7.5 m` (dry Kingsway floor `+0.8 m`), and split all `367` tunnel ways out of surface roads.

### 3.4 Cesium ion `Asset 2275207` Endpoint, `REPLACE` Outlier, AABB Inflation, Cache Misses & Ocean Bloat
- **Endpoint `KeyError: 'url'`:** External Google 3D Tiles assets nest the root URL under `ep["options"]["url"]` (not top-level `ep["url"]`). Never forward the Cesium `Bearer` token to `tile.googleapis.com`; propagate Google's `key` and child `session` query params.
- **Half-continent `REPLACE` outlier (`Local Z = [-3.81M, +2.46M] m`):** Removing the `REPLACE` parent-emission fallback when no child intersects the bbox eliminates coarse outlier tiles.
- **Tilted ECEF AABB inflation (`±330 m`):** Transforming the 8 corners of an ECEF-aligned accessor `min`/`max` box inflates local UTM bounds → compute bounds directly from transformed uncompressed `f32` `POSITION` vertices.
- **0% cache reuse across sessions:** Google embeds ephemeral session tokens inside `.glb` URL path segments → hash quantized ECEF `boundingVolume` + `geometricError` (`spatial_tile_id`) instead of URLs.
- **Open-ocean leaf explosion:** Google subdivides flat ocean to `ge = 2.0064 m` → prune branches with `ge <= 500.0` whose bounds + `--land-buffer-m 200.0` contain no IGN DEM cell `> 0.05 m`.
- **2.56 m geoid tilt (EGM2008 vs. EGM96):** Constant geoid offsets tilt the Bay by `2.56 m` (`42.3621 m` SW → `44.9275 m` NE) → use the 5×5 bilinear NGA `egm2008-1` grid in [`/crates/gibraltar_core/src/coords/geoid.rs`](/crates/gibraltar_core/src/coords/geoid.rs).

### 3.5 Overture STAC 404, Microsoft Buildings Gibraltar Gap & OSM JSON `null`s
- **Overture STAC HTTP 404:** `collection.json` item `href`s are already **full absolute HTTPS URLs** — do not prefix with the collection base URL.
- **Microsoft ML Buildings Gibraltar gap:** QuadKey `033113000` (`ms_Spain_033113000.csv.gz`) contains `15,269` buildings in Spanish Bay towns and **`0` inside Gibraltar** due to country-boundary clipping (Overture covers Gibraltar via `2,673` OSM + `60` IGN España).
- **OSM JSON `null` crash:** `#[serde(default)] field: String` fails on explicit JSON `null` (`"name": null`) → deserialize nullable strings as `Option<String>`.

---

## 4. CGAL 6.2 KSR, Stage 3 Facades & Scene Decomposition

### 4.1 `32.5%` Inverted Google 3D Tiles Normals & False Harbor/Airport Cliffs
- **Symptom:** First `scene decompose` run emitted `157` cliff chunks (`8.01M` tris), including `218k` false cliff tris in dead-flat La Línea and Airport cells.
- **Root Cause:** `32.5%` of Google 3D Tiles triangles have downward-facing normals (`nz < 0`), mapping flat backfaces to `~180° > 55°`; photogrammetry noise on harbor quays/containers also exceeds `55°`.
- **Exact Fix:** Fold normals via `normal.z.abs()` and gate cliff candidates on macro DEM slope `>= 35.0°` (`DemGrid::sample_max_slope_deg_radius(..., 6.0)`). Cliffs dropped `157 → 60` chunks (`0` false cliffs in La Línea/Airport). For KSR sampling, flip downward triangles `+Z` only when no mesh exists above them (`max_above <= centroid.z + 0.45`) to preserve real downward overhang soffits.

### 4.2 Road Vehicle Stripping Fragmented Coarse Car Boxes
- **Symptom:** Vehicle unit test stripped only half of a synthetic car box.
- **Root Cause:** 2D `0.75 m` centroid gridding split vertical side triangles into disconnected sub-`1.5 m²` fragments.
- **Exact Fix:** Replaced with 3D quantized vertex-proximity union-find (`0.35 m` weld).

### 4.3 CGAL 6.2 KSR Open Meshes, `lambda = 0.78` Collapse & T-Junctions
- **Symptom:** Initial KSR runs produced `134–345` micro-planes (`closed = false`), or collapsed to `0` polygons (exit code `3`) at `--mode ground --lambda 0.78`, or left `70` unstitched border edges along the bottom cap.
- **Root Cause:** Unscaled `min_region_size = 40` on 80k points; empty `external_nodes` map allowing open sides; aggressive `lambda = 0.78`; unmerged bottom-cap soup halfedges; collinear ring simplification touching vertices of `degree > 2`.
- **Exact Fix:** Populate all 6 `KSP::Face_support` bbox faces (`ZMIN..ZMAX = false`), call `PMP::stitch_borders(mesh)` before `CGAL::is_closed`, skip vertices with `mesh.degree(v) > 2` in `simplify_collinear_ring`, scale `min_region_size = (N * 0.0028).clamp(55, 150)`, and tune defaults to `sample_density = 30.0`, `lambda = 0.50`, `max_distance = 0.40`, `max_angle = 26°`.

### 4.4 CGAL `PMP::is_outward_oriented` Flipped 3/5 Watertight Buildings Inside-Out
- **Symptom:** Watertight KSR buildings rendered with inverted/missing roofs and negative signed volumes (`-2,866` to `-12,055`).
- **Root Cause:** `PMP::is_outward_oriented(mesh)` assumes triangulated faces and fails on closed meshes with concave n-gon faces.
- **Exact Fix:** Compute exact per-connected-component **Gauss Divergence Theorem** signed volume over Newell oriented polygon areas and reverse any component with `signed_vol < 0.0`.

### 4.5 Blind Party Walls vs. Hallucinated Courtyard/Tennis-Court Fins & Missing Courtyard Wings
- **Symptom:** Rowhouses lost hidden party walls; naive wall/skirt synthesis injected `22,000` synthetic points creating double-walls on Ark Royal House and a fin across Prior Park's tennis court; `Ark Royal House` dropped 2 of 3 wings at `k = 2, lambda = 0.62`.
- **Exact Fix:** Use **surgical party-wall closure** (require real overhead roof `>= 35%` / `>= 10` samples AND `< 22%` outward wall coverage within `perp <= 2.4 m`; no unconditional skirts) plus an automatic **footprint-coverage guardrail** (if `upward_projected_area < 0.55 * fp_area_m2`, retry with `k_intersections = 3` and `lambda = (lambda * 0.72).clamp(0.32, 0.38)`).

### 4.6 Stage 3 Facade Detection Glitches, Back-Face Bloat & Protruding Shell Floor Slabs
- **Symptoms:** Tall arched Cathedral windows split across transoms; cobalt-blue door missed; maroon Prior Park shutters classified as plain windows; cornice shadows spawned false openings; hidden `-n` back faces added `+26.5%` tris; `--interior-mode shell` floor slabs bridged across Ark Royal's hollow courtyard and Prior Park's tennis court.
- **Root Causes:** Over-eager vertical valley splitting (`2.85 m / 0.45`), low chroma weight, checking shutters only outside detected bounds, emitting `-n` faces on recessed boxes, and extruding 2D Overture footprints (which omit interior courtyards and include open stepped yards).
- **Exact Fixes:** Raised valley-split threshold (`3.25 m / 0.28`) + `merge_vertical_transom_pairs`, boosted saturated door `chroma_weight` (`0.48`), added internal `22%` flank shutter detection (`63 → 118` shutters), tightened cornice rejection (`v_max > height_m - 0.40`), omitted hidden `-n` back faces (`45,580 → 33,516` tris), and replaced 2D footprint extrusion with an **exact 3D horizontal cross-section slicer** across the watertight CGAL KSR mesh at `z_sample = z_top + 0.45 m`.

---

## 5. Blender 5.2, Arma3ObjectBuilder & `MCP for Blender`

### 5.1 Blender OOM Crash (`17,749` Materials) & Steep-Cliff `70×70` Texture Crush
- **Symptom:** Phase 1 `1.2 GB` `.blend` OOM-crashed on 31 GiB RAM; initial `2048×2048` square single-atlas fix made Dudley Ward Tunnel cliffs look blocky.
- **Root Cause:** 17,749 unmerged materials/images consumed ~25+ GB RAM; packing 651 steep-cliff tiles (`256×512`) into one `2048×2048` square crushed each tile to `70×70 px` (`96.3%` pixel loss).
- **Exact Fix:** Pack **172** `4096×4096` native `16×8` (`256×512` slot, `max_tiles_per_atlas = 128`) chunks + `--exclude-by-default` + compressed `.blend` (`4.38 GiB` fresh-open RSS, 100% native sharpness).

### 5.2 `read_factory_settings(use_empty=True)` & Wrong GLB/JSON Keys Ruined Standalone 49 km Scene
- **Symptom:** Standalone `gibraltar_49km_v0.1.0.blend` opened pitch-black at `(0,0,0)` with `clip_end = 1000 m`, misplaced all 60 Rock cliffs ~18 km into the ocean, left hero buildings unrotated, and caused blurry terrain Z-fighting.
- **Root Cause:** `read_factory_settings(use_empty=True)` wiped World/viewport; script looked up nonexistent `origin_local_utm` instead of `world_origin_zup` and overwrote `cliff_*.glb`'s already-baked object location; read `yaw_deg = 0.0` from `placements_custom.json` instead of `meta["world_transform"]["yaw_deg"]` (nested inside `.facade.json`, causing `KeyError: 'obb_cx'` if accessed at top level).
- **Exact Fix:** Deleted the duplicate script/blend and upgraded canonical [`/scripts/blender/import_world_24km.py`](/scripts/blender/import_world_24km.py) + [`/scripts/blender/preview_phase3.py`](/scripts/blender/preview_phase3.py) in-place on the core origin with `clear_scene()` + `setup_camera_lighting_viewport()`, zero-overlap `48.0 m` ring tiles, untouched `cliff_*.glb` locations, and `meta["world_transform"]` for hero facades.

### 5.3 `bmesh.ops.create_cube` Timeout (>180 s) & O(N²) UV Loop
- **Symptom:** Building 30,809 outer mockup cubes stalled past 180 s.
- **Root Cause:** Per-cube `bmesh.ops.create_cube` overhead plus scanning all accumulated `bm.faces` per cube (`~5.7B` checks).
- **Exact Fix:** Vectorized NumPy array construction + `mesh.{vertices,loops,polygons}.foreach_set` and `uv_layer.data.foreach_set` builds all **52,788 cubes in `< 1.5 s`**.

### 5.4 Blender 5.2 Headless Rendering, Python 3.14, Missing `PIL` & A3OB / MCP Quirks
- **Gray clay headless renders:** `CYCLES` is absent in this Linux Blender 5.2 build and falls back to `BLENDER_WORKBENCH` → explicitly set `scene.render.engine = 'BLENDER_EEVEE'` (headless EGL `< 1 s/frame`, full PBR/AgX).
- **Missing `PIL` & `cp314` ABI mismatch:** Blender 5.2 embeds Python 3.14 without Pillow → install `cp314` wheels with `uv pip install --python /usr/bin/python3.14 --target $HOME/.config/blender/5.2/scripts/modules` and write PNGs via `bpy.data.images.new(...)` + `img.pixels.foreach_set(rgba[::-1].ravel())` + `img.save()`.
- **`a3ob.import_p3d` invisible to collection diff:** `a3ob.import_p3d` spawns its own temporary collection → diff `set(bpy.data.objects)` and `set(bpy.data.collections)` globally, link `lod == "0"` into the target collection, and delete empty temp collections.
- **MCP raycast on excluded collections:** `o.ray_cast` fails with `has no evaluated mesh data` → build `BVHTree.FromPolygons` directly from raw `o.data`.
- **MCP `bpy.context.screen` is `None` after `open_mainfile`:** Split `bpy.ops.wm.open_mainfile` and camera scripting into separate `execute_blender_code` calls and iterate `bpy.data.screens`.
- **Benign headless startup noise:** PipeWire `ALSOFT` error and `bl_pkg/__init__.py` `ModuleNotFoundError: No module named 'cattrs'` are harmless (exit code `0`). Guard `mat.use_nodes = True` for Blender 6.0 deprecation.

---

## 6. Rust `1.100.0`, `xtask`, Git & GitHub Actions CI

- **`parquet 60.2.0` `MetadataFetch` error (`E0277`/`E0382`):** Pass `.load_and_finish(&mut *self, file_size)` (explicit reborrow, not a closure or bare `self`).
- **`rusqlite 0.43.0` `FromSql` for `usize`:** Not implemented → read `r.get::<_, i64>(0)?.max(0) as usize`.
- **`rstar 0.14.0` `E0308`:** `locate_in_envelope_intersecting(env)` takes `AABB` by value, not `&env`.
- **`geo 0.34.0` deprecation:** Use `Triangle::v1()/v2()/v3()` instead of `.0/.1/.2`.
- **`reqwest 0.13.5` missing `.form()`:** Workspace disables `form` feature → percent-encode `application/x-www-form-urlencoded` body directly.
- **Clap 4 digit-boundary mismatch (`fetch24km` / `dem49km`):** Add explicit `#[command(name = "fetch-24km")]` / `#[command(name = "dem-49km")]`.
- **Rust `1.100.0` Clippy (`-D warnings`):** Use `pub(crate)` in binary crates (`unreachable_pub`), `.as_chunks::<N>().0` (`chunks_exact_to_as_chunks`), Edition 2024 `&& let` (`collapsible_if`), and `.is_multiple_of(n)`.
- **Host CLI traps:** `xxd` is not installed (use `od -tx1 -tc -N 16`); system `python3` lacks `numpy`/`pyproj` (use stdlib `struct` or Rust CLI); piping Rust CLI to `head` triggers `Broken pipe (os error 32)`; verify Blender scripts with `python3 -B` + `ast.parse` so `__pycache__` is never created.
- **GitHub push with `.github/workflows/ci.yml`:** Requires `gh` OAuth `'workflow'` scope (`gh auth refresh -s workflow`); always wait for both `ubuntu-24.04` and `windows-2022` CI legs via `gh run watch`.
