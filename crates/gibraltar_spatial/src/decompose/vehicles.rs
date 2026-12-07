//! Pass 3.1 road corridor vehicle stripping via p15 road-deck estimation and 3D vertex clustering.

use std::collections::HashMap;

use gibraltar_core::coords::LocalBounds;

use crate::decompose::spatial_index::UnionFind;
use crate::decompose::{CellTriRecord, TriClass};
use crate::tile_mesh::DecodedTileMesh;

pub(crate) fn strip_road_vehicles(
    records: &mut [CellTriRecord],
    tiles: &[&DecodedTileMesh],
    road_deck_grid: HashMap<(u16, u16), Vec<f32>>,
    cell_bounds: LocalBounds,
) -> (u64, u32) {
    let mut road_deck_p15: HashMap<(u16, u16), f64> = HashMap::with_capacity(road_deck_grid.len());
    for (k, mut zs) in road_deck_grid {
        if zs.len() >= 2 {
            zs.sort_by(f32::total_cmp);
            let p15 = zs[((zs.len() * 15) / 100).min(zs.len() - 1)] as f64;
            road_deck_p15.insert(k, p15);
        }
    }

    let mut cand_indices: Vec<usize> = Vec::new();
    for (idx, rec) in records.iter().enumerate() {
        if rec.class != TriClass::Residual || !rec.in_road {
            continue;
        }
        let gx2 = (((rec.cx - cell_bounds.min_x) * 0.5).floor() as u16).min(255);
        let gy2 = (((rec.cy - cell_bounds.min_y) * 0.5).floor() as u16).min(255);
        let z_road = road_deck_p15.get(&(gx2, gy2)).copied().unwrap_or(rec.dem_z);
        let dz = rec.cz - z_road;
        if (0.35..=4.2).contains(&dz)
            && (dz >= 0.55 || rec.normal.z < 0.80)
            && !(rec.green_score > 0.35 && dz > 2.5)
        {
            cand_indices.push(idx);
        }
    }

    let mut vert_to_cands: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    for (local_i, &r_idx) in cand_indices.iter().enumerate() {
        let rec = &records[r_idx];
        let prim = &tiles[rec.tile_idx as usize].primitives[rec.prim_idx as usize];
        for &vi in &prim.triangles[rec.tri_idx as usize] {
            let p = prim.positions_zup[vi as usize];
            let vk = [
                (p[0] / 0.35).round() as i64,
                (p[1] / 0.35).round() as i64,
                (p[2] / 0.35).round() as i64,
            ];
            vert_to_cands.entry(vk).or_default().push(local_i);
        }
    }
    let mut uf = UnionFind::new(cand_indices.len());
    for list in vert_to_cands.values() {
        if let Some(&first) = list.first() {
            for &other in &list[1..] {
                uf.union(first, other);
            }
        }
    }
    let mut comp_groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for (local_i, &r_idx) in cand_indices.iter().enumerate() {
        comp_groups.entry(uf.find(local_i)).or_default().push(r_idx);
    }

    let mut vehicle_tris_stripped = 0u64;
    let mut vehicle_clusters = 0u32;
    for comp_tris in comp_groups.into_values() {
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for &t in &comp_tris {
            let r = &records[t];
            let prim = &tiles[r.tile_idx as usize].primitives[r.prim_idx as usize];
            for &vi in &prim.triangles[r.tri_idx as usize] {
                let p = prim.positions_zup[vi as usize];
                min_x = min_x.min(p[0]);
                max_x = max_x.max(p[0]);
                min_y = min_y.min(p[1]);
                max_y = max_y.max(p[1]);
            }
        }

        let bbox_area = (max_x - min_x).max(0.5) * (max_y - min_y).max(0.5);
        if (1.5..=65.0).contains(&bbox_area) && comp_tris.len() >= 4 {
            vehicle_clusters += 1;
            vehicle_tris_stripped += comp_tris.len() as u64;
            for t in comp_tris {
                records[t].class = TriClass::RoadVehicle;
            }
        }
    }

    (vehicle_tris_stripped, vehicle_clusters)
}
