//! `gibraltar data` subcommands for base 24.58 km dataset acquisition and export.

use clap::Subcommand;
use gibraltar_pipeline::{Fetch24KmConfig, run_fetch_24km};

use crate::cli::CliContext;

#[derive(Debug, Subcommand)]
pub(crate) enum DataCommand {
    /// Fetch and export the 24.58 km (8192x8192 @ 3.0 m) OSM, DEM, and Esri z16/z19 dataset.
    #[command(name = "fetch-24km")]
    Fetch24km {
        /// Also export Esri ASCII `.asc` heightmap alongside `gibraltar_24km_dem.npy`.
        #[arg(long, default_value_t = false)]
        export_asc: bool,

        /// Re-download cached OSM tiles, IGN WCS GeoTIFFs, and HD satellite tiles.
        #[arg(long, default_value_t = false)]
        force: bool,

        /// Skip downloading outer/HD satellite PNG tiles (fetch OSM + DEM + manifest only).
        #[arg(long, default_value_t = false)]
        skip_sat: bool,
    },
}

pub(crate) fn handle(ctx: CliContext, action: DataCommand) -> Result<(), String> {
    match action {
        DataCommand::Fetch24km {
            export_asc,
            force,
            skip_sat,
        } => {
            let cfg = Fetch24KmConfig {
                export_asc,
                force,
                skip_sat,
            };
            let summary =
                run_fetch_24km(&ctx.paths, &ctx.project_cfg, &cfg).map_err(|e| e.to_string())?;
            println!("=== 24.58 km Base Data Export Complete ===");
            println!(
                "Manifest               : {}",
                summary.manifest_path.display()
            );
            println!(
                "DEM (.npy)             : {}",
                summary.dem_npy_path.display()
            );
            println!(
                "OSM (.json)            : {}",
                summary.osm_json_path.display()
            );
            println!(
                "DEM elevation range    : [{:.2}, {:.2}] m ({} reclaimed cells)",
                summary.dem_stats.min_elevation_m,
                summary.dem_stats.max_elevation_m,
                summary.dem_stats.reclaimed_cells
            );
            println!(
                "Spot checks            : Runway27={:.2}m | RockPeak={:.2}m | Eastside={:.2}m",
                summary.dem_stats.spot_checks.runway_27_deck_m,
                summary.dem_stats.spot_checks.rock_summit_max_m,
                summary.dem_stats.spot_checks.eastside_reclamation_m
            );
            println!(
                "OSM counts             : {} Gibraltar bldgs | {} Spain bldgs | {} roads | {} tunnels",
                summary.osm_stats.buildings_gibraltar,
                summary.osm_stats.buildings_spain_total,
                summary.osm_stats.surface_roads,
                summary.osm_stats.tunnels
            );
            println!(
                "Satellite tiles        : {} outer | {} HD Gibraltar",
                summary.outer_sat_tiles, summary.hd_sat_tiles
            );
            Ok(())
        }
    }
}
