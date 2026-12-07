# `gibraltar_spatial` (`domain`)

Pure-Rust 2D/3D spatial geometry, raster DEM processing, GLB/glTF manipulation, architectural reconstruction I/O, facade stamping, and photogrammetry scene decomposition.

## Contents

- `src/dem/` — `.npy`/`.asc`/GeoTIFF decoders, bicubic mosaic resampler, slope-preserving Gaussian smoothing, OSM coastline flood-fill mask, Meijster EDT, Chamfer distance transform, reclamation lift, and runway deck grade.
- `src/glb/`, `src/merge/`, `src/tile_mesh/`, `src/tileset/`, `src/manifest/` — GLB parsing, ECEF-to-UTM transformation, single-atlas Blender chunk packing, and manifest serialization.
- `src/clip/`, `src/reconstruct/`, `src/facade/` — Per-building OBB clipping, oriented point sampling + CGAL KSR `.obj`/color assembly, and Stage 3 orthographic opening detection + 3D stamping + interior shells.
- `src/decompose/` — Road vehicle stripping, CHM tree clustering, linear infrastructure segmentation, and `>55°` Rock cliff isolation.
