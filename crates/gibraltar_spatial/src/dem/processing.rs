//! Pure-Rust DEM signal processing: slope-preserving Gaussian smoothing, exact Meijster 2D
//! Euclidean distance transform, Chamfer distance transform, reclamation lift, and deck grading.

use gibraltar_core::config::Dem24KmConfig;
use rayon::prelude::*;

use crate::dem::grid::DemGrid;

/// Computes per-pixel terrain slope in degrees on a north-down grid via central finite differences.
pub fn compute_slope_deg_grid(data: &[f32], rows: usize, cols: usize, cell_m: f32) -> Vec<f32> {
    let inv_2h = 1.0 / (2.0 * cell_m);
    let inv_h = 1.0 / cell_m;
    let out: Vec<Vec<f32>> = (0..rows)
        .into_par_iter()
        .map(|r| {
            let mut row_out = vec![0.0f32; cols];
            let r_prev = r.saturating_sub(1);
            let r_next = (r + 1).min(rows - 1);
            let dy_scale = if r == 0 || r + 1 == rows {
                inv_h
            } else {
                inv_2h
            };
            for (c, slot) in row_out.iter_mut().enumerate() {
                let c_prev = c.saturating_sub(1);
                let c_next = (c + 1).min(cols - 1);
                let dx_scale = if c == 0 || c + 1 == cols {
                    inv_h
                } else {
                    inv_2h
                };
                let dz_dx = (data[r * cols + c_next] - data[r * cols + c_prev]) * dx_scale;
                let dz_dy = (data[r_next * cols + c] - data[r_prev * cols + c]) * dy_scale;
                *slot = dz_dx.hypot(dz_dy).atan().to_degrees();
            }
            row_out
        })
        .collect();
    out.into_iter().flatten().collect()
}

/// Smooths gentle terrain (`slope < min_deg`) with a separable Gaussian kernel while keeping steep
/// cliffs (`slope >= max_deg`) raw and preserving sea (`<= 0.05 m`) at `0.0`.
pub fn slope_preserving_smooth(
    dem: &mut DemGrid,
    cell_m: f32,
    sigma: f64,
    slope_min_deg: f32,
    slope_max_deg: f32,
) {
    let (rows, cols) = dem.dimensions();
    let slopes = compute_slope_deg_grid(dem.data(), rows, cols, cell_m);
    let gentle = gaussian_blur_separable(dem.data(), rows, cols, sigma);
    let span = (slope_max_deg - slope_min_deg).max(0.1);

    let data = dem.data_mut();
    for i in 0..data.len() {
        if data[i] <= 0.05 {
            data[i] = 0.0;
        } else {
            let cliff_w = ((slopes[i] - slope_min_deg) / span).clamp(0.0, 1.0);
            data[i] = data[i] * cliff_w + gentle[i] * (1.0 - cliff_w);
        }
    }
}

/// Raises land cells below `reclamation_elevation_m` with a feathered coastal embankment ramp.
pub fn apply_reclamation_lift(dem: &mut DemGrid, land_mask: &[bool], cfg: &Dem24KmConfig) -> usize {
    let (rows, cols) = dem.dimensions();
    let dist_in = euclidean_distance_transform_2d(land_mask, rows, cols);
    let feather = cfg.reclamation_feather_px.max(0.1) as f32;
    let target = cfg.reclamation_elevation_m as f32;
    let data = dem.data_mut();
    let mut lifted = 0usize;
    for i in 0..data.len() {
        if land_mask[i] {
            let rz = (dist_in[i] / feather).clamp(0.0, 1.0) * target;
            if data[i] < rz {
                data[i] = rz;
                lifted += 1;
            }
        }
    }
    lifted
}

/// Smoothly raises the airport runway/isthmus deck so underground tunnel bores stay dry above sea level.
pub fn apply_runway_deck_grade(
    dem: &mut DemGrid,
    land_mask: &[bool],
    extent_m: f64,
    cfg: &Dem24KmConfig,
) {
    let (rows, cols) = dem.dimensions();
    let scale = (rows - 1) as f64 / extent_m;
    let r_y_max = (((extent_m - cfg.runway_y_min_m) * scale).round() as usize).min(rows - 1);
    let r_y_min = (((extent_m - cfg.runway_y_max_m) * scale).round() as usize).min(rows - 1);
    let c_x_min = ((cfg.runway_x_min_m * scale).round() as usize).min(cols - 1);
    let c_x_max = ((cfg.runway_x_max_m * scale).round() as usize).min(cols - 1);
    let target = cfg.runway_deck_elevation_m as f32;
    let data = dem.data_mut();

    for r in r_y_min..=r_y_max {
        let wy = extent_m - (r as f64 / scale);
        let wy_lin = ((wy - cfg.runway_core_y_min_m) / cfg.runway_feather_y_south_m)
            .min((cfg.runway_core_y_max_m - wy) / cfg.runway_feather_y_north_m)
            .clamp(0.0, 1.0);
        let wy_s = wy_lin * wy_lin * (3.0 - 2.0 * wy_lin);
        for c in c_x_min..=c_x_max {
            let idx = r * cols + c;
            if !land_mask[idx] {
                continue;
            }
            let wx = c as f64 / scale;
            let wx_lin = ((wx - cfg.runway_core_x_min_m) / cfg.runway_feather_x_m)
                .min((cfg.runway_core_x_max_m - wx) / cfg.runway_feather_x_m)
                .clamp(0.0, 1.0);
            let wx_s = wx_lin * wx_lin * (3.0 - 2.0 * wx_lin);
            let deck_w = (wy_s * wx_s) as f32;
            let cur = data[idx];
            let candidate = cur + (target - cur) * deck_w;
            if candidate > cur {
                data[idx] = candidate;
            }
        }
    }
}

/// Exact O(N) Meijster 2D Euclidean distance transform (in pixels) from `false` background cells.
pub fn euclidean_distance_transform_2d(foreground: &[bool], rows: usize, cols: usize) -> Vec<f32> {
    let inf = (rows + cols) as u32;
    let mut g = vec![0u32; rows * cols];

    for c in 0..cols {
        g[c] = if foreground[c] { inf } else { 0 };
        for r in 1..rows {
            let idx = r * cols + c;
            g[idx] = if foreground[idx] {
                g[(r - 1) * cols + c].saturating_add(1).min(inf)
            } else {
                0
            };
        }
        for r in (0..rows - 1).rev() {
            let idx = r * cols + c;
            let below = g[(r + 1) * cols + c].saturating_add(1);
            if below < g[idx] {
                g[idx] = below;
            }
        }
    }

    let rows_out: Vec<Vec<f32>> = (0..rows)
        .into_par_iter()
        .map(|r| {
            let row_g = &g[r * cols..(r + 1) * cols];
            let mut s = vec![0usize; cols];
            let mut t = vec![0isize; cols];
            let mut q = 0usize;
            s[0] = 0;
            t[0] = 0;

            let f = |x: isize, i: usize| -> i64 {
                let dx = x - i as isize;
                let gi = i64::from(row_g[i]);
                (dx as i64) * (dx as i64) + gi * gi
            };
            let sep = |i: usize, u: usize| -> isize {
                let ui = u as i64;
                let ii = i as i64;
                let gu = i64::from(row_g[u]);
                let gi = i64::from(row_g[i]);
                ((ui * ui - ii * ii + gu * gu - gi * gi) / (2 * (ui - ii))) as isize
            };

            for u in 1..cols {
                while f(t[q], s[q]) > f(t[q], u) {
                    if q == 0 {
                        break;
                    }
                    q -= 1;
                }
                if q == 0 && f(t[0], s[0]) > f(t[0], u) {
                    s[0] = u;
                    t[0] = 0;
                } else {
                    let w = sep(s[q], u) + 1;
                    if w < cols as isize {
                        q += 1;
                        s[q] = u;
                        t[q] = w;
                    }
                }
            }

            let mut out = vec![0.0f32; cols];
            for u in (0..cols).rev() {
                while (u as isize) < t[q] {
                    q -= 1;
                }
                out[u] = (f(u as isize, s[q]) as f64).sqrt() as f32;
            }
            out
        })
        .collect();

    rows_out.into_iter().flatten().collect()
}

/// Fast 2-pass Chamfer 2D distance transform in metres from `false` (land) pixels.
pub fn chamfer_distance_2d(ocean_mask: &[bool], rows: usize, cols: usize, cell_m: f32) -> Vec<f32> {
    let mut dist: Vec<f32> = ocean_mask
        .iter()
        .map(|&is_ocean| if is_ocean { 1e9 } else { 0.0 })
        .collect();
    let d1 = cell_m;
    let d2 = cell_m * std::f32::consts::SQRT_2;

    for r in 0..rows {
        let base = r * cols;
        if r > 0 {
            let prev = (r - 1) * cols;
            for c in 0..cols {
                let mut v = dist[base + c].min(dist[prev + c] + d1);
                if c > 0 {
                    v = v.min(dist[prev + c - 1] + d2);
                }
                if c + 1 < cols {
                    v = v.min(dist[prev + c + 1] + d2);
                }
                dist[base + c] = v;
            }
        }
        for c in 1..cols {
            let cand = dist[base + c - 1] + d1;
            if cand < dist[base + c] {
                dist[base + c] = cand;
            }
        }
    }

    for r in (0..rows).rev() {
        let base = r * cols;
        if r + 1 < rows {
            let next = (r + 1) * cols;
            for c in 0..cols {
                let mut v = dist[base + c].min(dist[next + c] + d1);
                if c > 0 {
                    v = v.min(dist[next + c - 1] + d2);
                }
                if c + 1 < cols {
                    v = v.min(dist[next + c + 1] + d2);
                }
                dist[base + c] = v;
            }
        }
        for c in (0..cols - 1).rev() {
            let cand = dist[base + c + 1] + d1;
            if cand < dist[base + c] {
                dist[base + c] = cand;
            }
        }
    }

    dist
}

fn gaussian_blur_separable(data: &[f32], rows: usize, cols: usize, sigma: f64) -> Vec<f32> {
    let radius = (sigma * 4.0).ceil().max(1.0) as isize;
    let mut kernel = Vec::with_capacity((2 * radius + 1) as usize);
    let mut sum = 0.0f64;
    for k in -radius..=radius {
        let w = (-(k as f64 * k as f64) / (2.0 * sigma * sigma)).exp();
        kernel.push(w as f32);
        sum += w;
    }
    for w in &mut kernel {
        *w /= sum as f32;
    }

    let horiz: Vec<Vec<f32>> = (0..rows)
        .into_par_iter()
        .map(|r| {
            let src = &data[r * cols..(r + 1) * cols];
            let mut dst = vec![0.0f32; cols];
            for (c, slot) in dst.iter_mut().enumerate().take(cols) {
                let mut acc = 0.0f32;
                for (ki, &w) in kernel.iter().enumerate() {
                    let cc =
                        (c as isize + ki as isize - radius).clamp(0, cols as isize - 1) as usize;
                    acc += src[cc] * w;
                }
                *slot = acc;
            }
            dst
        })
        .collect();
    let horiz_flat: Vec<f32> = horiz.into_iter().flatten().collect();

    let vert: Vec<Vec<f32>> = (0..rows)
        .into_par_iter()
        .map(|r| {
            let mut dst = vec![0.0f32; cols];
            for (c, slot) in dst.iter_mut().enumerate() {
                let mut acc = 0.0f32;
                for (ki, &w) in kernel.iter().enumerate() {
                    let rr =
                        (r as isize + ki as isize - radius).clamp(0, rows as isize - 1) as usize;
                    acc += horiz_flat[rr * cols + c] * w;
                }
                *slot = acc;
            }
            dst
        })
        .collect();
    vert.into_iter().flatten().collect()
}
