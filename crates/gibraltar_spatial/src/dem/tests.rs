//! Unit tests for `gibraltar_spatial::dem` (`.npy` roundtrip, EDT, Chamfer, slope smoothing).

use std::path::PathBuf;

use gibraltar_core::config::WorkspacePaths;

use super::*;

#[test]
fn npy_save_and_load_roundtrips_exactly() {
    let paths = WorkspacePaths::discover_from(&PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    let tmp_root = paths.ensure_tmp_dir().expect("create .gibraltar/tmp");
    let dir = tempfile::tempdir_in(tmp_root).expect("tempdir");
    let npy_path = dir.path().join("test_dem.npy");

    let orig = DemGrid::from_raw(4, 5, (0..20).map(|i| i as f32 * 1.25).collect()).expect("grid");
    orig.save_npy(&npy_path).expect("save_npy");
    let loaded = DemGrid::load_npy(&npy_path).expect("load_npy");
    assert_eq!(loaded.dimensions(), (4, 5));
    assert_eq!(loaded.data(), orig.data());
}

#[test]
fn meijster_edt_and_chamfer_match_exact_grid_distances() {
    // 5x5 grid with background (false) only at center (2, 2).
    let mut fg = vec![true; 25];
    fg[2 * 5 + 2] = false;
    let edt = euclidean_distance_transform_2d(&fg, 5, 5);
    assert!((edt[2 * 5 + 2] - 0.0).abs() < 1e-5);
    assert!((edt[2 * 5 + 3] - 1.0).abs() < 1e-5);
    assert!((edt[0] - (8.0f32).sqrt()).abs() < 1e-4);

    let cham = chamfer_distance_2d(&fg, 5, 5, 10.0);
    assert!((cham[2 * 5 + 2] - 0.0).abs() < 1e-4);
    assert!((cham[2 * 5 + 3] - 10.0).abs() < 1e-4);
    assert!((cham[6] - 10.0 * std::f32::consts::SQRT_2).abs() < 1e-3);
}

#[test]
fn slope_preserving_smooth_preserves_sea_zero_and_steep_cliff() {
    let mut data = vec![0.0f32; 16 * 16];
    for r in 4..12 {
        for c in 4..12 {
            data[r * 16 + c] = if c >= 8 { 120.0 } else { 2.0 };
        }
    }
    let mut dem = DemGrid::from_raw(16, 16, data).expect("grid");
    slope_preserving_smooth(&mut dem, 3.0, 0.7, 8.0, 16.0);
    assert_eq!(dem.get(0, 0), 0.0);
    assert!(dem.get(8, 9) > 100.0);
}
