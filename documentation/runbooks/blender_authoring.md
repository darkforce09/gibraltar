**Status:** live

# Blender Authoring Runbook

All Blender-embedded Python scripts live under [`/scripts/blender/`](/scripts/README.md) and load workspace paths and parameters from [`/gibraltar.toml`](/gibraltar.toml) via `_config.py`. Launch them through `gibraltar blender` so a repo-contained task config JSON is generated in `.gibraltar/tmp/`.

## Available Commands

```bash
# Export hero, authored, cliff, and skyline MLOD .p3d assets + build/placements_custom.json
CARGO_BUILD_JOBS=4 cargo run --locked -p gibraltar_cli -- blender export-p3ds

# Open a canonical building in Blender on (0, 0, 0) OBB axes with Arma3ObjectBuilder LOD scaffold
CARGO_BUILD_JOBS=4 cargo run --locked -p gibraltar_cli -- blender author-building --entity "Moorish Castle"

# Build the 24.58 km Blender terrain + OSM reference scene (`blend/gibraltar_24km.blend`)
CARGO_BUILD_JOBS=4 cargo run --locked -p gibraltar_cli -- blender import-world

# Import aligned Google 3D Tiles chunks into `Reference_Google_3D`
CARGO_BUILD_JOBS=4 cargo run --locked -p gibraltar_cli -- blender import-tiles

# Preview Phase 3 cliffs, trees, linear infra, and authored buildings inside the world scene
CARGO_BUILD_JOBS=4 cargo run --locked -p gibraltar_cli -- blender preview-phase3

# Build side-by-side CGAL KSR or Stage 3 facade comparison scenes
CARGO_BUILD_JOBS=4 cargo run --locked -p gibraltar_cli -- blender compare-ksr
CARGO_BUILD_JOBS=4 cargo run --locked -p gibraltar_cli -- blender compare-facades
```

## Canonical 49.15 km Master Scene (`blend/gibraltar_24km.blend`)

The canonical scene stays in core-local `EPSG:25830` coordinates (`270000, 3993500`) and spans the full **49.15 km Strait** (`X ∈ [-14496, +34656], Y ∈ [-24576, +24576]`). Rebuild in 3 stages:

```bash
# Optional: populate data/source/strait_outer_roads.json first
./target/release/gibraltar mod roads

./target/release/gibraltar blender import-world
./target/release/gibraltar blender import-tiles --background --blend-file blend/gibraltar_24km.blend
./target/release/gibraltar blender preview-phase3 --background --blend-file blend/gibraltar_24km.blend
```

`blend/gibraltar_24km.blend` (~1.6 GB compressed) contains 12 organized collections: `Terrain_Gibraltar_HD` (8 native 3 m / `0.25 m/px` tiles), `Terrain_Outer_Tiles` (16 Bay tiles), `Terrain_Strait_49km_Ring` (133 zero-overlap `48 m` ring tiles with inverse-HDR shading), `Tunnels_3D`, `Tunnels_Arma_CutCap`, `Water` (49.15 km), `OSM_Roads`, `Buildings_Gibraltar` (2,464), `Buildings_Spain` (19,678), `Buildings_Mockup_Cubes_49km` (`Mockups_Outer_Strait` 30,809 visible + `Mockups_Core_24km` 21,979 excluded by default to prevent Z-fighting), `Reference_Google_3D` (172 4K chunks, excluded by default), and `Phase3_Decomposition` (60 cliffs, 5 rotated Stage-3 heroes, 42,844 trees, 12,650 infra, authored `.p3d`s).

## Blender 5.2, A3OB & `MCP for Blender` Operational Notes

- **Headless rendering:** Always use `scene.render.engine = 'BLENDER_EEVEE'` (setting `CYCLES` falls back to gray `BLENDER_WORKBENCH` on this Linux build).
- **Never call `bpy.ops.wm.read_factory_settings(use_empty=True)`:** It resets `World` to `None` and `VIEW_3D` clip distance to `1000 m`.
- **Python 3.14 (`cp314`) & no `PIL`:** Install wheels with `uv pip install --python /usr/bin/python3.14 --target "$HOME/.config/blender/5.2/scripts/modules"`; write PNGs natively with `bpy.data.images` (bottom-up Y flip).
- **Script verification:** Check edits with `python3 -B` + `ast.parse` (never leave `__pycache__`). See [`/documentation/reference/bugs_and_troubleshooting.md`](/documentation/reference/bugs_and_troubleshooting.md) for A3OB/MCP workarounds.

## Eden Camera Navigation Add-on

Install [`/scripts/blender/eden_camera_nav.py`](/scripts/blender/eden_camera_nav.py) into `$HOME/.config/blender/5.2/scripts/addons/` to enable Arma 3 Eden Editor-style navigation (`Shift + ~` toggle, planar XY `WASD`, `Q/Z` vertical, hold `RMB` eye-pivot look, mouse-wheel speed `2–2500 m/s`, `Shift` 4×, `Alt` 0.2×).
