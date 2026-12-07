//! Unit tests for RDP simplification, Esri Shapefile binary layout, and `roadslib.cfg`.

use gibraltar_core::config::{ProjectConfig, WorkspacePaths};

use super::{RoadPolyline, rdp_simplify, write_roads_shapefile_set};

#[test]
fn rdp_simplifies_collinear_points_and_preserves_corners() {
    let pts = vec![[0.0, 0.0], [5.0, 0.05], [10.0, 0.0], [10.0, 10.0]];
    let simp = rdp_simplify(&pts, 0.5);
    assert_eq!(simp, vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]]);
}

#[test]
fn shapefile_writer_produces_valid_shp_shx_dbf_headers() {
    let paths = WorkspacePaths::discover();
    let cfg =
        ProjectConfig::load_from_path(&paths.project_config_path).expect("load gibraltar.toml");
    let tmp_root = paths.ensure_tmp_dir().expect("tmp dir");
    let td = tempfile::tempdir_in(tmp_root).expect("tempdir");

    let roads = vec![
        RoadPolyline {
            road_id: 2,
            points: vec![[100.0, 200.0], [150.0, 250.0]],
        },
        RoadPolyline {
            road_id: 1,
            points: vec![[10.0, 20.0], [30.0, 40.0], [60.0, 80.0]],
        },
    ];
    let stats = write_roads_shapefile_set(td.path(), &roads, &cfg.world_49km.road_types, 200_000.0)
        .expect("write roads");
    assert_eq!(stats.polyline_count, 2);
    assert_eq!(stats.vertex_count, 5);

    let shp = std::fs::read(td.path().join("roads.shp")).expect("read shp");
    assert_eq!(i32::from_be_bytes([shp[0], shp[1], shp[2], shp[3]]), 9994);
    assert_eq!(i32::from_le_bytes([shp[32], shp[33], shp[34], shp[35]]), 3);

    let shx = std::fs::read(td.path().join("roads.shx")).expect("read shx");
    assert_eq!(shx.len(), 100 + 2 * 8);

    let dbf = std::fs::read(td.path().join("roads.dbf")).expect("read dbf");
    assert_eq!(u32::from_le_bytes([dbf[4], dbf[5], dbf[6], dbf[7]]), 2);

    let roadslib = std::fs::read_to_string(td.path().join("roadslib.cfg")).expect("read roadslib");
    assert!(roadslib.contains("class Road0001"));
    assert!(roadslib.contains("class Road0005"));
}
