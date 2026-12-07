//! Unified CLI entrypoint (`gibraltar`) for the Gibraltar & Strait of Gibraltar Arma 3 pipeline.

#![forbid(unsafe_code)]

mod cli;

use std::process::ExitCode;

use clap::Parser;
use gibraltar_core::config::{EnvConfig, ProjectConfig, WorkspacePaths};
use gibraltar_core::coords::CoordinateFrame;
use tracing_subscriber::EnvFilter;

use crate::cli::{Cli, CliContext, Command};

fn main() -> ExitCode {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .init();

    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), String> {
    let paths = cli
        .workspace
        .map(WorkspacePaths::from_root)
        .unwrap_or_else(WorkspacePaths::discover);

    let config_path = cli
        .config
        .unwrap_or_else(|| paths.project_config_path.clone());
    let project_cfg = ProjectConfig::load_from_path(&config_path).map_err(|e| e.to_string())?;
    let env = EnvConfig::load_optional_from_workspace(&paths.root);

    let frame = if paths.manifest_json.is_file() {
        CoordinateFrame::load_from_manifest(&paths.manifest_json)
            .map_err(|e| format!("failed to load coordinate frame: {e}"))?
    } else {
        project_cfg.core_coordinate_frame()
    };

    let ctx = CliContext {
        paths,
        project_cfg,
        env,
        frame,
    };

    match cli.command {
        Command::Data { action } => cli::data::handle(ctx, action),
        Command::Tiles { action } => cli::tiles::handle(ctx, action),
        Command::Entities { action } => cli::entities::handle(ctx, action),
        Command::Buildings { action } => cli::buildings::handle(ctx, action),
        Command::Assets { action } => cli::assets::handle(ctx, action),
        Command::Scene { action } => cli::scene::handle(ctx, action),
        Command::Mod { action } => cli::mod_build::handle(ctx, action),
        Command::Blender { action } => cli::blender::handle(ctx, action),
    }
}
