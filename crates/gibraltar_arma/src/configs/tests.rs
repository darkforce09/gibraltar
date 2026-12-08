//! Unit tests for `gibraltar.toml`-driven `config.cpp`, `names.hpp`, and `mod.cpp` generation.

use gibraltar_core::config::{ProjectConfig, WorkspacePaths};

use super::{
    CustomAssetPlacement, CustomPlacementsManifest, write_assets_config_cpp, write_world_configs,
};

#[test]
fn configs_render_cleanly_from_gibraltar_toml() {
    let paths = WorkspacePaths::discover();
    let cfg =
        ProjectConfig::load_from_path(&paths.project_config_path).expect("load gibraltar.toml");
    let tmp = paths.ensure_tmp_dir().expect("tmp");
    let td = tempfile::tempdir_in(tmp).expect("tempdir");

    let manifest = CustomPlacementsManifest {
        heroes: vec![CustomAssetPlacement {
            model: "gibraltar_assets\\buildings\\moorish_castle.p3d".to_owned(),
            stem: Some("moorish_castle".to_owned()),
            x: 18_700.0,
            y: 120.0,
            z: 8_900.0,
            yaw_deg: 0.0,
            scale: 1.0,
            world_space: false,
            radius_m: 18.0,
        }],
        skyline: vec![
            CustomAssetPlacement {
                model: "gibraltar_assets\\skyline\\arch_080x135_h14_c0.p3d".to_owned(),
                stem: Some("arch_080x135_h14_c0".to_owned()),
                x: 33_000.0,
                y: 25.0,
                z: 33_000.0,
                yaw_deg: 42.0,
                scale: 1.0,
                world_space: true,
                radius_m: 7.8,
            },
            CustomAssetPlacement {
                model: "gibraltar_assets\\skyline\\arch_080x135_h14_c0.p3d".to_owned(),
                stem: Some("arch_080x135_h14_c0".to_owned()),
                x: 33_040.0,
                y: 26.0,
                z: 33_020.0,
                yaw_deg: 132.0,
                scale: 1.0,
                world_space: true,
                radius_m: 7.8,
            },
        ],
        ..Default::default()
    };

    let n_veh =
        write_assets_config_cpp(&td.path().join("assets"), &cfg, &manifest).expect("assets config");
    assert_eq!(n_veh, 2);
    let assets_cpp =
        std::fs::read_to_string(td.path().join("assets/config.cpp")).expect("read assets");
    assert!(assets_cpp.contains("class Land_moorish_castle: House_F"));
    assert!(assets_cpp.contains("class Land_arch_080x135_h14_c0: House_F"));

    let n_kp = write_world_configs(&td.path().join("world"), &td.path().join("mod"), &cfg)
        .expect("world config");
    assert!(n_kp >= 15, "expected >= 15 Strait keyplaces, got {n_kp}");

    let world_cpp =
        std::fs::read_to_string(td.path().join("world/config.cpp")).expect("read world");
    assert!(world_cpp.contains("mapSize = 49152;"));
    let mod_cpp = std::fs::read_to_string(td.path().join("mod/mod.cpp")).expect("mod.cpp");
    assert!(mod_cpp.contains("picture = \"gibraltar\\data\\picturemap_ca.paa\";"));
    let names_hpp = std::fs::read_to_string(td.path().join("world/names.hpp")).expect("names");
    assert!(names_hpp.contains("Jebel Musa"));
    assert!(names_hpp.contains("Gibraltar"));
}
