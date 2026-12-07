//! `gibraltar entities` subcommands for Phase 2 multi-source ingestion and GERS conflation.

use clap::Subcommand;
use gibraltar_db::WorldRegistry;
use gibraltar_pipeline::{EntityPipelineConfig, run_phase2_conflate, run_phase2_ingest};

use crate::cli::{CliContext, ScopeArg};

#[derive(Debug, Subcommand)]
pub(crate) enum EntitiesCommand {
    /// Download and cache Overture Maps GeoParquet, Microsoft ML Buildings, and local OSM.
    Ingest {
        #[arg(long)]
        overture_release: Option<String>,

        #[arg(long, value_enum, default_value_t = ScopeArg::Gibraltar)]
        scope: ScopeArg,

        #[arg(long, default_value_t = false)]
        force_refresh: bool,
    },

    /// Run 3-tier GERS conflation ECS schedule and write `data/gibraltar_world.db`.
    Conflate {
        #[arg(long)]
        overture_release: Option<String>,

        #[arg(long, value_enum, default_value_t = ScopeArg::Gibraltar)]
        scope: ScopeArg,

        #[arg(long, default_value_t = false)]
        force_refresh: bool,
    },

    /// Print canonical entity counts, GERS provenance tiers, conflicts, and landmark spot checks.
    Report,
}

pub(crate) fn handle(ctx: CliContext, action: EntitiesCommand) -> Result<(), String> {
    let default_release = ctx.project_cfg.sources.overture_release.clone();
    match action {
        EntitiesCommand::Ingest {
            overture_release,
            scope,
            force_refresh,
        } => {
            let config = EntityPipelineConfig {
                overture_release: overture_release.unwrap_or(default_release),
                scope: scope.into(),
                force_refresh,
            };
            let summary =
                run_phase2_ingest(&ctx.paths, &ctx.frame, &config).map_err(|e| e.to_string())?;
            println!("=== Phase 2 Multi-Source Ingestion Complete ===");
            println!("Overture release       : {}", summary.overture_release);
            println!("Geographic scope       : {}", summary.scope.label());
            println!("Overture buildings     : {}", summary.overture_buildings);
            println!(
                "Overture building_part : {}",
                summary.overture_building_parts
            );
            println!("Overture roads/segs    : {}", summary.overture_roads);
            println!("Overture land_cover    : {}", summary.overture_land_cover);
            println!("Overture land_use      : {}", summary.overture_land_use);
            println!(
                "Overture infrastructure: {}",
                summary.overture_infrastructure
            );
            println!("Local 2026 OSM bldgs   : {}", summary.osm_buildings);
            println!("Local 2026 OSM parts   : {}", summary.osm_building_parts);
            println!("Local 2026 OSM tunnels : {}", summary.osm_tunnels);
            println!("Microsoft ML buildings : {}", summary.ms_buildings);
            Ok(())
        }
        EntitiesCommand::Conflate {
            overture_release,
            scope,
            force_refresh,
        } => {
            let config = EntityPipelineConfig {
                overture_release: overture_release.unwrap_or(default_release),
                scope: scope.into(),
                force_refresh,
            };
            let summary =
                run_phase2_conflate(ctx.paths, ctx.frame, config).map_err(|e| e.to_string())?;
            println!("=== Phase 2 3-Tier GERS Conflation Complete ===");
            println!(
                "World SQLite DB           : {}",
                summary.world_db_path.display()
            );
            println!("Total canonical rows      : {}", summary.total_entities);
            println!(
                "Buildings (Overture GERS) : {}",
                summary.buildings_overture_gers
            );
            println!(
                "Buildings (OSM Fallback)  : {}",
                summary.buildings_osm_fallback
            );
            println!(
                "Buildings (MS Fallback)   : {}",
                summary.buildings_ms_fallback
            );
            println!(
                "OSM Tier-1 exact ID join  : {}",
                summary.osm_matched_exact_id
            );
            println!(
                "OSM Tier-2 spatial match  : {}",
                summary.osm_matched_spatial
            );
            println!(
                "MS matched existing bldg  : {}",
                summary.ms_matched_existing
            );
            println!(
                "Building parts linked     : {} / {}",
                summary.building_parts_linked, summary.building_parts_total
            );
            println!("Auditable conflicts       : {}", summary.conflicts_logged);
            Ok(())
        }
        EntitiesCommand::Report => {
            let reg = WorldRegistry::open(&ctx.paths.world_db_path).map_err(|e| e.to_string())?;
            let report = reg.generate_report().map_err(|e| e.to_string())?;
            println!("=== Gibraltar Canonical World Registry Report ===");
            println!(
                "Database               : {}",
                ctx.paths.world_db_path.display()
            );
            for (k, v) in &report.meta {
                println!("  meta.{k:<18}: {v}");
            }
            println!("Total entities         : {}", report.total_entities);
            println!("Occupied 512m cells    : {}", report.distinct_cells);
            println!("Entities by Kind:");
            for (k, v) in &report.by_kind {
                println!("  {k:<22}: {v}");
            }
            println!("Buildings by ID Authority:");
            for (k, v) in &report.buildings_by_authority {
                println!("  {k:<22}: {v}");
            }
            println!(
                "BuildingParts w/ parent: {}",
                report.building_parts_linked_to_parent
            );
            println!("Provenance Links by Dataset & Tier:");
            for (k, v) in &report.provenance_by_dataset_and_tier {
                println!("  {k:<42}: {v}");
            }
            println!("Conflation Conflicts:");
            if report.conflict_counts_by_kind.is_empty() {
                println!("  (none)");
            } else {
                for (k, v) in &report.conflict_counts_by_kind {
                    println!("  {k:<28}: {v}");
                }
            }
            println!("Top 20 Named Landmarks (Exact GERS IDs):");
            for (name, id_str, auth, h) in &report.named_landmarks_sample {
                let hs = h
                    .map(|v| format!("{v:.1}m"))
                    .unwrap_or_else(|| "n/a".to_owned());
                println!("  {name:<36} | {id_str} | {auth:<13} | H={hs}");
            }
            Ok(())
        }
    }
}
