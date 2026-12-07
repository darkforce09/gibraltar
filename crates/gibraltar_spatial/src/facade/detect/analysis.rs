//! Per-box facade visual cues: arch geometry, louvered shutters, frame tone, and contrast checks.

use crate::facade::ortho::OrthoFacade;

pub(crate) fn detect_arched_top(
    mask: &[bool],
    stride: usize,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
) -> bool {
    let sw = x1 - x0 + 1;
    let sh = y1 - y0 + 1;
    if sw < 8 || sh < 12 {
        return false;
    }
    let top_h = (sh * 24) / 100;
    let corner_w = (sw * 24) / 100;
    if top_h < 2 || corner_w < 2 {
        return false;
    }
    let y_start = y1 + 1 - top_h;
    let left_fill = box_fill_ratio(mask, stride, x0, x0 + corner_w - 1, y_start, y1);
    let right_fill = box_fill_ratio(mask, stride, x1 + 1 - corner_w, x1, y_start, y1);
    let mid_fill = box_fill_ratio(mask, stride, x0 + corner_w, x1 - corner_w, y_start, y1);
    left_fill < 0.42 && right_fill < 0.42 && mid_fill > 0.64
}

pub(crate) fn detect_shutters_and_color(
    ortho: &OrthoFacade,
    wall_rgb: [u8; 3],
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
) -> (bool, Option<[u8; 3]>) {
    let strip_px = (0.28 * ortho.scale_u).round().clamp(3.0, 10.0) as usize;
    let wall_l = luma_f64(wall_rgb);
    let mut shutter_pixels: Vec<[u8; 3]> = Vec::new();
    let mut total_checked = 0usize;

    let left_range = x0.saturating_sub(strip_px)..x0;
    let right_range = (x1 + 1)..(x1 + 1 + strip_px).min(ortho.width_px);

    for iy in y0..=y1 {
        for ix in left_range.clone().chain(right_range.clone()) {
            if !ortho.is_active(ix, iy) {
                continue;
            }
            total_checked += 1;
            let c = ortho.rgb[ortho.idx(ix, iy)];
            let l = luma_f64(c);
            let dr = f64::from(c[0]) - f64::from(wall_rgb[0]);
            let dg = f64::from(c[1]) - f64::from(wall_rgb[1]);
            let db = f64::from(c[2]) - f64::from(wall_rgb[2]);
            let cd = (dr * dr + dg * dg + db * db).sqrt();
            if (wall_l - l) > 22.0 && cd > 26.0 && l < 135.0 {
                shutter_pixels.push(c);
            }
        }
    }

    if total_checked >= 20 && (shutter_pixels.len() as f64 / total_checked as f64) >= 0.30 {
        let med = median_rgb(&mut shutter_pixels);
        return (true, Some(med));
    }

    let inner_w = ((x1 - x0 + 1) * 22 / 100).max(2);
    let mut inner_colored: Vec<[u8; 3]> = Vec::new();
    let mut inner_total = 0usize;
    let l_end = (x0 + inner_w).min(x1);
    let r_start = x1.saturating_sub(inner_w).max(x0);
    for iy in y0..=y1 {
        for ix in (x0..=l_end).chain(r_start..=x1) {
            if !ortho.is_active(ix, iy) {
                continue;
            }
            inner_total += 1;
            let c = ortho.rgb[ortho.idx(ix, iy)];
            let sat = rgb_saturation(c);
            let l = luma_f64(c);
            if sat >= 0.20 && l < 130.0 && (wall_l - l) > 25.0 {
                inner_colored.push(c);
            }
        }
    }
    if inner_total >= 20 && (inner_colored.len() as f64 / inner_total as f64) >= 0.36 {
        let med = median_rgb(&mut inner_colored);
        (true, Some(med))
    } else {
        (false, None)
    }
}

pub(crate) fn sample_frame_color(
    ortho: &OrthoFacade,
    wall_rgb: [u8; 3],
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
) -> [u8; 3] {
    let mut border_px: Vec<[u8; 3]> = Vec::new();
    let bx0 = x0.saturating_sub(2);
    let bx1 = (x1 + 2).min(ortho.width_px - 1);
    let by0 = y0.saturating_sub(2);
    let by1 = (y1 + 2).min(ortho.height_px - 1);
    for ix in bx0..=bx1 {
        for iy in [by0, by1] {
            if ortho.is_active(ix, iy) {
                border_px.push(ortho.rgb[ortho.idx(ix, iy)]);
            }
        }
    }
    if border_px.len() >= 8 {
        let m = median_rgb(&mut border_px);
        [
            m[0].saturating_add(12),
            m[1].saturating_add(12),
            m[2].saturating_add(10),
        ]
    } else {
        [
            wall_rgb[0].saturating_add(14),
            wall_rgb[1].saturating_add(14),
            wall_rgb[2].saturating_add(12),
        ]
    }
}

pub(crate) fn sample_box_stats(
    ortho: &OrthoFacade,
    score_map: &[f32],
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
) -> (f32, f32, [u8; 3], f64, f64) {
    let mut s_sum = 0.0_f64;
    let mut d_sum = 0.0_f64;
    let mut core_l_sum = 0.0_f64;
    let mut cnt = 0usize;
    let mut rgbs: Vec<[u8; 3]> = Vec::new();
    for iy in y0..=y1 {
        for ix in x0..=x1 {
            let i = ortho.idx(ix, iy);
            if ortho.is_active(ix, iy) {
                s_sum += f64::from(score_map[i]);
                d_sum += f64::from(ortho.depth_m[i]);
                core_l_sum += luma_f64(ortho.rgb[i]);
                rgbs.push(ortho.rgb[i]);
                cnt += 1;
            }
        }
    }
    if cnt == 0 {
        return (0.0, 0.0, [78, 62, 52], 0.0, 0.0);
    }

    let mut ring_l_sum = 0.0_f64;
    let mut ring_r_sum = 0.0_f64;
    let mut ring_g_sum = 0.0_f64;
    let mut ring_b_sum = 0.0_f64;
    let mut ring_cnt = 0usize;
    let rx0 = x0.saturating_sub(5);
    let rx1 = (x1 + 5).min(ortho.width_px - 1);
    let ry0 = y0.saturating_sub(5);
    let ry1 = (y1 + 5).min(ortho.height_px - 1);
    for iy in ry0..=ry1 {
        for ix in rx0..=rx1 {
            let inside = ix >= x0.saturating_sub(1)
                && ix <= (x1 + 1).min(ortho.width_px - 1)
                && iy >= y0.saturating_sub(1)
                && iy <= (y1 + 1).min(ortho.height_px - 1);
            if !inside && ortho.is_active(ix, iy) {
                let c = ortho.rgb[ortho.idx(ix, iy)];
                ring_l_sum += luma_f64(c);
                ring_r_sum += f64::from(c[0]);
                ring_g_sum += f64::from(c[1]);
                ring_b_sum += f64::from(c[2]);
                ring_cnt += 1;
            }
        }
    }

    let med = median_rgb(&mut rgbs);
    let core_l = core_l_sum / cnt as f64;
    let (border_contrast, core_chroma) = if ring_cnt >= 12 {
        let rl = ring_l_sum / ring_cnt as f64;
        let rr = ring_r_sum / ring_cnt as f64;
        let rg = ring_g_sum / ring_cnt as f64;
        let rb = ring_b_sum / ring_cnt as f64;
        let dr = f64::from(med[0]) - rr;
        let dg = f64::from(med[1]) - rg;
        let db = f64::from(med[2]) - rb;
        ((rl - core_l).max(0.0), (dr * dr + dg * dg + db * db).sqrt())
    } else {
        (20.0, 0.0)
    };
    (
        (s_sum / cnt as f64) as f32,
        (d_sum / cnt as f64) as f32,
        med,
        border_contrast,
        core_chroma,
    )
}

pub(crate) fn boundary_invalid_fraction(
    ortho: &OrthoFacade,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
) -> f64 {
    let mut bad = 0usize;
    let mut total = 0usize;
    let bx0 = x0.saturating_sub(2);
    let bx1 = (x1 + 2).min(ortho.width_px - 1);
    let by0 = y0.saturating_sub(2);
    let by1 = (y1 + 2).min(ortho.height_px - 1);
    for ix in bx0..=bx1 {
        for iy in [by0, by1] {
            total += 1;
            if !ortho.in_poly[ortho.idx(ix, iy)] {
                bad += 1;
            }
        }
    }
    for iy in by0..=by1 {
        for ix in [bx0, bx1] {
            total += 1;
            if !ortho.in_poly[ortho.idx(ix, iy)] {
                bad += 1;
            }
        }
    }
    bad as f64 / total.max(1) as f64
}

pub(crate) fn box_fill_ratio(
    mask: &[bool],
    stride: usize,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
) -> f32 {
    if x0 > x1 || y0 > y1 {
        return 0.0;
    }
    let mut hits = 0usize;
    let total = (x1 - x0 + 1) * (y1 - y0 + 1);
    for iy in y0..=y1 {
        for ix in x0..=x1 {
            if mask[iy * stride + ix] {
                hits += 1;
            }
        }
    }
    hits as f32 / total.max(1) as f32
}

#[inline]
pub(crate) fn rgb_saturation(c: [u8; 3]) -> f32 {
    let r = f32::from(c[0]) / 255.0;
    let g = f32::from(c[1]) / 255.0;
    let b = f32::from(c[2]) / 255.0;
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    if mx > 1e-4 { (mx - mn) / mx } else { 0.0 }
}

#[inline]
pub(crate) fn luma_f64(c: [u8; 3]) -> f64 {
    0.299 * f64::from(c[0]) + 0.587 * f64::from(c[1]) + 0.114 * f64::from(c[2])
}

pub(crate) fn is_ground_foliage(rgb: [u8; 3]) -> bool {
    let r = f32::from(rgb[0]) / 255.0;
    let g = f32::from(rgb[1]) / 255.0;
    let b = f32::from(rgb[2]) / 255.0;
    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    let sat = if max_c > 1e-4 {
        (max_c - min_c) / max_c
    } else {
        0.0
    };
    let exg = (2.0 * g - r - b) / (r + g + b + 1e-4);
    g > r * 1.06 && g > b * 1.08 && sat > 0.22 && exg > 0.08 && max_c < 0.72
}

fn median_rgb(rgbs: &mut [[u8; 3]]) -> [u8; 3] {
    if rgbs.is_empty() {
        return [80, 74, 68];
    }
    let mut rs: Vec<u8> = rgbs.iter().map(|c| c[0]).collect();
    let mut gs: Vec<u8> = rgbs.iter().map(|c| c[1]).collect();
    let mut bs: Vec<u8> = rgbs.iter().map(|c| c[2]).collect();
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = rgbs.len() / 2;
    [rs[mid], gs[mid], bs[mid]]
}
