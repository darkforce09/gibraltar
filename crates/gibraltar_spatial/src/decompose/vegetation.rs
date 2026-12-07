//! Pass 3.2 vegetation classification, Canopy Height Model (CHM) smoothing, and tree clustering.

use std::collections::HashMap;

use gibraltar_core::coords::LocalBounds;
use glam::DVec3;

use crate::decompose::{
    CellTriRecord, DecomposeConfig, ExtractedTreeCluster, TriClass, VegPriorKind,
};
use crate::dem::DemGrid;

/// Runs Pass 3.2: classifies canopy/shrub triangles, builds a 1 m CHM, smooths it, and extracts
/// discrete Mediterranean tree and maquis shrub crowns via greedy non-maximum suppression.
pub(crate) fn extract_vegetation_pass(
    records: &mut [CellTriRecord],
    roughness_grid: &HashMap<(u16, u16), (DVec3, u32)>,
    cell_bounds: LocalBounds,
    dem: &DemGrid,
    map_extent_m: f64,
    config: &DecomposeConfig,
) -> (u64, Vec<ExtractedTreeCluster>) {
    const CHM_N: usize = 512;
    let mut chm = vec![0.0f32; CHM_N * CHM_N];
    let mut green_sum = vec![0.0f32; CHM_N * CHM_N];
    let mut green_cnt = vec![0u16; CHM_N * CHM_N];
    let mut prior_map = vec![0u8; CHM_N * CHM_N];
    let mut vegetation_tris = 0u64;

    for rec in records.iter_mut() {
        if rec.class != TriClass::Residual {
            continue;
        }
        let hag = rec.cz - rec.dem_z;
        if hag < config.shrub_min_height_m || hag > 35.0 {
            continue;
        }
        let gx2 = (((rec.cx - cell_bounds.min_x) * 0.5).floor() as u16).min(255);
        let gy2 = (((rec.cy - cell_bounds.min_y) * 0.5).floor() as u16).min(255);
        let roughness = roughness_grid
            .get(&(gx2, gy2))
            .map(|&(sum_n, cnt)| {
                if cnt > 1 {
                    (1.0 - sum_n.length() / f64::from(cnt)).clamp(0.0, 1.0)
                } else {
                    0.0
                }
            })
            .unwrap_or(0.0);

        let is_veg = match rec.veg_prior {
            Some(VegPriorKind::Forest | VegPriorKind::Shrub) => {
                (rec.green_score >= 0.14 && roughness >= 0.05)
                    || rec.green_score >= 0.25
                    || (hag >= 2.2
                        && roughness >= 0.16
                        && rec.val_luma < 0.45
                        && rec.slope_deg < 72.0)
            }
            Some(VegPriorKind::ParkOrGarden | VegPriorKind::GrassOrMeadow) => {
                (rec.green_score >= 0.16 && roughness >= 0.07) || rec.green_score >= 0.30
            }
            None => {
                !rec.in_road
                    && hag >= config.tree_min_height_m
                    && rec.green_score >= 0.24
                    && roughness >= 0.09
            }
        };

        if is_veg {
            rec.class = TriClass::Vegetation;
            vegetation_tris += 1;
            let px = ((rec.cx - cell_bounds.min_x).floor() as usize).min(CHM_N - 1);
            let py = ((rec.cy - cell_bounds.min_y).floor() as usize).min(CHM_N - 1);
            let off = py * CHM_N + px;
            if (hag as f32) > chm[off] {
                chm[off] = hag as f32;
            }
            green_sum[off] += rec.green_score;
            green_cnt[off] = green_cnt[off].saturating_add(1);
            if prior_map[off] == 0
                && let Some(p) = rec.veg_prior
            {
                prior_map[off] = match p {
                    VegPriorKind::Forest => 1,
                    VegPriorKind::Shrub => 2,
                    VegPriorKind::ParkOrGarden => 3,
                    VegPriorKind::GrassOrMeadow => 4,
                };
            }
        }
    }

    let mut smooth_chm = vec![0.0f32; CHM_N * CHM_N];
    for y in 0..CHM_N {
        for x in 0..CHM_N {
            let c = chm[y * CHM_N + x];
            if c <= 0.0 {
                continue;
            }
            let mut w_sum = 0.0f32;
            let mut v_sum = 0.0f32;
            for dy in -1i32..=1 {
                let ny = y as i32 + dy;
                if !(0..CHM_N as i32).contains(&ny) {
                    continue;
                }
                for dx in -1i32..=1 {
                    let nx = x as i32 + dx;
                    if !(0..CHM_N as i32).contains(&nx) {
                        continue;
                    }
                    let v = chm[ny as usize * CHM_N + nx as usize];
                    if v > 0.0 {
                        let w = if dx == 0 && dy == 0 {
                            4.0
                        } else if dx == 0 || dy == 0 {
                            2.0
                        } else {
                            1.0
                        };
                        w_sum += w;
                        v_sum += w * v;
                    }
                }
            }
            if w_sum > 0.0 {
                smooth_chm[y * CHM_N + x] = v_sum / w_sum;
            }
        }
    }

    let mut peaks: Vec<(f32, usize, usize)> = Vec::new();
    for y in 1..(CHM_N - 1) {
        for x in 1..(CHM_N - 1) {
            let h = smooth_chm[y * CHM_N + x];
            if (h as f64) < config.shrub_min_height_m {
                continue;
            }
            let mut is_max = true;
            'nb: for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let nh =
                        smooth_chm[(y as i32 + dy) as usize * CHM_N + (x as i32 + dx) as usize];
                    if nh > h {
                        is_max = false;
                        break 'nb;
                    }
                }
            }
            if is_max {
                peaks.push((h, x, y));
            }
        }
    }

    peaks.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut claimed = vec![false; CHM_N * CHM_N];
    let mut trees = Vec::new();

    for (peak_h, px, py) in peaks {
        if claimed[py * CHM_N + px] {
            continue;
        }
        let h_f64 = peak_h as f64;
        let is_shrub = h_f64 < config.tree_min_height_m;
        let p_code = prior_map[py * CHM_N + px];
        if is_shrub && p_code != 1 && p_code != 2 && p_code != 3 {
            continue;
        }

        let sep_r = if is_shrub {
            3.0_f64
        } else {
            (0.30 * h_f64).clamp(2.5, 7.0)
        };
        let max_crown_r = if is_shrub {
            2.5_f64
        } else {
            (0.45 * h_f64).clamp(1.6, 7.5)
        };
        let r_i = max_crown_r.ceil() as i32;
        let thresh = (0.45 * peak_h).max(config.shrub_min_height_m as f32 * 0.7);

        let mut crown_px_count = 0usize;
        let mut g_acc = 0.0f64;
        let mut g_n = 0u64;
        for dy in -r_i..=r_i {
            let ny = py as i32 + dy;
            if !(0..CHM_N as i32).contains(&ny) {
                continue;
            }
            for dx in -r_i..=r_i {
                let nx = px as i32 + dx;
                if !(0..CHM_N as i32).contains(&nx) {
                    continue;
                }
                let dist = ((dx * dx + dy * dy) as f64).sqrt();
                let off = ny as usize * CHM_N + nx as usize;
                if dist <= sep_r {
                    claimed[off] = true;
                }
                if dist <= max_crown_r && smooth_chm[off] >= thresh {
                    crown_px_count += 1;
                    if green_cnt[off] > 0 {
                        g_acc += green_sum[off] as f64;
                        g_n += u64::from(green_cnt[off]);
                    }
                }
            }
        }

        if (!is_shrub && crown_px_count < 3) || (is_shrub && crown_px_count < 2) {
            continue;
        }

        let wx = cell_bounds.min_x + px as f64 + 0.5;
        let wy = cell_bounds.min_y + py as f64 + 0.5;
        let ground_z_m = dem.sample_bilinear(map_extent_m, wx, wy);
        let crown_radius_m = ((crown_px_count as f64) / std::f64::consts::PI)
            .sqrt()
            .clamp(1.0, max_crown_r);
        let mean_greenness = if g_n > 0 { g_acc / g_n as f64 } else { 0.0 };

        let biome_class = if is_shrub || h_f64 < 3.2 {
            "rock_maquis_shrub"
        } else if p_code == 3 || (ground_z_m < 65.0 && p_code != 1 && p_code != 2) {
            "urban_palm_park"
        } else if h_f64 >= 7.5 {
            "mediterranean_pine"
        } else {
            "olive_cypress_woodland"
        };

        trees.push(ExtractedTreeCluster {
            x: wx,
            y: wy,
            ground_z_m,
            canopy_height_m: h_f64,
            crown_radius_m,
            mean_greenness,
            is_shrub,
            biome_class: biome_class.to_owned(),
        });
    }

    (vegetation_tris, trees)
}

/// Mediterranean foliage greenness estimator `(green_score [0..1], value_luma [0..1])`.
pub(crate) fn mediterranean_greenness(rgb: [u8; 3]) -> (f32, f32) {
    let r = f32::from(rgb[0]) / 255.0;
    let g = f32::from(rgb[1]) / 255.0;
    let b = f32::from(rgb[2]) / 255.0;
    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    let delta = max_c - min_c;
    let val = max_c;
    let sat = if max_c > 1e-5 { delta / max_c } else { 0.0 };

    let hue_deg = if delta < 1e-5 {
        0.0
    } else if (max_c - r).abs() < 1e-6 {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max_c - g).abs() < 1e-6 {
        60.0 * (((b - r) / delta) + 2.0)
    } else {
        60.0 * (((r - g) / delta) + 4.0)
    };

    let sum = r + g + b + 1e-5;
    let exg = (2.0 * g - r - b) / sum;

    let in_foliage_hsv = (50.0..=170.0).contains(&hue_deg)
        && sat >= 0.11
        && (0.07..=0.84).contains(&val)
        && g >= b
        && g >= r * 0.86;

    let score = if in_foliage_hsv && exg > 0.01 {
        ((exg * 4.5).clamp(0.0, 0.70) + ((sat - 0.10) * 1.2).clamp(0.0, 0.30)).clamp(0.0, 1.0)
    } else if exg > 0.06 && val < 0.85 {
        (exg * 4.0).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (score, val)
}
