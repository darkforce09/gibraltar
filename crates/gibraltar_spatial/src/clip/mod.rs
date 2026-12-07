//! Exact 3D triangle clipping against arbitrary concave-with-holes 2D polygons, OBB building
//! rebasing, photogrammetry height measurement, and lossless textured `.glb` packing.

mod building;
mod glb_pack;
mod polygon;

#[cfg(test)]
mod tests;

pub use building::{
    BuildingClipInput, BuildingSidecarMeta, ClippedBuildingOutput, PolygonPartRings,
    clip_building_from_tiles,
};
pub use glb_pack::{PackedMeshGlb, TexturedTriBucket, encode_textured_mesh_glb};
pub use polygon::{ClipPolygon2D, ClipVertex, rings_to_geo_polygon};
