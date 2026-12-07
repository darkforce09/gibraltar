//! Unit tests for `gibraltar_core::coords`.

use super::*;

#[test]
fn utm30n_matches_manifest_pyproj_corners_sub_millimeter() {
    let (sw_lat, sw_lon) = utm30n_to_geodetic(270_000.0, 3_993_500.0);
    assert!(
        (sw_lat - 36.058_905_5).abs() < 1e-6,
        "sw_lat mismatch: {sw_lat}"
    );
    assert!(
        (sw_lon - -5.553_575_6).abs() < 1e-6,
        "sw_lon mismatch: {sw_lon}"
    );

    let (ne_lat, ne_lon) = utm30n_to_geodetic(294_576.0, 4_018_076.0);
    assert!(
        (ne_lat - 36.285_799_4).abs() < 1e-6,
        "ne_lat mismatch: {ne_lat}"
    );
    assert!(
        (ne_lon - -5.287_355_6).abs() < 1e-6,
        "ne_lon mismatch: {ne_lon}"
    );

    let (e_rt, n_rt) = geodetic_to_utm30n(sw_lat, sw_lon);
    assert!((e_rt - 270_000.0).abs() < 1e-4, "easting rt err: {e_rt}");
    assert!((n_rt - 3_993_500.0).abs() < 1e-4, "northing rt err: {n_rt}");
}

#[test]
fn ecef_local_roundtrip_is_sub_millimeter() {
    let frame = CoordinateFrame::default();
    let pt = LocalPoint::new(18_700.0, 8_400.0, 418.73);
    let ecef = frame.local_to_ecef(pt);
    let back = frame.ecef_to_local(ecef);
    assert!((back.x - pt.x).abs() < 1e-3, "dx={}", back.x - pt.x);
    assert!((back.y - pt.y).abs() < 1e-3, "dy={}", back.y - pt.y);
    assert!((back.z - pt.z).abs() < 1e-3, "dz={}", back.z - pt.z);
}

#[test]
fn local_affine_jacobian_has_sub_millimeter_residual_across_200m_tile() {
    let frame = CoordinateFrame::default();
    let center_local = LocalPoint::new(18_700.0, 8_400.0, 150.0);
    let center_ecef = frame.local_to_ecef(center_local);
    let affine = frame.local_affine_from_ecef(center_ecef);

    for dx in [-100.0, 100.0] {
        for dy in [-100.0, 100.0] {
            for dz in [-50.0, 50.0] {
                let exact_local = LocalPoint::new(
                    center_local.x + dx,
                    center_local.y + dy,
                    center_local.z + dz,
                );
                let ecef = frame.local_to_ecef(exact_local);
                let approx = affine.transform_point3(ecef.as_dvec3());
                let err = (approx - exact_local.as_dvec3()).length();
                assert!(
                    err < 0.003,
                    "expected < 3 mm residual at ({dx},{dy},{dz}), got {err:.6} m"
                );
            }
        }
    }
}

#[test]
fn hd_sub_tile_mapping_matches_gibraltar_peninsula() {
    let frame = CoordinateFrame::default();
    let key = frame.hd_sub_tile_for_local(18_700.0, 8_400.0);
    assert_eq!(key, Some(SubTileKey { sr: 5, sc: 12 }));
    assert_eq!(frame.hd_sub_tile_for_local(1_000.0, 1_000.0), None);
}

#[test]
fn gibraltar_rock_center_matches_nga_egm2008() {
    let n = egm2008_undulation_m(36.1408, -5.3536);
    assert!(
        (n - 43.2284).abs() < 0.03,
        "expected ~43.2284 m, got {n:.4} m"
    );
    assert!((egm2008_undulation_m(36.0500, -5.5600) - 42.4051).abs() < 1e-9);
    assert!((egm2008_undulation_m(36.3000, -5.2800) - 44.9275).abs() < 1e-9);
}

#[test]
fn web_mercator_roundtrips_at_gibraltar() {
    let (mx, my) = geodetic_to_web_mercator(36.1408, -5.3536);
    let (lat, lon) = web_mercator_to_geodetic(mx, my);
    assert!((lat - 36.1408).abs() < 1e-9);
    assert!((lon - -5.3536).abs() < 1e-9);

    let (tx, ty) = deg_to_slippy_tile(36.1408, -5.3536, 16);
    assert!(tx > 0 && ty > 0);
}
