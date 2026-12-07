//! `gibraltar tiles` subcommands for Phase 1 Google Photorealistic 3D Tiles.

use clap::{Args, Subcommand};
use gibraltar_core::coords::{CoordinateFrame, LocalBounds};
use gibraltar_core::ecs::TileFetchConfig;
use gibraltar_pipeline::{
    inspect_tiles, rebuild_blender_chunks_offline, run_phase1_fetch, verify_aligned_tiles,
};

use crate::cli::CliContext;

#[derive(Debug, Subcommand)]
pub(crate) enum TilesCommand {
    /// Traverse the 3D Tileset hierarchy metadata only (no `.glb` downloads) and report LOD counts.
    Inspect(InspectArgs),

    /// Download, cache, and transform Google Photorealistic 3D Tiles to local EPSG:25830 metres.
    Fetch(FetchArgs),

    /// Rebuild native-resolution 16x8 rectangular-slot Blender chunks offline from cached tiles.
    Merge {
        /// Maximum atlas dimension in pixels (default 4096 -> 16x8 native 256x512 slots).
        #[arg(long, default_value_t = 4096)]
        atlas_px: u32,

        /// Maximum leaf tiles per atlas sub-chunk (default 128 = 100% native 256x512 resolution).
        #[arg(long, default_value_t = 128)]
        max_tiles_per_atlas: usize,
    },

    /// Verify aligned tile bounds & elevations against `gibraltar_24km_dem.npy`.
    Verify,
}

#[derive(Debug, Args)]
pub(crate) struct InspectArgs {
    /// Cesium ion asset ID override (defaults to `sources.cesium_google_3d_tiles_asset_id` in `gibraltar.toml`).
    #[arg(long)]
    pub asset_id: Option<u64>,

    #[arg(long, default_value_t = 0.0)]
    pub max_geometric_error: f64,

    #[arg(long)]
    pub bbox: Option<String>,

    #[arg(long, default_value_t = 16)]
    pub concurrency: usize,

    #[arg(long, default_value_t = 200.0)]
    pub land_buffer_m: f64,
}

#[derive(Debug, Args)]
pub(crate) struct FetchArgs {
    /// Cesium ion asset ID override (defaults to `sources.cesium_google_3d_tiles_asset_id` in `gibraltar.toml`).
    #[arg(long)]
    pub asset_id: Option<u64>,

    #[arg(long, default_value_t = 0.0)]
    pub max_geometric_error: f64,

    #[arg(long)]
    pub bbox: Option<String>,

    #[arg(long, default_value_t = 16)]
    pub concurrency: usize,

    #[arg(long, default_value_t = 200.0)]
    pub land_buffer_m: f64,

    #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
    pub z_offset: f64,

    #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
    pub x_offset: f64,

    #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
    pub y_offset: f64,

    #[arg(long, default_value_t = false)]
    pub force_transform: bool,
}

pub(crate) fn handle(mut ctx: CliContext, action: TilesCommand) -> Result<(), String> {
    let default_asset_id = ctx.project_cfg.sources.cesium_google_3d_tiles_asset_id;
    match action {
        TilesCommand::Inspect(args) => {
            let asset_id = args.asset_id.unwrap_or(default_asset_id);
            let target_bounds =
                parse_bbox_or_default(&ctx.frame, &ctx.project_cfg, args.bbox.as_deref())?;
            let config = TileFetchConfig {
                asset_id,
                target_bounds,
                max_geometric_error: args.max_geometric_error,
                concurrency: args.concurrency,
                force_transform: false,
                land_buffer_m: (args.land_buffer_m > 0.0).then_some(args.land_buffer_m),
            };
            let report =
                inspect_tiles(ctx.paths, ctx.env, ctx.frame, config).map_err(|e| e.to_string())?;

            println!("=== Cesium 3D Tileset Inspection (Asset {asset_id}) ===");
            println!("Sub-tilesets fetched : {}", report.sub_tilesets_fetched);
            println!("Nodes visited        : {}", report.nodes_visited);
            println!("Nodes culled         : {}", report.nodes_culled);
            println!("Selected tiles       : {}", report.tiles.len());
            println!("LOD Histogram (geometricError):");
            for band in &report.lod_histogram {
                println!("  {:>14} : {}", band.label, band.tile_count);
            }
            Ok(())
        }
        TilesCommand::Fetch(args) => {
            let asset_id = args.asset_id.unwrap_or(default_asset_id);
            ctx.frame.x_calibration_m = args.x_offset;
            ctx.frame.y_calibration_m = args.y_offset;
            ctx.frame.z_calibration_m = args.z_offset;

            let target_bounds =
                parse_bbox_or_default(&ctx.frame, &ctx.project_cfg, args.bbox.as_deref())?;
            let config = TileFetchConfig {
                asset_id,
                target_bounds,
                max_geometric_error: args.max_geometric_error,
                concurrency: args.concurrency,
                force_transform: args.force_transform,
                land_buffer_m: (args.land_buffer_m > 0.0).then_some(args.land_buffer_m),
            };
            let summary = run_phase1_fetch(ctx.paths, ctx.env, ctx.frame, config)
                .map_err(|e| e.to_string())?;

            println!("=== Phase 1 Google 3D Tiles Fetch Complete ===");
            println!("Sub-tilesets traversed : {}", summary.sub_tilesets_fetched);
            println!("Discovered tiles       : {}", summary.discovered_tiles);
            println!("Downloaded new         : {}", summary.downloaded_new);
            println!("Reused from cache      : {}", summary.reused_cached);
            println!("Aligned GLBs written   : {}", summary.transformed_count);
            println!(
                "Blender chunks written : {}",
                summary.blender_chunks_written
            );
            println!("Total vertices         : {}", summary.total_vertices);
            println!(
                "Total aligned size     : {:.2} MB",
                summary.total_aligned_bytes as f64 / (1024.0 * 1024.0)
            );
            println!(
                "Manifest               : {}",
                summary.manifest_path.display()
            );
            Ok(())
        }
        TilesCommand::Merge {
            atlas_px,
            max_tiles_per_atlas,
        } => {
            let chunks = rebuild_blender_chunks_offline(&ctx.paths, atlas_px, max_tiles_per_atlas)
                .map_err(|e| e.to_string())?;
            let total_mb: f64 =
                chunks.iter().map(|c| c.byte_len).sum::<u64>() as f64 / (1024.0 * 1024.0);
            println!("=== Rebuilt Native-Resolution Single-Atlas Blender Chunks ===");
            println!("Chunks written      : {}", chunks.len());
            println!("Max tiles per atlas : {max_tiles_per_atlas}");
            println!("Max atlas size      : {atlas_px}x{atlas_px} (16x8 256x512 native slots)");
            println!("Total size          : {total_mb:.2} MB");
            Ok(())
        }
        TilesCommand::Verify => {
            let report = verify_aligned_tiles(&ctx.paths, &ctx.frame).map_err(|e| e.to_string())?;
            println!("=== Aligned Google 3D Tiles vs IGN DEM Verification ===");
            println!("Tiles                  : {}", report.tile_count);
            println!(
                "Draco compressed       : {} / {}",
                report.draco_tiles, report.tile_count
            );
            println!(
                "Had CESIUM_RTC folded  : {} / {}",
                report.cesium_rtc_tiles, report.tile_count
            );
            println!("Total vertices         : {}", report.total_vertices);
            println!(
                "Total size             : {:.2} MB",
                report.total_bytes as f64 / (1024.0 * 1024.0)
            );
            println!(
                "Local X range          : [{:.2}, {:.2}] m",
                report.overall_bounds.min_x, report.overall_bounds.max_x
            );
            println!(
                "Local Y range          : [{:.2}, {:.2}] m",
                report.overall_bounds.min_y, report.overall_bounds.max_y
            );
            println!(
                "Local Z range          : [{:.2}, {:.2}] m",
                report.overall_bounds.min_z, report.overall_bounds.max_z
            );
            println!(
                "Rock peak check        : Google max Z = {:.2} m | IGN DEM peak = {:.2} m",
                report.highest_tile_max_z_m, report.dem_rock_peak_in_bounds_m
            );
            if let Some(sea_z) = report.sea_tiles_min_z_p10_m {
                println!("Sea tiles median Z     : {sea_z:+.2} m (target 0.00 m)");
            }
            println!(
                "Tile base vs DEM       : median {:+.2} m | mean {:+.2} m",
                report.median_base_delta_vs_dem_m, report.mean_base_delta_vs_dem_m
            );
            println!("Per-HD-Sub-Tile Buckets:");
            for st in &report.sub_tiles {
                println!(
                    "  {:>10} : {:>4} tiles | {:>9} verts | {:>6.2} MB",
                    st.bucket,
                    st.tile_count,
                    st.total_vertices,
                    st.total_bytes as f64 / (1024.0 * 1024.0)
                );
            }
            Ok(())
        }
    }
}

fn parse_bbox_or_default(
    frame: &CoordinateFrame,
    project_cfg: &gibraltar_core::config::ProjectConfig,
    raw: Option<&str>,
) -> Result<LocalBounds, String> {
    let Some(spec) = raw else {
        return Ok(project_cfg.peninsula_bounds(frame));
    };
    let parts: Vec<f64> = spec
        .split(',')
        .map(|s| s.trim().parse::<f64>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| format!("invalid --bbox `{spec}`; expected `min_e,min_n,max_e,max_n`"))?;
    if parts.len() != 4 {
        return Err(format!(
            "invalid --bbox `{spec}`; expected 4 comma-separated UTM30N numbers"
        ));
    }
    LocalBounds::from_utm_2d(frame, parts[0], parts[1], parts[2], parts[3], -50.0, 600.0)
        .map_err(|e| e.to_string())
}
