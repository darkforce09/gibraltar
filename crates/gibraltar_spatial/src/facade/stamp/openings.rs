//! 3D stamping of window/door reveals, stone sills, arched architraves, mullions, shutters,
//! balcony balustrades, and hinged Arma 3 door leaf child nodes.

use std::collections::BTreeMap;

use glam::DVec3;

use crate::facade::stamp::primitives::{
    FacadeMat, HingedDoorNode, PrimBuf, emit_planar_polygon_with_holes, opening_contour_2d,
};
use crate::facade::{DetectedOpening, FacadeConfig, InteriorMode, OpeningKind};

/// Stamps crisp 3D architectural trim, jamb reveal, frame, mullions, glazing, shutters, or door leaf.
#[allow(clippy::too_many_arguments)]
pub(crate) fn stamp_opening_3d(
    prims: &mut BTreeMap<FacadeMat, PrimBuf>,
    origin: DVec3,
    u_axis: DVec3,
    v_axis: DVec3,
    n_axis: DVec3,
    wall_rgb: [u8; 3],
    op: &DetectedOpening,
    config: &FacadeConfig,
    skip_static_door_leaf: bool,
) {
    let u0 = op.u_min;
    let u1 = op.u_max;
    let v0 = op.v_min;
    let v1 = op.v_max;
    let w = (u1 - u0).max(0.3);
    let h = (v1 - v0).max(0.4);

    let is_through = config.interior_mode == InteriorMode::Shell;
    let depth = if is_through {
        config.wall_thickness_m
    } else if matches!(op.kind, OpeningKind::EntranceDoor | OpeningKind::Shopfront) {
        (config.recess_depth_m + 0.08).min(0.32)
    } else {
        config.recess_depth_m
    };

    let trim_rgb = [
        wall_rgb[0].saturating_add(16).min(242),
        wall_rgb[1].saturating_add(15).min(240),
        wall_rgb[2].saturating_add(12).min(234),
    ];
    let jamb_rgb = [
        (f32::from(wall_rgb[0]) * 0.88) as u8,
        (f32::from(wall_rgb[1]) * 0.88) as u8,
        (f32::from(wall_rgb[2]) * 0.87) as u8,
    ];
    let frame_rgb = op.frame_rgb_srgb;
    let glass_rgb = [26, 36, 48];

    let contour = opening_contour_2d(op);
    let jamb_buf = prims.entry(FacadeMat::Wall).or_insert_with(PrimBuf::new);
    let n_pts = contour.len();
    for i in 0..n_pts {
        let a = contour[i];
        let b = contour[(i + 1) % n_pts];
        let pa_out = origin + u_axis * a[0] + v_axis * a[1];
        let pb_out = origin + u_axis * b[0] + v_axis * b[1];
        let pa_in = pa_out - n_axis * depth;
        let pb_in = pb_out - n_axis * depth;
        let edge_dir = (pb_out - pa_out).normalize_or_zero();
        let rev_n = n_axis.cross(edge_dir).normalize_or_zero();
        let seg_len = (pb_out - pa_out).length() as f32;
        jamb_buf.push_quad(
            pa_out,
            pa_in,
            pb_in,
            pb_out,
            rev_n,
            depth as f32,
            seg_len,
            jamb_rgb,
        );
    }

    let trim_buf = prims.entry(FacadeMat::Trim).or_insert_with(PrimBuf::new);
    let sill_over = 0.06;
    if matches!(op.kind, OpeningKind::EntranceDoor | OpeningKind::Shopfront) {
        trim_buf.push_box_in_frame(
            origin,
            u_axis,
            v_axis,
            n_axis,
            u0 - 0.05,
            u1 + 0.05,
            v0 - 0.04,
            v0 + 0.03,
            -depth,
            0.09,
            [178, 174, 166],
        );
    } else {
        trim_buf.push_box_in_frame(
            origin,
            u_axis,
            v_axis,
            n_axis,
            u0 - sill_over,
            u1 + sill_over,
            v0 - 0.07,
            v0 + 0.01,
            -depth * 0.4,
            0.07,
            trim_rgb,
        );
    }
    if op.kind != OpeningKind::ArchedWindow {
        trim_buf.push_box_in_frame(
            origin,
            u_axis,
            v_axis,
            n_axis,
            u0 - 0.05,
            u1 + 0.05,
            v1,
            v1 + 0.08,
            -0.02,
            0.05,
            trim_rgb,
        );
    } else {
        let arch_buf = prims.entry(FacadeMat::Trim).or_insert_with(PrimBuf::new);
        let r = (0.5 * w).min(h * 0.42);
        let u_c = 0.5 * (u0 + u1);
        let v_spring = v1 - r;
        let segs = 6usize;
        for s in 0..segs {
            let t0 = std::f64::consts::PI * (s as f64 / segs as f64);
            let t1 = std::f64::consts::PI * ((s + 1) as f64 / segs as f64);
            let p_in0 = origin + u_axis * (u_c + r * t0.cos()) + v_axis * (v_spring + r * t0.sin());
            let p_in1 = origin + u_axis * (u_c + r * t1.cos()) + v_axis * (v_spring + r * t1.sin());
            let p_out0 = origin
                + u_axis * (u_c + (r + 0.09) * t0.cos())
                + v_axis * (v_spring + (r + 0.09) * t0.sin());
            let p_out1 = origin
                + u_axis * (u_c + (r + 0.09) * t1.cos())
                + v_axis * (v_spring + (r + 0.09) * t1.sin());
            let front = n_axis * 0.045;
            arch_buf.push_quad(
                p_in0 + front,
                p_out0 + front,
                p_out1 + front,
                p_in1 + front,
                n_axis,
                0.09,
                0.35,
                trim_rgb,
            );
        }
    }

    let f_t = 0.055;
    let f_d0 = -(depth - 0.02);
    let f_d1 = -(depth - 0.09).max(0.03);
    let frame_buf = prims.entry(FacadeMat::Frame).or_insert_with(PrimBuf::new);
    let v_top_frame = if op.kind == OpeningKind::ArchedWindow {
        v1 - (0.5 * w).min(h * 0.42)
    } else {
        v1
    };
    frame_buf.push_box_in_frame(
        origin,
        u_axis,
        v_axis,
        n_axis,
        u0,
        u0 + f_t,
        v0,
        v_top_frame,
        f_d0,
        f_d1,
        frame_rgb,
    );
    frame_buf.push_box_in_frame(
        origin,
        u_axis,
        v_axis,
        n_axis,
        u1 - f_t,
        u1,
        v0,
        v_top_frame,
        f_d0,
        f_d1,
        frame_rgb,
    );
    frame_buf.push_box_in_frame(
        origin,
        u_axis,
        v_axis,
        n_axis,
        u0,
        u1,
        v0,
        v0 + f_t,
        f_d0,
        f_d1,
        frame_rgb,
    );
    if op.kind != OpeningKind::ArchedWindow {
        frame_buf.push_box_in_frame(
            origin,
            u_axis,
            v_axis,
            n_axis,
            u0,
            u1,
            v1 - f_t,
            v1,
            f_d0,
            f_d1,
            frame_rgb,
        );
    }

    match op.kind {
        OpeningKind::EntranceDoor => {
            if !skip_static_door_leaf {
                let door_rgb = op.shutter_rgb_srgb.unwrap_or([88, 62, 46]);
                let leaf_d = -(depth - 0.04);
                let shutter_buf = prims.entry(FacadeMat::Shutter).or_insert_with(PrimBuf::new);
                shutter_buf.push_box_in_frame(
                    origin,
                    u_axis,
                    v_axis,
                    n_axis,
                    u0 + f_t,
                    u1 - f_t,
                    v0 + 0.03,
                    v1 - f_t,
                    leaf_d - 0.04,
                    leaf_d,
                    door_rgb,
                );
                if h >= 2.35 {
                    let g_buf = prims.entry(FacadeMat::Glass).or_insert_with(PrimBuf::new);
                    let tv0 = v1 - 0.45;
                    let gp = |u: f64, v: f64| {
                        origin + u_axis * u + v_axis * v + n_axis * (leaf_d + 0.008)
                    };
                    g_buf.push_quad(
                        gp(u0 + f_t + 0.06, tv0),
                        gp(u1 - f_t - 0.06, tv0),
                        gp(u1 - f_t - 0.06, v1 - f_t - 0.04),
                        gp(u0 + f_t + 0.06, v1 - f_t - 0.04),
                        n_axis,
                        (w - 0.2) as f32,
                        0.38,
                        glass_rgb,
                    );
                }
            }
        }
        OpeningKind::Shopfront => {
            if !is_through {
                let g_d = -(depth - 0.03);
                let glass_buf = prims.entry(FacadeMat::Glass).or_insert_with(PrimBuf::new);
                let gp = |u: f64, v: f64| origin + u_axis * u + v_axis * v + n_axis * g_d;
                glass_buf.push_quad(
                    gp(u0 + f_t, v0 + f_t),
                    gp(u1 - f_t, v0 + f_t),
                    gp(u1 - f_t, v1 - f_t),
                    gp(u0 + f_t, v1 - f_t),
                    n_axis,
                    w as f32,
                    h as f32,
                    glass_rgb,
                );
            }
            let frame_buf = prims.entry(FacadeMat::Frame).or_insert_with(PrimBuf::new);
            for frac in [0.33, 0.67] {
                let um = u0 + w * frac;
                frame_buf.push_box_in_frame(
                    origin,
                    u_axis,
                    v_axis,
                    n_axis,
                    um - 0.025,
                    um + 0.025,
                    v0 + f_t,
                    v1 - f_t,
                    f_d0,
                    f_d1,
                    frame_rgb,
                );
            }
        }
        _ => {
            let frame_buf = prims.entry(FacadeMat::Frame).or_insert_with(PrimBuf::new);
            let u_mid = 0.5 * (u0 + u1);
            if w >= 0.85 {
                frame_buf.push_box_in_frame(
                    origin,
                    u_axis,
                    v_axis,
                    n_axis,
                    u_mid - 0.022,
                    u_mid + 0.022,
                    v0 + f_t,
                    v1 - f_t,
                    f_d0 + 0.01,
                    f_d1,
                    frame_rgb,
                );
            }
            if h >= 1.15 {
                let v_tr = v0 + h * 0.58;
                frame_buf.push_box_in_frame(
                    origin,
                    u_axis,
                    v_axis,
                    n_axis,
                    u0 + f_t,
                    u1 - f_t,
                    v_tr - 0.02,
                    v_tr + 0.02,
                    f_d0 + 0.01,
                    f_d1,
                    frame_rgb,
                );
            }

            if !is_through {
                let g_d = -(depth - 0.015);
                let glass_buf = prims.entry(FacadeMat::Glass).or_insert_with(PrimBuf::new);
                let back_origin = origin + n_axis * g_d;
                emit_planar_polygon_with_holes(
                    glass_buf,
                    &contour,
                    &[],
                    back_origin,
                    u_axis,
                    v_axis,
                    n_axis,
                    false,
                    glass_rgb,
                );
            }

            if op.has_shutters {
                let sh_rgb = op.shutter_rgb_srgb.unwrap_or([48, 78, 56]);
                let sh_w = (w * 0.42).clamp(0.26, 0.52);
                let sh_buf = prims.entry(FacadeMat::Shutter).or_insert_with(PrimBuf::new);
                sh_buf.push_box_in_frame(
                    origin,
                    u_axis,
                    v_axis,
                    n_axis,
                    u0 - sh_w - 0.02,
                    u0 - 0.02,
                    v0 + 0.02,
                    v_top_frame - 0.02,
                    0.005,
                    0.045,
                    sh_rgb,
                );
                sh_buf.push_box_in_frame(
                    origin,
                    u_axis,
                    v_axis,
                    n_axis,
                    u1 + 0.02,
                    u1 + sh_w + 0.02,
                    v0 + 0.02,
                    v_top_frame - 0.02,
                    0.005,
                    0.045,
                    sh_rgb,
                );
            }

            if op.kind == OpeningKind::BalconyDoor {
                let rail_rgb = [58, 62, 68];
                let rail_buf = prims.entry(FacadeMat::Frame).or_insert_with(PrimBuf::new);
                let v_rail = (v0 + 1.02).min(v1 - 0.45);
                rail_buf.push_box_in_frame(
                    origin,
                    u_axis,
                    v_axis,
                    n_axis,
                    u0 - 0.04,
                    u1 + 0.04,
                    v_rail - 0.03,
                    v_rail + 0.03,
                    0.02,
                    0.12,
                    rail_rgb,
                );
                let posts = ((w / 0.28).round() as usize).clamp(3, 12);
                for pi in 0..=posts {
                    let up = u0 + w * (pi as f64 / posts as f64);
                    rail_buf.push_box_in_frame(
                        origin,
                        u_axis,
                        v_axis,
                        n_axis,
                        up - 0.015,
                        up + 0.015,
                        v0,
                        v_rail,
                        0.04,
                        0.09,
                        rail_rgb,
                    );
                }
            }
        }
    }
}

/// Builds a separate hinge-pivoted door leaf child node for `InteriorMode::Shell`.
pub(crate) fn build_hinged_door_node(
    name: String,
    pivot: DVec3,
    u_axis: DVec3,
    v_axis: DVec3,
    n_axis: DVec3,
    op: &DetectedOpening,
) -> HingedDoorNode {
    let mut prims: BTreeMap<FacadeMat, PrimBuf> = BTreeMap::new();
    let leaf_w = ((op.u_max - op.u_min) - 0.12).max(0.65);
    let leaf_h = ((op.v_max - op.v_min) - 0.09).max(1.75);
    let door_rgb = op.shutter_rgb_srgb.unwrap_or([96, 68, 48]);

    let sh_buf = prims.entry(FacadeMat::Shutter).or_insert_with(PrimBuf::new);
    sh_buf.push_closed_box_in_frame(
        DVec3::ZERO,
        u_axis,
        v_axis,
        n_axis,
        0.0,
        leaf_w,
        0.0,
        leaf_h,
        -0.025,
        0.025,
        door_rgb,
    );
    let handle_buf = prims.entry(FacadeMat::Frame).or_insert_with(PrimBuf::new);
    handle_buf.push_closed_box_in_frame(
        DVec3::ZERO,
        u_axis,
        v_axis,
        n_axis,
        (leaf_w - 0.16).max(0.1),
        (leaf_w - 0.06).max(0.2),
        0.98,
        1.04,
        -0.06,
        0.06,
        [195, 168, 92],
    );

    HingedDoorNode {
        name,
        pivot_local_zup: pivot,
        prims,
    }
}
