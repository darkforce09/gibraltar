# Gibraltar Arma 3 Pipeline — Roadmap

## Completed Foundations

- **Phase 0 — Repository Governance & Pure-Rust Architecture**:
  - Standardized workspace crate tiers, `#![forbid(unsafe_code)]`, `cargo xtask` static laws (11 laws) + auto-generated [`code_map.md`](/documentation/architecture/code_map.md) + cross-platform GitHub Actions CI.
  - Replaced standalone non-Blender Python scripts with declarative `gibraltar.toml`-driven Rust crates (`gibraltar_ingest`, `gibraltar_spatial`, `gibraltar_arma`, `gibraltar_pipeline`, `gibraltar_cli`).
  - Parameterized all Blender-embedded scripts under `/scripts/blender/` with zero hardcoded paths.
- **Phase 1 — 24.58 km HD Gibraltar Core & Google 3D Tiles Alignment**:
  - 8192×8192 @ 3.0 m slope-preserving DEM with 2026 OSM reclamation lift and +7.5 m runway deck grade for dry Kingsway Tunnel clearance.
  - Full Gibraltar peninsula Google Photorealistic 3D Tiles ingestion and local `EPSG:25830` alignment.
- **Phase 2 — Canonical GERS Entity Registry (`data/gibraltar_world.db`)**:
  - 3-tier `bevy_ecs` conflation fusing Overture Maps GERS, 2026 OSM, and Microsoft Global ML Building Footprints into SQLite + R*-tree.
- **Phase 3 — Photogrammetry Extraction, CGAL KSR, Facade Stamping, and Scene Decomposition**:
  - Per-building OBB-aligned GLB clipping, CGAL 6.2 KSR watertight shell reconstruction (`native/cgal_ksr`), Stage 3 orthographic opening/shutter/interior stamping, vehicle stripping, CHM tree clustering, linear infra segmentation, and >55° Rock cliff isolation.
- **Phase 4 — 49.15 km Strait of Gibraltar `@gibraltar` Terrain Mod**:
  - 16384×16384 @ 3.0 m Copernicus GLO-30 + feathered HD Gibraltar core DEM with smooth coastal bathymetry.
  - 13×13 cloud-free PNOA + Esri + HD Gibraltar satellite layers, 4-material surface masks, core + Overpass Strait roads, custom multi-LOD P3Ds, and `rubin` + `armake2` PBO packing.

## Upcoming Milestones

1. **Gibraltar Peninsula Full-Scale Architectural Pass**:
   - Scale Stage 2 (CGAL KSR) + Stage 3 (orthographic facade stamping & enterable shells) from the 5-building benchmark across Old Town, Moorish Castle, Europa Point, and Dockyard cells.
   - Expand reusable Arma 3 P3D archetypes (`gibraltar assets archetype-add`) for Spanish and Moroccan urban districts (La Línea, Algeciras, Ceuta, Tangier Med).
2. **Underground & Rock Tunnel Engineering**:
   - Export dedicated enterable 3D tunnel bores (Kingsway, Dudley Ward, Keightley Way, Admiralty) with seamless terrain trench cut-caps and AI roadway paths.
3. **Gameplay & Lighting Polish**:
   - Author custom `CfgWorlds::Lighting` and Mediterranean clutter definitions, verify FPS and object draw budgets at 49.15 km scale, and publish reproducible benchmark telemetry under `.workstation/scratch/benchmarks/`.
