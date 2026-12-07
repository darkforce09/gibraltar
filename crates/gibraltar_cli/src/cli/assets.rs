//! `gibraltar assets` subcommands for registering authored P3Ds and reusable archetypes.

use clap::Subcommand;
use gibraltar_core::ecs::AuthoringStatus;
use gibraltar_db::{AssetArchetypeRow, EntityAssetRow, WorldRegistry};

use crate::cli::CliContext;

#[derive(Debug, Subcommand)]
pub(crate) enum AssetsCommand {
    /// Register an authored Arma 3 `.p3d` and/or `.blend` asset for a canonical entity.
    Register {
        #[arg(long)]
        entity: String,
        #[arg(long)]
        p3d: Option<String>,
        #[arg(long)]
        blend: Option<String>,
        #[arg(long)]
        archetype: Option<String>,
        #[arg(long, default_value = "authored_p3d")]
        status: String,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        dx: f64,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        dy: f64,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        dz: f64,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        dyaw: f64,
        #[arg(long, default_value_t = 1.0)]
        scale: f64,
        #[arg(long)]
        notes: Option<String>,
    },

    /// Create or update a reusable Arma 3 archetype P3D entry in `asset_archetypes`.
    ArchetypeAdd {
        #[arg(long)]
        id: String,
        #[arg(long)]
        name: String,
        #[arg(long, default_value = "building")]
        category: String,
        #[arg(long)]
        p3d: String,
        #[arg(long)]
        blend: Option<String>,
        #[arg(long)]
        width_m: Option<f64>,
        #[arg(long)]
        length_m: Option<f64>,
        #[arg(long)]
        height_m: Option<f64>,
        #[arg(long, default_value = "{}")]
        lod_json: String,
    },

    /// Assign a reusable archetype to one or more canonical entities.
    AssignArchetype {
        #[arg(long)]
        archetype: String,
        #[arg(long, value_delimiter = ',')]
        entities: Vec<String>,
    },

    /// List registered archetypes and entity asset assignments.
    List {
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        archetype: Option<String>,
        #[arg(long, default_value_t = 40)]
        limit: usize,
    },
}

pub(crate) fn handle(ctx: CliContext, action: AssetsCommand) -> Result<(), String> {
    match action {
        AssetsCommand::Register {
            entity,
            p3d,
            blend,
            archetype,
            status,
            dx,
            dy,
            dz,
            dyaw,
            scale,
            notes,
        } => {
            let parsed_status = AuthoringStatus::parse(&status).ok_or_else(|| {
                format!(
                    "invalid --status `{status}`; expected extracted|in_progress|authored_p3d|archetype_assigned|verified"
                )
            })?;
            let mut reg =
                WorldRegistry::open(&ctx.paths.world_db_path).map_err(|e| e.to_string())?;
            let found = reg
                .find_entities_by_id_or_name(&entity, 5)
                .map_err(|e| e.to_string())?;
            if found.is_empty() {
                return Err(format!("no canonical entity matching `{entity}`"));
            }
            if found.len() > 1 && found[0].entity.entity_id.0.to_string() != entity.trim() {
                return Err(format!(
                    "ambiguous entity `{entity}` ({} matches); provide exact GERS UUID",
                    found.len()
                ));
            }
            let target = &found[0].entity;
            let row = EntityAssetRow {
                entity_id: target.entity_id,
                status: parsed_status,
                archetype_id: archetype,
                p3d_path: p3d,
                blend_path: blend,
                offset_x: dx,
                offset_y: dy,
                offset_z: dz,
                yaw_offset_deg: dyaw,
                scale,
                notes,
            };
            reg.register_entity_asset(&row).map_err(|e| e.to_string())?;
            println!(
                "Registered asset for {} ({}) -> status={}, p3d={:?}, archetype={:?}",
                target.entity_id.0,
                target.name.as_deref().unwrap_or("<unnamed>"),
                row.status.as_str(),
                row.p3d_path,
                row.archetype_id
            );
            Ok(())
        }
        AssetsCommand::ArchetypeAdd {
            id,
            name,
            category,
            p3d,
            blend,
            width_m,
            length_m,
            height_m,
            lod_json,
        } => {
            let mut reg =
                WorldRegistry::open(&ctx.paths.world_db_path).map_err(|e| e.to_string())?;
            reg.upsert_archetype(&AssetArchetypeRow {
                archetype_id: id.clone(),
                display_name: name.clone(),
                category: category.clone(),
                p3d_path: p3d.clone(),
                blend_path: blend,
                nominal_width_m: width_m,
                nominal_length_m: length_m,
                nominal_height_m: height_m,
                lod_summary_json: lod_json,
                tags_json: "{}".to_owned(),
            })
            .map_err(|e| e.to_string())?;
            println!("Upserted archetype `{id}` ({name}, {category}) -> {p3d}");
            Ok(())
        }
        AssetsCommand::AssignArchetype {
            archetype,
            entities,
        } => {
            let mut reg =
                WorldRegistry::open(&ctx.paths.world_db_path).map_err(|e| e.to_string())?;
            let matched = reg
                .load_entities_by_id_strs(&entities)
                .map_err(|e| e.to_string())?;
            if matched.is_empty() {
                return Err("no entities matched the supplied --entities IDs".to_owned());
            }
            let ids: Vec<_> = matched.iter().map(|e| e.entity_id).collect();
            let count = reg
                .assign_archetype_to_entities(&archetype, &ids)
                .map_err(|e| e.to_string())?;
            println!("Assigned archetype `{archetype}` to {count} canonical entities.");
            Ok(())
        }
        AssetsCommand::List {
            status,
            archetype,
            limit,
        } => {
            let reg = WorldRegistry::open(&ctx.paths.world_db_path).map_err(|e| e.to_string())?;
            let archetypes = reg.list_archetypes().map_err(|e| e.to_string())?;
            println!("=== Registered Archetypes ({}) ===", archetypes.len());
            for a in &archetypes {
                println!(
                    "  {:<28} | {:<10} | {} | {}",
                    a.archetype_id, a.category, a.display_name, a.p3d_path
                );
            }
            let assets = reg
                .list_entity_assets(status.as_deref(), archetype.as_deref(), limit)
                .map_err(|e| e.to_string())?;
            println!(
                "=== Entity Assets (showing {} / limit {limit}) ===",
                assets.len()
            );
            for (id_str, name, a) in assets {
                println!(
                    "  {} | {:<28} | {:<18} | arch={:<20} | p3d={}",
                    id_str,
                    name.as_deref().unwrap_or("<unnamed>"),
                    a.status.as_str(),
                    a.archetype_id.as_deref().unwrap_or("-"),
                    a.p3d_path.as_deref().unwrap_or("-"),
                );
            }
            Ok(())
        }
    }
}
