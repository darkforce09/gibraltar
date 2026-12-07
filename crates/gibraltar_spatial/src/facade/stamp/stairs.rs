//! Replacement of qualifying `18°–42°` ground-adjacent exterior stair ramps with stepped 3D geometry.

use glam::DVec3;

use crate::facade::SteppedStairMeta;
use crate::facade::stamp::primitives::PrimBuf;
use crate::reconstruct::{ReconstructedFaceMeta, SemanticFaceClass};

/// Replaces qualifying ground-adjacent exterior stair ramps (`18°–42°`) with stepped risers & treads.
pub(crate) fn try_build_stepped_stair(
    face: &ReconstructedFaceMeta,
    dem_min_local: f64,
    dem_max_local: f64,
    buf: &mut PrimBuf,
) -> Option<SteppedStairMeta> {
    if face.semantic_class != SemanticFaceClass::StairRamp {
        return None;
    }
    let nz = face.normal[2];
    if !(0.74..=0.955).contains(&nz) {
        return None;
    }
    let origin = DVec3::from_array(face.origin);
    let u_axis = DVec3::from_array(face.u_axis).normalize_or_zero();
    let v_axis = DVec3::from_array(face.v_axis).normalize_or_zero();

    let (mut min_z, mut max_z) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut min_u, mut max_u) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut min_v, mut max_v) = (f64::INFINITY, f64::NEG_INFINITY);
    for &[u, v] in &face.polygon_2d {
        let p = origin + u_axis * u + v_axis * v;
        min_z = min_z.min(p.z);
        max_z = max_z.max(p.z);
        min_u = min_u.min(u);
        max_u = max_u.max(u);
        min_v = min_v.min(v);
        max_v = max_v.max(v);
    }

    let rise_m = max_z - min_z;
    let width_m = max_u - min_u;
    let slope_len = max_v - min_v;
    let horiz_run_m = (slope_len * slope_len - rise_m * rise_m).max(0.0).sqrt();

    if !(0.45..=5.0).contains(&rise_m) || width_m < 0.85 || horiz_run_m < 0.65 {
        return None;
    }
    if min_z > dem_max_local + 2.2 || max_z < dem_min_local - 1.5 {
        return None;
    }

    let num_steps = ((rise_m / 0.17).round() as usize).clamp(3, 28);
    let riser_m = rise_m / num_steps as f64;
    let tread_m = horiz_run_m / num_steps as f64;

    let run_dir = DVec3::new(v_axis.x, v_axis.y, 0.0).normalize_or_zero();
    if run_dir.length_squared() < 0.5 {
        return None;
    }
    let width_dir = DVec3::new(u_axis.x, u_axis.y, 0.0).normalize_or_zero();
    let up = DVec3::Z;

    let start_p = origin + u_axis * min_u + v_axis * min_v;
    let base_corner = DVec3::new(start_p.x, start_p.y, min_z);

    let step_rgb = face.median_rgb_srgb;
    let riser_rgb = [
        (f32::from(step_rgb[0]) * 0.86) as u8,
        (f32::from(step_rgb[1]) * 0.86) as u8,
        (f32::from(step_rgb[2]) * 0.85) as u8,
    ];

    for s in 0..num_steps {
        let r0 = s as f64 * tread_m;
        let r1 = (s + 1) as f64 * tread_m;
        let z_bot = min_z;
        let z_top = min_z + (s + 1) as f64 * riser_m;
        let z_prev = min_z + s as f64 * riser_m;

        let p0 = base_corner + run_dir * r0 + up * (z_prev - min_z);
        let p1 = p0 + width_dir * width_m;
        let p2 = p1 + up * riser_m;
        let p3 = p0 + up * riser_m;
        buf.push_quad(
            p0,
            p1,
            p2,
            p3,
            -run_dir,
            width_m as f32,
            riser_m as f32,
            riser_rgb,
        );

        let t0 = p3;
        let t1 = p2;
        let t2 = t1 + run_dir * tread_m;
        let t3 = t0 + run_dir * tread_m;
        buf.push_quad(t0, t1, t2, t3, up, width_m as f32, tread_m as f32, step_rgb);

        let l0 = base_corner + run_dir * r0;
        let l1 = base_corner + run_dir * r1;
        let l2 = l1 + up * (z_top - z_bot);
        let l3 = l0 + up * (z_top - z_bot);
        buf.push_quad(
            l1,
            l0,
            l3,
            l2,
            -width_dir,
            tread_m as f32,
            (z_top - z_bot) as f32,
            riser_rgb,
        );

        let w_off = width_dir * width_m;
        buf.push_quad(
            l0 + w_off,
            l1 + w_off,
            l2 + w_off,
            l3 + w_off,
            width_dir,
            tread_m as f32,
            (z_top - z_bot) as f32,
            riser_rgb,
        );
    }

    let q0 = base_corner;
    let q1 = base_corner + width_dir * width_m;
    let q2 = q1 + run_dir * horiz_run_m + up * rise_m;
    let q3 = q0 + run_dir * horiz_run_m + up * rise_m;

    Some(SteppedStairMeta {
        face_id: face.face_id,
        step_count: num_steps as u32,
        riser_m,
        tread_m,
        width_m,
        rise_m,
        roadway_quad_local: [
            [q0.x, q0.y, q0.z],
            [q1.x, q1.y, q1.z],
            [q2.x, q2.y, q2.z],
            [q3.x, q3.y, q3.z],
        ],
    })
}
