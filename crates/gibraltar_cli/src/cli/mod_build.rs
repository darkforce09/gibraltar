//! `gibraltar mod` subcommands for building the 49.15 km Strait of Gibraltar Arma 3 mod and
//! running synthetic WRP binarization benchmarks.

use clap::Subcommand;
use gibraltar_arma::configs::CustomPlacementsManifest;
use gibraltar_pipeline::{
    BenchWrpConfig, binarize_and_pack_stage, build_configs_stage, build_dem_49km_stage,
    build_full_mod, build_layers_stage, build_outer_buildings_stage, build_roads_stage,
    build_wrp_stage, run_bench_wrp, run_hemtt_publish,
};

use crate::cli::CliContext;

#[derive(Debug, Subcommand)]
pub(crate) enum ModCommand {
    /// Run the full 49.15 km Strait of Gibraltar mod build (DEM -> layers -> roads -> configs -> WRP -> PBOs).
    Build {
        #[arg(long, default_value_t = false)]
        force: bool,

        /// Symlink the built `@gibraltar` mod into `GIBRALTAR_ARMA3_DIR` from `.env`.
        #[arg(long, default_value_t = false)]
        link_arma3: bool,
    },

    /// Stage 1: Build/cache the 16384x16384 @ 3.0 m Copernicus + HD core DEM & bathymetry.
    #[command(name = "dem-49km")]
    Dem49km {
        #[arg(long, default_value_t = false)]
        force: bool,
    },

    /// Stage 2: Build 13x13 satellite/mask PNGs, `.rvmat`s, overview maps, and convert to `.paa`.
    Layers {
        #[arg(long, default_value_t = false)]
        force: bool,
    },

    /// Stage 3: Compile core + Overpass outer-Strait roads shapefile & `roadslib.cfg`.
    Roads {
        #[arg(long, default_value_t = false)]
        force: bool,
    },

    /// Stage 4: Render `gibraltar_assets/config.cpp`, `gibraltar/config.cpp`, `names.hpp`, and `mod.cpp`.
    Configs,

    /// Stage 5: Stream-write `gibraltar.wrp` (`8WVR`) with custom P3Ds + core & outer trees.
    Wrp,

    /// Stage 6: Binarize P3Ds & WRP with `rubin`, cap OPRW peaks, rapify, and pack PBOs via `armake2`.
    Pack {
        #[arg(long, default_value_t = false)]
        force: bool,

        /// Symlink the built `@gibraltar` mod into `GIBRALTAR_ARMA3_DIR` from `.env`.
        #[arg(long, default_value_t = false)]
        link_arma3: bool,
    },

    /// Fetch and cache outer 49.15 km Strait buildings (Ceuta, Tarifa, Morocco) from Overture Maps.
    #[command(name = "outer-buildings")]
    OuterBuildings {
        #[arg(long, default_value_t = false)]
        force: bool,
    },

    /// Stage `build/hemtt_workshop/` from binarized addons and validate via `hemtt publish --dry-run`.
    #[command(name = "publish-prep")]
    PublishPrep,

    /// Stage `build/hemtt_workshop/` and publish the mod to Steam Workshop via `hemtt publish`.
    Publish {
        /// Preview the Workshop payload and sign PBOs without connecting to Steam or uploading.
        #[arg(long, default_value_t = false)]
        dry_run: bool,

        /// Skip interactive confirmation prompt in `hemtt publish`.
        #[arg(short = 'y', long, default_value_t = false)]
        yes: bool,
    },

    /// Run synthetic 8192x8192 WRP binarization benchmarks (`rubin` vs optional Wine `binarize_x64.exe`).
    BenchWrp {
        /// Also benchmark Wine `binarize_x64.exe` when configured in `.env`.
        #[arg(long, default_value_t = false)]
        compare_binarize: bool,

        /// Limit the number of configured benchmark tiers executed.
        #[arg(long)]
        max_tiers: Option<usize>,
    },
}

pub(crate) fn handle(ctx: CliContext, action: ModCommand) -> Result<(), String> {
    match action {
        ModCommand::Build { force, link_arma3 } => {
            let summary = build_full_mod(&ctx.paths, &ctx.project_cfg, &ctx.env, force, link_arma3)
                .map_err(|e| e.to_string())?;
            println!("=== Strait of Gibraltar 49.15 km Mod Build Complete ===");
            println!("Mod directory   : {}", summary.mod_dir.display());
            println!("Assets PBO      : {}", summary.assets_pbo.display());
            println!("World PBO       : {}", summary.world_pbo.display());
            println!("World WRP       : {}", summary.world_wrp.display());
            println!(
                "Roads / Verts   : {} / {}",
                summary.road_count, summary.road_vertices
            );
            println!(
                "Configs         : {} Land_* classes | {} keyplaces",
                summary.asset_classes, summary.keyplaces
            );
            println!("WRP objects     : {}", summary.wrp_objects);
            Ok(())
        }
        ModCommand::Dem49km { force } => {
            let dem = build_dem_49km_stage(&ctx.paths, &ctx.project_cfg, force)
                .map_err(|e| e.to_string())?;
            println!("49.15 km DEM ready: {}", dem.raw_su_path.display());
            Ok(())
        }
        ModCommand::Layers { force } => {
            let dem = build_dem_49km_stage(&ctx.paths, &ctx.project_cfg, false)
                .map_err(|e| e.to_string())?;
            build_layers_stage(&ctx.paths, &ctx.project_cfg, &ctx.env, &dem, force)
                .map_err(|e| e.to_string())?;
            println!("49.15 km satellite layers & PAAs ready.");
            Ok(())
        }
        ModCommand::Roads { force } => {
            let (roads, verts) = build_roads_stage(&ctx.paths, &ctx.project_cfg, force)
                .map_err(|e| e.to_string())?;
            println!("Compiled {roads} Strait roads ({verts} vertices).");
            Ok(())
        }
        ModCommand::Configs => {
            let manifest =
                CustomPlacementsManifest::load_from_path(&ctx.paths.placements_custom_json)
                    .map_err(|e| e.to_string())?;
            let (assets, keyplaces) = build_configs_stage(&ctx.paths, &ctx.project_cfg, &manifest)
                .map_err(|e| e.to_string())?;
            println!("Wrote Arma 3 configs ({assets} Land_* classes, {keyplaces} keyplaces).");
            Ok(())
        }
        ModCommand::Wrp => {
            let manifest =
                CustomPlacementsManifest::load_from_path(&ctx.paths.placements_custom_json)
                    .map_err(|e| e.to_string())?;
            let dem = build_dem_49km_stage(&ctx.paths, &ctx.project_cfg, false)
                .map_err(|e| e.to_string())?;
            let total = build_wrp_stage(&ctx.paths, &ctx.project_cfg, &dem, &manifest)
                .map_err(|e| e.to_string())?;
            println!("Wrote 8WVR world file ({total} placed objects).");
            Ok(())
        }
        ModCommand::Pack { force, link_arma3 } => {
            let (assets_pbo, world_pbo, world_wrp, mod_dir) =
                binarize_and_pack_stage(&ctx.paths, &ctx.project_cfg, &ctx.env, force, link_arma3)
                    .map_err(|e| e.to_string())?;
            println!("Packed Arma 3 mod at {}", mod_dir.display());
            println!("  assets : {}", assets_pbo.display());
            println!("  world  : {}", world_pbo.display());
            println!("  wrp    : {}", world_wrp.display());
            Ok(())
        }
        ModCommand::OuterBuildings { force } => {
            let count = build_outer_buildings_stage(&ctx.paths, &ctx.project_cfg, force)
                .map_err(|e| e.to_string())?;
            println!(
                "Cached {count} outer 49.15 km Strait buildings at {}",
                ctx.paths.outer_buildings_cache_json.display()
            );
            Ok(())
        }
        ModCommand::PublishPrep => {
            let summary = run_hemtt_publish(&ctx.paths, &ctx.project_cfg, &ctx.env, true, false)
                .map_err(|e| e.to_string())?;
            println!("=== HEMTT Steam Workshop Dry-Run Complete ===");
            println!("Staging dir : {}", summary.staging_dir.display());
            println!("Preview     : {}", summary.preview_path.display());
            println!("Visibility  : {}", summary.visibility);
            println!("Version     : {}", summary.version);
            Ok(())
        }
        ModCommand::Publish { dry_run, yes } => {
            let summary = run_hemtt_publish(&ctx.paths, &ctx.project_cfg, &ctx.env, dry_run, yes)
                .map_err(|e| e.to_string())?;
            println!(
                "=== HEMTT Steam Workshop {} Complete ===",
                if dry_run { "Dry-Run" } else { "Publish" }
            );
            println!("Staging dir : {}", summary.staging_dir.display());
            println!("Visibility  : {}", summary.visibility);
            println!("Version     : {}", summary.version);
            if summary.meta_synced {
                println!(
                    "Meta synced : {}",
                    ctx.paths.workshop_dir.join("meta.cpp").display()
                );
            }
            Ok(())
        }
        ModCommand::BenchWrp {
            compare_binarize,
            max_tiers,
        } => {
            let cfg = BenchWrpConfig {
                compare_binarize,
                max_tiers,
            };
            let report = run_bench_wrp(&ctx.paths, &ctx.project_cfg, &ctx.env, &cfg)
                .map_err(|e| e.to_string())?;
            println!("=== WRP Binarization Benchmark Complete ===");
            println!("JSON report : {}", report.report_json_path.display());
            println!("MD report   : {}", report.report_md_path.display());
            for r in &report.results {
                println!(
                    "  {:<18} | {:>10} objs | rubin={:.2}s ({} obj/s) | parity={}",
                    r.tier, r.objects, r.rubin_wall_s, r.rubin_objs_per_sec, r.parity
                );
            }
            Ok(())
        }
    }
}
