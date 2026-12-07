//! Orthographic facade opening detection: integral-image contrast scoring, morphological
//! extraction, architectural classification, and floor/bay grid regularization.

mod analysis;
mod extract;
mod refine;

use crate::facade::ortho::OrthoFacade;
use crate::facade::{DetectedOpening, OpeningKind};
use crate::reconstruct::ReconstructedFaceMeta;

use analysis::{
    boundary_invalid_fraction, box_fill_ratio, detect_arched_top, detect_shutters_and_color,
    sample_box_stats, sample_frame_color,
};
use extract::{compute_response_and_mask, extract_connected_boxes};
use refine::{
    assign_floor_idx, merge_vertical_transom_pairs, opening_fits_inside_wall,
    regularize_rows_and_columns, seed_procedural_fallback,
};

#[derive(Debug, Clone)]
pub(crate) struct CandidateBox {
    pub(crate) u_min: f64,
    pub(crate) u_max: f64,
    pub(crate) v_min: f64,
    pub(crate) v_max: f64,
    pub(crate) confidence: f32,
    pub(crate) is_ground_door: bool,
    pub(crate) is_arched: bool,
    pub(crate) is_balcony: bool,
    pub(crate) has_shutters: bool,
    pub(crate) shutter_rgb: Option<[u8; 3]>,
    pub(crate) frame_rgb: [u8; 3],
    pub(crate) door_rgb: Option<[u8; 3]>,
    pub(crate) floor_idx: usize,
}

impl CandidateBox {
    #[inline]
    pub(crate) fn width(&self) -> f64 {
        (self.u_max - self.u_min).max(0.0)
    }

    #[inline]
    pub(crate) fn height(&self) -> f64 {
        (self.v_max - self.v_min).max(0.0)
    }

    #[inline]
    pub(crate) fn u_mid(&self) -> f64 {
        0.5 * (self.u_min + self.u_max)
    }

    #[inline]
    pub(crate) fn v_mid(&self) -> f64 {
        0.5 * (self.v_min + self.v_max)
    }
}

/// Detects windows, shutters, arched windows, balconies, and ground-floor entrance doors on an
/// orthographically projected facade, then regularizes them to consistent floor rows and bay columns.
pub fn detect_facade_openings(
    ortho: &OrthoFacade,
    face: &ReconstructedFaceMeta,
    estimated_floor_zs: &[f64],
    next_opening_id: &mut usize,
    procedural_fallback: bool,
) -> Vec<DetectedOpening> {
    if ortho.valid_coverage < 0.22 || face.width_m < 2.0 || face.height_m < 2.0 {
        return Vec::new();
    }

    let w = ortho.width_px;
    let vz = face.v_axis[2].abs().max(0.5);
    let floor_vs: Vec<f64> = estimated_floor_zs
        .iter()
        .map(|&fz| (fz - face.origin[2]) / vz)
        .collect();

    let Some((score_map, thresh, clean)) = compute_response_and_mask(ortho) else {
        return Vec::new();
    };
    let raw_boxes = extract_connected_boxes(ortho, &clean);

    let mut candidates: Vec<CandidateBox> = Vec::new();
    for (x0, x1, y0, y1) in raw_boxes {
        let mut u_min = x0 as f64 / ortho.scale_u;
        let mut u_max = (x1 + 1) as f64 / ortho.scale_u;
        let mut v_min = y0 as f64 / ortho.scale_v;
        let mut v_max = (y1 + 1) as f64 / ortho.scale_v;

        let bw = u_max - u_min;
        let bh = v_max - v_min;
        if bw < 0.56 || bw > 4.2 || bh < 0.72 || bh > 4.6 {
            continue;
        }
        let fill = box_fill_ratio(&clean, w, x0, x1, y0, y1);
        if fill < 0.30 {
            continue;
        }
        if boundary_invalid_fraction(ortho, x0, x1, y0, y1) > 0.22 {
            continue;
        }

        let u_mid = 0.5 * (u_min + u_max);
        let v_ground = ortho.ground_v_at_u(u_mid);
        let dist_above_ground = v_min - v_ground;

        if v_max > face.height_m - 0.40 {
            continue;
        }

        let (mean_score, mean_depth, core_rgb, border_contrast, core_chroma) =
            sample_box_stats(ortho, &score_map, x0, x1, y0, y1);
        if border_contrast < 11.0 && core_chroma < 38.0 {
            continue;
        }

        let is_arched_raw = (v_max - v_min) / (u_max - u_min).max(1e-4) >= 1.02
            && detect_arched_top(&clean, w, x0, x1, y0, y1);

        let is_ground_door =
            dist_above_ground <= 0.65 && (1.55..=4.30).contains(&bh) && (0.72..=3.60).contains(&bw);

        if !is_ground_door {
            let max_win_h = if is_arched_raw { 4.50 } else { 3.10 };
            let aspect = bh / bw.max(1e-4);
            if bw < 0.58
                || bw > 3.10
                || bh < 0.74
                || bh > max_win_h
                || !(0.42..=3.80).contains(&aspect)
            {
                continue;
            }
            if dist_above_ground < 0.45 && bh < 1.35 {
                continue;
            }
        } else {
            if dist_above_ground > 0.04 && dist_above_ground <= 0.62 {
                v_min = (v_ground + 0.04).max(0.05);
            }
            if v_max - v_min > 3.65 {
                v_max = v_min + 2.85;
            }
        }

        let (has_shutters, shutter_rgb) =
            detect_shutters_and_color(ortho, face.median_rgb_srgb, x0, x1, y0, y1);
        if has_shutters && !is_ground_door && bw > 1.35 {
            let trim_u = (bw * 0.10).min(0.20);
            u_min += trim_u;
            u_max -= trim_u;
        }

        let is_arched = !is_ground_door && is_arched_raw;
        let confidence =
            ((mean_score / (thresh * 1.45).max(1.0)) * (0.65 + 0.35 * fill)).clamp(0.15, 1.0);

        let floor_idx = assign_floor_idx(0.5 * (v_min + v_max), v_ground, &floor_vs);
        let near_floor_slab = floor_vs
            .get(floor_idx)
            .is_some_and(|&fv| (v_min - fv).abs() <= 0.42);
        let is_balcony =
            !is_ground_door && (v_max - v_min) >= 1.85 && (near_floor_slab || mean_depth < -0.16);

        let frame_rgb = sample_frame_color(ortho, face.median_rgb_srgb, x0, x1, y0, y1);
        let door_rgb = is_ground_door.then_some(core_rgb);

        candidates.push(CandidateBox {
            u_min,
            u_max,
            v_min,
            v_max,
            confidence,
            is_ground_door,
            is_arched,
            is_balcony,
            has_shutters,
            shutter_rgb,
            frame_rgb,
            door_rgb,
            floor_idx,
        });
    }

    merge_vertical_transom_pairs(&mut candidates);
    regularize_rows_and_columns(&mut candidates);

    if candidates.is_empty()
        && procedural_fallback
        && face.area_m2 >= 18.0
        && face.support_sample_count >= 150
    {
        seed_procedural_fallback(ortho, face, &floor_vs, &mut candidates);
    }

    candidates.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    let mut accepted: Vec<CandidateBox> = Vec::new();
    for mut cand in candidates {
        if cand.width() < 0.50 || cand.height() < 0.65 {
            continue;
        }
        if !opening_fits_inside_wall(&cand, &face.polygon_2d, 0.16) {
            cand.u_min += 0.08;
            cand.u_max -= 0.08;
            cand.v_min += 0.08;
            cand.v_max -= 0.08;
            if cand.width() < 0.50
                || cand.height() < 0.65
                || !opening_fits_inside_wall(&cand, &face.polygon_2d, 0.15)
            {
                continue;
            }
        }
        let overlaps = accepted.iter().any(|ex| {
            cand.u_min < ex.u_max + 0.18
                && cand.u_max > ex.u_min - 0.18
                && cand.v_min < ex.v_max + 0.18
                && cand.v_max > ex.v_min - 0.18
        });
        if overlaps {
            continue;
        }
        accepted.push(cand);
    }

    accepted.sort_by(|a, b| {
        a.floor_idx
            .cmp(&b.floor_idx)
            .then_with(|| a.u_min.total_cmp(&b.u_min))
    });

    let mut out = Vec::with_capacity(accepted.len());
    for cand in accepted {
        let kind = if cand.is_ground_door {
            if cand.width() >= 2.35 {
                OpeningKind::Shopfront
            } else {
                OpeningKind::EntranceDoor
            }
        } else if cand.is_arched {
            OpeningKind::ArchedWindow
        } else if cand.is_balcony {
            OpeningKind::BalconyDoor
        } else if cand.has_shutters {
            OpeningKind::ShutteredWindow
        } else {
            OpeningKind::Window
        };

        let opening_id = *next_opening_id;
        *next_opening_id += 1;

        let shutter_rgb_srgb = if cand.is_ground_door {
            cand.door_rgb
        } else if cand.has_shutters {
            cand.shutter_rgb
        } else {
            None
        };

        out.push(DetectedOpening {
            opening_id,
            face_id: face.face_id,
            floor_idx: cand.floor_idx,
            kind,
            u_min: cand.u_min,
            u_max: cand.u_max,
            v_min: cand.v_min,
            v_max: cand.v_max,
            confidence: cand.confidence,
            has_shutters: cand.has_shutters && !cand.is_ground_door,
            shutter_rgb_srgb,
            frame_rgb_srgb: cand.frame_rgb,
            is_enterable_portal: false,
            door_selection_name: None,
            hinge_pivot_local: None,
        });
    }

    out
}
