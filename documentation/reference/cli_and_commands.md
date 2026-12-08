**Status:** live

# CLI, Toolchain & Configuration Reference

Complete command surface verified against [`/crates/gibraltar_cli/src/cli/mod.rs`](/crates/gibraltar_cli/src/cli/mod.rs), [`/tools/xtask/src/main.rs`](/tools/xtask/src/main.rs), and [`/gibraltar.toml`](/gibraltar.toml). Always run Cargo commands from the repository root with `CARGO_BUILD_JOBS=4 RUST_TEST_THREADS=4`.

---

## 1. `gibraltar` CLI Global Flags

```bash
CARGO_BUILD_JOBS=4 cargo build --locked --release -p gibraltar_cli
./target/release/gibraltar [--workspace <PATH>] [--config <PATH>] <COMMAND>
```

- `--workspace <PATH>`: Override auto-discovery of [`.repository_root`](/.repository_root).
- `--config <PATH>`: Override `<workspace>/gibraltar.toml`.

### `gibraltar data` — Base 24.58 km Core Data

| Command | Flags & Defaults | Purpose |
|---|---|---|
| `gibraltar data fetch-24km` | `--export-asc` (`false`), `--force` (`false`), `--skip-sat` (`false`) | Fetch 6×6 OSM v0.6 grid, IGN MDT05 DEM (8192×8192 @ 3.0 m, slope-preserving + 2026 reclamation lift + `+7.5 m` runway deck), and Esri z16/z19 satellite mosaics. |

### `gibraltar tiles` — Phase 1/1B Google Photorealistic 3D Tiles

| Command | Flags & Defaults | Purpose |
|---|---|---|
| `gibraltar tiles inspect` | `--asset-id <u64>` (`2275207`), `--max-geometric-error <f64>` (`0.0`), `--bbox <min_e,min_n,max_e,max_n>`, `--concurrency <usize>` (`16`), `--land-buffer-m <f64>` (`200.0`) | Metadata-only 3D Tileset traversal and LOD histogram (zero `.glb` downloads). |
| `gibraltar tiles fetch` | Same as `inspect` plus `--x-offset`, `--y-offset`, `--z-offset` (`0.0`), `--force-transform` (`false`) | Download, cache (`spatial_tile_id`), align ECEF+EGM2008 → local `EPSG:25830`, and merge 512 m Blender chunks. Requires `CESIUM_ION_TOKEN` in `.env`. |
| `gibraltar tiles merge` | `--atlas-px <u32>` (`4096`), `--max-tiles-per-atlas <usize>` (`128`) | Rebuild native-res `16×8` (`256×512` slot) single-atlas Blender chunks offline (0 Cesium quota). |
| `gibraltar tiles verify` | *(none)* | Audit aligned GLB bounds, Draco/RTC counts, sea median Z, Rock peak, and per-HD-sub-tile counts vs IGN DEM. |

### `gibraltar entities` — Phase 2 Canonical GERS Registry

| Command | Flags & Defaults | Purpose |
|---|---|---|
| `gibraltar entities ingest` | `--overture-release <STR>` (`2026-11-18.0`), `--scope <gibraltar\|full24km>` (`gibraltar`), `--force-refresh` (`false`) | Download & cache Overture Maps HTTPS Range GeoParquet (6 layers), Microsoft ML Buildings QuadKey `033113000`, and local 2026 OSM. |
| `gibraltar entities conflate` | `--overture-release <STR>`, `--scope <gibraltar\|full24km>` (`gibraltar`), `--force-refresh` (`false`) | Run 5-stage `bevy_ecs` 3-tier GERS conflation and persist WAL SQLite `data/gibraltar_world.db`. |
| `gibraltar entities report` | *(none)* | Print entity counts, ID authorities, provenance tiers, conflicts, and top 20 landmarks with exact GERS UUIDs. |

### `gibraltar buildings` — Phase 3 Clipping, CGAL KSR & Stage 3 Facades

| Command | Flags & Defaults | Purpose |
|---|---|---|
| `gibraltar buildings clip` | `--scope <gibraltar\|full24km>` (`gibraltar`), `--ids <CSV>`, `--cell <cx,cy>`, `--buffer-m <f64>` (`1.5`), `--atlas-px <u32>` (`4096`), `--max-buildings <usize>`, `--force`, `--no-parts-merge` | Clip aligned Google 3D Tiles per building, rebase to OBB axes at `(0,0,0)`, pack single atlas, and write measured photogrammetry roof/eave heights into SQLite. |
| `gibraltar buildings reconstruct` | `--scope`, `--benchmark-5`, `--ids <CSV>`, `--cell <cx,cy>`, `--max-buildings`, `--sample-density` (`30.0`), `--max-distance` (`0.40`), `--max-angle` (`26.0`), `--min-region-size` (`90`), `--angle-tolerance` (`8.0`), `--max-offset` (`0.20`), `--k-intersections` (`2`), `--lambda` (`0.50`), `--mode <auto\|ground\|closed>` (`auto`), `--reorient-bbox`, `--keep-samples`, `--force`, `--timeout-secs` (`60`) | Sample clutter-filtered oriented point cloud, run [`/native/cgal_ksr/`](/native/cgal_ksr/README.md) for watertight shells, and transfer trimmed-median RGB colors & semantic classes. |
| `gibraltar buildings facades` | `--scope`, `--benchmark-5`, `--ids <CSV>`, `--cell <cx,cy>`, `--max-buildings`, `--px-per-m` (`24.0`), `--interior-mode <recessed\|shell>` (`recessed`), `--wall-thickness` (`0.30`), `--recess-depth` (`0.20`), `--procedural-fallback` (`false`), `--export-ortho` (`false`), `--force` | Orthographic wall projection, illumination-invariant opening/shutter detection, earcut hole-punching, 3D modular stamping, stair stepping, and optional enterable 3D-sliced floor slabs + hinged `door_N` nodes. |
| `gibraltar buildings inspect` | `<QUERY>`, `--limit <usize>` (`10`) | Inspect canonical entity metadata, OBB, heights, and Phase 3 extraction/KSR/facade/asset status by GERS UUID/prefix or name. |

### `gibraltar assets` — Authored P3Ds & Reusable Archetypes

| Command | Flags & Defaults | Purpose |
|---|---|---|
| `gibraltar assets register` | `--entity <ID_OR_NAME>`, `--p3d <PATH>`, `--blend <PATH>`, `--archetype <ID>`, `--status <extracted\|in_progress\|authored_p3d\|archetype_assigned\|verified>` (`authored_p3d`), `--dx`/`--dy`/`--dz`/`--dyaw` (`0.0`), `--scale` (`1.0`), `--notes <STR>` | Register a hand-authored `.p3d`/`.blend` asset against a canonical GERS entity in SQLite. |
| `gibraltar assets archetype-add` | `--id <ID>`, `--name <NAME>`, `--category <STR>` (`building`), `--p3d <PATH>`, `--blend <PATH>`, `--width-m`, `--length-m`, `--height-m`, `--lod-json` (`{}`) | Upsert a reusable archetype in `asset_archetypes`. |
| `gibraltar assets assign-archetype` | `--archetype <ID>`, `--entities <CSV>` | Assign an existing archetype to one or more canonical entities. |
| `gibraltar assets list` | `--status <STR>`, `--archetype <ID>`, `--limit <usize>` (`40`) | List registered archetypes and entity asset assignments. |

### `gibraltar scene` — Phase 3 Scene Decomposition

| Command | Flags & Defaults | Purpose |
|---|---|---|
| `gibraltar scene decompose` | `--scope`, `--cell <cx,cy>`, `--layers <all\|vehicles,trees,infra,cliffs>` (`all`), `--road-buffer-m` (`0.5`), `--tree-min-height-m` (`1.8`), `--shrub-min-height-m` (`0.8`), `--cliff-slope-deg` (`55.0`), `--cliff-min-area-m2` (`25.0`), `--cliff-min-span-m` (`3.0`), `--emit-bare-ground` (`false`) | Strip road vehicles (`0.35 m` 3D weld), extract CHM trees/shrubs, segment linear infrastructure, and isolate DEM-gated (`>= 35°`) `>55°` Rock cliffs per `512 m` cell. |
| `gibraltar scene report` | *(none)* | Full Phase 3 report (extractions, KSR, facades, measured heights, archetypes, vehicles, vegetation, infra, cliffs, bare-ground DEM delta). |

### `gibraltar mod` — Phase 4 49.15 km `@gibraltar` Build, Workshop & Benchmarks

| Command | Flags & Defaults | Purpose |
|---|---|---|
| `gibraltar mod build` | `--force`, `--link-arma3` | Full 6-stage build (`dem-49km` → `layers` → `roads` → `configs` → `wrp` → `pack`). |
| `gibraltar mod dem-49km` | `--force` | Stage 1: Copernicus GLO-30 + feathered HD Gibraltar core DEM (`16384×16384 @ 3.0 m`) + coastal bathymetry (`gibraltar_49km_su.f32`). |
| `gibraltar mod layers` | `--force` | Stage 2: 13×13 cloud-free PNOA + Esri + HD Gibraltar sat/mask PNGs, `TerrainX`/`Terrain` `.rvmat`s, overview maps, parallel `.paa` conversion. |
| `gibraltar mod roads` | `--force` | Stage 3: Core + Overpass outer-Strait drivable roads shapefile (`+200,000 m` false easting) + `roadslib.cfg`. |
| `gibraltar mod configs` | *(none)* | Stage 4: Render `gibraltar_assets/config.cpp` (`Land_*` classes), `gibraltar/config.cpp`, `names.hpp`, and enriched `mod.cpp`. |
| `gibraltar mod wrp` | *(none)* | Stage 5: Stream-write `gibraltar.wrp` (`8WVR`) with custom P3Ds (`world_space` + core-shifted) and core/outer trees. |
| `gibraltar mod pack` | `--force`, `--link-arma3` | Stage 6: Convert asset PNGs→PAAs, binarize P3Ds & WRP via `rubin`, cap `OPRW v25` peaks (`300`), rapify & pack PBOs via `armake2`. |
| `gibraltar mod outer-buildings` | `--force` | Fetch & cache outer 49.15 km Strait buildings (Ceuta, Tarifa, Morocco) from Overture Maps (`data/source/strait_outer_buildings.json`). |
| `gibraltar mod publish-prep` | *(none)* | Stage `build/hemtt_workshop/`, sign PBOs (`keys/*.bikey`, `*.bisign`), and run `hemtt publish --no-bin --no-rap --no-archive --dry-run`. |
| `gibraltar mod publish` | `--dry-run`, `-y`/`--yes` | Stage & publish/update unlisted Steam Workshop item `3852441974` via `hemtt` (requires running, logged-in Steam client). |
| `gibraltar mod bench-wrp` | `--compare-binarize`, `--max-tiers <usize>` | Run synthetic `8192×8192` WRP binarization benchmarks (`2M`–`20.76M` objects) into `.workstation/scratch/benchmarks/`. |

### `gibraltar blender` — Parameterized Blender 5.2 Orchestration

| Command | Flags & Defaults | Purpose |
|---|---|---|
| `gibraltar blender export-p3ds` | `--background` (`true`) | Export heroes, authored P3Ds, 60 Rock cliffs, and 49.15 km OBB mockup cube cells + `build/placements_custom.json`. |
| `gibraltar blender author-building` | `--entity <ID_OR_NAME>`, `--background` (`false`) | Open canonical building squared on `(0,0,0)` OBB axes with photogrammetry, KSR, guides, and 4 starter A3OB LODs. |
| `gibraltar blender import-world` | `--background` (`true`), `--output-blend <PATH>` | Build canonical 49.15 km `blend/gibraltar_24km.blend` (8 HD + 16 Bay + 133 outer ring tiles, tunnels, roads, buildings, OBB mockups). |
| `gibraltar blender import-tiles` | `--background` (`false`), `--blend-file <PATH>` | Import 172 native-res 4K Google 3D Tiles chunks into `Reference_Google_3D` (excluded by default). |
| `gibraltar blender preview-phase3` | `--background` (`false`), `--blend-file <PATH>` | Sync 60 cliffs, 5 rotated Stage-3 hero facades, 42,844 trees, 12,650 infra segments, and authored `.p3d`s into world `.blend`. |
| `gibraltar blender compare-ksr` | `--background` (`false`) | Build/render side-by-side CGAL KSR vs raw photogrammetry comparison scene (`blend/ksr_benchmark_5.blend`). |
| `gibraltar blender compare-facades` | `--background` (`false`) | Build/render 3-way Raw / KSR / Stage 3 facade comparison & shell cutaway scene (`blend/stage3_benchmark_5.blend`). |

---

## 2. `cargo xtask` Governance Commands

```bash
CARGO_BUILD_JOBS=4 RUST_TEST_THREADS=4 cargo xtask check all           # fmt -> clippy -> test -> 11 laws -> code-map
CARGO_BUILD_JOBS=4 cargo xtask check fmt                               # cargo fmt --all -- --check
CARGO_BUILD_JOBS=4 cargo xtask check clippy                            # clippy --locked --all-targets --workspace -- -D warnings
CARGO_BUILD_JOBS=4 RUST_TEST_THREADS=4 cargo xtask check test          # cargo test --locked --workspace
CARGO_BUILD_JOBS=4 cargo xtask check laws [--only <law1> <law2> ...]   # run all or selected static laws
CARGO_BUILD_JOBS=4 cargo xtask check code-map                          # verify code_map.md matches workspace
CARGO_BUILD_JOBS=4 cargo xtask code-map                                # regenerate /documentation/architecture/code_map.md
CARGO_BUILD_JOBS=4 cargo xtask install-hooks                           # install .git/hooks/pre-commit (fmt + laws + code-map)
```

---

## 3. External Tool Commands

### Native CGAL 6.2 KSR Worker (`native/cgal_ksr`)
```bash
cmake -S native/cgal_ksr -B native/cgal_ksr/build -G Ninja -DCMAKE_BUILD_TYPE=Release
cmake --build native/cgal_ksr/build -j4
./native/cgal_ksr/build/cgal_ksr --help
# Flags: --input <ply> --output-obj <obj> --output-meta <json>
#        --max-distance 0.40 --max-angle 26.0 --min-region-size 90 --angle-tolerance 8.0
#        --max-offset 0.20 --k-intersections 2 --lambda 0.50 --mode ground|closed
#        [--reorient-bbox] [--no-axis-symmetry] [--no-merge]
```

### Arma 3 Build & Inspection Tools (`rubin`, `armake2`, `hemtt`)
```bash
# Always unlink target .paa first — hemtt refuses to overwrite existing .paa files
rm -f out.paa && hemtt utils paa convert in.png out.paa

# Binarize MLOD P3Ds -> ODOL v75 (unencrypted + PhysX)
rubin -pdrive=build/src -noencrypt -always build/src/gibraltar_assets build/bin/gibraltar_assets "*.p3d"

# Binarize 8WVR -> OPRW v25 (requires TerrainX/Terrain RVMATs; follow with cap_oprw_peaks!)
rubin -pdrive=build/src -textures=build/bin -addon=build/src/gibraltar_assets -always -v build/src/gibraltar build/bin/gibraltar "*.wrp"

# Generate texHeaders.bin (0DHT)
rubin -texheader build/bin/gibraltar build/bin/gibraltar

# Rapify configs/RVMATs & pack/inspect PBOs
armake2 rapify -f -i build/src/gibraltar build/src/gibraltar/config.cpp build/bin/gibraltar/config.bin
armake2 pack -f -e prefix=gibraltar build/bin/gibraltar build/@gibraltar/addons/gibraltar.pbo
hemtt utils pbo inspect build/hemtt_workshop/.hemttout/release/addons/gibraltar_gibraltar.pbo
armake2 inspect build/@gibraltar/addons/gibraltar.pbo

# Inspect binary MLOD header without xxd
od -tx1 -tc -N 16 assets/p3d/buildings/bldg_f9f894a7-9082-4d40-b0ea-43ed86e157d8.p3d
```

### Live Arma 3 Linux / Proton Launch & RPT Diagnostics
```bash
ARMA3="$HOME/.local/share/Steam/steamapps/common/Arma 3"
PROTON="$HOME/.local/share/Steam/compatibilitytools.d/GE-Proton11-7-arma/proton"
DEFORMER="$HOME/.local/share/Steam/steamapps/workshop/content/107410/2822758266"

# Both cd "$ARMA3" and SteamAppId + SteamGameId are mandatory for SteamAPI attachment
cd "$ARMA3"
STEAM_COMPAT_CLIENT_INSTALL_PATH="$HOME/.local/share/Steam" \
STEAM_COMPAT_DATA_PATH="$HOME/.local/share/Steam/steamapps/compatdata/107410" \
SteamAppId=107410 \
SteamGameId=107410 \
"$PROTON" run "$ARMA3/arma3_x64.exe" -noSplash -skipIntro -world=gibraltar \
  -mod="@gibraltar;$DEFORMER"

# Check live RSS and newest RPT log
grep -E 'VmRSS|VmPeak' "/proc/$(pgrep -f arma3_x64.exe)/status"
ls -t "$HOME/.local/share/Steam/steamapps/compatdata/107410/pfx/drive_c/users/steamuser/AppData/Local/Arma 3"/*.rpt | head -n 1
```

### Blender 5.2 Setup & Bytecode-Clean Script Verification
```bash
# Install cp314 wheels for Blender 5.2 embedded Python 3.14
uv pip install --python /usr/bin/python3.14 --reinstall \
  --target "$HOME/.config/blender/5.2/scripts/modules" numpy requests

# Verify all /scripts/blender/*.py parse cleanly without generating __pycache__
python3 -B -c "import ast, pathlib; [ast.parse(p.read_text(), filename=str(p)) for p in sorted(pathlib.Path('scripts/blender').glob('*.py'))]; print('AST OK')"
```

---

## 4. Legacy Python → Current Rust CLI Migration Map

Early exploratory scripts from initial map setup were either converted to Rust or moved & parameterized under [`/scripts/blender/`](/scripts/README.md):

| Legacy Script | Current Replacement |
|---|---|
| `scripts/fetch_gibraltar_24km.py` | `gibraltar data fetch-24km` |
| `scripts/build_arma3_mod.py` | `gibraltar mod build` (`dem-49km`, `layers`, `roads`, `configs`, `wrp`, `pack`) |
| `scripts/bench_wrp_8192.py` | `gibraltar mod bench-wrp` |
| `scripts/fetch_gibraltar.py`, `scripts/import_blender.py` | Removed (superseded 8.19 km prototype) |
| `scripts/export_world_49km_blend.py` | Removed (superseded by canonical 49.15 km `import_world_24km.py`) |
| `scripts/export_mod_p3ds.py` | [`/scripts/blender/export_mod_p3ds.py`](/scripts/blender/export_mod_p3ds.py) via `gibraltar blender export-p3ds` |
| `scripts/author_building.py` | [`/scripts/blender/author_building.py`](/scripts/blender/author_building.py) via `gibraltar blender author-building` |
| `scripts/import_blender_24km.py` | [`/scripts/blender/import_world_24km.py`](/scripts/blender/import_world_24km.py) via `gibraltar blender import-world` |
| `scripts/import_google_3d_tiles.py` | [`/scripts/blender/import_google_3d_tiles.py`](/scripts/blender/import_google_3d_tiles.py) via `gibraltar blender import-tiles` |
| `scripts/preview_phase3_in_world.py` | [`/scripts/blender/preview_phase3.py`](/scripts/blender/preview_phase3.py) via `gibraltar blender preview-phase3` |
| `scripts/compare_ksr_buildings.py` | [`/scripts/blender/compare_ksr.py`](/scripts/blender/compare_ksr.py) via `gibraltar blender compare-ksr` |
| `scripts/compare_stage3_facades.py` | [`/scripts/blender/compare_facades.py`](/scripts/blender/compare_facades.py) via `gibraltar blender compare-facades` |
| `scripts/eden_camera_nav.py` | [`/scripts/blender/eden_camera_nav.py`](/scripts/blender/eden_camera_nav.py) (Blender GUI add-on) |
| `tools/cgal_ksr/` | [`/native/cgal_ksr/`](/native/cgal_ksr/README.md) |
| `cyprus_poc/` | `.workstation/experiments/cyprus_poc/` (gitignored) |

---

## 5. Environment Variables & Key `gibraltar.toml` Constants

### `.env` Variables (Template: [`/.env.example`](/.env.example), Read Exclusively by [`/crates/gibraltar_core/src/config/env.rs`](/crates/gibraltar_core/src/config/env.rs))

| Variable | Required For | Default / Fallback |
|---|---|---|
| `CESIUM_ION_TOKEN` | `gibraltar tiles inspect\|fetch` | *(none; required for Cesium ion Asset `2275207`)* |
| `GIBRALTAR_RUBIN_BIN` | `gibraltar mod pack\|build\|bench-wrp` | `rubin` on `PATH` |
| `GIBRALTAR_HEMTT_BIN` | `gibraltar mod layers\|pack\|publish*` | `hemtt` on `PATH` |
| `GIBRALTAR_ARMAKE2_BIN` | `gibraltar mod pack\|build` | `armake2` on `PATH` |
| `GIBRALTAR_BLENDER_BIN` | `gibraltar blender ...` | `blender` on `PATH` |
| `GIBRALTAR_BLENDER_MODULES` | Optional `PYTHONPATH` for Blender 5.2 modules | *(unset)* |
| `GIBRALTAR_CGAL_KSR_BIN` | `gibraltar buildings reconstruct` | `native/cgal_ksr/build/cgal_ksr` |
| `GIBRALTAR_ARMA3_DIR` | `--link-arma3` symlink target | *(unset)* |
| `GIBRALTAR_WINE64_BIN`, `GIBRALTAR_WINE_PREFIX`, `GIBRALTAR_BINARIZE_EXE` | `gibraltar mod bench-wrp --compare-binarize` | *(optional Wine benchmark comparison)* |

### Core `gibraltar.toml` Constants

| Domain | Key Settings |
|---|---|
| 24.58 km HD Core | `EPSG:25830`, origin `(270000, 3993500)`, `8192×8192 @ 3.0 m`, 8 HD sub-tiles `0.25 m/px` (`z19`), reclamation `+2.8 m`, Runway 27 `+7.5 m`, Kingsway floor `+0.8 m` |
| 49.15 km Strait World | `16384×16384 @ 3.0 m`, shift `(+14496, +24576)`, `land_range = 1024`, `sat_res = 2.0 m`, `13×13` `2048 px` tiles (`step = 1920 px`), `feather_ramp_px = 50`, `max_oprw_peaks = 300` (`min_peak_dist_m = 600`), `arma3_false_easting_m = 200000`, HDR `0.72 / 1.12 / 0.92`, `outer_trees_target = 90000` |
| Blender & Mockups | `a3ob_module = "bl_ext.user_default.Arma3ObjectBuilder"`, P3D HDR `0.64 / 1.15 / max_v=178`, cliff LODs `[2400, 600, 160]`, skyline `200 m / 25`, mockups `250 m / 40` |
| Steam Workshop | `version = "0.1.0"`, `prefix = "gibraltar"`, `visibility = "unlisted"`, `publishedid = 3852441974` ([`/workshop/meta.cpp`](/workshop/meta.cpp)) |
