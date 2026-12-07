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

## Eden Camera Navigation Add-on

Install or run `/scripts/blender/eden_camera_nav.py` inside Blender to enable Arma 3 Eden Editor-style planar WASD + Q/Z + RMB free-look camera navigation (`Shift + ~`).
