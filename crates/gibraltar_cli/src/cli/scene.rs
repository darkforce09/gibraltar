//! `gibraltar scene` subcommands for Phase 3 scene decomposition and QA reporting.

use clap::Subcommand;
use gibraltar_db::WorldRegistry;
use gibraltar_pipeline::{
    DecomposeConfig, SceneDecomposeConfig, parse_cell_filter, run_phase3_decompose_scene,
};

use crate::cli::{CliContext, ScopeArg};

#[derive(Debug, Subcommand)]
pub(crate) enum SceneCommand {
    /// Decompose aligned 3D tiles per 512 m cell: vehicles, trees, linear infra, >55 deg cliffs.
    Decompose {
        #[arg(long, value_enum, default_value_t = ScopeArg::Gibraltar)]
        scope: ScopeArg,
        #[arg(long)]
        cell: Option<String>,
        #[arg(long, default_value = "all")]
        layers: String,
        #[arg(long, default_value_t = 0.5)]
        road_buffer_m: f64,
        #[arg(long, default_value_t = 1.8)]
        tree_min_height_m: f64,
        #[arg(long, default_value_t = 0.8)]
        shrub_min_height_m: f64,
        #[arg(long, default_value_t = 55.0)]
        cliff_slope_deg: f64,
        #[arg(long, default_value_t = 25.0)]
        cliff_min_area_m2: f64,
        #[arg(long, default_value_t = 3.0)]
        cliff_min_span_m: f64,
        #[arg(long, default_value_t = false)]
        emit_bare_ground: bool,
    },

    /// Print full Phase 3 summary: extractions, reconstructions, facades, assets, and decomposition.
    Report,
}

pub(crate) fn handle(ctx: CliContext, action: SceneCommand) -> Result<(), String> {
    match action {
        SceneCommand::Decompose {
            scope,
            cell,
            layers,
            road_buffer_m,
            tree_min_height_m,
            shrub_min_height_m,
            cliff_slope_deg,
            cliff_min_area_m2,
            cliff_min_span_m,
            emit_bare_ground,
        } => {
            let cell_filter = match cell.as_deref() {
                Some(spec) => Some(parse_cell_filter(spec).ok_or_else(|| {
                    format!("invalid --cell `{spec}`; expected `cx,cy` (e.g. `36,16`)")
                })?),
                None => None,
            };
            let (enable_vehicles, enable_trees, enable_infra, enable_cliffs) =
                parse_decompose_layers(&layers)?;
            let config = SceneDecomposeConfig {
                scope: scope.into(),
                cell_filter,
                decompose: DecomposeConfig {
                    enable_vehicles,
                    enable_trees,
                    enable_infra,
                    enable_cliffs,
                    emit_bare_ground,
                    road_buffer_m,
                    tree_min_height_m,
                    shrub_min_height_m,
                    cliff_slope_deg,
                    cliff_min_dem_slope_deg: 35.0,
                    cliff_min_area_m2,
                    cliff_min_span_m,
                    atlas_max_px: 4096,
                },
            };
            let summary = run_phase3_decompose_scene(ctx.paths, ctx.frame, config)
                .map_err(|e| e.to_string())?;
            println!("=== Phase 3 Scene Decomposition & Filtering Complete ===");
            println!("Cells processed          : {}", summary.cells_processed);
            println!("Total source triangles   : {}", summary.total_source_tris);
            println!("Building-masked tris     : {}", summary.building_tris);
            println!(
                "Road vehicles stripped   : {} tris ({} blobs)",
                summary.vehicle_tris_stripped, summary.vehicle_clusters
            );
            println!(
                "Vegetation extracted     : {} trees | {} shrubs",
                summary.trees_extracted, summary.shrubs_extracted
            );
            println!(
                "Linear infra segments    : {}",
                summary.infra_segments_extracted
            );
            println!(
                "Steep >{cliff_slope_deg:.0}° cliff meshes : {} chunks | {} tris | {:.1} m^2",
                summary.cliff_chunks_written, summary.cliff_tris, summary.cliff_area_m2
            );
            if emit_bare_ground {
                println!(
                    "Bare-ground ref chunks   : {}",
                    summary.bare_ground_chunks_written
                );
            }
            Ok(())
        }
        SceneCommand::Report => {
            let reg = WorldRegistry::open(&ctx.paths.world_db_path).map_err(|e| e.to_string())?;
            let r = reg.generate_phase3_report().map_err(|e| e.to_string())?;
            println!("=== Gibraltar Phase 3 Extraction & Scene Decomposition Report ===");
            println!(
                "Buildings extracted      : {} / {} ({} tris, {:.2} MB)",
                r.extracted_buildings,
                r.total_buildings,
                r.total_building_tris,
                r.total_building_glb_bytes as f64 / (1024.0 * 1024.0)
            );
            println!(
                "CGAL KSR reconstructed   : {} ({} tris total)",
                r.reconstructed_buildings, r.total_ksr_tris
            );
            println!(
                "Stage 3 facades stamped  : {} ({} tris | {} windows | {} doors | {} stairs)",
                r.facade_buildings,
                r.total_facade_tris,
                r.total_windows_stamped,
                r.total_doors_stamped,
                r.total_stairs_stepped
            );
            println!(
                "Measured photo heights   : {} (compared vs Overture/OSM on {} rows, median delta = {})",
                r.measured_height_count,
                r.height_delta_sample_count,
                r.median_photo_vs_overture_height_delta_m
                    .map(|d| format!("{d:+.2} m"))
                    .unwrap_or_else(|| "n/a".to_owned())
            );
            println!("Registered archetypes    : {}", r.archetype_count);
            for (k, v) in &r.assets_by_status {
                println!("  asset.{k:<18}: {v}");
            }
            println!("Decomposed 512 m cells   : {}", r.decomposed_cells);
            println!(
                "Road vehicles stripped   : {} tris ({} clusters)",
                r.total_vehicle_tris_stripped, r.total_vehicle_clusters
            );
            println!(
                "Vegetation clusters      : {} trees | {} shrubs",
                r.total_trees, r.total_shrubs
            );
            for (k, v) in &r.trees_by_class {
                println!("  veg.{k:<20}: {v}");
            }
            for (k, v) in &r.infra_segments_by_class {
                println!("  infra.{k:<18}: {v}");
            }
            println!(
                "Rock Cliff Meshes (>55°) : {} chunks | {} tris | {:.1} m^2",
                r.cliff_mesh_count, r.total_cliff_tris, r.total_cliff_area_m2
            );
            if let Some(d) = r.bare_ground_median_dem_delta_m {
                println!("Bare-ground vs IGN DEM   : median {d:+.2} m");
            }
            if !r.landmark_heights_sample.is_empty() {
                println!(
                    "Top 15 Extracted Landmarks (Overture/OSM H vs Measured Photo Roof/Eave):"
                );
                for s in &r.landmark_heights_sample {
                    let fmt_h = |o: Option<f64>| {
                        o.map(|v| format!("{v:5.1}m"))
                            .unwrap_or_else(|| "   n/a".to_owned())
                    };
                    let name_trunc: String = s.name.chars().take(32).collect();
                    println!(
                        "  {:<32} | {} | Ov={} Roof={} Eave={} | {} tris",
                        name_trunc,
                        &s.id_str[..8],
                        fmt_h(s.overture_height_m),
                        fmt_h(s.photo_roof_height_m),
                        fmt_h(s.photo_eave_height_m),
                        s.triangle_count
                    );
                }
            }
            Ok(())
        }
    }
}

fn parse_decompose_layers(spec: &str) -> Result<(bool, bool, bool, bool), String> {
    let trimmed = spec.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed == "all" {
        return Ok((true, true, true, true));
    }
    let mut vehicles = false;
    let mut trees = false;
    let mut infra = false;
    let mut cliffs = false;
    for part in trimmed.split(',') {
        match part.trim() {
            "vehicles" | "cars" => vehicles = true,
            "trees" | "vegetation" | "veg" => trees = true,
            "infra" | "walls" | "linear" => infra = true,
            "cliffs" | "rock" | "ground" => cliffs = true,
            other => {
                return Err(format!(
                    "unknown --layers item `{other}`; expected `all` or subset of `vehicles,trees,infra,cliffs`"
                ));
            }
        }
    }
    Ok((vehicles, trees, infra, cliffs))
}
