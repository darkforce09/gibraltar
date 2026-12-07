//! Stage 1–2 CGAL Kinetic Surface Reconstruction sampling, semantic face classification,
//! median color transfer, and low-poly architectural `.glb` assembly.

mod assembly;
mod color_transfer;
mod sampler;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use gibraltar_core::coords::LocalBounds;
use gibraltar_core::ecs::BuildingRebaseTransform;
use serde::{Deserialize, Serialize};

pub use assembly::{build_reconstructed_building_glb, build_reconstructed_from_parsed};
pub use sampler::{sample_building_oriented_points, write_oriented_ply};

/// Oriented point sample extracted from a cropped building `.glb`, retaining its UV-sampled RGB.
#[derive(Debug, Clone, Copy)]
pub struct ColoredOrientedSample {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub rgb: [u8; 3],
}

/// Configuration for Stage 1A clutter-filtered oriented point sampling.
#[derive(Debug, Clone)]
pub struct SampleConfig {
    pub density_pts_per_m2: f64,
    pub min_points: usize,
    pub max_points: usize,
    pub filter_outside_foliage: bool,
    pub add_bottom_cap: bool,
    pub close_party_walls: bool,
}

impl Default for SampleConfig {
    fn default() -> Self {
        Self {
            density_pts_per_m2: 35.0,
            min_points: 4_000,
            max_points: 45_000,
            filter_outside_foliage: true,
            add_bottom_cap: true,
            close_party_walls: true,
        }
    }
}

/// Output of Stage 1A sampling ready for CGAL KSR and Stage 2 color transfer.
#[derive(Debug, Clone)]
pub struct SampledPointCloud {
    pub samples: Vec<ColoredOrientedSample>,
    pub input_triangle_count: u64,
    pub kept_triangle_count: u64,
    pub filtered_clutter_triangles: u64,
    pub bottom_cap_points: usize,
    pub party_wall_points: usize,
}

/// Architectural semantic surface classification for Arma 3 materials, Stage 3 facade stamping,
/// and Stage 4 LOD generation (`Roadway`, `Geometry`, `View Geometry`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SemanticFaceClass {
    Wall,
    RoofPitched,
    RoofFlat,
    OverhangSoffit,
    GroundTerrace,
    StairRamp,
    FoundationBottom,
}

impl SemanticFaceClass {
    pub const fn material_name(self) -> &'static str {
        match self {
            Self::Wall => "Mat_KSR_Wall",
            Self::RoofPitched => "Mat_KSR_RoofPitched",
            Self::RoofFlat => "Mat_KSR_RoofFlat",
            Self::OverhangSoffit => "Mat_KSR_OverhangSoffit",
            Self::GroundTerrace => "Mat_KSR_GroundTerrace",
            Self::StairRamp => "Mat_KSR_StairRamp",
            Self::FoundationBottom => "Mat_KSR_FoundationBottom",
        }
    }

    pub const fn roughness(self) -> f32 {
        match self {
            Self::Wall => 0.86,
            Self::RoofPitched => 0.82,
            Self::RoofFlat => 0.90,
            Self::OverhangSoffit => 0.88,
            Self::GroundTerrace => 0.85,
            Self::StairRamp => 0.85,
            Self::FoundationBottom => 0.95,
        }
    }

    pub const fn fallback_rgb(self) -> [u8; 3] {
        match self {
            Self::Wall => [212, 202, 182],
            Self::RoofPitched => [166, 98, 72],
            Self::RoofFlat => [174, 172, 166],
            Self::OverhangSoffit => [190, 182, 168],
            Self::GroundTerrace => [168, 164, 156],
            Self::StairRamp => [162, 158, 152],
            Self::FoundationBottom => [118, 115, 110],
        }
    }
}

/// JSON schema emitted by `native/cgal_ksr/build/cgal_ksr`.
#[derive(Debug, Clone, Deserialize)]
pub struct CgalKsrOutputMeta {
    pub input_points: usize,
    pub detected_planes: usize,
    pub total_planes: usize,
    pub merged_coplanar_edges: usize,
    pub output_vertices: usize,
    pub output_polygons: usize,
    pub output_triangles: usize,
    pub is_manifold: bool,
    pub is_closed: bool,
    pub elapsed_ms: u64,
    pub faces: Vec<CgalKsrFace>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CgalKsrFace {
    pub face_id: usize,
    pub plane_id: i32,
    pub vertex_indices: Vec<usize>,
    pub normal: [f64; 3],
    pub area_m2: f64,
    pub centroid: [f64; 3],
    pub origin: [f64; 3],
    pub u_axis: [f64; 3],
    pub v_axis: [f64; 3],
    pub width_m: f64,
    pub height_m: f64,
}

/// Rich semantic face record persisted in `bldg_<uuid>.recon.json` for Stage 3 orthographic
/// facade window/door stamping, stair replacement, and enterable interior floor generation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReconstructedFaceMeta {
    pub face_id: usize,
    pub plane_id: i32,
    pub semantic_class: SemanticFaceClass,
    pub median_rgb_srgb: [u8; 3],
    pub support_sample_count: usize,
    pub area_m2: f64,
    pub normal: [f64; 3],
    pub centroid: [f64; 3],
    pub origin: [f64; 3],
    pub u_axis: [f64; 3],
    pub v_axis: [f64; 3],
    pub width_m: f64,
    pub height_m: f64,
    pub polygon_2d: Vec<[f64; 2]>,
}

/// Complete Stage 2 semantic sidecar (`bldg_<uuid>.recon.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReconstructedBuildingMeta {
    pub gers_id: String,
    pub name: Option<String>,
    pub world_transform: BuildingRebaseTransform,
    pub input_triangles: u64,
    pub sampled_points: usize,
    pub detected_planes: usize,
    pub output_polygons: usize,
    pub output_triangles: u64,
    pub output_vertices: u64,
    pub is_manifold: bool,
    pub is_closed: bool,
    pub cgal_elapsed_ms: u64,
    pub estimated_floors: u32,
    pub estimated_floor_zs: Vec<f64>,
    pub semantic_counts: BTreeMap<String, usize>,
    pub local_bounds: LocalBounds,
    pub faces: Vec<ReconstructedFaceMeta>,
}

/// Complete Stage 2 reconstruction artifact ready to write to disk & SQLite.
#[derive(Debug, Clone)]
pub struct ReconstructedBuildingOutput {
    pub glb_bytes: Vec<u8>,
    pub meta: ReconstructedBuildingMeta,
    pub wall_count: u32,
    pub roof_count: u32,
    pub overhang_count: u32,
    pub stair_ramp_count: u32,
}
