//! `gibraltar buildings` subcommands: clip, CGAL KSR reconstruct, Stage 3 facades, and inspect.

use clap::{Subcommand, ValueEnum};
use gibraltar_db::WorldRegistry;
use gibraltar_pipeline::{
    BENCHMARK_5_BUILDING_IDS, BuildingClipConfig, FacadeRunConfig, InteriorMode, KsrMode,
    ReconstructConfig, parse_cell_filter, run_phase3_building_facades, run_phase3_clip_buildings,
    run_phase3_reconstruct_buildings,
};

use crate::cli::{CliContext, ScopeArg};

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum KsrModeArg {
    Auto,
    Ground,
    Closed,
}

impl From<KsrModeArg> for KsrMode {
    fn from(v: KsrModeArg) -> Self {
        match v {
            KsrModeArg::Auto => Self::Auto,
            KsrModeArg::Ground => Self::Ground,
            KsrModeArg::Closed => Self::Closed,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum InteriorModeArg {
    Recessed,
    Shell,
}

impl From<InteriorModeArg> for InteriorMode {
    fn from(v: InteriorModeArg) -> Self {
        match v {
            InteriorModeArg::Recessed => Self::Recessed,
            InteriorModeArg::Shell => Self::Shell,
        }
    }
}

#[derive(Debug, Subcommand)]
pub(crate) enum BuildingsCommand {
    /// Clip aligned Google 3D Tiles against buffered footprints, rebase to OBB axes, measure heights.
    Clip {
        #[arg(long, value_enum, default_value_t = ScopeArg::Gibraltar)]
        scope: ScopeArg,
        #[arg(long, value_delimiter = ',')]
        ids: Vec<String>,
        #[arg(long)]
        cell: Option<String>,
        #[arg(long, default_value_t = 1.5)]
        buffer_m: f64,
        #[arg(long, default_value_t = 4096)]
        atlas_px: u32,
        #[arg(long)]
        max_buildings: Option<usize>,
        #[arg(long, default_value_t = false)]
        force: bool,
        #[arg(long, default_value_t = false)]
        no_parts_merge: bool,
    },

    /// Reconstruct watertight architectural meshes via CGAL 6.2 KSR + median color transfer.
    Reconstruct {
        #[arg(long, value_enum, default_value_t = ScopeArg::Gibraltar)]
        scope: ScopeArg,
        #[arg(long, default_value_t = false)]
        benchmark_5: bool,
        #[arg(long, value_delimiter = ',')]
        ids: Vec<String>,
        #[arg(long)]
        cell: Option<String>,
        #[arg(long)]
        max_buildings: Option<usize>,
        #[arg(long, default_value_t = 30.0)]
        sample_density: f64,
        #[arg(long, default_value_t = 0.40)]
        max_distance: f64,
        #[arg(long, default_value_t = 26.0)]
        max_angle: f64,
        #[arg(long, default_value_t = 90)]
        min_region_size: usize,
        #[arg(long, default_value_t = 8.0)]
        angle_tolerance: f64,
        #[arg(long, default_value_t = 0.20)]
        max_offset: f64,
        #[arg(long, default_value_t = 2)]
        k_intersections: usize,
        #[arg(long, default_value_t = 0.50)]
        lambda: f64,
        #[arg(long, value_enum, default_value_t = KsrModeArg::Auto)]
        mode: KsrModeArg,
        #[arg(long, default_value_t = false)]
        reorient_bbox: bool,
        #[arg(long, default_value_t = false)]
        keep_samples: bool,
        #[arg(long, default_value_t = false)]
        force: bool,
        #[arg(long, default_value_t = 60)]
        timeout_secs: u64,
    },

    /// Stage 3: Orthographic facade projection, opening detection, hole-punching, and stamping.
    Facades {
        #[arg(long, value_enum, default_value_t = ScopeArg::Gibraltar)]
        scope: ScopeArg,
        #[arg(long, default_value_t = false)]
        benchmark_5: bool,
        #[arg(long, value_delimiter = ',')]
        ids: Vec<String>,
        #[arg(long)]
        cell: Option<String>,
        #[arg(long)]
        max_buildings: Option<usize>,
        #[arg(long, default_value_t = 24.0)]
        px_per_m: f64,
        #[arg(long, value_enum, default_value_t = InteriorModeArg::Recessed)]
        interior_mode: InteriorModeArg,
        #[arg(long, default_value_t = 0.30)]
        wall_thickness: f64,
        #[arg(long, default_value_t = 0.20)]
        recess_depth: f64,
        #[arg(long, default_value_t = false)]
        procedural_fallback: bool,
        #[arg(long, default_value_t = false)]
        export_ortho: bool,
        #[arg(long, default_value_t = false)]
        force: bool,
    },

    /// Inspect a building by GERS UUID/prefix or landmark name.
    Inspect {
        query: String,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
}

pub(crate) fn handle(ctx: CliContext, action: BuildingsCommand) -> Result<(), String> {
    match action {
        BuildingsCommand::Clip {
            scope,
            ids,
            cell,
            buffer_m,
            atlas_px,
            max_buildings,
            force,
            no_parts_merge,
        } => {
            let cell_filter = parse_optional_cell(cell.as_deref())?;
            let config = BuildingClipConfig {
                scope: scope.into(),
                entity_ids: ids,
                cell_filter,
                buffer_m,
                atlas_max_px: atlas_px,
                max_buildings,
                merge_building_parts: !no_parts_merge,
                force,
            };
            let summary = run_phase3_clip_buildings(ctx.paths, ctx.frame, config)
                .map_err(|e| e.to_string())?;
            println!("=== Phase 3 Building 3D Clipping & Height Measurement Complete ===");
            println!("Cells processed        : {}", summary.cells_processed);
            println!("Buildings targeted     : {}", summary.buildings_targeted);
            println!("Buildings clipped      : {}", summary.buildings_clipped);
            println!(
                "Skipped (cached)       : {}",
                summary.buildings_skipped_cached
            );
            println!(
                "Empty tile overlap     : {}",
                summary.buildings_empty_overlap
            );
            println!("Total clipped tris     : {}", summary.total_triangles);
            println!(
                "Total GLB size         : {:.2} MB",
                summary.total_glb_bytes as f64 / (1024.0 * 1024.0)
            );
            println!("Output root            : {}", summary.output_root.display());
            Ok(())
        }
        BuildingsCommand::Reconstruct {
            scope,
            benchmark_5,
            mut ids,
            cell,
            max_buildings,
            sample_density,
            max_distance,
            max_angle,
            min_region_size,
            angle_tolerance,
            max_offset,
            k_intersections,
            lambda,
            mode,
            reorient_bbox,
            keep_samples,
            force,
            timeout_secs,
        } => {
            if benchmark_5 && ids.is_empty() {
                ids = BENCHMARK_5_BUILDING_IDS
                    .iter()
                    .map(|s| (*s).to_owned())
                    .collect();
            }
            let cell_filter = parse_optional_cell(cell.as_deref())?;
            let cgal_bin = ctx.env.cgal_ksr_cmd(&ctx.paths.cgal_ksr_bin);
            let config = ReconstructConfig {
                scope: scope.into(),
                entity_ids: ids,
                cell_filter,
                max_buildings,
                sample_density,
                max_distance,
                max_angle,
                min_region_size,
                angle_tolerance,
                max_offset,
                k_intersections,
                lambda,
                mode: mode.into(),
                reorient_bbox,
                keep_samples,
                force,
                timeout_secs,
                cgal_ksr_bin: Some(cgal_bin),
            };
            let summary = run_phase3_reconstruct_buildings(ctx.paths, ctx.frame, config)
                .map_err(|e| e.to_string())?;
            println!("=== CGAL 6.2 KSR Architectural Building Reconstruction Complete ===");
            println!("Buildings targeted     : {}", summary.buildings_targeted);
            println!(
                "Buildings reconstructed: {}",
                summary.buildings_reconstructed
            );
            println!(
                "Skipped (cached)       : {}",
                summary.buildings_skipped_cached
            );
            println!("Failed                 : {}", summary.buildings_failed);
            let pct = if summary.total_input_tris > 0 {
                100.0 * (1.0 - (summary.total_output_tris as f64 / summary.total_input_tris as f64))
            } else {
                0.0
            };
            println!(
                "Total triangles        : {} -> {} ({pct:.1}% reduction)",
                summary.total_input_tris, summary.total_output_tris
            );
            println!("Output root            : {}", summary.output_root.display());
            for m in &summary.metrics {
                let name_trunc: String = m.name.chars().take(28).collect();
                let red = if m.input_tris > 0 {
                    100.0 * (1.0 - (m.output_tris as f64 / m.input_tris as f64))
                } else {
                    0.0
                };
                println!(
                    "  {:<28} | {} | {:<6} | {:>5} -> {:>4} tris ({:>4.1}%) | {} polys | W={} R={} Ov={} St={} | closed={} | {} ms",
                    name_trunc,
                    &m.id_str[..8],
                    m.mode_used,
                    m.input_tris,
                    m.output_tris,
                    red,
                    m.output_polys,
                    m.walls,
                    m.roofs,
                    m.overhangs,
                    m.stair_ramps,
                    m.is_closed,
                    m.elapsed_ms,
                );
            }
            Ok(())
        }
        BuildingsCommand::Facades {
            scope,
            benchmark_5,
            mut ids,
            cell,
            max_buildings,
            px_per_m,
            interior_mode,
            wall_thickness,
            recess_depth,
            procedural_fallback,
            export_ortho,
            force,
        } => {
            if benchmark_5 && ids.is_empty() {
                ids = BENCHMARK_5_BUILDING_IDS
                    .iter()
                    .map(|s| (*s).to_owned())
                    .collect();
            }
            let cell_filter = parse_optional_cell(cell.as_deref())?;
            let config = FacadeRunConfig {
                scope: scope.into(),
                entity_ids: ids,
                cell_filter,
                max_buildings,
                px_per_m,
                interior_mode: interior_mode.into(),
                wall_thickness_m: wall_thickness,
                recess_depth_m: recess_depth,
                procedural_fallback,
                export_ortho,
                force,
            };
            let summary = run_phase3_building_facades(ctx.paths, ctx.frame, config)
                .map_err(|e| e.to_string())?;
            println!("=== Stage 3 Orthographic Facade Stamping Complete ===");
            println!("Buildings targeted     : {}", summary.buildings_targeted);
            println!("Buildings processed    : {}", summary.buildings_processed);
            println!(
                "Skipped (cached)       : {}",
                summary.buildings_skipped_cached
            );
            println!("Failed                 : {}", summary.buildings_failed);
            println!(
                "Openings stamped       : {} windows | {} arches | {} doors | {} shuttered",
                summary.total_windows_stamped,
                summary.total_arches_stamped,
                summary.total_doors_stamped,
                summary.total_shutters_stamped
            );
            println!("Exterior stairs stepped: {}", summary.total_stairs_stepped);
            println!("Total output triangles : {}", summary.total_output_tris);
            println!("Output root            : {}", summary.output_root.display());
            for m in &summary.metrics {
                let name_trunc: String = m.name.chars().take(28).collect();
                println!(
                    "  {:<28} | {} | {:<8} | walls={:>2} | Win={:>2} Arch={:>2} Door={:>2} Sh={:>2} St={:>1} Fl={:>1} | {:>4} -> {:>5} tris | {} ms",
                    name_trunc,
                    &m.id_str[..8],
                    m.interior_mode,
                    m.facades_analyzed,
                    m.windows_stamped,
                    m.arches_stamped,
                    m.doors_stamped,
                    m.shutters_stamped,
                    m.stairs_stepped,
                    m.floor_slabs_built,
                    m.ksr_tris,
                    m.output_tris,
                    m.elapsed_ms,
                );
            }
            Ok(())
        }
        BuildingsCommand::Inspect { query, limit } => inspect_buildings(&ctx, &query, limit),
    }
}

fn parse_optional_cell(spec: Option<&str>) -> Result<Option<gibraltar_core::ecs::CellKey>, String> {
    match spec {
        Some(raw) => Ok(Some(parse_cell_filter(raw).ok_or_else(|| {
            format!("invalid --cell `{raw}`; expected `cx,cy` (e.g. `36,17`)")
        })?)),
        None => Ok(None),
    }
}

fn inspect_buildings(ctx: &CliContext, query: &str, limit: usize) -> Result<(), String> {
    let reg = WorldRegistry::open(&ctx.paths.world_db_path).map_err(|e| e.to_string())?;
    let matches = reg
        .find_entities_by_id_or_name(query, limit)
        .map_err(|e| e.to_string())?;
    if matches.is_empty() {
        println!("No entities matching `{query}`.");
        return Ok(());
    }
    for m in matches {
        let e = &m.entity;
        let id_str = e.entity_id.0.to_string();
        println!(
            "=== {} ({}) ===",
            e.name.as_deref().unwrap_or("<unnamed>"),
            id_str
        );
        println!(
            "  Kind / Authority     : {} / {} (cell {})",
            e.kind.label(),
            e.authority.label(),
            e.cell_id.folder_name()
        );
        println!(
            "  Class / Area         : {:?} / {:?} | {:.1} m^2",
            e.class, e.subtype, e.area_m2
        );
        println!(
            "  OBB / Centroid       : ({:.2}, {:.2}) yaw={:.2} deg W={:.1} m L={:.1} m",
            e.centroid_x,
            e.centroid_y,
            e.obb_yaw_deg.unwrap_or(0.0),
            e.obb_width_m.unwrap_or(0.0),
            e.obb_length_m.unwrap_or(0.0)
        );
        println!(
            "  Heights (m)          : Overture/OSM={:?} | PhotoRoof={:?} | PhotoEave={:?} | GroundZ={:?}",
            e.height_m.map(|v| (v * 10.0).round() / 10.0),
            m.photo_roof_height_m.map(|v| (v * 10.0).round() / 10.0),
            m.photo_eave_height_m.map(|v| (v * 10.0).round() / 10.0),
            m.ground_z_m.map(|v| (v * 100.0).round() / 100.0),
        );
        if let Some(ext) = &m.extraction {
            println!(
                "  Extracted GLB        : {} ({} tris, {} tiles, {}x{} atlas, {:.1} KB)",
                ext.glb_path,
                ext.triangle_count,
                ext.source_tile_count,
                ext.atlas_width,
                ext.atlas_height,
                ext.glb_bytes as f64 / 1024.0
            );
        }
        if let Some(recon) = &m.reconstruction {
            println!(
                "  CGAL KSR Mesh        : {} ({} -> {} tris, {} polys, closed={})",
                recon.ksr_glb_path,
                recon.input_tris,
                recon.output_tris,
                recon.output_polys,
                recon.is_watertight
            );
        }
        if let Some(fac) = &m.facade {
            println!(
                "  Stage 3 Facade Mesh  : {} (mode={}, Win={} Arch={} Door={}, {} tris)",
                fac.facade_glb_path,
                fac.interior_mode,
                fac.windows_stamped,
                fac.arches_stamped,
                fac.doors_stamped,
                fac.output_tris
            );
        }
        if let Some(asset) = &m.asset {
            println!(
                "  Authoring Asset      : status={} archetype={:?} p3d={:?} blend={:?}",
                asset.status.as_str(),
                asset.archetype_id,
                asset.p3d_path,
                asset.blend_path
            );
        }
    }
    Ok(())
}
