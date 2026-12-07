//! Spatial-hash color transfer, trimmed luminance median, and 2D earcut face triangulation.

use std::collections::HashMap;

use geo::{Coord, LineString, Polygon, TriangulateEarcut};
use glam::DVec3;

use crate::reconstruct::ColoredOrientedSample;

#[allow(clippy::too_many_arguments)]
pub(crate) fn match_face_median_color(
    ring_3d: &[DVec3],
    poly_2d: &[[f64; 2]],
    origin: DVec3,
    u_axis: DVec3,
    v_axis: DVec3,
    normal: DVec3,
    centroid: DVec3,
    width_m: f64,
    height_m: f64,
    samples: &[ColoredOrientedSample],
    grid: &HashMap<[i32; 3], Vec<usize>>,
    fallback: [u8; 3],
) -> ([u8; 3], usize) {
    let mut bmin = DVec3::splat(f64::INFINITY);
    let mut bmax = DVec3::splat(f64::NEG_INFINITY);
    for &p in ring_3d {
        bmin = bmin.min(p);
        bmax = bmax.max(p);
    }
    let pad = 0.45;
    let gx0 = ((bmin.x - pad) * 2.0).floor() as i32;
    let gx1 = ((bmax.x + pad) * 2.0).floor() as i32;
    let gy0 = ((bmin.y - pad) * 2.0).floor() as i32;
    let gy1 = ((bmax.y + pad) * 2.0).floor() as i32;
    let gz0 = ((bmin.z - pad) * 2.0).floor() as i32;
    let gz1 = ((bmax.z + pad) * 2.0).floor() as i32;

    let mut strict_rgbs: Vec<[u8; 3]> = Vec::new();
    let mut relaxed_rgbs: Vec<[u8; 3]> = Vec::new();

    let span_x = (gx1 - gx0).clamp(0, 120);
    let span_y = (gy1 - gy0).clamp(0, 120);
    let span_z = (gz1 - gz0).clamp(0, 120);

    for gx in gx0..=(gx0 + span_x) {
        for gy in gy0..=(gy0 + span_y) {
            for gz in gz0..=(gz0 + span_z) {
                let Some(bucket) = grid.get(&[gx, gy, gz]) else {
                    continue;
                };
                for &si in bucket {
                    let s = &samples[si];
                    let sp = DVec3::new(
                        f64::from(s.pos[0]),
                        f64::from(s.pos[1]),
                        f64::from(s.pos[2]),
                    );
                    let pdist = (sp - centroid).dot(normal).abs();
                    if pdist > 0.45 {
                        continue;
                    }
                    let rel = sp - origin;
                    let u = rel.dot(u_axis);
                    let v = rel.dot(v_axis);
                    if u < -0.25 || u > width_m + 0.25 || v < -0.25 || v > height_m + 0.25 {
                        continue;
                    }
                    let sn = DVec3::new(
                        f64::from(s.normal[0]),
                        f64::from(s.normal[1]),
                        f64::from(s.normal[2]),
                    );
                    let ndot = sn.dot(normal);
                    if pdist <= 0.35
                        && ndot >= 0.55
                        && point_in_poly_2d_or_near([u, v], poly_2d, 0.25)
                    {
                        strict_rgbs.push(s.rgb);
                    } else if ndot >= 0.25 {
                        relaxed_rgbs.push(s.rgb);
                    }
                }
            }
        }
    }

    let chosen = if strict_rgbs.len() >= 5 {
        &mut strict_rgbs
    } else if !relaxed_rgbs.is_empty() {
        &mut relaxed_rgbs
    } else {
        return (fallback, 0);
    };

    let count = chosen.len();
    let median = trimmed_median_rgb(chosen);
    (median, count)
}

/// Computes trimmed component-wise median RGB (dropping darkest 10% shadow + brightest 5% glare).
pub(crate) fn trimmed_median_rgb(rgbs: &mut [[u8; 3]]) -> [u8; 3] {
    if rgbs.is_empty() {
        return [180, 176, 170];
    }
    rgbs.sort_by_key(|c| u32::from(c[0]) * 299 + u32::from(c[1]) * 587 + u32::from(c[2]) * 114);
    let slice = if rgbs.len() >= 12 {
        let lo = rgbs.len() / 10;
        let hi = rgbs.len() - (rgbs.len() / 20).max(1);
        &rgbs[lo..hi.max(lo + 1)]
    } else {
        &rgbs[..]
    };
    let mut rs: Vec<u8> = slice.iter().map(|c| c[0]).collect();
    let mut gs: Vec<u8> = slice.iter().map(|c| c[1]).collect();
    let mut bs: Vec<u8> = slice.iter().map(|c| c[2]).collect();
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = slice.len() / 2;
    [rs[mid], gs[mid], bs[mid]]
}

pub(crate) fn triangulate_face_2d(poly_2d: &[[f64; 2]]) -> Vec<[usize; 3]> {
    if poly_2d.len() < 3 {
        return Vec::new();
    }
    if poly_2d.len() == 3 {
        return vec![[0, 1, 2]];
    }
    let mut coords: Vec<Coord<f64>> = poly_2d.iter().map(|&[x, y]| Coord { x, y }).collect();
    coords.push(coords[0]);
    let poly = Polygon::new(LineString::new(coords), Vec::new());
    let ear = poly.earcut_triangulation();
    let mut tris = Vec::with_capacity(ear.triangle_indices.len() / 3);
    for &t in ear.triangle_indices.as_chunks::<3>().0 {
        if t[0] < poly_2d.len() && t[1] < poly_2d.len() && t[2] < poly_2d.len() {
            tris.push(t);
        }
    }
    if tris.is_empty() {
        for i in 1..(poly_2d.len() - 1) {
            tris.push([0, i, i + 1]);
        }
    }
    tris
}

fn point_in_poly_2d_or_near(p: [f64; 2], ring: &[[f64; 2]], tol: f64) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let mut inside = false;
    let n = ring.len();
    let mut j = n - 1;
    let tol_sq = tol * tol;
    for i in 0..n {
        let a = ring[j];
        let b = ring[i];
        if dist_sq_pt_seg(p, a, b) <= tol_sq {
            return true;
        }
        if ((a[1] > p[1]) != (b[1] > p[1]))
            && (p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1] + 1e-15) + a[0])
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

#[inline]
fn dist_sq_pt_seg(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let vx = b[0] - a[0];
    let vy = b[1] - a[1];
    let len_sq = vx * vx + vy * vy;
    if len_sq < 1e-14 {
        let dx = p[0] - a[0];
        let dy = p[1] - a[1];
        return dx * dx + dy * dy;
    }
    let t = (((p[0] - a[0]) * vx + (p[1] - a[1]) * vy) / len_sq).clamp(0.0, 1.0);
    let dx = p[0] - (a[0] + t * vx);
    let dy = p[1] - (a[1] + t * vy);
    dx * dx + dy * dy
}
