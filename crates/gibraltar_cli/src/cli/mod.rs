//! CLI command tree definitions and shared runtime context.

pub(crate) mod assets;
pub(crate) mod blender;
pub(crate) mod buildings;
pub(crate) mod data;
pub(crate) mod entities;
pub(crate) mod mod_build;
pub(crate) mod scene;
pub(crate) mod tiles;

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use gibraltar_core::config::{EnvConfig, ProjectConfig, WorkspacePaths};
use gibraltar_core::coords::CoordinateFrame;
use gibraltar_core::ecs::EntityScope;

/// Resolved workspace, declarative project config, environment overrides, and coordinate frame.
pub(crate) struct CliContext {
    pub paths: WorkspacePaths,
    pub project_cfg: ProjectConfig,
    pub env: EnvConfig,
    pub frame: CoordinateFrame,
}

#[derive(Debug, Parser)]
#[command(
    name = "gibraltar",
    about = "Gibraltar & Strait of Gibraltar 1:1 Arma 3 Rust ECS spatial pipeline & mod builder"
)]
pub(crate) struct Cli {
    /// Optional workspace root override (auto-discovers `.repository_root` by default).
    #[arg(long, global = true)]
    pub workspace: Option<PathBuf>,

    /// Optional path to `gibraltar.toml` (defaults to `<workspace>/gibraltar.toml`).
    #[arg(long, global = true)]
    pub config: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Base 24.58 km data ingestion (OSM v0.6, IGN DEM, Esri z16/z19 satellite, manifest).
    Data {
        #[command(subcommand)]
        action: data::DataCommand,
    },

    /// Phase 1: Cesium ion Google Photorealistic 3D Tiles ingestion & verification.
    Tiles {
        #[command(subcommand)]
        action: tiles::TilesCommand,
    },

    /// Phase 2: Canonical GERS spatial entity registry (Overture Maps + OSM + MS Buildings).
    Entities {
        #[command(subcommand)]
        action: entities::EntitiesCommand,
    },

    /// Phase 3.1: Per-building clipping, CGAL KSR reconstruction, and Stage 3 facade stamping.
    Buildings {
        #[command(subcommand)]
        action: buildings::BuildingsCommand,
    },

    /// Phase 3.2: Per-object Arma 3 P3D asset & reusable archetype registration in SQLite.
    Assets {
        #[command(subcommand)]
        action: assets::AssetsCommand,
    },

    /// Phase 3.3: Scene decomposition & filtering (vehicles, trees, linear infra, >55 deg cliffs).
    Scene {
        #[command(subcommand)]
        action: scene::SceneCommand,
    },

    /// Phase 4: 49.15 km Strait of Gibraltar Arma 3 mod builder (`@gibraltar`) & WRP benchmarks.
    Mod {
        #[command(subcommand)]
        action: mod_build::ModCommand,
    },

    /// Blender-embedded visual authoring and MLOD P3D export orchestration (`scripts/blender/`).
    Blender {
        #[command(subcommand)]
        action: blender::BlenderCommand,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum ScopeArg {
    Gibraltar,
    Full24km,
}

impl From<ScopeArg> for EntityScope {
    fn from(value: ScopeArg) -> Self {
        match value {
            ScopeArg::Gibraltar => Self::Gibraltar,
            ScopeArg::Full24km => Self::Full24Km,
        }
    }
}
