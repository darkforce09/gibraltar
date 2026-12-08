//! Orchestrator for Blender-embedded Python scripts under `scripts/blender/`.
//!
//! Writes a repo-contained JSON task configuration file inside `.gibraltar/tmp/` and invokes
//! the configured Blender binary (`EnvConfig::blender_cmd()`) so Blender scripts contain zero
//! hardcoded paths or magic numbers.

use std::path::PathBuf;
use std::process::Command;

use gibraltar_core::config::{EnvConfig, ProjectConfig, WorkspacePaths};
use serde::Serialize;
use tracing::info;

use crate::error::{PipelineError, PipelineResult};

/// Supported Blender-embedded automation scripts in `scripts/blender/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlenderTask {
    ExportP3ds,
    AuthorBuilding,
    ImportWorld24Km,
    ImportGoogle3dTiles,
    PreviewPhase3,
    CompareKsr,
    CompareFacades,
}

impl BlenderTask {
    pub const fn script_filename(self) -> &'static str {
        match self {
            Self::ExportP3ds => "export_mod_p3ds.py",
            Self::AuthorBuilding => "author_building.py",
            Self::ImportWorld24Km => "import_world_24km.py",
            Self::ImportGoogle3dTiles => "import_google_3d_tiles.py",
            Self::PreviewPhase3 => "preview_phase3.py",
            Self::CompareKsr => "compare_ksr.py",
            Self::CompareFacades => "compare_facades.py",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::ExportP3ds => "export_p3ds",
            Self::AuthorBuilding => "author_building",
            Self::ImportWorld24Km => "import_world_24km",
            Self::ImportGoogle3dTiles => "import_google_3d_tiles",
            Self::PreviewPhase3 => "preview_phase3",
            Self::CompareKsr => "compare_ksr",
            Self::CompareFacades => "compare_facades",
        }
    }
}

/// Parameters forwarded to a Blender script invocation.
#[derive(Debug, Clone, Default)]
pub struct BlenderRunConfig {
    pub background: bool,
    pub blend_file: Option<PathBuf>,
    pub entity_id: Option<String>,
    pub output_blend: Option<PathBuf>,
    pub extra_args: Vec<String>,
}

#[derive(Serialize)]
struct BlenderTaskPayload {
    task: String,
    workspace_root: PathBuf,
    project_config_path: PathBuf,
    world_db_path: PathBuf,
    export_24km_dir: PathBuf,
    dem_49km_raw_su: PathBuf,
    outer_buildings_cache_json: PathBuf,
    outer_roads_cache_json: PathBuf,
    world_layers_dir: PathBuf,
    aligned_manifest_json: PathBuf,
    phase3_dir: PathBuf,
    blend_dir: PathBuf,
    build_dir: PathBuf,
    placements_custom_json: PathBuf,
    hemtt_bin: PathBuf,
    a3ob_module: String,
    p3d_hdr_gain: f64,
    p3d_hdr_gamma: f64,
    p3d_hdr_max_v: u8,
    cliff_lod_targets: Vec<u32>,
    skyline_cell_m: f64,
    skyline_max_per_cell: usize,
    mockup_cell_m: f64,
    mockup_max_per_cell: usize,
    mockup_max_span_m: f64,
    mockup_short_bins_m: Vec<f64>,
    mockup_long_bins_m: Vec<f64>,
    mockup_height_tiers_m: Vec<f64>,
    mockup_color_variant_top_n: usize,
    world_shift_easting_m: f64,
    world_shift_northing_m: f64,
    world_grid_size: usize,
    world_cell_size_m: f64,
    world_sat_res_m: f64,
    world_tile_size_px: usize,
    world_step_px: usize,
    world_num_tiles: usize,
    world_hdr_gain: f32,
    world_hdr_gamma: f32,
    entity_id: Option<String>,
    output_blend: Option<PathBuf>,
}

/// Writes `.gibraltar/tmp/blender_<task>.json` and invokes Blender with `scripts/blender/<script>.py`.
pub fn run_blender_script(
    paths: &WorkspacePaths,
    project_cfg: &ProjectConfig,
    env: &EnvConfig,
    task: BlenderTask,
    run_cfg: &BlenderRunConfig,
) -> PipelineResult<()> {
    let script_path = paths.blender_scripts_dir.join(task.script_filename());
    if !script_path.is_file() {
        return Err(PipelineError::Io {
            path: script_path,
            source: std::io::Error::new(std::io::ErrorKind::NotFound, "Blender script not found"),
        });
    }

    let tmp_dir = paths.ensure_tmp_dir().map_err(|source| PipelineError::Io {
        path: paths.tmp_dir.clone(),
        source,
    })?;
    let cfg_json_path = tmp_dir.join(format!("blender_{}.json", task.label()));

    let payload = BlenderTaskPayload {
        task: task.label().to_owned(),
        workspace_root: paths.root.clone(),
        project_config_path: paths.project_config_path.clone(),
        world_db_path: paths.world_db_path.clone(),
        export_24km_dir: paths.export_24km_dir.clone(),
        dem_49km_raw_su: paths.dem_49km_raw_su.clone(),
        outer_buildings_cache_json: paths.outer_buildings_cache_json.clone(),
        outer_roads_cache_json: paths.outer_roads_cache_json.clone(),
        world_layers_dir: paths
            .build_dir
            .join("src")
            .join(&project_cfg.project.world_name)
            .join("data")
            .join("layers"),
        aligned_manifest_json: paths.aligned_manifest_json.clone(),
        phase3_dir: paths.phase3_dir.clone(),
        blend_dir: paths.blend_dir.clone(),
        build_dir: paths.build_dir.clone(),
        placements_custom_json: paths.placements_custom_json.clone(),
        hemtt_bin: env.hemtt_cmd(),
        a3ob_module: project_cfg.blender.a3ob_module.clone(),
        p3d_hdr_gain: project_cfg.blender.p3d_hdr_gain,
        p3d_hdr_gamma: project_cfg.blender.p3d_hdr_gamma,
        p3d_hdr_max_v: project_cfg.blender.p3d_hdr_max_v,
        cliff_lod_targets: project_cfg.blender.cliff_lod_targets.clone(),
        skyline_cell_m: project_cfg.blender.skyline_cell_m,
        skyline_max_per_cell: project_cfg.blender.skyline_max_per_cell,
        mockup_cell_m: project_cfg.blender.mockup_cell_m,
        mockup_max_per_cell: project_cfg.blender.mockup_max_per_cell,
        mockup_max_span_m: project_cfg.blender.mockup_max_span_m,
        mockup_short_bins_m: project_cfg.blender.mockup_short_bins_m.clone(),
        mockup_long_bins_m: project_cfg.blender.mockup_long_bins_m.clone(),
        mockup_height_tiers_m: project_cfg.blender.mockup_height_tiers_m.clone(),
        mockup_color_variant_top_n: project_cfg.blender.mockup_color_variant_top_n,
        world_shift_easting_m: project_cfg.world_49km.shift_easting_m,
        world_shift_northing_m: project_cfg.world_49km.shift_northing_m,
        world_grid_size: project_cfg.world_49km.grid_size,
        world_cell_size_m: project_cfg.world_49km.cell_size_m,
        world_sat_res_m: project_cfg.world_49km.sat_res_m,
        world_tile_size_px: project_cfg.world_49km.tile_size_px,
        world_step_px: project_cfg.world_49km.step_px(),
        world_num_tiles: project_cfg.world_49km.num_tiles(),
        world_hdr_gain: project_cfg.world_49km.hdr_calibration.gain,
        world_hdr_gamma: project_cfg.world_49km.hdr_calibration.gamma,
        entity_id: run_cfg.entity_id.clone(),
        output_blend: run_cfg.output_blend.clone(),
    };

    let bytes = serde_json::to_vec_pretty(&payload).map_err(|e| PipelineError::Io {
        path: cfg_json_path.clone(),
        source: std::io::Error::other(e.to_string()),
    })?;
    std::fs::write(&cfg_json_path, bytes).map_err(|source| PipelineError::Io {
        path: cfg_json_path.clone(),
        source,
    })?;

    let blender_bin = env.blender_cmd();
    let mut cmd = Command::new(&blender_bin);
    if run_cfg.background {
        cmd.arg("--background");
    }
    if let Some(blend) = &run_cfg.blend_file {
        cmd.arg(blend);
    }
    cmd.arg("--python")
        .arg(&script_path)
        .arg("--")
        .arg("--config")
        .arg(&cfg_json_path)
        .args(&run_cfg.extra_args);

    if let Some(mod_dir) = &env.blender_scripts_modules {
        cmd.env("PYTHONPATH", mod_dir);
    }

    info!(
        blender = %blender_bin.display(),
        script = %script_path.display(),
        config = %cfg_json_path.display(),
        background = run_cfg.background,
        "launching Blender task"
    );

    let status = cmd.status().map_err(|source| PipelineError::Io {
        path: blender_bin.clone(),
        source,
    })?;
    if !status.success() {
        return Err(PipelineError::ProcessFailed {
            tool: blender_bin.display().to_string(),
            reason: format!("script `{}` exited with {status}", task.script_filename()),
        });
    }
    Ok(())
}
