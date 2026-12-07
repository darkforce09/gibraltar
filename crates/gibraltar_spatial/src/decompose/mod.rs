//! Cell-streamed Phase 3 scene decomposition: road vehicle stripping, tree canopy extraction,
//! linear infrastructure segmentation, steep Rock cliff isolation, and bare-ground checks.

mod cliffs;
mod infra;
mod spatial_index;
mod vegetation;
mod vehicles;

#[cfg(test)]
mod tests;

use std::collections::HashMap;

use geo::{MultiPolygon, Polygon};
use gibraltar_core::coords::LocalBounds;
use gibraltar_core::ecs::CellKey;
use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::clip::PackedMeshGlb;
use crate::dem::DemGrid;
use crate::error::SpatialResult;
use crate::merge::DEFAULT_ATLAS_MAX_PX;
use crate::tile_mesh::DecodedTileMesh;
use cliffs::extract_cliffs_and_bare_ground_pass;
use infra::extract_infra_pass;
use spatial_index::{
    build_poly_rtree, build_road_rtree, build_wall_exclusion_rtree, point_in_poly_rtree,
    point_in_seg_rtree,
};
use vegetation::{extract_vegetation_pass, mediterranean_greenness};
use vehicles::strip_road_vehicles;

/// Configuration knobs for Phase 3 cell-streamed Scene Decomposition & Filtering.
#[derive(Debug, Clone)]
pub struct DecomposeConfig {
    pub enable_vehicles: bool,
    pub enable_trees: bool,
    pub enable_infra: bool,
    pub enable_cliffs: bool,
    pub emit_bare_ground: bool,
    pub road_buffer_m: f64,
    pub tree_min_height_m: f64,
    pub shrub_min_height_m: f64,
    pub cliff_slope_deg: f64,
    pub cliff_min_dem_slope_deg: f64,
    pub cliff_min_area_m2: f64,
    pub cliff_min_span_m: f64,
    pub atlas_max_px: u32,
}

impl Default for DecomposeConfig {
    fn default() -> Self {
        Self {
            enable_vehicles: true,
            enable_trees: true,
            enable_infra: true,
            enable_cliffs: true,
            emit_bare_ground: false,
            road_buffer_m: 0.5,
            tree_min_height_m: 1.8,
            shrub_min_height_m: 0.8,
            cliff_slope_deg: 55.0,
            cliff_min_dem_slope_deg: 35.0,
            cliff_min_area_m2: 25.0,
            cliff_min_span_m: 3.0,
            atlas_max_px: DEFAULT_ATLAS_MAX_PX,
        }
    }
}

/// Vegetation prior polygon derived from Overture `LandCover` / `LandUse`.
#[derive(Debug, Clone)]
pub struct VegPriorPolygon {
    pub kind_tag: VegPriorKind,
    pub poly: Polygon<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VegPriorKind {
    Forest,
    Shrub,
    ParkOrGarden,
    GrassOrMeadow,
}

/// Vehicular road polyline passed into road-corridor vehicle stripping.
#[derive(Debug, Clone)]
pub struct RoadLineInput {
    pub class: String,
    pub half_width_m: f64,
    pub points: Vec<[f64; 2]>,
}

/// Linear infrastructure polyline (`wall`, `retaining_wall`, `city_wall`, `fence`, `pier`, etc.).
#[derive(Debug, Clone)]
pub struct LinearInfraInput {
    pub entity_id_bytes: [u8; 16],
    pub id_str: String,
    pub class: String,
    pub subtype: Option<String>,
    pub name: Option<String>,
    pub points: Vec<[f64; 2]>,
}

/// Extracted discrete vegetation canopy / shrub cluster ready for `EntityKind::Tree` persistence.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedTreeCluster {
    pub x: f64,
    pub y: f64,
    pub ground_z_m: f64,
    pub canopy_height_m: f64,
    pub crown_radius_m: f64,
    pub mean_greenness: f64,
    pub is_shrub: bool,
    pub biome_class: String,
}

/// Extracted Arma 3 modular linear infrastructure segment (`wall`, `fence`, `city_wall`, `pier`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedInfraSegment {
    pub parent_entity_id_bytes: [u8; 16],
    pub parent_id_str: String,
    pub segment_idx: u32,
    pub class: String,
    pub subtype: Option<String>,
    pub start_x: f64,
    pub start_y: f64,
    pub start_z: f64,
    pub end_x: f64,
    pub end_y: f64,
    pub end_z: f64,
    pub mid_x: f64,
    pub mid_y: f64,
    pub mid_z: f64,
    pub yaw_deg: f64,
    pub pitch_deg: f64,
    pub length_m: f64,
    pub width_m: f64,
    pub measured_height_m: f64,
    pub archetype_hint: String,
}

/// Extracted textured >55° Rock cliff (or bare-ground) GLB chunk with world anchor metadata.
#[derive(Debug, Clone)]
pub struct ExtractedMeshChunk {
    pub part_index: u32,
    pub world_origin_zup: [f64; 3],
    pub world_bounds: LocalBounds,
    pub surface_area_m2: f64,
    pub max_slope_deg: f64,
    pub packed: PackedMeshGlb,
}

/// Complete Scene Decomposition output for one `512 m x 512 m` spatial cell.
#[derive(Debug)]
pub struct CellDecomposeOutput {
    pub cell_key: CellKey,
    pub source_tile_count: u32,
    pub total_source_tris: u64,
    pub building_tris: u64,
    pub vehicle_tris_stripped: u64,
    pub vehicle_clusters: u32,
    pub vegetation_tris: u64,
    pub trees: Vec<ExtractedTreeCluster>,
    pub infra_segments: Vec<ExtractedInfraSegment>,
    pub cliff_tris: u64,
    pub cliff_area_m2: f64,
    pub cliff_chunks: Vec<ExtractedMeshChunk>,
    pub bare_ground_tris: u64,
    pub bare_ground_dem_median_delta_m: Option<f64>,
    pub bare_ground_chunks: Vec<ExtractedMeshChunk>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TriClass {
    Residual,
    Building,
    RoadVehicle,
    Vegetation,
    Cliff,
}

pub(crate) struct CellTriRecord {
    pub(crate) tile_idx: u32,
    pub(crate) prim_idx: u16,
    pub(crate) tri_idx: u32,
    pub(crate) cx: f64,
    pub(crate) cy: f64,
    pub(crate) cz: f64,
    pub(crate) dem_z: f64,
    pub(crate) normal: DVec3,
    pub(crate) area_3d: f64,
    pub(crate) slope_deg: f64,
    pub(crate) in_road: bool,
    pub(crate) veg_prior: Option<VegPriorKind>,
    pub(crate) green_score: f32,
    pub(crate) val_luma: f32,
    pub(crate) class: TriClass,
}

/// Runs all enabled Phase 3 scene decomposition & filtering passes for a single `512 m` cell.
#[allow(clippy::too_many_arguments)]
pub fn decompose_cell(
    cell_key: CellKey,
    tiles: &[&DecodedTileMesh],
    building_polys: &[MultiPolygon<f64>],
    roads: &[RoadLineInput],
    veg_priors: &[VegPriorPolygon],
    infra_lines: &[LinearInfraInput],
    dem: &DemGrid,
    map_extent_m: f64,
    config: &DecomposeConfig,
) -> SpatialResult<CellDecomposeOutput> {
    let cell_bounds = cell_key.bounds_local(0.0);

    let building_tree = build_poly_rtree(
        building_polys
            .iter()
            .flat_map(|mp| mp.0.iter().map(|p| (p.clone(), None))),
    );
    let veg_tree = build_poly_rtree(
        veg_priors
            .iter()
            .map(|vp| (vp.poly.clone(), Some(vp.kind_tag))),
    );
    let road_tree = build_road_rtree(roads, config.road_buffer_m);
    let wall_excl_tree = build_wall_exclusion_rtree(infra_lines, 1.5);

    let mut records: Vec<CellTriRecord> = Vec::new();
    let mut road_deck_grid: HashMap<(u16, u16), Vec<f32>> = HashMap::new();
    let mut roughness_grid: HashMap<(u16, u16), (DVec3, u32)> = HashMap::new();
    let mut infra_z_grid: HashMap<(u16, u16), Vec<f32>> = HashMap::new();
    let mut building_tris = 0u64;

    for (tile_idx, tile) in tiles.iter().enumerate() {
        let tb = tile.local_bounds;
        if tb.max_x < cell_bounds.min_x
            || tb.min_x >= cell_bounds.max_x
            || tb.max_y < cell_bounds.min_y
            || tb.min_y >= cell_bounds.max_y
        {
            continue;
        }
        for (prim_idx, prim) in tile.primitives.iter().enumerate() {
            for (tri_idx, &[i0, i1, i2]) in prim.triangles.iter().enumerate() {
                let p0 = prim.positions_zup[i0 as usize];
                let p1 = prim.positions_zup[i1 as usize];
                let p2 = prim.positions_zup[i2 as usize];
                let cx = (p0[0] + p1[0] + p2[0]) / 3.0;
                let cy = (p0[1] + p1[1] + p2[1]) / 3.0;

                if cx < cell_bounds.min_x
                    || cx >= cell_bounds.max_x
                    || cy < cell_bounds.min_y
                    || cy >= cell_bounds.max_y
                {
                    continue;
                }
                let cz = (p0[2] + p1[2] + p2[2]) / 3.0;

                let e1 = DVec3::new(p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]);
                let e2 = DVec3::new(p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]);
                let cross = e1.cross(e2);
                let cross_len = cross.length();
                if cross_len < 1e-10 {
                    continue;
                }
                let area_3d = 0.5 * cross_len;
                let normal = cross / cross_len;
                let slope_deg = normal.z.abs().clamp(0.0, 1.0).acos().to_degrees();

                if point_in_poly_rtree(&building_tree, cx, cy).is_some() {
                    building_tris += 1;
                    records.push(CellTriRecord {
                        tile_idx: tile_idx as u32,
                        prim_idx: prim_idx as u16,
                        tri_idx: tri_idx as u32,
                        cx,
                        cy,
                        cz,
                        dem_z: cz,
                        normal,
                        area_3d,
                        slope_deg,
                        in_road: false,
                        veg_prior: None,
                        green_score: 0.0,
                        val_luma: 0.5,
                        class: TriClass::Building,
                    });
                    continue;
                }

                let dem_z = dem.sample_bilinear(map_extent_m, cx, cy);
                let in_road = config.enable_vehicles && point_in_seg_rtree(&road_tree, cx, cy);
                let veg_prior = if config.enable_trees {
                    point_in_poly_rtree(&veg_tree, cx, cy)
                } else {
                    None
                };

                let gx2 = (((cx - cell_bounds.min_x) * 0.5).floor() as u16).min(255);
                let gy2 = (((cy - cell_bounds.min_y) * 0.5).floor() as u16).min(255);

                if in_road && normal.z >= 0.85 {
                    road_deck_grid
                        .entry((gx2, gy2))
                        .or_default()
                        .push(cz as f32);
                }
                if config.enable_trees {
                    let entry = roughness_grid.entry((gx2, gy2)).or_insert((DVec3::ZERO, 0));
                    entry.0 += normal;
                    entry.1 += 1;
                }
                if config.enable_infra {
                    let gx4 = (((cx - cell_bounds.min_x) * 0.25).floor() as u16).min(127);
                    let gy4 = (((cy - cell_bounds.min_y) * 0.25).floor() as u16).min(127);
                    infra_z_grid.entry((gx4, gy4)).or_default().push(cz as f32);
                }

                let (green_score, val_luma) = if (config.enable_trees || in_road)
                    && (cz - dem_z) >= (config.shrub_min_height_m - 0.5)
                {
                    let uv0 = prim.uvs[i0 as usize];
                    let uv1 = prim.uvs[i1 as usize];
                    let uv2 = prim.uvs[i2 as usize];
                    let cu = (uv0[0] + uv1[0] + uv2[0]) / 3.0;
                    let cv = (uv0[1] + uv1[1] + uv2[1]) / 3.0;
                    prim.sample_rgb(cu, cv)
                        .map(|rgb| mediterranean_greenness(rgb.0))
                        .unwrap_or((0.0, 0.5))
                } else {
                    (0.0, 0.5)
                };

                records.push(CellTriRecord {
                    tile_idx: tile_idx as u32,
                    prim_idx: prim_idx as u16,
                    tri_idx: tri_idx as u32,
                    cx,
                    cy,
                    cz,
                    dem_z,
                    normal,
                    area_3d,
                    slope_deg,
                    in_road,
                    veg_prior,
                    green_score,
                    val_luma,
                    class: TriClass::Residual,
                });
            }
        }
    }

    let total_source_tris = records.len() as u64;

    let (vehicle_tris_stripped, vehicle_clusters) = if config.enable_vehicles {
        strip_road_vehicles(&mut records, tiles, road_deck_grid, cell_bounds)
    } else {
        (0, 0)
    };

    let (vegetation_tris, trees) = if config.enable_trees {
        extract_vegetation_pass(
            &mut records,
            &roughness_grid,
            cell_bounds,
            dem,
            map_extent_m,
            config,
        )
    } else {
        (0, Vec::new())
    };

    let infra_segments = if config.enable_infra {
        extract_infra_pass(infra_lines, infra_z_grid, cell_bounds, dem, map_extent_m)
    } else {
        Vec::new()
    };

    let cliff_out = extract_cliffs_and_bare_ground_pass(
        cell_key,
        cell_bounds,
        &mut records,
        tiles,
        &wall_excl_tree,
        dem,
        map_extent_m,
        config,
    )?;

    Ok(CellDecomposeOutput {
        cell_key,
        source_tile_count: tiles.len() as u32,
        total_source_tris,
        building_tris,
        vehicle_tris_stripped,
        vehicle_clusters,
        vegetation_tris,
        trees,
        infra_segments,
        cliff_tris: cliff_out.cliff_tris,
        cliff_area_m2: cliff_out.cliff_area_m2,
        cliff_chunks: cliff_out.cliff_chunks,
        bare_ground_tris: cliff_out.bare_ground_tris,
        bare_ground_dem_median_delta_m: cliff_out.bare_ground_dem_median_delta_m,
        bare_ground_chunks: cliff_out.bare_ground_chunks,
    })
}

/// Maps an Overture transportation road `class` to a realistic Gibraltar corridor half-width.
pub fn road_class_half_width_m(class: &str) -> Option<f64> {
    match class {
        "motorway" | "trunk" => Some(5.2),
        "primary" => Some(4.8),
        "secondary" => Some(4.0),
        "tertiary" => Some(3.8),
        "residential" | "unclassified" | "living_street" | "unknown" => Some(3.2),
        "service" => Some(2.4),
        _ => None,
    }
}

/// Returns `(nominal_span_m, thickness_m, default_height_m, archetype_hint)` for modular linear
/// Arma 3 infrastructure classes, or `None` for non-linear/unsupported classes.
pub fn linear_infra_spec(class: &str) -> Option<(f64, f64, f64, &'static str)> {
    match class {
        "fence" => Some((4.0, 0.2, 1.8, "gib_fence_4m")),
        "guard_rail" => Some((4.0, 0.3, 0.9, "gib_guardrail_4m")),
        "hedge" => Some((4.0, 1.0, 1.6, "gib_hedge_4m")),
        "wall" | "barrier" => Some((6.0, 0.4, 2.2, "gib_stone_wall_6m")),
        "retaining_wall" => Some((6.0, 0.8, 3.0, "gib_retaining_wall_6m")),
        "city_wall" => Some((8.0, 1.8, 6.5, "gib_historic_city_wall_8m")),
        "pier" => Some((10.0, 4.0, 2.0, "gib_harbor_pier_10m")),
        "bridge" => Some((10.0, 6.0, 3.0, "gib_bridge_span_10m")),
        _ => None,
    }
}
