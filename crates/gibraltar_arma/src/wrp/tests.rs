//! Unit tests for `8WVR` binary layout, streaming `f32` sampling, and `OPRW v25` peak thinning.

use gibraltar_core::config::WorkspacePaths;

use super::{
    RawF32Heightfield, WrpHeaderSpec, WrpObjectPlacement, cap_oprw_peaks, write_8wvr_from_slice,
};

#[test]
fn wrp_8wvr_writer_emits_valid_header_and_objects() {
    let paths = WorkspacePaths::discover();
    let tmp = paths.ensure_tmp_dir().expect("tmp");
    let td = tempfile::tempdir_in(tmp).expect("tempdir");
    let wrp = td.path().join("test.wrp");

    let heights = vec![12.5f32; 16];
    let mat_idx = vec![1u16; 4];
    let mat_names = vec![
        String::new(),
        "gibraltar\\data\\layers\\p_000-000.rvmat".to_owned(),
    ];
    let objs = vec![WrpObjectPlacement {
        model: "a3\\plants_f\\tree\\t_pinuss2s_f.p3d".to_owned(),
        x: 100.0,
        y: 19.5,
        z: 200.0,
        yaw_deg: 45.0,
        scale: 1.0,
    }];

    let bytes_written = write_8wvr_from_slice(
        &wrp,
        WrpHeaderSpec {
            layer_x: 2,
            layer_y: 2,
            map_x: 4,
            map_y: 4,
            layer_cell_size_m: 6.0,
        },
        &heights,
        &mat_idx,
        &mat_names,
        &objs,
    )
    .expect("write 8wvr");
    assert!(bytes_written > 120);

    let data = std::fs::read(&wrp).expect("read wrp");
    assert_eq!(&data[0..4], b"8WVR");
    assert_eq!(
        i32::from_le_bytes([data[12], data[13], data[14], data[15]]),
        4
    );
}

#[test]
fn raw_f32_heightfield_samples_bilinear_elevation() {
    let paths = WorkspacePaths::discover();
    let tmp = paths.ensure_tmp_dir().expect("tmp");
    let td = tempfile::tempdir_in(tmp).expect("tempdir");
    let raw_path = td.path().join("dem.f32");

    // 4x4 south-up grid where z(r, c) = r * 10 + c
    let mut bytes = Vec::with_capacity(16 * 4);
    for r in 0..4 {
        for c in 0..4 {
            let v = (r * 10 + c) as f32;
            bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    std::fs::write(&raw_path, bytes).expect("write f32");

    let mut hf = RawF32Heightfield::open(&raw_path, 4, 3.0).expect("open");
    let z = hf.sample_bilinear(4.5, 4.5).expect("sample"); // r=1.5, c=1.5 -> 16.5
    assert!((z - 16.5).abs() < 1e-4, "z={z}");
}

#[test]
fn oprw_peak_capper_skips_abpackets_and_filters_dense_peaks() {
    let paths = WorkspacePaths::discover();
    let tmp = paths.ensure_tmp_dir().expect("tmp");
    let td = tempfile::tempdir_in(tmp).expect("tempdir");
    let wrp = td.path().join("bin.wrp");

    let mut buf = Vec::new();
    buf.extend_from_slice(b"OPRW");
    buf.extend_from_slice(&25u32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 24]); // header padding up to byte 32
    // Two constant ABPackets (flag=0 + 4-byte constant)
    buf.push(0);
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.push(0);
    buf.extend_from_slice(&0u32.to_le_bytes());
    // 3 peaks: 426 m at (1000, 1000), 400 m nearby at (1100, 1000) [dropped], 851 m far at (5000, 5000) [kept]
    buf.extend_from_slice(&3u32.to_le_bytes());
    for [x, y, z] in [
        [1000.0f32, 426.0, 1000.0],
        [1100.0f32, 400.0, 1000.0],
        [5000.0f32, 851.0, 5000.0],
    ] {
        buf.extend_from_slice(&x.to_le_bytes());
        buf.extend_from_slice(&y.to_le_bytes());
        buf.extend_from_slice(&z.to_le_bytes());
    }
    buf.extend_from_slice(b"TAIL");
    std::fs::write(&wrp, buf).expect("write synthetic oprw");

    let stats = cap_oprw_peaks(&wrp, 300, 600.0).expect("cap peaks");
    assert_eq!(stats.original_peaks, 3);
    assert_eq!(stats.kept_peaks, 2);

    let after = std::fs::read(&wrp).expect("read after");
    assert!(after.ends_with(b"TAIL"));
}
