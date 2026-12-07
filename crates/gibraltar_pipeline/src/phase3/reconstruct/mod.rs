//! Phase 3 Stage 2 `bevy_ecs` schedule: CGAL 6.2 Kinetic Surface Reconstruction + color/semantic
//! per-building mesh synthesis.

mod worker;

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use bevy_ecs::prelude::*;
use gibraltar_core::config::WorkspacePaths;
use gibraltar_core::coords::CoordinateFrame;
use gibraltar_core::ecs::{CanonicalEntityId, CellKey, EntityKind, EntityScope};
use gibraltar_db::{BuildingExtractionRow, BuildingReconstructionRow, WorldRegistry};
use rayon::prelude::*;
use tracing::{info, warn};

use crate::error::{PipelineError, PipelineResult};
use crate::phase3::reconstruct::worker::{OneReconstructOutcome, reconstruct_one_building};

/// Curated 5 diverse Gibraltar benchmark buildings for Milestone 1 validation.
pub const BENCHMARK_5_BUILDING_IDS: [&str; 5] = [
    "cb7e8b0c-2698-4014-914f-4353e0af224a",
    "8c2a105e-78a2-4b7a-8427-faa6476181cc",
    "e47b2d4e-2804-41ed-b1b5-1771292f72e3",
    "52b1fff5-6c67-4196-9e5f-f5bc299d2e22",
    "ac0e9a10-8e58-4169-ab56-c685d5ca7a93",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KsrMode {
    Auto,
    Ground,
    Closed,
}

impl KsrMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Ground => "ground",
            Self::Closed => "closed",
        }
    }
}

/// Runtime configuration for CGAL 6.2 KSR + Rust color/semantic per-building reconstruction.
#[derive(Debug, Clone, Resource)]
pub struct ReconstructConfig {
    pub scope: EntityScope,
    pub entity_ids: Vec<String>,
    pub cell_filter: Option<CellKey>,
    pub max_buildings: Option<usize>,
    pub sample_density: f64,
    pub max_distance: f64,
    pub max_angle: f64,
    pub min_region_size: usize,
    pub angle_tolerance: f64,
    pub max_offset: f64,
    pub k_intersections: usize,
    pub lambda: f64,
    pub mode: KsrMode,
    pub reorient_bbox: bool,
    pub keep_samples: bool,
    pub force: bool,
    pub timeout_secs: u64,
    pub cgal_ksr_bin: Option<PathBuf>,
}

impl Default for ReconstructConfig {
    fn default() -> Self {
        Self {
            scope: EntityScope::Gibraltar,
            entity_ids: Vec::new(),
            cell_filter: None,
            max_buildings: None,
            sample_density: 30.0,
            max_distance: 0.40,
            max_angle: 26.0,
            min_region_size: 90,
            angle_tolerance: 8.0,
            max_offset: 0.20,
            k_intersections: 2,
            lambda: 0.50,
            mode: KsrMode::Closed,
            reorient_bbox: false,
            keep_samples: false,
            force: false,
            timeout_secs: 60,
            cgal_ksr_bin: None,
        }
    }
}

/// Per-building metric entry reported in [`ReconstructSummary`].
#[derive(Debug, Clone)]
pub struct ReconstructBuildingMetric {
    pub id_str: String,
    pub name: String,
    pub mode_used: String,
    pub input_tris: u64,
    pub output_polys: u64,
    pub output_tris: u64,
    pub planes: u32,
    pub walls: u32,
    pub roofs: u32,
    pub overhangs: u32,
    pub stair_ramps: u32,
    pub is_closed: bool,
    pub elapsed_ms: u64,
    pub ksr_glb_path: String,
}

/// Aggregate summary returned by [`run_phase3_reconstruct_buildings`].
#[derive(Debug, Clone)]
pub struct ReconstructSummary {
    pub buildings_targeted: usize,
    pub buildings_reconstructed: usize,
    pub buildings_skipped_cached: usize,
    pub buildings_failed: usize,
    pub total_input_tris: u64,
    pub total_output_tris: u64,
    pub metrics: Vec<ReconstructBuildingMetric>,
    pub output_root: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, SystemSet)]
pub enum Phase3ReconstructSet {
    VerifyCgalWorker,
    PlanReconstructBuildings,
    ReconstructBuildingsParallel,
    PersistReconstructions,
}

pub(super) struct PlannedReconstructItem {
    pub entity_id: CanonicalEntityId,
    pub id_str: String,
    pub name: Option<String>,
    pub cell: CellKey,
    pub extraction: BuildingExtractionRow,
}

#[derive(Default, Resource)]
struct ReconstructRuntimeData {
    cgal_bin: PathBuf,
    items: Vec<PlannedReconstructItem>,
    db_rows: Vec<BuildingReconstructionRow>,
    metrics: Vec<ReconstructBuildingMetric>,
    skipped_cached: usize,
    failed: usize,
    fatal_error: Option<PipelineError>,
}

/// Runs the Phase 3 CGAL 6.2 KSR + Rust color/semantic reconstruction `bevy_ecs` schedule.
pub fn run_phase3_reconstruct_buildings(
    paths: WorkspacePaths,
    frame: CoordinateFrame,
    config: ReconstructConfig,
) -> PipelineResult<ReconstructSummary> {
    let output_root = paths.phase3_reconstructed_dir.clone();

    let mut world = World::new();
    world.insert_resource(paths);
    world.insert_resource(frame);
    world.insert_resource(config);
    world.insert_resource(ReconstructRuntimeData::default());

    let mut schedule = Schedule::default();
    schedule.configure_sets(
        (
            Phase3ReconstructSet::VerifyCgalWorker,
            Phase3ReconstructSet::PlanReconstructBuildings,
            Phase3ReconstructSet::ReconstructBuildingsParallel,
            Phase3ReconstructSet::PersistReconstructions,
        )
            .chain(),
    );
    schedule.add_systems((
        verify_cgal_worker_system.in_set(Phase3ReconstructSet::VerifyCgalWorker),
        plan_reconstruct_buildings_system.in_set(Phase3ReconstructSet::PlanReconstructBuildings),
        reconstruct_buildings_parallel_system
            .in_set(Phase3ReconstructSet::ReconstructBuildingsParallel),
        persist_reconstructions_system.in_set(Phase3ReconstructSet::PersistReconstructions),
    ));

    schedule.run(&mut world);

    let mut state = world
        .remove_resource::<ReconstructRuntimeData>()
        .unwrap_or_default();
    if let Some(err) = state.fatal_error.take() {
        return Err(err);
    }

    let total_input_tris = state.metrics.iter().map(|m| m.input_tris).sum();
    let total_output_tris = state.metrics.iter().map(|m| m.output_tris).sum();

    Ok(ReconstructSummary {
        buildings_targeted: state.items.len(),
        buildings_reconstructed: state.db_rows.len(),
        buildings_skipped_cached: state.skipped_cached,
        buildings_failed: state.failed,
        total_input_tris,
        total_output_tris,
        metrics: state.metrics,
        output_root,
    })
}

fn verify_cgal_worker_system(
    paths: Res<WorkspacePaths>,
    config: Res<ReconstructConfig>,
    mut state: ResMut<ReconstructRuntimeData>,
) {
    if state.fatal_error.is_some() {
        return;
    }
    let bin = config
        .cgal_ksr_bin
        .clone()
        .unwrap_or_else(|| paths.cgal_ksr_bin.clone());
    if !bin.is_file() {
        state.fatal_error = Some(PipelineError::Io {
            path: bin,
            source: std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "CGAL KSR worker binary not found; build native/cgal_ksr with cmake + ninja or set CGAL_KSR_BIN",
            ),
        });
        return;
    }
    state.cgal_bin = bin;
}

fn plan_reconstruct_buildings_system(
    paths: Res<WorkspacePaths>,
    frame: Res<CoordinateFrame>,
    config: Res<ReconstructConfig>,
    mut state: ResMut<ReconstructRuntimeData>,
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

    let mut entities = Vec::new();
    if !config.entity_ids.is_empty() {
        match reg.load_entities_by_id_strs(&config.entity_ids) {
            Ok(v) => entities.extend(v.into_iter().filter(|e| e.kind == EntityKind::Building)),
            Err(err) => {
                state.fatal_error = Some(err.into());
                return;
            }
        }
    } else if let Some(cell) = config.cell_filter {
        match reg.load_entities_in_cell(cell, &[EntityKind::Building]) {
            Ok(v) => entities.extend(v),
            Err(err) => {
                state.fatal_error = Some(err.into());
                return;
            }
        }
    } else {
        let scope_bounds = config.scope.local_bounds(&frame);
        let cells = match reg.list_occupied_cells(Some(EntityKind::Building)) {
            Ok(c) => c,
            Err(err) => {
                state.fatal_error = Some(err.into());
                return;
            }
        };
        for cell in cells {
            if !cell.bounds_local(0.0).intersects_2d(&scope_bounds) {
                continue;
            }
            match reg.load_entities_in_cell(cell, &[EntityKind::Building]) {
                Ok(v) => entities.extend(v),
                Err(err) => {
                    state.fatal_error = Some(err.into());
                    return;
                }
            }
        }
    }

    let mut planned = Vec::new();
    for e in entities {
        if let Some(cap) = config.max_buildings
            && planned.len() >= cap
        {
            break;
        }
        match reg.get_building_extraction(e.entity_id) {
            Ok(Some(ext)) => {
                planned.push(PlannedReconstructItem {
                    entity_id: e.entity_id,
                    id_str: e.entity_id.0.to_string(),
                    name: e.name,
                    cell: e.cell_id,
                    extraction: ext,
                });
            }
            Ok(None) => {}
            Err(err) => {
                state.fatal_error = Some(err.into());
                return;
            }
        }
    }

    info!(
        buildings = planned.len(),
        mode = config.mode.as_str(),
        lambda = config.lambda,
        "planned CGAL 6.2 KSR building reconstruction run"
    );
    state.items = planned;
}

fn reconstruct_buildings_parallel_system(
    paths: Res<WorkspacePaths>,
    config: Res<ReconstructConfig>,
    mut state: ResMut<ReconstructRuntimeData>,
) {
    if state.fatal_error.is_some() || state.items.is_empty() {
        return;
    }

    let total = state.items.len();
    let done = AtomicUsize::new(0);
    let cgal_bin = state.cgal_bin.clone();
    let threads = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(4)
        .clamp(1, 8);
    let pool = match rayon::ThreadPoolBuilder::new().num_threads(threads).build() {
        Ok(p) => p,
        Err(err) => {
            state.fatal_error = Some(PipelineError::Io {
                path: paths.phase3_reconstructed_dir.clone(),
                source: std::io::Error::other(format!("rayon pool init failed: {err}")),
            });
            return;
        }
    };

    let outcomes: Vec<OneReconstructOutcome> = pool.install(|| {
        state
            .items
            .par_iter()
            .map(|item| {
                let res = reconstruct_one_building(item, &paths, &cgal_bin, &config);
                let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                if n.is_multiple_of(5) || n == total {
                    info!(
                        progress = format!("{n}/{total}"),
                        "CGAL KSR reconstruction progress"
                    );
                }
                res
            })
            .collect()
    });

    for outcome in outcomes {
        match outcome {
            OneReconstructOutcome::Reconstructed(boxed) => {
                let (row, metric) = *boxed;
                state.db_rows.push(row);
                state.metrics.push(metric);
            }
            OneReconstructOutcome::SkippedCached => {
                state.skipped_cached += 1;
            }
            OneReconstructOutcome::Failed(reason) => {
                warn!(error = %reason, "building CGAL KSR reconstruction failed");
                state.failed += 1;
            }
        }
    }
}

fn persist_reconstructions_system(
    paths: Res<WorkspacePaths>,
    mut state: ResMut<ReconstructRuntimeData>,
) {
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
    if let Err(err) = reg.write_building_reconstructions_batch(&state.db_rows) {
        state.fatal_error = Some(err.into());
        return;
    }
    info!(
        rows = state.db_rows.len(),
        db = %paths.world_db_path.display(),
        "persisted CGAL KSR building reconstructions to SQLite"
    );
}
