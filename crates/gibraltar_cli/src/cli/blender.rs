//! `gibraltar blender` subcommands for launching parameterized Blender-embedded scripts.

use std::path::PathBuf;

use clap::Subcommand;
use gibraltar_pipeline::{BlenderRunConfig, BlenderTask, run_blender_script};

use crate::cli::CliContext;

#[derive(Debug, Subcommand)]
pub(crate) enum BlenderCommand {
    /// Export hero/authored/cliff/skyline MLOD `.p3d` assets + `placements_custom.json` via Blender A3OB.
    ExportP3ds {
        /// Run Blender headlessly (`--background`).
        #[arg(long, default_value_t = true)]
        background: bool,
    },

    /// Open a canonical building in Blender with photogrammetry, KSR, and Arma 3 LOD authoring scaffold.
    AuthorBuilding {
        /// Canonical GERS UUID (or prefix / exact name) to load for authoring.
        #[arg(long)]
        entity: String,

        /// Run Blender headlessly (`--background`) to generate the `.blend` file without opening GUI.
        #[arg(long, default_value_t = false)]
        background: bool,
    },

    /// Import the 24.58 km DEM, satellite tiles, and OSM overlays into a Blender `.blend` scene.
    ImportWorld {
        #[arg(long, default_value_t = true)]
        background: bool,
        #[arg(long)]
        output_blend: Option<PathBuf>,
    },

    /// Import aligned Google 3D Tiles chunks from `tiles_manifest.json` into Blender.
    ImportTiles {
        #[arg(long, default_value_t = false)]
        background: bool,
        #[arg(long)]
        blend_file: Option<PathBuf>,
    },

    /// Preview Phase 3 reconstructed buildings, cliffs, and scene layers inside the world `.blend`.
    PreviewPhase3 {
        #[arg(long, default_value_t = false)]
        background: bool,
        #[arg(long)]
        blend_file: Option<PathBuf>,
    },

    /// Open side-by-side CGAL KSR vs raw photogrammetry building comparison scene in Blender.
    CompareKsr {
        #[arg(long, default_value_t = false)]
        background: bool,
    },

    /// Open side-by-side Stage 3 facade-stamped vs KSR building comparison scene in Blender.
    CompareFacades {
        #[arg(long, default_value_t = false)]
        background: bool,
    },
}

pub(crate) fn handle(ctx: CliContext, action: BlenderCommand) -> Result<(), String> {
    let (task, run_cfg) = match action {
        BlenderCommand::ExportP3ds { background } => (
            BlenderTask::ExportP3ds,
            BlenderRunConfig {
                background,
                ..Default::default()
            },
        ),
        BlenderCommand::AuthorBuilding { entity, background } => (
            BlenderTask::AuthorBuilding,
            BlenderRunConfig {
                background,
                entity_id: Some(entity),
                ..Default::default()
            },
        ),
        BlenderCommand::ImportWorld {
            background,
            output_blend,
        } => (
            BlenderTask::ImportWorld24Km,
            BlenderRunConfig {
                background,
                output_blend,
                ..Default::default()
            },
        ),
        BlenderCommand::ImportTiles {
            background,
            blend_file,
        } => (
            BlenderTask::ImportGoogle3dTiles,
            BlenderRunConfig {
                background,
                blend_file,
                ..Default::default()
            },
        ),
        BlenderCommand::PreviewPhase3 {
            background,
            blend_file,
        } => (
            BlenderTask::PreviewPhase3,
            BlenderRunConfig {
                background,
                blend_file,
                ..Default::default()
            },
        ),
        BlenderCommand::CompareKsr { background } => (
            BlenderTask::CompareKsr,
            BlenderRunConfig {
                background,
                ..Default::default()
            },
        ),
        BlenderCommand::CompareFacades { background } => (
            BlenderTask::CompareFacades,
            BlenderRunConfig {
                background,
                ..Default::default()
            },
        ),
    };

    run_blender_script(&ctx.paths, &ctx.project_cfg, &ctx.env, task, &run_cfg)
        .map_err(|e| e.to_string())
}
