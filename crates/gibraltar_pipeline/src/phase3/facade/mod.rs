//! Phase 3 Stage 3 `bevy_ecs` schedule: orthographic facade projection, opening detection,
//! 2D hole-punching, 3D stamping, stair stepping, and optional enterable interior shells.

mod worker;

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use bevy_ecs::prelude::*;
use gibraltar_core::config::WorkspacePaths;
use gibraltar_core::coords::CoordinateFrame;
use gibraltar_core::ecs::{CanonicalEntityId, CellKey, EntityKind, EntityScope};
use gibraltar_db::{
    BuildingExtractionRow, BuildingFacadeRow, BuildingReconstructionRow, WorldRegistry,
};
use gibraltar_spatial::InteriorMode;
use rayon::prelude::*;
use tracing::{info, warn};

use crate::error::{PipelineError, PipelineResult};
use crate::phase3::facade::worker::{OneFacadeOutcome, process_one_building};

/// Runtime configuration for Stage 3 orthographic facade detection, stamping, and interior shells.
#[derive(Debug, Clone, Resource)]
pub struct FacadeRunConfig {
    pub scope: EntityScope,
    pub entity_ids: Vec<String>,
    pub cell_filter: Option<CellKey>,
    pub max_buildings: Option<usize>,
    pub px_per_m: f64,
    pub interior_mode: InteriorMode,
    pub wall_thickness_m: f64,
    pub recess_depth_m: f64,
    pub procedural_fallback: bool,
    pub export_ortho: bool,
    pub force: bool,
}

impl Default for FacadeRunConfig {
    fn default() -> Self {
        Self {
            scope: EntityScope::Gibraltar,
            entity_ids: Vec::new(),
            cell_filter: None,
            max_buildings: None,
            px_per_m: 24.0,
            interior_mode: InteriorMode::Recessed,
            wall_thickness_m: 0.30,
            recess_depth_m: 0.20,
            procedural_fallback: false,
            export_ortho: false,
            force: false,
        }
    }
}

/// Per-building summary reported by [`FacadeRunSummary`].
#[derive(Debug, Clone)]
pub struct FacadeBuildingMetric {
    pub id_str: String,
    pub name: String,
    pub interior_mode: String,
    pub facades_analyzed: u32,
    pub windows_stamped: u32,
    pub doors_stamped: u32,
    pub arches_stamped: u32,
    pub shutters_stamped: u32,
    pub stairs_stepped: u32,
    pub floor_slabs_built: u32,
    pub ksr_tris: u64,
    pub output_tris: u64,
    pub elapsed_ms: u64,
    pub facade_glb_path: String,
}

/// Aggregate summary returned by [`run_phase3_building_facades`].
#[derive(Debug, Clone)]
pub struct FacadeRunSummary {
    pub buildings_targeted: usize,
    pub buildings_processed: usize,
    pub buildings_skipped_cached: usize,
    pub buildings_failed: usize,
    pub total_windows_stamped: u64,
    pub total_doors_stamped: u64,
    pub total_arches_stamped: u64,
    pub total_shutters_stamped: u64,
    pub total_stairs_stepped: u64,
    pub total_output_tris: u64,
    pub metrics: Vec<FacadeBuildingMetric>,
    pub output_root: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, SystemSet)]
pub enum Phase3FacadeSet {
    PlanFacadeBuildings,
    ProcessFacadesParallel,
    PersistFacades,
}

pub(super) struct PlannedFacadeItem {
    pub entity_id: CanonicalEntityId,
    pub id_str: String,
    pub name: Option<String>,
    pub cell: CellKey,
    pub extraction: BuildingExtractionRow,
    pub reconstruction: BuildingReconstructionRow,
}

#[derive(Default, Resource)]
struct FacadeRuntimeData {
    items: Vec<PlannedFacadeItem>,
    db_rows: Vec<BuildingFacadeRow>,
    metrics: Vec<FacadeBuildingMetric>,
    skipped_cached: usize,
    failed: usize,
    fatal_error: Option<PipelineError>,
}

/// Runs the Stage 3 facade projection, opening detection, stamping, and interior shell schedule.
pub fn run_phase3_building_facades(
    paths: WorkspacePaths,
    frame: CoordinateFrame,
    config: FacadeRunConfig,
) -> PipelineResult<FacadeRunSummary> {
    let output_root = paths.phase3_facades_dir.clone();

    let mut world = World::new();
    world.insert_resource(paths);
    world.insert_resource(frame);
    world.insert_resource(config);
    world.insert_resource(FacadeRuntimeData::default());

    let mut schedule = Schedule::default();
    schedule.configure_sets(
        (
            Phase3FacadeSet::PlanFacadeBuildings,
            Phase3FacadeSet::ProcessFacadesParallel,
            Phase3FacadeSet::PersistFacades,
        )
            .chain(),
    );
    schedule.add_systems((
        plan_facade_buildings_system.in_set(Phase3FacadeSet::PlanFacadeBuildings),
        process_facades_parallel_system.in_set(Phase3FacadeSet::ProcessFacadesParallel),
        persist_facades_system.in_set(Phase3FacadeSet::PersistFacades),
    ));

    schedule.run(&mut world);

    let mut state = world
        .remove_resource::<FacadeRuntimeData>()
        .unwrap_or_default();
    if let Some(err) = state.fatal_error.take() {
        return Err(err);
    }

    let total_windows_stamped = state
        .metrics
        .iter()
        .map(|m| u64::from(m.windows_stamped))
        .sum();
    let total_doors_stamped = state
        .metrics
        .iter()
        .map(|m| u64::from(m.doors_stamped))
        .sum();
    let total_arches_stamped = state
        .metrics
        .iter()
        .map(|m| u64::from(m.arches_stamped))
        .sum();
    let total_shutters_stamped = state
        .metrics
        .iter()
        .map(|m| u64::from(m.shutters_stamped))
        .sum();
    let total_stairs_stepped = state
        .metrics
        .iter()
        .map(|m| u64::from(m.stairs_stepped))
        .sum();
    let total_output_tris = state.metrics.iter().map(|m| m.output_tris).sum();

    Ok(FacadeRunSummary {
        buildings_targeted: state.items.len(),
        buildings_processed: state.db_rows.len(),
        buildings_skipped_cached: state.skipped_cached,
        buildings_failed: state.failed,
        total_windows_stamped,
        total_doors_stamped,
        total_arches_stamped,
        total_shutters_stamped,
        total_stairs_stepped,
        total_output_tris,
        metrics: state.metrics,
        output_root,
    })
}

fn plan_facade_buildings_system(
    paths: Res<WorkspacePaths>,
    frame: Res<CoordinateFrame>,
    config: Res<FacadeRunConfig>,
    mut state: ResMut<FacadeRuntimeData>,
) {
    if state.fatal_error.is_some() {
        return;
    }
    let reg = match WorldRegistry::open(&paths.world_db_path) {
        Ok(r) => r,
        Err(err) => {
            state.fatal_error = Some(err.into());
            return;
        }
    };

    let mut entities = if !config.entity_ids.is_empty() {
        match reg.load_entities_by_id_strs(&config.entity_ids) {
            Ok(v) => v,
            Err(err) => {
                state.fatal_error = Some(err.into());
                return;
            }
        }
    } else if let Some(cell) = config.cell_filter {
        match reg.load_entities_in_cell(cell, &[EntityKind::Building]) {
            Ok(v) => v,
            Err(err) => {
                state.fatal_error = Some(err.into());
                return;
            }
        }
    } else {
        let bounds = config.scope.local_bounds(&frame);
        match reg.load_entities_in_bbox(bounds, &[EntityKind::Building]) {
            Ok(v) => v,
            Err(err) => {
                state.fatal_error = Some(err.into());
                return;
            }
        }
    };

    entities.retain(|e| e.kind == EntityKind::Building);

    let mut planned = Vec::new();
    for e in entities {
        let ext = match reg.get_building_extraction(e.entity_id) {
            Ok(Some(row)) => row,
            Ok(None) => continue,
            Err(err) => {
                state.fatal_error = Some(err.into());
                return;
            }
        };
        let recon = match reg.get_building_reconstruction(e.entity_id) {
            Ok(Some(row)) => row,
            Ok(None) => continue,
            Err(err) => {
                state.fatal_error = Some(err.into());
                return;
            }
        };
        planned.push(PlannedFacadeItem {
            entity_id: e.entity_id,
            id_str: e.entity_id.0.to_string(),
            name: e.name,
            cell: e.cell_id,
            extraction: ext,
            reconstruction: recon,
        });
        if let Some(cap) = config.max_buildings
            && planned.len() >= cap
        {
            break;
        }
    }

    info!(
        buildings = planned.len(),
        interior_mode = config.interior_mode.as_str(),
        px_per_m = config.px_per_m,
        "planned Stage 3 facade stamping run"
    );
    state.items = planned;
}

fn process_facades_parallel_system(
    paths: Res<WorkspacePaths>,
    config: Res<FacadeRunConfig>,
    mut state: ResMut<FacadeRuntimeData>,
) {
    if state.fatal_error.is_some() || state.items.is_empty() {
        return;
    }

    let total = state.items.len();
    let done = AtomicUsize::new(0);

    let outcomes: Vec<OneFacadeOutcome> = state
        .items
        .par_iter()
        .map(|item| {
            let res = process_one_building(item, &paths, &config);
            let n = done.fetch_add(1, Ordering::Relaxed) + 1;
            if n.is_multiple_of(5) || n == total {
                info!(
                    progress = format!("{n}/{total}"),
                    "Stage 3 facade stamping progress"
                );
            }
            res
        })
        .collect();

    for outcome in outcomes {
        match outcome {
            OneFacadeOutcome::Processed(boxed) => {
                let (row, metric) = *boxed;
                state.db_rows.push(row);
                state.metrics.push(metric);
            }
            OneFacadeOutcome::SkippedCached => {
                state.skipped_cached += 1;
            }
            OneFacadeOutcome::Failed(reason) => {
                warn!(error = %reason, "building Stage 3 facade pass failed");
                state.failed += 1;
            }
        }
    }
}

fn persist_facades_system(paths: Res<WorkspacePaths>, mut state: ResMut<FacadeRuntimeData>) {
    if state.fatal_error.is_some() || state.db_rows.is_empty() {
        return;
    }
    let mut reg = match WorldRegistry::open(&paths.world_db_path) {
        Ok(r) => r,
        Err(err) => {
            state.fatal_error = Some(err.into());
            return;
        }
    };
    if let Err(err) = reg.write_building_facades_batch(&state.db_rows) {
        state.fatal_error = Some(err.into());
        return;
    }
    info!(
        rows = state.db_rows.len(),
        db = %paths.world_db_path.display(),
        "persisted Stage 3 building facade results to SQLite"
    );
}
