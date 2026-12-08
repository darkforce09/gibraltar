---
name: blender-5-gibraltar-authoring
description: >-
  Rebuild the canonical 49.15 km blend/gibraltar_24km.blend scene, run
  gibraltar blender tasks (import-world, import-tiles, preview-phase3,
  export-p3ds, author-building, compare-ksr, compare-facades), author/export
  Arma 3 MLOD P3Ds with Arma3ObjectBuilder v2.5.1, use eden_camera_nav.py, and
  run headless Blender 5.2 or live MCP for Blender audits. Use whenever editing
  scripts/blender/*.py, rebuilding .blend files, or inspecting scenes in Blender.
---

# Blender 5.2, Arma3ObjectBuilder & Canonical 49.15 km Scene Workflows

All Blender Python scripts live strictly in `scripts/blender/` (enforced by `no-duplicate-tooling`), contain **zero hardcoded machine paths**, and load parameters from `gibraltar.toml` + `.gibraltar/tmp/blender_<task>.json` via `scripts/blender/_config.py`.

## 1. Canonical 3-Stage 49.15 km Scene Rebuild (`blend/gibraltar_24km.blend`)

Never create duplicate standalone `.blend` scene pipelines — upgrade and rebuild the single canonical `blend/gibraltar_24km.blend` in-place via Rust CLI:

```bash
CARGO_BUILD_JOBS=4 cargo build --locked --release -p gibraltar_cli

# Optional first: populate data/source/strait_outer_roads.json if missing
./target/release/gibraltar mod roads

# Stage 1 (~17 s): 8 HD Gibraltar tiles + 16 Bay tiles + 133 outer 49.15 km ring tiles + tunnels + roads + buildings + 49.15 km OBB mockups
./target/release/gibraltar blender import-world

# Stage 2 (~38 s): 172 native-res 4K Google Photorealistic 3D Tiles chunks (excluded by default -> ~4.4 GiB RSS)
./target/release/gibraltar blender import-tiles --background --blend-file blend/gibraltar_24km.blend

# Stage 3 (~45 s): 60 Rock cliffs + 5 rotated Stage-3 hero facades + 42,844 trees + 12,650 infra + authored P3Ds
./target/release/gibraltar blender preview-phase3 --background --blend-file blend/gibraltar_24km.blend
```

Expected 12 collections in `blend/gibraltar_24km.blend` (~1.6 GB compressed): `Terrain_Gibraltar_HD` (8), `Terrain_Outer_Tiles` (16), `Terrain_Strait_49km_Ring` (133), `Tunnels_3D` (8 groups), `Tunnels_Arma_CutCap` (4), `Water` (full 49.15 km plane), `OSM_Roads`, `Buildings_Gibraltar` (2,464), `Buildings_Spain` (6 districts / 19,678), `Buildings_Mockup_Cubes_49km` (`Mockups_Outer_Strait` 30,809 visible + `Mockups_Core_24km` 21,979 **excluded by default** to avoid Z-fighting), `Reference_Google_3D` (172 chunks, excluded by default), and `Phase3_Decomposition`.

## 2. Per-Building Authoring, P3D Export & EEVEE QA

```bash
# Open a canonical building squared on (0,0,0) OBB axes with photogrammetry + 4 starter A3OB LODs
./target/release/gibraltar blender author-building --entity "Moorish Castle"

# Export all Arma 3 MLOD P3Ds (heroes, authored, 60 cliffs, 4,143 mockup cells) + build/placements_custom.json
./target/release/gibraltar blender export-p3ds

# Verify binary MLOD header (xxd is not installed on host — use od)
od -tx1 -tc -N 16 assets/p3d/buildings/bldg_<gers_id>.p3d   # expect: MLOD ... P3DM

# Side-by-side CGAL KSR and Stage 3 facade EEVEE comparison scenes
./target/release/gibraltar blender compare-ksr
./target/release/gibraltar blender compare-facades

# Bytecode-clean AST & _config verification after editing scripts/blender/*.py (never leave __pycache__)
python3 -B -c "import ast, pathlib; [ast.parse(p.read_text(), filename=str(p)) for p in sorted(pathlib.Path('scripts/blender').glob('*.py'))]; print('AST OK')"
```

## 3. Critical Coordinate, Transform & Performance Invariants

- **Canonical Core-Local Frame in Blender**:
  - Origin is `EPSG:25830 (270000.0, 3993500.0)` so the 49.15 km Strait spans `X ∈ [-14496, +34656], Y ∈ [-24576, +24576]`.
  - **Opposite DEM Y-orientations**: `gibraltar_24km_dem.npy` is **north-down** (`row = (24576 - y) / 3.0`), whereas `gibraltar_49km_su.f32` (`16384×16384` `<f4`) is **south-up** (`row = wy / 3.0`).
  - **Zero-overlap 49.15 km satellite ring**: `48.0 m` quad spacing divides `3840 m`, `14496 m`, `24576 m`, and `49152 m` evenly (`133` outer ring tiles). Apply inverse-HDR shader nodes (`SCALE 1/0.72` → `GAMMA 1/1.12`) to match daylight 24 km core tiles without duplicating PNGs.
- **Asset Transform Contracts (Do NOT Mix Up!)**:
  - `cliff_*.glb`: Already has `world_origin_zup` baked into object `location` (JSON key is `"world_origin_zup"`, NOT `"origin_local_utm"`). Import untouched in `preview_phase3.py`; zero `vis.location = (0,0,0)` in `export_mod_p3ds.py` so WRP places via `origin`.
  - `bldg_*_facade.glb`: Imports at local `(0,0,0)` with `rot = (0,0,0)`. Read placement + yaw from **`meta["world_transform"]`** (`obb_cx`, `obb_cy`, `ground_z_m`, `yaw_deg`) — NOT top-level JSON keys and NOT `placements_custom.json` (which stores `yaw_deg = 0.0` because P3D export bakes yaw into vertices!).
- **NEVER Call `bpy.ops.wm.read_factory_settings(use_empty=True)`**:
  - It wipes `World` to `None` (pitch black sky) and resets every `VIEW_3D` space to `clip_end = 1000.0`, `SOLID` shading, and `view_location = (0,0,0)` (45 km out at sea). Always use `clear_scene()` + `setup_camera_lighting_viewport()` (`clip=(1.0, 100000.0)`, `MATERIAL` shading, focused on `[18700, 8400, 140]`).
- **Vectorized NumPy `foreach_set` for Bulk Meshes**:
  - Calling `bmesh.ops.create_cube` in a loop for 30,000+ mockup cubes stalls past 180 s (and scanning `bm.faces` per cube is O(N²)). Build vertex/loop/polygon/UV NumPy arrays and write via `mesh.*.foreach_set` (builds all **52,788 cubes in `< 1.5 s`**).

## 4. Blender 5.2, Arma3ObjectBuilder v2.5.1 & MCP Gotchas

- **Headless Rendering Engine = `'BLENDER_EEVEE'`**:
  - This Linux Blender 5.2 build has no `CYCLES` engine; trying to set `CYCLES` falls back to `BLENDER_WORKBENCH` (flat gray clay hiding textures & vertex colors). Set `scene.render.engine = 'BLENDER_EEVEE'` (headless EGL renders `< 1 s/frame` with full PBR/vertex colors/AgX).
- **Python 3.14 (`cp314`) & No `PIL` in Blender 5.2**:
  - External wheels for Blender 5.2 go into `$HOME/.config/blender/5.2/scripts/modules` via `uv pip install --python /usr/bin/python3.14 --target ...`.
  - `PIL`/Pillow is absent inside Blender 5.2; write PNG textures natively via `bpy.data.images.new(...)` + `img.pixels.foreach_set(rgba[::-1].ravel())` + `img.save()` (note bottom-up Y flip!).
- **A3OB v2.5.1 Extension (`bl_ext.user_default.Arma3ObjectBuilder`)**:
  - LOD IDs: `"0"` Visual (`resolution = 1,3,4,6,8,12`), `"4"` ShadowVolume (`resolution = 0`), `"6"` Geometry (`autocenter=0`), `"10"` LandContact, `"11"` Roadway, `"14"` View Geometry, `"15"` Fire Geometry.
  - `bpy.ops.a3ob.import_p3d` creates its OWN temporary collection; diff `set(bpy.data.objects)` and `set(bpy.data.collections)` globally, move visual LOD (`lod == "0"`) to the target collection, and delete empty temp collections.
- **Material Nodes Deprecation**: Guard `if not getattr(mat, "use_nodes", True): mat.use_nodes = True` (Blender 6.0 removal warning).
- **`MCP for Blender` Live Inspection Tricks**:
  - Raycasting against excluded collections fails with `has no evaluated mesh data`. Build `BVHTree.FromPolygons` directly from raw `obj.data` meshes instead.
  - Calling `bpy.ops.wm.open_mainfile(...)` invalidates `bpy.context.screen` (`None`) for the rest of that `execute_blender_code` call. Put camera/viewport edits in a second call iterating `bpy.data.screens`.
- **Benign Headless Startup Noise**: `[ALSOFT] (EE) Failed to create PipeWire event context (errno: 2)` and `bl_pkg/__init__.py` `ModuleNotFoundError: No module named 'cattrs'` are harmless when exit code is `0`.
- **Eden Camera Navigation (`scripts/blender/eden_camera_nav.py`)**: Installed in `$HOME/.config/blender/5.2/scripts/addons/`. Toggle with `Shift + ~`: planar XY `WASD`, `Q/Z` vertical, hold `RMB` look, scroll-wheel speed (`2–2500 m/s`), `Shift` 4×, `Alt` 0.2×.

## 5. Reference Pointers

- Full coordinate & transform contract: `documentation/architecture/coordinate_systems_and_transforms.md`
- Blender runbook & troubleshooting: `documentation/runbooks/blender_authoring.md`, `documentation/reference/bugs_and_troubleshooting.md`
