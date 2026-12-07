//! Exact 3D horizontal cross-section slicing for `InteriorMode::Shell` floor slabs & stairwells.

use std::collections::BTreeMap;

use geo::{Polygon, TriangulateEarcut};
use glam::DVec3;

use crate::facade::InteriorFloorSlabMeta;
use crate::facade::ortho::{dist_to_poly_boundary_2d, point_in_poly_2d};
use crate::facade::stamp::primitives::{
    FacadeMat, PrimBuf, emit_planar_polygon_with_holes, signed_area_2d, to_closed_linestring,
};
use crate::reconstruct::ReconstructedBuildingMeta;

type Ring2D = Vec<[f64; 2]>;
type CrossSection2D = (Ring2D, Vec<Ring2D>);

/// Builds walkable interior floor slabs & connecting stairwell flights for `InteriorMode::Shell`
/// by slicing exact horizontal cross-section loops directly from the watertight CGAL KSR mesh.
pub(crate) fn build_interior_floor_slabs(
    recon_meta: &ReconstructedBuildingMeta,
    wall_thickness_m: f64,
    prims: &mut BTreeMap<FacadeMat, PrimBuf>,
    out_slabs: &mut Vec<InteriorFloorSlabMeta>,
) {
    if recon_meta.estimated_floor_zs.is_empty() || recon_meta.faces.is_empty() {
        return;
    }

    let mut ksr_tris_3d: Vec<[DVec3; 3]> = Vec::new();
    for face in &recon_meta.faces {
        if face.polygon_2d.len() < 3 {
            continue;
        }
        let origin = DVec3::from_array(face.origin);
        let u_axis = DVec3::from_array(face.u_axis).normalize_or_zero();
        let v_axis = DVec3::from_array(face.v_axis).normalize_or_zero();
        let mut ext_pts = face.polygon_2d.clone();
        if signed_area_2d(&ext_pts) < 0.0 {
            ext_pts.reverse();
        }
        let poly = Polygon::new(to_closed_linestring(&ext_pts), Vec::new());
        let ear = poly.earcut_triangulation();
        let n_v = ear.vertices.len();
        for &t in ear.triangle_indices.as_chunks::<3>().0 {
            if t[0] < n_v && t[1] < n_v && t[2] < n_v {
                let p0 = origin + u_axis * ear.vertices[t[0]][0] + v_axis * ear.vertices[t[0]][1];
                let p1 = origin + u_axis * ear.vertices[t[1]][0] + v_axis * ear.vertices[t[1]][1];
                let p2 = origin + u_axis * ear.vertices[t[2]][0] + v_axis * ear.vertices[t[2]][1];
                ksr_tris_3d.push([p0, p1, p2]);
            }
        }
    }

    if ksr_tris_3d.is_empty() {
        return;
    }

    let roof_max_z = recon_meta.local_bounds.max_z;
    let slab_thick = 0.22;
    let floor_rgb = [184, 174, 158];
    let ceil_rgb = [238, 236, 230];

    let valid_floors: Vec<f64> = recon_meta
        .estimated_floor_zs
        .iter()
        .copied()
        .filter(|&fz| fz <= roof_max_z - 2.15)
        .collect();
    if valid_floors.is_empty() {
        return;
    }

    let mut floor_sections: Vec<(f64, Vec<CrossSection2D>)> = Vec::new();
    for &z_top in &valid_floors {
        let z_sample = z_top + 0.45;
        let sections = slice_ksr_cross_sections(&ksr_tris_3d, z_sample, wall_thickness_m + 0.06);
        if !sections.is_empty() {
            floor_sections.push((z_top, sections));
        }
    }

    let stair_shaft = if floor_sections.len() >= 2 {
        find_shared_stairwell_shaft(&floor_sections, 2.0, 3.6)
    } else {
        None
    };

    let slab_buf = prims
        .entry(FacadeMat::InteriorFloor)
        .or_insert_with(PrimBuf::new);

    for (fi, (z_top, sections)) in floor_sections.iter().enumerate() {
        let z_bot = z_top - slab_thick;
        let mut total_floor_area = 0.0;
        let mut floor_shaft_used = None;

        for (outer_ccw, holes_cw_orig) in sections {
            let mut holes_cw = holes_cw_orig.clone();
            if fi > 0
                && let Some([sx0, sy0, sx1, sy1]) = stair_shaft
                && rect_inside_section([sx0, sy0, sx1, sy1], outer_ccw, holes_cw_orig, 0.25)
            {
                holes_cw.push(vec![[sx0, sy0], [sx0, sy1], [sx1, sy1], [sx1, sy0]]);
                floor_shaft_used = Some([sx0, sy0, sx1, sy1]);
            }

            let outer_a = signed_area_2d(outer_ccw).abs();
            let holes_a: f64 = holes_cw.iter().map(|h| signed_area_2d(h).abs()).sum();
            total_floor_area += (outer_a - holes_a).max(0.0);

            emit_planar_polygon_with_holes(
                slab_buf,
                outer_ccw,
                &holes_cw,
                DVec3::new(0.0, 0.0, *z_top),
                DVec3::X,
                DVec3::Y,
                DVec3::Z,
                false,
                floor_rgb,
            );
            emit_planar_polygon_with_holes(
                slab_buf,
                outer_ccw,
                &holes_cw,
                DVec3::new(0.0, 0.0, z_bot),
                DVec3::X,
                DVec3::Y,
                -DVec3::Z,
                true,
                ceil_rgb,
            );
        }

        out_slabs.push(InteriorFloorSlabMeta {
            floor_idx: fi,
            elevation_z_m: *z_top,
            thickness_m: slab_thick,
            area_m2: total_floor_area,
            stairwell_cutout_xy: floor_shaft_used,
        });
    }

    if let Some([sx0, sy0, sx1, sy1]) = stair_shaft {
        let stair_buf = prims
            .entry(FacadeMat::StairStep)
            .or_insert_with(PrimBuf::new);
        let run_len = (sy1 - sy0).max(2.0);
        let sw = (sx1 - sx0).min(1.35);
        for fi in 0..floor_sections.len().saturating_sub(1) {
            let z0 = floor_sections[fi].0;
            let z1 = floor_sections[fi + 1].0;
            let rise = z1 - z0;
            if !(1.8..=4.8).contains(&rise) {
                continue;
            }
            let steps = ((rise / 0.18).round() as usize).clamp(8, 22);
            let r_h = rise / steps as f64;
            let t_d = (run_len - 0.5) / steps as f64;
            for s in 0..steps {
                let y0 = sy0 + 0.25 + s as f64 * t_d;
                let y1 = y0 + t_d;
                let z_s = z0 + (s + 1) as f64 * r_h;
                stair_buf.push_closed_box_in_frame(
                    DVec3::ZERO,
                    DVec3::X,
                    DVec3::Y,
                    DVec3::Z,
                    sx0 + 0.1,
                    sx0 + 0.1 + sw,
                    y0,
                    y1,
                    z_s - r_h - 0.06,
                    z_s,
                    [165, 158, 148],
                );
            }
        }
    }
}

fn slice_ksr_cross_sections(
    tris: &[[DVec3; 3]],
    z_slice: f64,
    inset_m: f64,
) -> Vec<CrossSection2D> {
    let z = z_slice + 1.37e-4;
    let mut segs: Vec<([f64; 2], [f64; 2])> = Vec::new();

    for &[v0, v1, v2] in tris {
        let a0 = v0.z > z;
        let a1 = v1.z > z;
        let a2 = v2.z > z;
        if (a0 && a1 && a2) || (!a0 && !a1 && !a2) {
            continue;
        }
        let edges = [(v0, v1, a0, a1), (v1, v2, a1, a2), (v2, v0, a2, a0)];
        let mut p_above_to_below: Option<[f64; 2]> = None;
        let mut p_below_to_above: Option<[f64; 2]> = None;

        for (pa, pb, aa, ab) in edges {
            if aa == ab {
                continue;
            }
            let t = ((z - pa.z) / (pb.z - pa.z)).clamp(0.0, 1.0);
            let p = [pa.x + (pb.x - pa.x) * t, pa.y + (pb.y - pa.y) * t];
            if aa && !ab {
                p_above_to_below = Some(p);
            } else {
                p_below_to_above = Some(p);
            }
        }

        if let (Some(s0), Some(s1)) = (p_above_to_below, p_below_to_above) {
            let dx = s1[0] - s0[0];
            let dy = s1[1] - s0[1];
            if dx * dx + dy * dy > 1e-8 {
                segs.push((s0, s1));
            }
        }
    }

    if segs.len() < 3 {
        return Vec::new();
    }

    let mut used = vec![false; segs.len()];
    let mut outers: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut holes: Vec<Vec<[f64; 2]>> = Vec::new();

    for start_i in 0..segs.len() {
        if used[start_i] {
            continue;
        }
        used[start_i] = true;
        let mut ring = vec![segs[start_i].0, segs[start_i].1];
        let mut closed = false;

        for _ in 0..segs.len() {
            let tail = *ring.last().unwrap_or(&[0.0, 0.0]);
            let head = ring[0];
            if ring.len() >= 4 && dist_sq_2d(tail, head) <= 0.01 {
                ring.pop();
                closed = true;
                break;
            }
            let mut best_j = None;
            let mut best_d2 = 0.04;
            for (j, &(sa, _)) in segs.iter().enumerate() {
                if used[j] {
                    continue;
                }
                let d2 = dist_sq_2d(tail, sa);
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_j = Some(j);
                }
            }
            let Some(j) = best_j else {
                break;
            };
            used[j] = true;
            ring.push(segs[j].1);
        }

        if !closed
            && ring.len() >= 3
            && dist_sq_2d(*ring.last().unwrap_or(&[0.0, 0.0]), ring[0]) <= 0.25
        {
            closed = true;
        }
        if !closed || ring.len() < 3 {
            continue;
        }
        let clean = simplify_collinear_2d(&ring);
        let area = signed_area_2d(&clean);
        if area.abs() < 4.0 {
            continue;
        }
        if area > 0.0 {
            let inset = offset_ring_signed(&clean, inset_m);
            if inset.len() >= 3 && signed_area_2d(&inset) > 3.0 {
                outers.push(inset);
            }
        } else {
            let mut ccw_hole = clean;
            ccw_hole.reverse();
            let expanded = offset_ring_signed(&ccw_hole, -inset_m);
            if expanded.len() >= 3 && signed_area_2d(&expanded) > 2.0 {
                let mut cw_hole = expanded;
                cw_hole.reverse();
                holes.push(cw_hole);
            }
        }
    }

    let mut sections: Vec<CrossSection2D> = outers.into_iter().map(|o| (o, Vec::new())).collect();
    for h in holes {
        let hc = h[0];
        let mut best_idx = None;
        let mut best_area = f64::INFINITY;
        for (i, (outer, _)) in sections.iter().enumerate() {
            let a = signed_area_2d(outer);
            if a < best_area && point_in_poly_2d(hc, outer) {
                best_area = a;
                best_idx = Some(i);
            }
        }
        if let Some(i) = best_idx {
            sections[i].1.push(h);
        }
    }
    sections
}

#[inline]
fn dist_sq_2d(a: [f64; 2], b: [f64; 2]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    dx * dx + dy * dy
}

fn simplify_collinear_2d(ring: &[[f64; 2]]) -> Vec<[f64; 2]> {
    if ring.len() <= 3 {
        return ring.to_vec();
    }
    let mut out = Vec::with_capacity(ring.len());
    let n = ring.len();
    for i in 0..n {
        let prev = ring[(i + n - 1) % n];
        let cur = ring[i];
        let next = ring[(i + 1) % n];
        let e1 = [cur[0] - prev[0], cur[1] - prev[1]];
        let e2 = [next[0] - cur[0], next[1] - cur[1]];
        let l1 = (e1[0] * e1[0] + e1[1] * e1[1]).sqrt();
        let l2 = (e2[0] * e2[0] + e2[1] * e2[1]).sqrt();
        if l1 < 0.04 || l2 < 0.04 {
            continue;
        }
        let c = (e1[0] * e2[0] + e1[1] * e2[1]) / (l1 * l2);
        if c > 0.998 {
            continue;
        }
        out.push(cur);
    }
    if out.len() >= 3 { out } else { ring.to_vec() }
}

fn offset_ring_signed(ccw_ring: &[[f64; 2]], offset_m: f64) -> Vec<[f64; 2]> {
    let n = ccw_ring.len();
    if n < 3 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = ccw_ring[(i + n - 1) % n];
        let cur = ccw_ring[i];
        let next = ccw_ring[(i + 1) % n];
        let e1 = [cur[0] - prev[0], cur[1] - prev[1]];
        let e2 = [next[0] - cur[0], next[1] - cur[1]];
        let l1 = (e1[0] * e1[0] + e1[1] * e1[1]).sqrt().max(1e-6);
        let l2 = (e2[0] * e2[0] + e2[1] * e2[1]).sqrt().max(1e-6);
        let n1 = [-e1[1] / l1, e1[0] / l1];
        let n2 = [-e2[1] / l2, e2[0] / l2];
        let bx = n1[0] + n2[0];
        let by = n1[1] + n2[1];
        let bl = (bx * bx + by * by).sqrt();
        if bl > 0.25 {
            let miter = (offset_m / (0.5 * bl).max(0.45))
                .clamp(-offset_m.abs() * 1.8, offset_m.abs() * 1.8);
            out.push([cur[0] + (bx / bl) * miter, cur[1] + (by / bl) * miter]);
        } else {
            out.push([cur[0] + n1[0] * offset_m, cur[1] + n1[1] * offset_m]);
        }
    }
    out
}

fn rect_inside_section(
    rect: [f64; 4],
    outer_ccw: &[[f64; 2]],
    holes_cw: &[Vec<[f64; 2]>],
    margin: f64,
) -> bool {
    let pts = [
        [rect[0], rect[1]],
        [rect[2], rect[1]],
        [rect[2], rect[3]],
        [rect[0], rect[3]],
        [0.5 * (rect[0] + rect[2]), 0.5 * (rect[1] + rect[3])],
    ];
    for p in pts {
        if !point_in_poly_2d(p, outer_ccw) || dist_to_poly_boundary_2d(p, outer_ccw) < margin {
            return false;
        }
        for h in holes_cw {
            if point_in_poly_2d(p, h) || dist_to_poly_boundary_2d(p, h) < margin {
                return false;
            }
        }
    }
    true
}

fn find_shared_stairwell_shaft(
    floor_sections: &[(f64, Vec<CrossSection2D>)],
    sx: f64,
    sy: f64,
) -> Option<[f64; 4]> {
    let (_, first_secs) = floor_sections.first()?;
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for (outer, _) in first_secs {
        for &[x, y] in outer {
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    let steps = 9usize;
    for iy in 1..steps {
        let py = min_y + (max_y - min_y) * (iy as f64 / steps as f64);
        for ix in 1..steps {
            let px = min_x + (max_x - min_x) * (ix as f64 / steps as f64);
            let rect = [px - 0.5 * sx, py - 0.5 * sy, px + 0.5 * sx, py + 0.5 * sy];
            let hits = floor_sections
                .iter()
                .filter(|(_, secs)| {
                    secs.iter()
                        .any(|(o, h)| rect_inside_section(rect, o, h, 0.35))
                })
                .count();
            if hits >= 2 {
                return Some(rect);
            }
        }
    }
    None
}
