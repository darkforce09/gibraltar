//! Unit tests for `gibraltar_core::config`.

use std::path::PathBuf;

use super::{ProjectConfig, WorkspacePaths};

#[test]
fn discovers_repo_root_and_loads_gibraltar_toml() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let paths = WorkspacePaths::discover_from(&manifest_dir);
    assert!(
        paths.project_config_path.is_file(),
        "expected gibraltar.toml at {}",
        paths.project_config_path.display()
    );

    let cfg = ProjectConfig::load_from_path(&paths.project_config_path)
        .expect("gibraltar.toml should parse and validate");
    assert_eq!(cfg.project.world_name, "gibraltar");
    assert_eq!(cfg.coordinate_frame.core_grid_size, 8192);
    assert_eq!(cfg.world_49km.grid_size, 16_384);
    assert_eq!(cfg.world_49km.num_tiles(), 13);
    assert_eq!(cfg.world_49km.step_px(), 1920);
    assert_eq!(cfg.world_49km.top_px(), 24_640);
    assert!((cfg.world_49km.uv_scale() - 0.000_244_140_625).abs() < 1e-12);
    assert_eq!(cfg.world_49km.keyplaces.len(), 17);
    assert_eq!(cfg.world_49km.road_types.len(), 5);
    assert_eq!(cfg.workshop.visibility, "unlisted");
    assert_eq!(cfg.workshop.prefix, "gibraltar");
    assert_eq!(cfg.blender.mockup_cell_m, 250.0);
    assert_eq!(cfg.blender.mockup_max_per_cell, 40);
}

#[test]
fn rejects_invalid_workshop_visibility() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let paths = WorkspacePaths::discover_from(&manifest_dir);
    let mut cfg = ProjectConfig::load_from_path(&paths.project_config_path)
        .expect("gibraltar.toml should parse");
    cfg.workshop.visibility = "invalid_mode".to_owned();
    assert!(cfg.validate().is_err());
}
