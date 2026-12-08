---
name: arma3-mod-build-and-launch
description: >-
  Build the 49.15 km Strait of Gibraltar Arma 3 terrain mod (@gibraltar),
  run gibraltar mod stages (dem-49km, layers, roads, configs, wrp, pack,
  outer-buildings, bench-wrp), troubleshoot rubin/armake2/hemtt PAA errors,
  launch Arma 3 cleanly under Linux Proton without DLC lockouts, inspect RPT
  telemetry, and use tbd_mcp for live in-game QA. Use whenever building,
  debugging, benchmarking, or testing @gibraltar in Arma 3.
---

# Arma 3 Mod Build, Engine Ceilings & Proton Launch

Use this skill for all Phase 4 `@gibraltar` build operations, Arma 3 binary format (`8WVR`/`OPRW v25`/P3D/PAA/PBO) debugging, and live Linux/Proton playtesting. All declarative terrain settings live in `gibraltar.toml`; machine-local tool overrides live in `.env` (never read or print `.env`).

## 1. End-to-End Native Linux Build Sequence

Run from the repository root with bounded Cargo concurrency (`CARGO_BUILD_JOBS=4`):

```bash
# Build release CLI once
CARGO_BUILD_JOBS=4 cargo build --locked --release -p gibraltar_cli

# 1. Cache outer 49.15 km Strait buildings (Ceuta, Tarifa, Morocco) from Overture Maps
./target/release/gibraltar mod outer-buildings

# 2. Export heroes, authored P3Ds, 60 Rock cliffs, and ~128 instanced 49.15 km OBB mockup archetypes
./target/release/gibraltar blender export-p3ds

# 3. Full 6-stage mod build (or run stages individually below)
./target/release/gibraltar mod build --link-arma3

# Granular stages (useful when iterating on one layer):
./target/release/gibraltar mod dem-49km        # Stage 1: 16384x16384 @ 3.0m DEM + bathymetry
./target/release/gibraltar mod layers          # Stage 2: 13x13 PNOA+Esri+HD sat/mask PNGs + RVMATs + PAAs
./target/release/gibraltar mod roads           # Stage 3: core + Overpass Strait roads.shp + roadslib.cfg
./target/release/gibraltar mod configs         # Stage 4: config.cpp, Land_* classes, names.hpp, mod.cpp
./target/release/gibraltar mod wrp             # Stage 5: streaming 8WVR world assembly
./target/release/gibraltar mod pack --force --link-arma3  # Stage 6: rubin P3D/WRP + peak cap + rapify + PBOs

# Synthetic 8192x8192 WRP binarization stress benchmark
./target/release/gibraltar mod bench-wrp --max-tiers 2
```

If `rubin` is not on `PATH` and `GIBRALTAR_RUBIN_BIN` is not yet configured in `.env`, pass `GIBRALTAR_RUBIN_BIN=/path/to/rubin` in the command environment (or configure it in `.env`).

## 2. Hard-Won Arma 3 Engine & Toolchain Invariants

Never violate or silently relax these constraints:

- **Locked Grid Spec — `16384 × 16384 @ 3.0 m` (`49.152 km`, `lx = 1024`, `layer_cell = 48.0 m`, `ratio = 16`)**:
  - Empirical `arma3_x64.exe` ceiling is **`16384 × 16384`** (`18 s` load, `6.12 GiB` RSS). **`32768 × 32768`** hangs permanently in `rvMain` at `24.05 GiB` RSS (signed `int16` wrap / `ratio = 32` wall) and overflows `ru_bin`'s `u32` LZO input length (`2^32` wraps to `0`).
  - Never silently downgrade the grid resolution without explicit user approval.
- **Mandatory `OPRW v25` `peaks` Capping (`cap_oprw_peaks`)**:
  - `rubin` emits every raw 8-neighbor heightfield maximum (`77,806–109,093` peaks). Arma 3 runs an $O(N^2)$ pairwise distance loop over `peaks` on `rvMain`, causing a 15+ minute infinite load freeze with 0 disk I/O.
  - Always cap binarized `OPRW v25` peaks to **`250–350`** prominent summits (`>= 20 m`, `min_dist = 600 m` on 49.15 km Gibraltar) — drops load time to **`18–21 s`**.
- **Hard PBO Size Limit = `2.0 GiB`**: Arma 3's `FileBank` uses signed 32-bit offsets. Split layer PBOs if approaching `2.0 GiB`.
- **`float32` World Precision**: `0–65.5 km` has `<= 3.9 mm` ULP (Gibraltar `49.15 km` is jitter-free). Past `131 km` (`15.6 mm` ULP, observed on the `229.4 km` Cyprus PoC) subtle vertex jitter appears.
- **Layer `.rvmat` Shaders Required by `rubin`**:
  - Must declare `PixelShaderID = "TerrainX"; VertexShaderID = "Terrain";` (`vertex_shader == 0xd`). Using `NormalMapDiffuse` causes `rubin` to fail with `no usable layer mask (binarize crashes on this material)`.
- **`hemtt utils paa convert` Overwrite Refusal**:
  - `hemtt utils paa convert` fails silently (empty stderr) if the destination `.paa` already exists. Always delete existing target `.paa` files before converting.
- **Asset Texture Freshness**:
  - `mod pack` must convert all `.png`s under `build/src/gibraltar_assets/` (including `gibraltar_palette_co.png`) to `.paa` before copying into `build/bin/gibraltar_assets/` and running `rubin -texheader`.
- **Coastal Bathymetry (No `Z = 0.0` Sea Vertices)**:
  - Leaving sea vertices at exact `Z = 0.0` causes checkerboard water z-fighting and painted ships bleeding through waves. Maintain smooth offshore bathymetry (`-0.8 m` shoreline → `-6.0 m @ 30 m` → `-45.0 m` offshore) and uniform offshore ocean RGB `(10, 24, 44)`.
- **Runway 27 Deck = `+7.5 m` (Arma 3 Fixed `Z = 0` Water Plane)**:
  - Keeps Kingsway Airport Tunnel dry at `+0.8 m` (`6.7 m` clearance).
- **Road Shapefile & Stutter Prevention**:
  - Every `roads.shp` X coordinate requires `+200,000.0 m` false easting (`arma3_false_easting_m`), `.dbf` integer fields `ID` and `ORDER`, and matching `roadslib.cfg` (`Road0001..Road0005`).
  - Filter strictly to drivable road classes (drop `service`/`pedestrian`/`track`/`footway`/`path`) and RDP-simplify (`1.2 m`) to prevent `No more slot to add roadlink connection` movement stutters.
- **Object Placement Height, Scale & Yaw Convention**:
  - Static WRP buildings **must use `scale = 1.0`** (non-1.0 scaling on WRP `house` models breaks PhysX `Geometry`/`Fire`/`Roadway` collisions).
  - Custom P3Ds set Geometry LOD property `autocenter = 0` (`class = house`, `map = house`, `canocclude = 1`, `dammage = no`) and explicit `a3ob_mass = 50000.0` so WRP `Y` anchors directly to local `(0, 0, 0)`.
  - Instanced mockup archetypes (`arch_{s}x{l}_h{h}_c{v}.p3d`, `~128` P3Ds, `<= 38 m` max span) are **roof-anchored** (`Z ∈ [-ht, 0]`, `Roadway` at `Z = 0`), placed at `Y = z_ground_top + h`, `scale = 1.0`, clockwise `8WVR` yaw `wrp_yaw_deg = (-deg(eff_yaw)) % 360`, and `world_space = true` (bypassing the `(+14496, +24576)` core shift).
  - Vanilla `plants_f.pbo` trees use `autocenter = 1`, so WRP `Y = ground_z + boundingCenterY * scale` (exact ODOL v73 values live in `gibraltar.toml` under `[world_49km.biomes.*]`). Both core and outer trees are excluded from placed building footprints via `building_blocked_8m`.
  - Pre-rotating hero/authored P3Ds in Blender lets WRP placements use identity yaw (`yaw_deg = 0.0`).
- **Arma 3 HDR Albedo Calibration (Anti-Blowout)**:
  - Satellite layers: `gain = 0.72, gamma = 1.12, saturation = 0.92`; RVMAT `ambient/diffuse = 0.75, forcedDiffuse = 0.0`.
  - Building palettes: `gain = 0.64, gamma = 1.15, max_v = 178`. Cliffs: `gain = 0.68, gamma = 1.12`.
- **Config Trap Fixes**:
  - `class Grid: Grid` must define `Zoom1`..`Zoom3` with numeric `zoomMax = 1000000` (never `1e30`, which `armake2` rapifies as a string).
  - Every `SecondaryAirports` subclass must include `ilsTaxiIn[] = {}; ilsTaxiOff[] = {};` to avoid blocking startup popups.
  - Every custom building P3D needs a matching `Land_<p3d_stem>` class in `gibraltar_assets/config.cpp` (deduplicated per unique model stem) to avoid `house, config class missing` RPT spam.
- **Draw-Call, Span & Streaming Discipline**:
  - Keep every static building model span `<= 38 m` (well under Arma 3's `50 m` visibility/culling/PhysX threshold) and share a compact catalog of `~128` instanced `6-LOD` archetypes (`LOD 1`, `ShadowVolume 0`, `Geometry` + `a3ob_mass`, `Fire`, `View`, `Roadway`) referencing one shared `gibraltar_palette_co.paa` (`52 MB` `gibraltar_assets.pbo`, `0.39 s` `rubin` binarization).
  - **Layer RVMAT `TexGen` Invariant (`Zero-Hitch lPGCl`):** In `data/layers/p_*.rvmat`, reserve `uvSource = "worldPos"` strictly for `TexGen3` (`Stage0` satmap) and `TexGen4` (`Stage1` mask). Always use `uvSource = "tex"` on `TexGen0` (`Stage2` CDT), `TexGen1` (`Stage3/5/7/9` `*_nopx.paa`), and `TexGen2` (`Stage4/6/8/10` `*_co.paa`) — putting `worldPos` on `TexGen0` triggers a `250×–435×` slower `lPGCl` / `lDGCJ` (`tccci`) CPU stall at every `LandGrid` cell boundary (`60–189 ms` spikes).
  - Under Linux Proton, pass external mods outside `$ARMA3` in `-mod=` using Windows `Z:\...` backslash paths (Unix `/...` paths are silently ignored by `arma3_x64.exe`).

## 3. Live Arma 3 Linux/Proton Launch & RPT Verification

Always `cd "$ARMA3"` and export **both** `SteamAppId=107410` and `SteamGameId=107410`. Omitting `cd` or `SteamGameId` breaks SteamAPI initialization and triggers a false `PURCHASE` DLC lock on `@gibraltar` in Eden Editor:

```bash
ARMA3="$HOME/.local/share/Steam/steamapps/common/Arma 3"
PROTON="$HOME/.local/share/Steam/compatibilitytools.d/GE-Proton11-7-arma/proton"
DEFORMER="$HOME/.local/share/Steam/steamapps/workshop/content/107410/2822758266"

cd "$ARMA3"
STEAM_COMPAT_CLIENT_INSTALL_PATH="$HOME/.local/share/Steam" \
STEAM_COMPAT_DATA_PATH="$HOME/.local/share/Steam/steamapps/compatdata/107410" \
SteamAppId=107410 \
SteamGameId=107410 \
"$PROTON" run "$ARMA3/arma3_x64.exe" -noSplash -skipIntro -world=gibraltar \
  -mod="@gibraltar;$DEFORMER"
```

### Verification Checklist After Launch
1. Inspect the newest `.rpt` under `$HOME/.local/share/Steam/steamapps/compatdata/107410/pfx/drive_c/users/steamuser/AppData/Local/Arma 3/`:
   - `Detected number of DLCs: 24` (confirms SteamAPI attached cleanly).
   - Load duration `~18–25 s` (if stuck >60 s at 100% CPU / 0 I/O, verify `cap_oprw_peaks` ran).
   - Zero `house, config class missing`, zero `No entry` popups, minimal `roadlink` warnings.
2. Check memory footprint: `grep -E 'VmRSS|VmPeak' /proc/$(pgrep -f arma3_x64.exe)/status` (baseline: `~6.12 GiB` RSS).
3. If using `tbd_mcp` (`127.0.0.1:19833`) for live automated inspection:
   - Use `editor_inspect_zone` for terrain sampling in 3DEN (heavy `eval_sqf` loops time out).
   - For MP missions without a SP player slot, use `start_mp_preview` + `lobby_continue`.
   - Always convert ASL coordinates with `ASLToAGL` before calling `camSetTarget`.

## 4. Reference Pointers

- Full command & flag list: `documentation/reference/cli_and_commands.md`
- Complete Arma 3 bug catalog: `documentation/reference/bugs_and_troubleshooting.md`
- Benchmarks & open gaps: `documentation/reference/decisions_and_benchmarks.md`
