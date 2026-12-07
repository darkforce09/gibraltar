//! Post-detection transom merging, storey-row / bay-column grid regularization, and wall fit checks.

use crate::facade::detect::CandidateBox;
use crate::facade::ortho::{OrthoFacade, dist_to_poly_boundary_2d, point_in_poly_2d};
use crate::reconstruct::ReconstructedFaceMeta;

pub(crate) fn regularize_rows_and_columns(cands: &mut [CandidateBox]) {
    if cands.len() < 2 {
        return;
    }

    let mut row_groups: Vec<Vec<usize>> = Vec::new();
    for (idx, c) in cands.iter().enumerate() {
        if c.is_ground_door {
            continue;
        }
        let mut placed = false;
        for grp in &mut row_groups {
            let avg_v = grp.iter().map(|&i| cands[i].v_mid()).sum::<f64>() / grp.len() as f64;
            if (c.v_mid() - avg_v).abs() <= 0.72 {
                grp.push(idx);
                placed = true;
                break;
            }
        }
        if !placed {
            row_groups.push(vec![idx]);
        }
    }

    for grp in &row_groups {
        if grp.len() < 2 {
            continue;
        }
        let mut sills: Vec<f64> = grp.iter().map(|&i| cands[i].v_min).collect();
        let mut heads: Vec<f64> = grp.iter().map(|&i| cands[i].v_max).collect();
        sills.sort_by(f64::total_cmp);
        heads.sort_by(f64::total_cmp);
        let med_sill = sills[sills.len() / 2];
        let med_head = heads[heads.len() / 2];
        if med_head - med_sill < 0.65 {
            continue;
        }
        for &i in grp {
            if (cands[i].v_min - med_sill).abs() <= 0.48 {
                cands[i].v_min = 0.20 * cands[i].v_min + 0.80 * med_sill;
            }
            if (cands[i].v_max - med_head).abs() <= 0.48 {
                cands[i].v_max = 0.20 * cands[i].v_max + 0.80 * med_head;
            }
        }
    }

    let mut col_groups: Vec<Vec<usize>> = Vec::new();
    for (idx, c) in cands.iter().enumerate() {
        if c.is_ground_door {
            continue;
        }
        let mut placed = false;
        for grp in &mut col_groups {
            let avg_u = grp.iter().map(|&i| cands[i].u_mid()).sum::<f64>() / grp.len() as f64;
            if (c.u_mid() - avg_u).abs() <= 0.45 {
                grp.push(idx);
                placed = true;
                break;
            }
        }
        if !placed {
            col_groups.push(vec![idx]);
        }
    }

    for grp in &col_groups {
        if grp.len() < 2 {
            continue;
        }
        let mut mids: Vec<f64> = grp.iter().map(|&i| cands[i].u_mid()).collect();
        let mut widths: Vec<f64> = grp.iter().map(|&i| cands[i].width()).collect();
        mids.sort_by(f64::total_cmp);
        widths.sort_by(f64::total_cmp);
        let med_u = mids[mids.len() / 2];
        let med_w = widths[widths.len() / 2];
        for &i in grp {
            let cur_u = cands[i].u_mid();
            let cur_w = cands[i].width();
            let new_u = 0.20 * cur_u + 0.80 * med_u;
            let new_w = if (cur_w - med_w).abs() <= 0.40 {
                0.25 * cur_w + 0.75 * med_w
            } else {
                cur_w
            };
            cands[i].u_min = new_u - 0.5 * new_w;
            cands[i].u_max = new_u + 0.5 * new_w;
        }
    }
}

pub(crate) fn merge_vertical_transom_pairs(cands: &mut Vec<CandidateBox>) {
    if cands.len() < 2 {
        return;
    }
    let mut merged = true;
    while merged {
        merged = false;
        'outer: for i in 0..cands.len() {
            for j in (i + 1)..cands.len() {
                let (lo, hi) = if cands[i].v_min <= cands[j].v_min {
                    (i, j)
                } else {
                    (j, i)
                };
                let gap = cands[hi].v_min - cands[lo].v_max;
                if !(-0.20..=0.65).contains(&gap) {
                    continue;
                }
                if (cands[lo].u_mid() - cands[hi].u_mid()).abs() > 0.35 {
                    continue;
                }
                let w_ratio = cands[lo].width() / cands[hi].width().max(1e-4);
                if !(0.60..=1.65).contains(&w_ratio) {
                    continue;
                }
                let comb_h = cands[hi].v_max - cands[lo].v_min;
                if comb_h > 4.45 {
                    continue;
                }
                if cands[hi].is_arched || cands[lo].is_ground_door {
                    let top = cands[hi].clone();
                    let bot = &mut cands[lo];
                    bot.u_min = bot.u_min.min(top.u_min);
                    bot.u_max = bot.u_max.max(top.u_max);
                    bot.v_max = top.v_max;
                    bot.is_arched = bot.is_arched || top.is_arched;
                    bot.confidence = bot.confidence.max(top.confidence);
                    cands.remove(hi);
                    merged = true;
                    break 'outer;
                }
            }
        }
    }
}

pub(crate) fn seed_procedural_fallback(
    ortho: &OrthoFacade,
    face: &ReconstructedFaceMeta,
    floor_vs: &[f64],
    candidates: &mut Vec<CandidateBox>,
) {
    let bay_pitch = 3.2;
    let bays = ((face.width_m - 1.4) / bay_pitch).floor().max(1.0) as usize;
    let start_u = 0.5 * (face.width_m - (bays as f64 - 1.0) * bay_pitch);
    let levels: Vec<f64> = if floor_vs.is_empty() {
        vec![0.0]
    } else {
        floor_vs.to_vec()
    };
    for (fi, &fv) in levels.iter().enumerate() {
        for bi in 0..bays {
            let u_c = start_u + bi as f64 * bay_pitch;
            let vg = ortho.ground_v_at_u(u_c);
            let is_door = fi == 0 && bi == bays / 2 && (fv - vg).abs() <= 0.8;
            let (w_m, v0, v1) = if is_door {
                (1.15, vg.max(fv) + 0.04, vg.max(fv) + 2.25)
            } else {
                (1.10, fv + 0.95, fv + 2.30)
            };
            candidates.push(CandidateBox {
                u_min: u_c - 0.5 * w_m,
                u_max: u_c + 0.5 * w_m,
                v_min: v0,
                v_max: v1,
                confidence: 0.35,
                is_ground_door: is_door,
                is_arched: false,
                is_balcony: false,
                has_shutters: !is_door,
                shutter_rgb: Some([56, 86, 62]),
                frame_rgb: [232, 228, 220],
                door_rgb: Some([88, 62, 46]),
                floor_idx: fi,
            });
        }
    }
}

pub(crate) fn opening_fits_inside_wall(
    cand: &CandidateBox,
    poly: &[[f64; 2]],
    min_margin: f64,
) -> bool {
    let pts = [
        [cand.u_min, cand.v_min],
        [cand.u_max, cand.v_min],
        [cand.u_max, cand.v_max],
        [cand.u_min, cand.v_max],
        [cand.u_mid(), cand.v_min],
        [cand.u_mid(), cand.v_max],
        [cand.u_min, cand.v_mid()],
        [cand.u_max, cand.v_mid()],
    ];
    for p in pts {
        if !point_in_poly_2d(p, poly) {
            return false;
        }
        if dist_to_poly_boundary_2d(p, poly) < min_margin {
            return false;
        }
    }
    true
}

pub(crate) fn assign_floor_idx(v_mid: f64, v_ground: f64, floor_vs: &[f64]) -> usize {
    if floor_vs.is_empty() {
        return ((v_mid - v_ground).max(0.0) / 3.0).floor() as usize;
    }
    let mut best_i = 0usize;
    let mut best_d = f64::INFINITY;
    for (i, &fv) in floor_vs.iter().enumerate() {
        let d = (v_mid - (fv + 1.45)).abs();
        if d < best_d {
            best_d = d;
            best_i = i;
        }
    }
    best_i
}
