//! Phase 2 `bevy_ecs` 3-tier GERS conflation schedule: Overture Maps GeoParquet, Microsoft
//! Global ML Building Footprints, and local 2026 OSM fusion into `gibraltar_world.db`.

mod conflate_ms;
mod conflate_osm;
pub mod geom;
mod overture_load;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use bevy_ecs::prelude::*;
use geo::Polygon;
use gibraltar_core::config::WorkspacePaths;
use gibraltar_core::coords::CoordinateFrame;
use gibraltar_core::ecs::{CanonicalEntityId, EntityKind, EntityScope, IdAuthority};
use gibraltar_db::{ConflictRow, EntityRow, ProvenanceRow, WorldRegistry};
use gibraltar_ingest::{
    DEFAULT_OVERTURE_RELEASE, MsBuildingRecord, OsmDataset, OvertureBundle, ingest_ms_buildings,
    ingest_overture_release, load_local_osm,
};
use rstar::{AABB, RTree, RTreeObject};
use tokio::runtime::Runtime;
use tracing::info;

use crate::entities::conflate_ms::{
    conflate_microsoft_buildings_system, resolve_building_part_parents_system,
};
use crate::entities::conflate_osm::conflate_local_osm_system;
use crate::entities::overture_load::load_overture_gers_system;
use crate::error::{PipelineError, PipelineResult};

#[derive(Debug, Clone)]
pub struct EntityPipelineConfig {
    pub overture_release: String,
    pub scope: EntityScope,
    pub force_refresh: bool,
}

impl Default for EntityPipelineConfig {
    fn default() -> Self {
        Self {
            overture_release: DEFAULT_OVERTURE_RELEASE.to_owned(),
            scope: EntityScope::Gibraltar,
            force_refresh: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct IngestSummary {
    pub overture_release: String,
    pub scope: EntityScope,
    pub overture_buildings: usize,
    pub overture_building_parts: usize,
    pub overture_roads: usize,
    pub overture_land_cover: usize,
    pub overture_land_use: usize,
    pub overture_infrastructure: usize,
    pub osm_buildings: usize,
    pub osm_building_parts: usize,
    pub osm_tunnels: usize,
    pub ms_buildings: usize,
}

#[derive(Debug, Clone)]
pub struct ConflationSummary {
    pub world_db_path: PathBuf,
    pub total_entities: usize,
    pub buildings_overture_gers: usize,
    pub buildings_osm_fallback: usize,
    pub buildings_ms_fallback: usize,
    pub osm_matched_exact_id: usize,
    pub osm_matched_spatial: usize,
    pub ms_matched_existing: usize,
    pub building_parts_total: usize,
    pub building_parts_linked: usize,
    pub conflicts_logged: usize,
}

/// Runs Phase 2 source ingestion (`Overture` GeoParquet + `Microsoft Global ML` + local `OSM`)
/// and caches everything locally for offline ECS conflation.
pub fn run_phase2_ingest(
    paths: &WorkspacePaths,
    frame: &CoordinateFrame,
    config: &EntityPipelineConfig,
) -> PipelineResult<IngestSummary> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|source| PipelineError::RuntimeBuild { source })?;

    let target_bounds = config.scope.local_bounds(frame);
    let overture = rt.block_on(ingest_overture_release(
        &paths.overture_cache_dir,
        &config.overture_release,
        config.scope,
        frame,
        target_bounds,
        config.force_refresh,
    ))?;

    let ms_buildings = rt.block_on(ingest_ms_buildings(
        &paths.ms_buildings_cache_dir,
        frame,
        target_bounds,
    ))?;

    let osm = load_local_osm(&paths.osm_24km_json, config.scope, target_bounds)?;

    Ok(IngestSummary {
        overture_release: config.overture_release.clone(),
        scope: config.scope,
        overture_buildings: overture.buildings.len(),
        overture_building_parts: overture.building_parts.len(),
        overture_roads: overture.transportation_segments.len(),
        overture_land_cover: overture.land_cover.len(),
        overture_land_use: overture.land_use.len(),
        overture_infrastructure: overture.infrastructure.len(),
        osm_buildings: osm.buildings.len(),
        osm_building_parts: osm.building_parts.len(),
        osm_tunnels: osm.tunnels.len(),
        ms_buildings: ms_buildings.len(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, SystemSet)]
pub enum Phase2Set {
    LoadOvertureGers,
    ConflateLocalOsm,
    ConflateMicrosoftBuildings,
    ResolveBuildingPartParents,
    PersistWorldDb,
}

#[derive(Debug, Clone, Component)]
pub(super) struct CanonicalEntityComponent {
    pub row: EntityRow,
    pub geo_polygon: Option<Polygon<f64>>,
    pub provenance: Vec<ProvenanceRow>,
}

#[derive(Debug, Clone)]
pub(super) struct IndexedBuilding {
    pub ecs_entity: Entity,
    pub canonical_id: CanonicalEntityId,
    pub envelope: AABB<[f64; 2]>,
}

impl RTreeObject for IndexedBuilding {
    type Envelope = AABB<[f64; 2]>;

    fn envelope(&self) -> Self::Envelope {
        self.envelope
    }
}

#[derive(Resource)]
pub(super) struct ConflationInputs {
    pub paths: WorkspacePaths,
    pub config: EntityPipelineConfig,
    pub overture: OvertureBundle,
    pub osm: OsmDataset,
    pub ms_buildings: Vec<MsBuildingRecord>,
}

#[derive(Default, Resource)]
pub(super) struct ConflationIndices {
    pub osm_id_to_entity: HashMap<i64, Entity>,
    pub gers_to_entity: HashMap<CanonicalEntityId, Entity>,
    pub building_rtree: RTree<IndexedBuilding>,
}

#[derive(Default, Resource)]
pub(super) struct ConflationState {
    pub conflicts: Vec<ConflictRow>,
    pub osm_matched_exact_id: usize,
    pub osm_matched_spatial: usize,
    pub ms_matched_existing: usize,
    pub summary: Option<ConflationSummary>,
    pub fatal_error: Option<PipelineError>,
}

/// Runs the complete Phase 2 `bevy_ecs` 3-tier GERS conflation schedule and writes
/// `data/gibraltar_world.db`.
pub fn run_phase2_conflate(
    paths: WorkspacePaths,
    frame: CoordinateFrame,
    config: EntityPipelineConfig,
) -> PipelineResult<ConflationSummary> {
    let rt = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|source| PipelineError::RuntimeBuild { source })?,
    );

    let target_bounds = config.scope.local_bounds(&frame);
    let overture = load_overture_for_conflate(&rt, &paths, &frame, &config, target_bounds)?;
    let ms_buildings = rt.block_on(ingest_ms_buildings(
        &paths.ms_buildings_cache_dir,
        &frame,
        target_bounds,
    ))?;
    let osm = load_local_osm(&paths.osm_24km_json, config.scope, target_bounds)?;

    let mut world = World::new();
    world.insert_resource(frame);
    world.insert_resource(ConflationInputs {
        paths,
        config,
        overture,
        osm,
        ms_buildings,
    });
    world.insert_resource(ConflationIndices::default());
    world.insert_resource(ConflationState::default());

    let mut schedule = Schedule::default();
    schedule.configure_sets(
        (
            Phase2Set::LoadOvertureGers,
            Phase2Set::ConflateLocalOsm,
            Phase2Set::ConflateMicrosoftBuildings,
            Phase2Set::ResolveBuildingPartParents,
            Phase2Set::PersistWorldDb,
        )
            .chain(),
    );
    schedule.add_systems((
        load_overture_gers_system.in_set(Phase2Set::LoadOvertureGers),
        conflate_local_osm_system.in_set(Phase2Set::ConflateLocalOsm),
        conflate_microsoft_buildings_system.in_set(Phase2Set::ConflateMicrosoftBuildings),
        resolve_building_part_parents_system.in_set(Phase2Set::ResolveBuildingPartParents),
        persist_world_db_system.in_set(Phase2Set::PersistWorldDb),
    ));

    schedule.run(&mut world);

    let mut state = world
        .remove_resource::<ConflationState>()
        .unwrap_or_default();
    if let Some(err) = state.fatal_error.take() {
        return Err(err);
    }

    Ok(state.summary.unwrap_or(ConflationSummary {
        world_db_path: PathBuf::new(),
        total_entities: 0,
        buildings_overture_gers: 0,
        buildings_osm_fallback: 0,
        buildings_ms_fallback: 0,
        osm_matched_exact_id: 0,
        osm_matched_spatial: 0,
        ms_matched_existing: 0,
        building_parts_total: 0,
        building_parts_linked: 0,
        conflicts_logged: 0,
    }))
}

fn load_overture_for_conflate(
    rt: &Runtime,
    paths: &WorkspacePaths,
    frame: &CoordinateFrame,
    config: &EntityPipelineConfig,
    target_bounds: gibraltar_core::LocalBounds,
) -> PipelineResult<OvertureBundle> {
    Ok(rt.block_on(ingest_overture_release(
        &paths.overture_cache_dir,
        &config.overture_release,
        config.scope,
        frame,
        target_bounds,
        config.force_refresh,
    ))?)
}

fn persist_world_db_system(
    inputs: Res<ConflationInputs>,
    frame: Res<CoordinateFrame>,
    mut state: ResMut<ConflationState>,
    query: Query<&CanonicalEntityComponent>,
) {
    if state.fatal_error.is_some() {
        return;
    }

    let mut registry = match WorldRegistry::open(&inputs.paths.world_db_path) {
        Ok(r) => r,
        Err(err) => {
            state.fatal_error = Some(err.into());
            return;
        }
    };

    if let Err(err) = registry.clear_all() {
        state.fatal_error = Some(err.into());
        return;
    }

    let origin_e = frame.origin_easting_m.to_string();
    let origin_n = frame.origin_northing_m.to_string();
    let meta_pairs = [
        ("overture_release", inputs.config.overture_release.as_str()),
        ("scope", inputs.config.scope.label()),
        ("crs", frame.crs.as_str()),
        ("origin_easting_m", origin_e.as_str()),
        ("origin_northing_m", origin_n.as_str()),
    ];
    for (k, v) in meta_pairs {
        if let Err(err) = registry.set_meta(k, v) {
            state.fatal_error = Some(err.into());
            return;
        }
    }

    let mut entities = Vec::new();
    let mut provenance = Vec::new();
    let mut buildings_overture_gers = 0usize;
    let mut buildings_osm_fallback = 0usize;
    let mut buildings_ms_fallback = 0usize;
    let mut building_parts_total = 0usize;
    let mut building_parts_linked = 0usize;

    for comp in &query {
        match comp.row.kind {
            EntityKind::Building => match comp.row.authority {
                IdAuthority::OvertureGers => buildings_overture_gers += 1,
                IdAuthority::OsmFallback => buildings_osm_fallback += 1,
                IdAuthority::MicrosoftFallback => buildings_ms_fallback += 1,
                _ => {}
            },
            EntityKind::BuildingPart => {
                building_parts_total += 1;
                if comp.row.parent_id.is_some() {
                    building_parts_linked += 1;
                }
            }
            _ => {}
        }
        entities.push(comp.row.clone());
        provenance.extend(comp.provenance.iter().cloned());
    }

    if let Err(err) = registry.write_batch(&entities, &provenance, &state.conflicts) {
        state.fatal_error = Some(err.into());
        return;
    }

    info!(
        db = %inputs.paths.world_db_path.display(),
        total_entities = entities.len(),
        provenance_rows = provenance.len(),
        conflicts = state.conflicts.len(),
        "persisted canonical Phase 2 spatial registry to SQLite"
    );

    state.summary = Some(ConflationSummary {
        world_db_path: inputs.paths.world_db_path.clone(),
        total_entities: entities.len(),
        buildings_overture_gers,
        buildings_osm_fallback,
        buildings_ms_fallback,
        osm_matched_exact_id: state.osm_matched_exact_id,
        osm_matched_spatial: state.osm_matched_spatial,
        ms_matched_existing: state.ms_matched_existing,
        building_parts_total,
        building_parts_linked,
        conflicts_logged: state.conflicts.len(),
    });
}
