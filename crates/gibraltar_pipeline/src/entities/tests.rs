//! Unit tests for Phase 2 polygon overlap and rotating-calipers OBB analysis.

use crate::entities::geom::{compute_min_area_obb, polygon_overlap_metrics, ring_to_geo_polygon};

#[test]
fn obb_recovers_exact_rotated_rectangle_yaw_and_dimensions() {
    let angle = 30.0_f64.to_radians();
    let (s, c) = angle.sin_cos();
    let corners = [[-10.0, -5.0], [10.0, -5.0], [10.0, 5.0], [-10.0, 5.0]];
    let rot: Vec<[f64; 2]> = corners
        .iter()
        .map(|&[x, y]| [x * c - y * s, x * s + y * c])
        .collect();
    let poly = ring_to_geo_polygon(&rot, &[]).expect("poly");
    let obb = compute_min_area_obb(&poly).expect("obb");
    assert!((obb.yaw_deg - 30.0).abs() < 0.01, "yaw={}", obb.yaw_deg);
    assert!((obb.width_m - 10.0).abs() < 0.01, "w={}", obb.width_m);
    assert!((obb.length_m - 20.0).abs() < 0.01, "l={}", obb.length_m);
}

#[test]
fn polygon_overlap_computes_exact_iou_and_containment() {
    let a =
        ring_to_geo_polygon(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]], &[]).expect("a");
    let b =
        ring_to_geo_polygon(&[[5.0, 0.0], [15.0, 0.0], [15.0, 10.0], [5.0, 10.0]], &[]).expect("b");
    let (iou, cont, cov_a) = polygon_overlap_metrics(&a, 100.0, &b, 100.0);
    assert!((iou - (50.0 / 150.0)).abs() < 1e-6);
    assert!((cont - 0.5).abs() < 1e-6);
    assert!((cov_a - 0.5).abs() < 1e-6);
}
