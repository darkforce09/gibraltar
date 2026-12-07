//! Pass 3.3 modular linear infrastructure segmentation (`wall`, `fence`, `city_wall`, `pier`).

use std::collections::HashMap;

use gibraltar_core::coords::LocalBounds;

use crate::decompose::{ExtractedInfraSegment, LinearInfraInput, linear_infra_spec};
use crate::dem::DemGrid;

pub(crate) fn extract_infra_pass(
    infra_lines: &[LinearInfraInput],
    infra_z_grid: HashMap<(u16, u16), Vec<f32>>,
    cell_bounds: LocalBounds,
    dem: &DemGrid,
    map_extent_m: f64,
) -> Vec<ExtractedInfraSegment> {
    if infra_lines.is_empty() {
        return Vec::new();
    }
    let mut infra_z_p90: HashMap<(u16, u16), f64> = HashMap::with_capacity(infra_z_grid.len());
    for (k, mut zs) in infra_z_grid {
        if !zs.is_empty() {
            zs.sort_by(f32::total_cmp);
            let p90 = zs[((zs.len() * 90) / 100).min(zs.len() - 1)] as f64;
            infra_z_p90.insert(k, p90);
        }
    }

    let mut infra_segments = Vec::new();
    for line in infra_lines {
        extract_linear_infra_segments(
            line,
            cell_bounds,
            dem,
            map_extent_m,
            &infra_z_p90,
            &mut infra_segments,
        );
    }
    infra_segments
}

fn extract_linear_infra_segments(
    line: &LinearInfraInput,
    cell_bounds: LocalBounds,
    dem: &DemGrid,
    map_extent_m: f64,
    infra_z_p90: &HashMap<(u16, u16), f64>,
    out: &mut Vec<ExtractedInfraSegment>,
) {
    let Some((nominal_span, width_m, default_h, archetype_hint)) =
        linear_infra_spec(line.class.as_str())
    else {
        return;
    };
    if line.points.len() < 2 {
        return;
    }

    let is_pier = line.class == "pier";
    let mut seg_idx = 0u32;

    for win in line.points.windows(2) {
        let a = win[0];
        let b = win[1];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let edge_len = (dx * dx + dy * dy).sqrt();
        if edge_len < 0.75 {
            continue;
        }
        let n_parts = (edge_len / nominal_span).ceil().max(1.0) as u32;
        for part in 0..n_parts {
            let t0 = f64::from(part) / f64::from(n_parts);
            let t1 = f64::from(part + 1) / f64::from(n_parts);
            let sx = a[0] + dx * t0;
            let sy = a[1] + dy * t0;
            let ex = a[0] + dx * t1;
            let ey = a[1] + dy * t1;
            let mx = 0.5 * (sx + ex);
            let my = 0.5 * (sy + ey);

            seg_idx += 1;
            if mx < cell_bounds.min_x
                || mx >= cell_bounds.max_x
                || my < cell_bounds.min_y
                || my >= cell_bounds.max_y
            {
                continue;
            }

            let mut sz = dem.sample_bilinear(map_extent_m, sx, sy);
            let mut ez = dem.sample_bilinear(map_extent_m, ex, ey);

            let gx4 = (((mx - cell_bounds.min_x) * 0.25).floor() as u16).min(127);
            let gy4 = (((my - cell_bounds.min_y) * 0.25).floor() as u16).min(127);
            let photo_z = infra_z_p90.get(&(gx4, gy4)).copied();

            let measured_height_m = if is_pier {
                if let Some(pz) = photo_z
                    && pz > 0.4
                {
                    let deck_z = pz.clamp(0.5, 6.0);
                    sz = sz.max(deck_z);
                    ez = ez.max(deck_z);
                    deck_z
                } else {
                    sz = sz.max(1.5);
                    ez = ez.max(1.5);
                    default_h
                }
            } else if let Some(pz) = photo_z {
                let mid_dem = 0.5 * (sz + ez);
                let delta = pz - mid_dem;
                if (0.5..=14.0).contains(&delta) {
                    delta
                } else {
                    default_h
                }
            } else {
                default_h
            };

            let mz = 0.5 * (sz + ez);
            let seg_dx = ex - sx;
            let seg_dy = ey - sy;
            let horiz_len = (seg_dx * seg_dx + seg_dy * seg_dy).sqrt().max(0.1);
            let yaw_deg = seg_dy.atan2(seg_dx).to_degrees();
            let pitch_deg = (ez - sz).atan2(horiz_len).to_degrees();

            out.push(ExtractedInfraSegment {
                parent_entity_id_bytes: line.entity_id_bytes,
                parent_id_str: line.id_str.clone(),
                segment_idx: seg_idx,
                class: format!("{}_segment", line.class),
                subtype: line.subtype.clone(),
                start_x: sx,
                start_y: sy,
                start_z: sz,
                end_x: ex,
                end_y: ey,
                end_z: ez,
                mid_x: mx,
                mid_y: my,
                mid_z: mz,
                yaw_deg,
                pitch_deg,
                length_m: horiz_len,
                width_m,
                measured_height_m,
                archetype_hint: archetype_hint.to_owned(),
            });
        }
    }
}
