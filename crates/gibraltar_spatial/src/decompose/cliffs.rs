//! Pass 3.4 steep >55° Rock cliff isolation and Pass 3.5 bare-ground residual verification.

use std::collections::HashMap;

use gibraltar_core::coords::LocalBounds;
use gibraltar_core::ecs::CellKey;
use rstar::RTree;

use crate::decompose::spatial_index::{
    IndexedSeg, UnionFind, pack_classified_records_to_glbs, point_in_seg_rtree,
};
use crate::decompose::{CellTriRecord, DecomposeConfig, ExtractedMeshChunk, TriClass};
use crate::dem::DemGrid;
use crate::error::SpatialResult;
use crate::tile_mesh::DecodedTileMesh;

pub(crate) struct CliffAndGroundOutcome {
    pub(crate) cliff_tris: u64,
    pub(crate) cliff_area_m2: f64,
    pub(crate) cliff_chunks: Vec<ExtractedMeshChunk>,
    pub(crate) bare_ground_tris: u64,
    pub(crate) bare_ground_dem_median_delta_m: Option<f64>,
    pub(crate) bare_ground_chunks: Vec<ExtractedMeshChunk>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn extract_cliffs_and_bare_ground_pass(
    cell_key: CellKey,
    cell_bounds: LocalBounds,
    records: &mut [CellTriRecord],
    tiles: &[&DecodedTileMesh],
    wall_excl_tree: &RTree<IndexedSeg>,
    dem: &DemGrid,
    map_extent_m: f64,
    config: &DecomposeConfig,
) -> SpatialResult<CliffAndGroundOutcome> {
    let mut cliff_tris = 0u64;
    let mut cliff_area_m2 = 0.0f64;
    let mut cliff_chunks = Vec::new();

    if config.enable_cliffs {
        let mut steep_indices: Vec<usize> = Vec::new();
        let mut dem_slope_cache: HashMap<(u16, u16), f64> = HashMap::new();
        for (idx, rec) in records.iter().enumerate() {
            if rec.class != TriClass::Residual {
                continue;
            }
            if rec.slope_deg > config.cliff_slope_deg
                && rec.cz > 1.0
                && rec.cz >= rec.dem_z - 3.0
                && !point_in_seg_rtree(wall_excl_tree, rec.cx, rec.cy)
            {
                let gx4 = (((rec.cx - cell_bounds.min_x) * 0.25).floor() as u16).min(127);
                let gy4 = (((rec.cy - cell_bounds.min_y) * 0.25).floor() as u16).min(127);
                let macro_dem_slope = *dem_slope_cache.entry((gx4, gy4)).or_insert_with(|| {
                    let sx = cell_bounds.min_x + (f64::from(gx4) + 0.5) * 4.0;
                    let sy = cell_bounds.min_y + (f64::from(gy4) + 0.5) * 4.0;
                    dem.sample_max_slope_deg_radius(map_extent_m, sx, sy, 6.0)
                });
                if macro_dem_slope >= config.cliff_min_dem_slope_deg {
                    steep_indices.push(idx);
                }
            }
        }

        if !steep_indices.is_empty() {
            let mut vert_to_tris: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
            for (local_i, &rec_idx) in steep_indices.iter().enumerate() {
                let rec = &records[rec_idx];
                let prim = &tiles[rec.tile_idx as usize].primitives[rec.prim_idx as usize];
                let tri = prim.triangles[rec.tri_idx as usize];
                for &vi in &tri {
                    let p = prim.positions_zup[vi as usize];
                    let vk = [
                        (p[0] * 10.0).round() as i64,
                        (p[1] * 10.0).round() as i64,
                        (p[2] * 10.0).round() as i64,
                    ];
                    vert_to_tris.entry(vk).or_default().push(local_i);
                }
            }

            let mut uf = UnionFind::new(steep_indices.len());
            for tris in vert_to_tris.values() {
                if let Some(&first) = tris.first() {
                    for &other in &tris[1..] {
                        uf.union(first, other);
                    }
                }
            }

            let mut comp_groups: HashMap<usize, Vec<usize>> = HashMap::new();
            for (local_i, &rec_idx) in steep_indices.iter().enumerate() {
                let root = uf.find(local_i);
                comp_groups.entry(root).or_default().push(rec_idx);
            }

            let mut accepted_cliff_recs: Vec<usize> = Vec::new();
            for comp in comp_groups.into_values() {
                let mut area = 0.0f64;
                let mut min_z = f64::INFINITY;
                let mut max_z = f64::NEG_INFINITY;
                for &r_idx in &comp {
                    let r = &records[r_idx];
                    area += r.area_3d;
                    min_z = min_z.min(r.cz);
                    max_z = max_z.max(r.cz);
                }
                if area >= config.cliff_min_area_m2 && (max_z - min_z) >= config.cliff_min_span_m {
                    cliff_area_m2 += area;
                    for r_idx in comp {
                        records[r_idx].class = TriClass::Cliff;
                        accepted_cliff_recs.push(r_idx);
                    }
                }
            }

            cliff_tris = accepted_cliff_recs.len() as u64;
            if !accepted_cliff_recs.is_empty() {
                let prefix = format!("cliff_{}", cell_key.folder_name());
                cliff_chunks = pack_classified_records_to_glbs(
                    &prefix,
                    &accepted_cliff_recs,
                    records,
                    tiles,
                    config.atlas_max_px,
                )?;
            }
        }
    }

    let mut bare_ground_recs: Vec<usize> = Vec::new();
    let mut bg_deltas: Vec<f64> = Vec::new();
    for (idx, rec) in records.iter().enumerate() {
        if rec.class == TriClass::Residual {
            bare_ground_recs.push(idx);
            bg_deltas.push(rec.cz - rec.dem_z);
        }
    }
    bg_deltas.sort_by(f64::total_cmp);
    let bare_ground_dem_median_delta_m =
        (!bg_deltas.is_empty()).then(|| bg_deltas[bg_deltas.len() / 2]);
    let bare_ground_tris = bare_ground_recs.len() as u64;
    let bare_ground_chunks = if config.emit_bare_ground && !bare_ground_recs.is_empty() {
        let prefix = format!("ground_{}", cell_key.folder_name());
        pack_classified_records_to_glbs(
            &prefix,
            &bare_ground_recs,
            records,
            tiles,
            config.atlas_max_px,
        )?
    } else {
        Vec::new()
    };

    Ok(CliffAndGroundOutcome {
        cliff_tris,
        cliff_area_m2,
        cliff_chunks,
        bare_ground_tris,
        bare_ground_dem_median_delta_m,
        bare_ground_chunks,
    })
}
