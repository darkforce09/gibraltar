#![forbid(unsafe_code)]
//! Pure-Rust zero-network spatial algorithms: OGC 3D Tileset geometry, GLB/b3dm local-UTM
//! re-baking, GeoTIFF/NPY DEM raster processing, building clipping, CGAL KSR reconstruction
//! assembly, orthographic facade opening detection/stamping, and scene decomposition.

pub mod clip;
pub mod decompose;
pub mod dem;
pub mod error;
pub mod facade;
pub mod glb;
pub mod manifest;
pub mod merge;
pub mod reconstruct;
pub mod tile_mesh;
pub mod tileset;

pub use clip::{
    BuildingClipInput, BuildingSidecarMeta, ClipPolygon2D, ClipVertex, ClippedBuildingOutput,
    PackedMeshGlb, PolygonPartRings, TexturedTriBucket, clip_building_from_tiles,
    encode_textured_mesh_glb, rings_to_geo_polygon,
};
pub use decompose::{
    CellDecomposeOutput, DecomposeConfig, ExtractedInfraSegment, ExtractedMeshChunk,
    ExtractedTreeCluster, LinearInfraInput, RoadLineInput, VegPriorKind, VegPriorPolygon,
    decompose_cell, linear_infra_spec, road_class_half_width_m,
};
pub use dem::{
    DemFootprintStats, DemGrid, GeoTiffRaster, build_modern_land_mask, chamfer_distance_2d,
    compute_slope_deg_grid, euclidean_distance_transform_2d, resample_geotiff_mosaic_cubic,
    slope_preserving_smooth,
};
pub use error::{SpatialError, SpatialResult};
pub use facade::{
    AnalyzedFacadeSummary, DetectedOpening, FacadeBuildingMeta, FacadeBuildingOutput, FacadeConfig,
    InteriorFloorSlabMeta, InteriorMode, OpeningKind, OrthoFacade, SteppedStairMeta,
    build_facade_detailed_building, detect_facade_openings, project_facade_ortho,
};
pub use glb::{TransformGlbOutcome, transform_tile_glb_to_local_utm};
pub use manifest::{AlignedTileEntry, AlignedTilesManifest};
pub use merge::{
    DEFAULT_ATLAS_MAX_PX, DEFAULT_MAX_TILES_PER_ATLAS, MergedChunkEntry, compute_atlas_layout,
    merge_aligned_glbs_to_chunk,
};
pub use reconstruct::{
    CgalKsrFace, CgalKsrOutputMeta, ColoredOrientedSample, ReconstructedBuildingMeta,
    ReconstructedBuildingOutput, ReconstructedFaceMeta, SampleConfig, SampledPointCloud,
    SemanticFaceClass, build_reconstructed_building_glb, sample_building_oriented_points,
    write_oriented_ply,
};
pub use tile_mesh::{DecodedPrimitive, DecodedTileMesh};
pub use tileset::{BoundingVolume, Refine, TargetRegionEcef, Tile, Tileset};
