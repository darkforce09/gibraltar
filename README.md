# Gibraltar — 1:1 Arma 3 Strait of Gibraltar Terrain & Asset Pipeline

Rust ECS geospatial pipeline, CGAL 6.2 architectural surface reconstruction worker, and Blender/Arma3ObjectBuilder toolchain for building the **`@gibraltar`** Arma 3 mod: a **49.15 km × 49.15 km** (`16384 × 16384 @ 3.0 m`, `EPSG:25830`) terrain spanning Gibraltar, Algeciras Bay, Tarifa, the Strait of Gibraltar, Ceuta, Jebel Musa, and Tangier Med, with a **24.58 km** HD Gibraltar core.

## Repository Layout

| Zone | Purpose |
|---|---|
| [`/crates`](/crates/README.md) | 8 Rust workspace crates (`gibraltar_core`, `gibraltar_db`, `gibraltar_spatial`, `gibraltar_arma`, `gibraltar_cesium`, `gibraltar_ingest`, `gibraltar_pipeline`, `gibraltar_cli`) |
| [`/tools`](/tools/README.md) | Repository governance & CI runner ([`xtask`](/tools/xtask/README.md)) |
| [`/native`](/native/README.md) | Native C++20 geometry workers ([`cgal_ksr`](/native/cgal_ksr/README.md)) |
| [`/scripts`](/scripts/README.md) | Parameterized Blender-embedded (`bpy`/`A3OB`) scripts under `/scripts/blender/` |
| [`/documentation`](/documentation/README.md) | Engineering standards, architecture, auto-generated code map, and runbooks |
| [`/gibraltar.toml`](/gibraltar.toml) | Declarative coordinate frame, data sources, terrain/layer/road/biome config |
| [`/.env.example`](/.env.example) | Machine-local secret & external tool path override template |

## Quickstart

```bash
# 1. Configure local secrets and external binary paths (optional if on PATH)
cp .env.example .env

# 2. Verify formatting, clippy, tests, all 11 repository laws, and code map
CARGO_BUILD_JOBS=4 RUST_TEST_THREADS=4 cargo xtask check all

# 3. Inspect CLI commands
CARGO_BUILD_JOBS=4 cargo run --locked -p gibraltar_cli -- --help
```

## Core CLI Workflows

| Command | Purpose |
|---|---|
| `gibraltar data fetch-24km` | Fetch 24.58 km OSM v0.6 grid, IGN DEM (slope-preserving + 2026 reclamation + runway deck), and Esri z16/z19 satellite tiles |
| `gibraltar tiles fetch` | Ingest and local-UTM-align Google Photorealistic 3D Tiles via Cesium ion |
| `gibraltar entities conflate` | Run 3-tier Overture GERS + OSM + MS Buildings conflation into `data/gibraltar_world.db` |
| `gibraltar buildings clip \| reconstruct \| facades` | Extract per-building GLBs, reconstruct watertight meshes via CGAL 6.2 KSR, and stamp openings |
| `gibraltar scene decompose` | Strip road vehicles, extract tree canopies, segment linear infrastructure, and isolate >55° Rock cliffs |
| `gibraltar blender export-p3ds` | Export multi-LOD MLOD `.p3d` assets and `build/placements_custom.json` via Blender + A3OB |
| `gibraltar mod build` | Build 49.15 km DEM, 13×13 satellite/mask PAAs, roads shapefile, configs, `8WVR`, `OPRW v25`, and `@gibraltar` PBOs |

## Documentation & Governance

- Contributor & agent rules: [`/AGENTS.md`](/AGENTS.md)
- Workspace agent skills: [`/.agents/skills/`](/.agents/skills) (7 domain skills covering Arma 3 builds, Workshop publishing, Cesium/GERS, CGAL KSR & facades, Blender 5.2, Rust governance, and GitHub CI)
- Roadmap & milestone status: [`/ROADMAP.md`](/ROADMAP.md)
- Setup & build runbooks: [`/documentation/runbooks/README.md`](/documentation/runbooks/README.md)
- Commands, bug catalog, decisions & benchmarks: [`/documentation/reference/README.md`](/documentation/reference/README.md)
- Coordinate & transform contract: [`/documentation/architecture/coordinate_systems_and_transforms.md`](/documentation/architecture/coordinate_systems_and_transforms.md)
- Auto-generated Rust code map: [`/documentation/architecture/code_map.md`](/documentation/architecture/code_map.md)
