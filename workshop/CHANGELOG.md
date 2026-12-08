# Changelog

All notable changes to the Strait of Gibraltar Arma 3 terrain mod are documented here.

## [0.2.0] - 2026-12-08

### Fixed
- Eliminated 60–189 ms periodic movement hitches across the full 49.15 km (16384 × 16384 @ 3.0 m) terrain by switching layer RVMAT TexGen0/1/2 from worldPos to tex (256× faster ground clutter preparation, zero movement spikes at Ultra Terrain Detail).

### Changed
- Replaced 4,143 cell-batched skyline P3D files with 128 instanced, unscaled (scale = 1.0), roof-anchored 6-LOD building archetypes (<= 38 m max span, ShadowVolume 0, View Geometry, Roadway, and explicit PhysX Geometry mass), reducing gibraltar_assets.pbo size by 74% (198 MB -> 52 MB) and ensuring 100% slope grounding.

### Added
- Building-footprint tree exclusion (8 m grid) keeping scattered core and outer vegetation out of placed building footprints.

## [0.1.0] - 2026-12-07

### Added
- Initial unlisted Steam Workshop WIP release of the 49.15 km Strait of Gibraltar terrain (`@gibraltar`).
- Full-map OBB building mockup cubes across Gibraltar, Spanish Bay of Gibraltar districts, Ceuta, Tarifa, and Northern Morocco.
- Signed `gibraltar.pbo` and `gibraltar_assets.pbo` packaged via HEMTT.
