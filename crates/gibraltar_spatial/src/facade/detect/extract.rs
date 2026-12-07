//! Integral-image contrast response, morphological cleanup, and valley-splitting blob extraction.

use std::collections::VecDeque;

use crate::facade::detect::analysis::{is_ground_foliage, luma_f64, rgb_saturation};
use crate::facade::ortho::OrthoFacade;

pub(crate) fn compute_response_and_mask(ortho: &OrthoFacade) -> Option<(Vec<f32>, f32, Vec<bool>)> {
    let w = ortho.width_px;
    let h = ortho.height_px;
    let n_px = w * h;

    let mut int_cnt = vec![0u32; (w + 1) * (h + 1)];
    let mut int_r = vec![0f64; (w + 1) * (h + 1)];
    let mut int_g = vec![0f64; (w + 1) * (h + 1)];
    let mut int_b = vec![0f64; (w + 1) * (h + 1)];
    let mut int_l = vec![0f64; (w + 1) * (h + 1)];

    let mut active_lumas: Vec<f32> = Vec::with_capacity(n_px / 2);

    for iy in 0..h {
        let mut row_cnt = 0u32;
        let mut row_r = 0.0;
        let mut row_g = 0.0;
        let mut row_b = 0.0;
        let mut row_l = 0.0;
        for ix in 0..w {
            if ortho.is_active(ix, iy) {
                let c = ortho.rgb[ortho.idx(ix, iy)];
                let l = luma_f64(c);
                row_cnt += 1;
                row_r += f64::from(c[0]);
                row_g += f64::from(c[1]);
                row_b += f64::from(c[2]);
                row_l += l;
                active_lumas.push(l as f32);
            }
            let dst = (iy + 1) * (w + 1) + (ix + 1);
            let up = iy * (w + 1) + (ix + 1);
            int_cnt[dst] = int_cnt[up] + row_cnt;
            int_r[dst] = int_r[up] + row_r;
            int_g[dst] = int_g[up] + row_g;
            int_b[dst] = int_b[up] + row_b;
            int_l[dst] = int_l[up] + row_l;
        }
    }

    if active_lumas.len() < 120 {
        return None;
    }

    let mean_luma =
        active_lumas.iter().map(|&v| f64::from(v)).sum::<f64>() / active_lumas.len() as f64;
    let var_luma = active_lumas
        .iter()
        .map(|&v| {
            let d = f64::from(v) - mean_luma;
            d * d
        })
        .sum::<f64>()
        / active_lumas.len() as f64;
    let std_luma = var_luma.sqrt();

    let rad_x = (1.40 * ortho.scale_u).round().clamp(10.0, 44.0) as usize;
    let rad_y = (1.20 * ortho.scale_v).round().clamp(8.0, 38.0) as usize;

    let mut score_map = vec![0.0_f32; n_px];
    let mut active_scores: Vec<f32> = Vec::with_capacity(active_lumas.len());

    let query_sum_u32 = |tbl: &[u32], x0: usize, y0: usize, x1: usize, y1: usize| -> u32 {
        tbl[y1 * (w + 1) + x1] + tbl[y0 * (w + 1) + x0]
            - tbl[y0 * (w + 1) + x1]
            - tbl[y1 * (w + 1) + x0]
    };
    let query_sum_f64 = |tbl: &[f64], x0: usize, y0: usize, x1: usize, y1: usize| -> f64 {
        tbl[y1 * (w + 1) + x1] + tbl[y0 * (w + 1) + x0]
            - tbl[y0 * (w + 1) + x1]
            - tbl[y1 * (w + 1) + x0]
    };

    for iy in 0..h {
        let y0 = iy.saturating_sub(rad_y);
        let y1 = (iy + rad_y + 1).min(h);
        let v_m = ortho.px_to_v(iy);
        for ix in 0..w {
            let i = ortho.idx(ix, iy);
            if !ortho.is_active(ix, iy) {
                continue;
            }
            let x0 = ix.saturating_sub(rad_x);
            let x1 = (ix + rad_x + 1).min(w);
            let cnt = query_sum_u32(&int_cnt, x0, y0, x1, y1);
            if cnt < 16 {
                continue;
            }
            let inv_c = 1.0 / f64::from(cnt);
            let bg_r = query_sum_f64(&int_r, x0, y0, x1, y1) * inv_c;
            let bg_g = query_sum_f64(&int_g, x0, y0, x1, y1) * inv_c;
            let bg_b = query_sum_f64(&int_b, x0, y0, x1, y1) * inv_c;
            let bg_l = query_sum_f64(&int_l, x0, y0, x1, y1) * inv_c;

            let c = ortho.rgb[i];
            let l = luma_f64(c);

            if v_m < ortho.v_ground_m[ix] + 2.2 && is_ground_foliage(c) {
                continue;
            }

            let dark_drop = (bg_l - l).max(0.0);
            let dr = f64::from(c[0]) - bg_r;
            let dg = f64::from(c[1]) - bg_g;
            let db = f64::from(c[2]) - bg_b;
            let chroma_dist = (dr * dr + dg * dg + db * db).sqrt();
            let sat = rgb_saturation(c);
            let chroma_weight = if sat >= 0.24 && !is_ground_foliage(c) {
                0.48
            } else {
                0.24
            };
            let chroma_term = if l <= bg_l + 10.0 {
                chroma_weight * chroma_dist
            } else {
                0.0
            };

            let d = f64::from(ortho.depth_m[i]);
            let recess_bonus = if d < -0.10 {
                ((-d - 0.10) * 38.0).min(20.0)
            } else {
                0.0
            };

            let resp = (dark_drop + chroma_term + recess_bonus) as f32;
            score_map[i] = resp;
            active_scores.push(resp);
        }
    }

    if active_scores.len() < 120 {
        return None;
    }

    active_scores.sort_by(f32::total_cmp);
    let p78 = active_scores[(active_scores.len() * 78) / 100];
    let p92 = active_scores[(active_scores.len() * 92) / 100];
    let std_floor = (std_luma as f32 * 0.78).clamp(18.0, 34.0);
    let thresh = p78.max(std_floor).min((p92 * 0.85).max(std_floor));

    let mut mask = vec![false; n_px];
    for i in 0..n_px {
        if score_map[i] >= thresh {
            mask[i] = true;
        }
    }

    let closed = morph_erode_3x3(&morph_dilate_3x3(&mask, w, h), w, h);
    let clean = morph_dilate_3x3(&morph_erode_3x3(&closed, w, h), w, h);
    Some((score_map, thresh, clean))
}

pub(crate) fn extract_connected_boxes(
    ortho: &OrthoFacade,
    clean: &[bool],
) -> Vec<(usize, usize, usize, usize)> {
    let w = ortho.width_px;
    let h = ortho.height_px;
    let mut visited = vec![false; w * h];
    let mut raw_boxes: Vec<(usize, usize, usize, usize)> = Vec::new();
    let mut queue: VecDeque<(usize, usize)> = VecDeque::new();

    for iy in 0..h {
        for ix in 0..w {
            let start = iy * w + ix;
            if !clean[start] || visited[start] {
                continue;
            }
            visited[start] = true;
            queue.push_back((ix, iy));
            let (mut x0, mut x1, mut y0, mut y1) = (ix, ix, iy, iy);
            let mut area_px = 0usize;

            while let Some((cx, cy)) = queue.pop_front() {
                area_px += 1;
                x0 = x0.min(cx);
                x1 = x1.max(cx);
                y0 = y0.min(cy);
                y1 = y1.max(cy);

                let neighbors = [
                    (cx.wrapping_sub(1), cy),
                    (cx + 1, cy),
                    (cx, cy.wrapping_sub(1)),
                    (cx, cy + 1),
                ];
                for (nx, ny) in neighbors {
                    if nx < w && ny < h {
                        let ni = ny * w + nx;
                        if clean[ni] && !visited[ni] {
                            visited[ni] = true;
                            queue.push_back((nx, ny));
                        }
                    }
                }
            }

            let min_blob_px = ((0.30 * ortho.scale_u * ortho.scale_v) as usize).max(12);
            if area_px >= min_blob_px {
                split_merged_component(
                    clean,
                    w,
                    ortho.scale_u,
                    ortho.scale_v,
                    x0,
                    x1,
                    y0,
                    y1,
                    &mut raw_boxes,
                    0,
                );
            }
        }
    }
    raw_boxes
}

#[allow(clippy::too_many_arguments)]
fn split_merged_component(
    mask: &[bool],
    stride: usize,
    scale_u: f64,
    scale_v: f64,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
    out: &mut Vec<(usize, usize, usize, usize)>,
    depth: usize,
) {
    let bw = (x1 - x0 + 1) as f64 / scale_u;
    let bh = (y1 - y0 + 1) as f64 / scale_v;

    if depth < 4 && bw > 2.65 {
        let span_x = x1 - x0 + 1;
        let mut col_counts = vec![0usize; span_x];
        for (ci, col) in col_counts.iter_mut().enumerate() {
            let ix = x0 + ci;
            let mut cnt = 0;
            for iy in y0..=y1 {
                if mask[iy * stride + ix] {
                    cnt += 1;
                }
            }
            *col = cnt;
        }
        let max_c = col_counts.iter().copied().max().unwrap_or(0);
        let lo = (span_x * 18) / 100;
        let hi = (span_x * 82) / 100;
        if max_c >= 4 && lo < hi {
            let mut best_i = None;
            let mut best_val = usize::MAX;
            for (ci, &val) in col_counts.iter().enumerate().take(hi).skip(lo) {
                if val < best_val {
                    best_val = val;
                    best_i = Some(ci);
                }
            }
            if let Some(ci) = best_i
                && (best_val as f64) <= (max_c as f64) * 0.42
            {
                let split_x = x0 + ci;
                if split_x > x0 + 2 && split_x + 2 < x1 {
                    if let Some(b) = tight_bbox(mask, stride, x0, split_x - 1, y0, y1) {
                        split_merged_component(
                            mask,
                            stride,
                            scale_u,
                            scale_v,
                            b.0,
                            b.1,
                            b.2,
                            b.3,
                            out,
                            depth + 1,
                        );
                    }
                    if let Some(b) = tight_bbox(mask, stride, split_x + 1, x1, y0, y1) {
                        split_merged_component(
                            mask,
                            stride,
                            scale_u,
                            scale_v,
                            b.0,
                            b.1,
                            b.2,
                            b.3,
                            out,
                            depth + 1,
                        );
                    }
                    return;
                }
            }
        }
    }

    if depth < 4 && bh > 3.25 {
        let span_y = y1 - y0 + 1;
        let mut row_counts = vec![0usize; span_y];
        for (ri, row) in row_counts.iter_mut().enumerate() {
            let iy = y0 + ri;
            let mut cnt = 0;
            for ix in x0..=x1 {
                if mask[iy * stride + ix] {
                    cnt += 1;
                }
            }
            *row = cnt;
        }
        let max_r = row_counts.iter().copied().max().unwrap_or(0);
        let lo = (span_y * 22) / 100;
        let hi = (span_y * 78) / 100;
        if max_r >= 4 && lo < hi {
            let mut best_i = None;
            let mut best_val = usize::MAX;
            for (ri, &val) in row_counts.iter().enumerate().take(hi).skip(lo) {
                if val < best_val {
                    best_val = val;
                    best_i = Some(ri);
                }
            }
            if let Some(ri) = best_i
                && (best_val as f64) <= (max_r as f64) * 0.28
            {
                let split_y = y0 + ri;
                if split_y > y0 + 2 && split_y + 2 < y1 {
                    if let Some(b) = tight_bbox(mask, stride, x0, x1, y0, split_y - 1) {
                        split_merged_component(
                            mask,
                            stride,
                            scale_u,
                            scale_v,
                            b.0,
                            b.1,
                            b.2,
                            b.3,
                            out,
                            depth + 1,
                        );
                    }
                    if let Some(b) = tight_bbox(mask, stride, x0, x1, split_y + 1, y1) {
                        split_merged_component(
                            mask,
                            stride,
                            scale_u,
                            scale_v,
                            b.0,
                            b.1,
                            b.2,
                            b.3,
                            out,
                            depth + 1,
                        );
                    }
                    return;
                }
            }
        }
    }

    out.push((x0, x1, y0, y1));
}

fn tight_bbox(
    mask: &[bool],
    stride: usize,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
) -> Option<(usize, usize, usize, usize)> {
    let (mut nx0, mut nx1, mut ny0, mut ny1) = (usize::MAX, 0usize, usize::MAX, 0usize);
    let mut cnt = 0usize;
    for iy in y0..=y1 {
        for ix in x0..=x1 {
            if mask[iy * stride + ix] {
                cnt += 1;
                nx0 = nx0.min(ix);
                nx1 = nx1.max(ix);
                ny0 = ny0.min(iy);
                ny1 = ny1.max(iy);
            }
        }
    }
    (cnt >= 12 && nx0 <= nx1 && ny0 <= ny1).then_some((nx0, nx1, ny0, ny1))
}

fn morph_dilate_3x3(src: &[bool], w: usize, h: usize) -> Vec<bool> {
    let mut dst = vec![false; w * h];
    for iy in 0..h {
        let y0 = iy.saturating_sub(1);
        let y1 = (iy + 1).min(h - 1);
        for ix in 0..w {
            let x0 = ix.saturating_sub(1);
            let x1 = (ix + 1).min(w - 1);
            let mut any = false;
            'outer: for ny in y0..=y1 {
                for nx in x0..=x1 {
                    if src[ny * w + nx] {
                        any = true;
                        break 'outer;
                    }
                }
            }
            dst[iy * w + ix] = any;
        }
    }
    dst
}

fn morph_erode_3x3(src: &[bool], w: usize, h: usize) -> Vec<bool> {
    let mut dst = vec![false; w * h];
    for iy in 0..h {
        let y0 = iy.saturating_sub(1);
        let y1 = (iy + 1).min(h - 1);
        for ix in 0..w {
            let x0 = ix.saturating_sub(1);
            let x1 = (ix + 1).min(w - 1);
            let mut all = true;
            'outer: for ny in y0..=y1 {
                for nx in x0..=x1 {
                    if !src[ny * w + nx] {
                        all = false;
                        break 'outer;
                    }
                }
            }
            dst[iy * w + ix] = all;
        }
    }
    dst
}
