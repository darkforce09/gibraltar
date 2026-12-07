//! Headless `bevy_ecs` schedules and multi-stage orchestration for the Gibraltar Arma 3 pipeline:
//! base 24.58 km data ingestion, Cesium 3D Tiles alignment, Overture GERS conflation, Phase 3
//! mesh processing, 49.15 km Strait of Gibraltar mod building, and Blender script orchestration.

#![forbid(unsafe_code)]

pub mod base_data;
pub mod blender;
pub mod entities;
pub mod error;
pub mod mod_build;
pub mod phase3;
pub mod verify;
pub mod world;

pub use base_data::{Fetch24KmConfig, Fetch24KmSummary, run_fetch_24km};
pub use blender::{BlenderRunConfig, BlenderTask, run_blender_script};
pub use entities::{
    ConflationSummary, EntityPipelineConfig, IngestSummary, run_phase2_conflate, run_phase2_ingest,
};
pub use error::{PipelineError, PipelineResult};
pub use gibraltar_spatial::{DecomposeConfig, InteriorMode};
pub use mod_build::{
    BenchWrpConfig, BenchWrpReport, Dem49KmOutput, HemttPublishSummary, ModBuildSummary,
    binarize_and_pack_stage, build_configs_stage, build_dem_49km_stage, build_full_mod,
    build_layers_stage, build_outer_buildings_stage, build_roads_stage, build_wrp_stage,
    prepare_hemtt_workshop_stage, run_bench_wrp, run_hemtt_publish,
};
pub use phase3::{
    BENCHMARK_5_BUILDING_IDS, BuildingClipConfig, BuildingClipSummary, FacadeBuildingMetric,
    FacadeRunConfig, FacadeRunSummary, KsrMode, ReconstructBuildingMetric, ReconstructConfig,
    ReconstructSummary, SceneDecomposeConfig, SceneDecomposeSummary, parse_cell_filter,
    run_phase3_building_facades, run_phase3_clip_buildings, run_phase3_decompose_scene,
    run_phase3_reconstruct_buildings,
};
pub use verify::{DemVerificationReport, SubTileSummary, verify_aligned_tiles};
pub use world::{Phase1Summary, inspect_tiles, rebuild_blender_chunks_offline, run_phase1_fetch};
