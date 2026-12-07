//! Passive data-transfer structs for `gibraltar_world.db` tables and aggregate QA reports.

use std::collections::BTreeMap;

use gibraltar_core::ecs::{
    AuthoringStatus, CanonicalEntityId, CellKey, EntityKind, IdAuthority, MatchTier,
};

use crate::codec::GeometryBlob;

#[derive(Debug, Clone)]
pub struct EntityRow {
    pub entity_id: CanonicalEntityId,
    pub authority: IdAuthority,
    pub kind: EntityKind,
    pub cell_id: CellKey,
    pub parent_id: Option<CanonicalEntityId>,
    pub name: Option<String>,
    pub class: Option<String>,
    pub subtype: Option<String>,
    pub district: Option<String>,
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
    pub centroid_x: f64,
    pub centroid_y: f64,
    pub area_m2: f64,
    pub height_m: Option<f64>,
    pub min_height_m: Option<f64>,
    pub num_floors: Option<i32>,
    pub roof_shape: Option<String>,
    pub roof_color: Option<String>,
    pub facade_color: Option<String>,
    pub obb_yaw_deg: Option<f64>,
    pub obb_width_m: Option<f64>,
    pub obb_length_m: Option<f64>,
    pub tags_json: String,
    pub geometry: GeometryBlob,
}

#[derive(Debug, Clone)]
pub struct ProvenanceRow {
    pub entity_id: CanonicalEntityId,
    pub dataset: String,
    pub record_id: String,
    pub match_tier: MatchTier,
    pub iou: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct ConflictRow {
    pub cell_id: CellKey,
    pub kind: String,
    pub source_dataset: String,
    pub source_record_id: String,
    pub candidate_ids_json: String,
    pub centroid_x: f64,
    pub centroid_y: f64,
    pub area_m2: f64,
    pub details: String,
}

#[derive(Debug, Clone)]
pub struct WorldRegistryReport {
    pub meta: BTreeMap<String, String>,
    pub total_entities: usize,
    pub by_kind: BTreeMap<String, usize>,
    pub buildings_by_authority: BTreeMap<String, usize>,
    pub provenance_by_dataset_and_tier: BTreeMap<String, usize>,
    pub building_parts_linked_to_parent: usize,
    pub conflict_counts_by_kind: BTreeMap<String, usize>,
    pub named_landmarks_sample: Vec<(String, String, String, Option<f64>)>,
    pub distinct_cells: usize,
}

/// Phase 3 per-building clipped photogrammetry extraction & height measurement row.
#[derive(Debug, Clone)]
pub struct BuildingExtractionRow {
    pub entity_id: CanonicalEntityId,
    pub glb_path: String,
    pub meta_path: String,
    pub obb_cx: f64,
    pub obb_cy: f64,
    pub ground_z_m: f64,
    pub yaw_deg: f64,
    pub dem_min_z_m: f64,
    pub dem_max_z_m: f64,
    pub photo_base_z_m: Option<f64>,
    pub photo_eave_z_m: Option<f64>,
    pub photo_roof_z_m: Option<f64>,
    pub photo_max_z_m: Option<f64>,
    pub photo_roof_height_m: Option<f64>,
    pub photo_eave_height_m: Option<f64>,
    pub triangle_count: u64,
    pub vertex_count: u64,
    pub source_tile_count: u32,
    pub atlas_width: u32,
    pub atlas_height: u32,
    pub glb_bytes: u64,
    pub buffer_m: f64,
}

/// Reusable Arma 3 P3D archetype entry (`asset_archetypes`).
#[derive(Debug, Clone)]
pub struct AssetArchetypeRow {
    pub archetype_id: String,
    pub display_name: String,
    pub category: String,
    pub p3d_path: String,
    pub blend_path: Option<String>,
    pub nominal_width_m: Option<f64>,
    pub nominal_length_m: Option<f64>,
    pub nominal_height_m: Option<f64>,
    pub lod_summary_json: String,
    pub tags_json: String,
}

/// Per-entity authored Arma 3 asset & placement offset (`entity_assets`).
#[derive(Debug, Clone)]
pub struct EntityAssetRow {
    pub entity_id: CanonicalEntityId,
    pub status: AuthoringStatus,
    pub archetype_id: Option<String>,
    pub p3d_path: Option<String>,
    pub blend_path: Option<String>,
    pub offset_x: f64,
    pub offset_y: f64,
    pub offset_z: f64,
    pub yaw_offset_deg: f64,
    pub scale: f64,
    pub notes: Option<String>,
}

/// CGAL 6.2 Kinetic Surface Reconstruction telemetry row (`building_reconstructions`).
#[derive(Debug, Clone)]
pub struct BuildingReconstructionRow {
    pub entity_id: CanonicalEntityId,
    pub ksr_glb_path: String,
    pub recon_json_path: String,
    pub input_tris: u64,
    pub output_polys: u64,
    pub output_tris: u64,
    pub plane_count: u32,
    pub wall_count: u32,
    pub roof_count: u32,
    pub overhang_count: u32,
    pub stair_ramp_count: u32,
    pub is_watertight: bool,
    pub elapsed_ms: u64,
    pub params_json: String,
}

/// Stage 3 orthographic facade stamping, stair stepping & interior shell telemetry (`building_facades`).
#[derive(Debug, Clone)]
pub struct BuildingFacadeRow {
    pub entity_id: CanonicalEntityId,
    pub facade_glb_path: String,
    pub facade_json_path: String,
    pub interior_mode: String,
    pub facades_analyzed: u32,
    pub windows_stamped: u32,
    pub doors_stamped: u32,
    pub arches_stamped: u32,
    pub shutters_stamped: u32,
    pub stairs_stepped: u32,
    pub floor_slabs_built: u32,
    pub output_tris: u64,
    pub elapsed_ms: u64,
    pub params_json: String,
}

/// Enriched entity lookup row combining Phase 2 registry + Phase 3 extraction, KSR, facade & authoring asset.
#[derive(Debug, Clone)]
pub struct EntityLookupRow {
    pub entity: EntityRow,
    pub ground_z_m: Option<f64>,
    pub photo_roof_height_m: Option<f64>,
    pub photo_eave_height_m: Option<f64>,
    pub extraction: Option<BuildingExtractionRow>,
    pub reconstruction: Option<BuildingReconstructionRow>,
    pub facade: Option<BuildingFacadeRow>,
    pub asset: Option<EntityAssetRow>,
}

/// Procedural Phase 3 entity (Tree, CliffMesh, linear infra Prop segment) with ground datum.
#[derive(Debug, Clone)]
pub struct ProceduralEntityRow {
    pub entity: EntityRow,
    pub ground_z_m: Option<f64>,
}

/// Lightweight tree centroid + biome class row for Arma 3 WRP placement.
#[derive(Debug, Clone)]
pub struct TreePlacementRow {
    pub centroid_x: f64,
    pub centroid_y: f64,
    pub class: Option<String>,
}

/// Per-cell telemetry written by Phase 3 scene decomposition.
#[derive(Debug, Clone)]
pub struct SceneDecompositionCellRow {
    pub cell_id: CellKey,
    pub source_tile_count: u32,
    pub total_source_tris: u64,
    pub building_tris: u64,
    pub vehicle_tris_stripped: u64,
    pub vehicle_clusters: u32,
    pub vegetation_tris: u64,
    pub tree_clusters: u32,
    pub shrub_clusters: u32,
    pub infra_segments: u32,
    pub cliff_tris: u64,
    pub cliff_area_m2: f64,
    pub cliff_glb_path: Option<String>,
    pub bare_ground_tris: u64,
    pub bare_ground_dem_median_delta_m: Option<f64>,
    pub bare_ground_glb_path: Option<String>,
}

/// Landmark height comparison entry (`Overture/OSM height` vs measured photogrammetry roof/eave).
#[derive(Debug, Clone)]
pub struct LandmarkHeightSample {
    pub name: String,
    pub id_str: String,
    pub overture_height_m: Option<f64>,
    pub photo_roof_height_m: Option<f64>,
    pub photo_eave_height_m: Option<f64>,
    pub triangle_count: u64,
}

/// Aggregate Phase 3 status & QA verification report.
#[derive(Debug, Clone)]
pub struct Phase3Report {
    pub total_buildings: usize,
    pub extracted_buildings: usize,
    pub reconstructed_buildings: usize,
    pub total_ksr_tris: u64,
    pub facade_buildings: usize,
    pub total_facade_tris: u64,
    pub total_windows_stamped: u64,
    pub total_doors_stamped: u64,
    pub total_stairs_stepped: u64,
    pub total_building_tris: u64,
    pub total_building_glb_bytes: u64,
    pub measured_height_count: usize,
    pub height_delta_sample_count: usize,
    pub median_photo_vs_overture_height_delta_m: Option<f64>,
    pub assets_by_status: BTreeMap<String, usize>,
    pub archetype_count: usize,
    pub decomposed_cells: usize,
    pub total_vehicle_tris_stripped: u64,
    pub total_vehicle_clusters: u64,
    pub total_trees: usize,
    pub total_shrubs: usize,
    pub trees_by_class: BTreeMap<String, usize>,
    pub infra_segments_by_class: BTreeMap<String, usize>,
    pub cliff_mesh_count: usize,
    pub total_cliff_tris: u64,
    pub total_cliff_area_m2: f64,
    pub bare_ground_median_dem_delta_m: Option<f64>,
    pub landmark_heights_sample: Vec<LandmarkHeightSample>,
}
