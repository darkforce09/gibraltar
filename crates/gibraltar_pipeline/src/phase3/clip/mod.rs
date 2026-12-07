//! Phase 3 Stage 1 `bevy_ecs` schedule: exact per-building photogrammetry clipping and
//! OBB-rebased height measurement.

mod worker;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bevy_ecs::prelude::*;
use gibraltar_core::config::WorkspacePaths;
use gibraltar_core::coords::CoordinateFrame;
use gibraltar_core::ecs::{CanonicalEntityId, CellKey, EntityKind, EntityScope};
use gibraltar_db::{BuildingExtractionRow, EntityRow, WorldRegistry};
use gibraltar_spatial::{AlignedTilesManifest, DEFAULT_ATLAS_MAX_PX, DemGrid};
use rayon::prelude::*;
use rstar::RTree;
use tracing::info;

use crate::error::{PipelineError, PipelineResult};
use crate::phase3::clip::worker::{CellClipResult, process_single_building_cell};
use crate::phase3::{IndexedAlignedTile, build_tile_rtree};

/// Runtime configuration for Phase 3 exact 3D building clipping and height measurement.
#[derive(Debug, Clone, Resource)]
pub struct BuildingClipConfig {
    pub scope: EntityScope,
    pub entity_ids: Vec<String>,
    pub cell_filter: Option<CellKey>,
    pub buffer_m: f64,
    pub atlas_max_px: u32,
    pub max_buildings: Option<usize>,
    pub merge_building_parts: bool,
    pub force: bool,
}

impl Default for BuildingClipConfig {
    fn default() -> Self {
        Self {
            scope: EntityScope::Gibraltar,
            entity_ids: Vec::new(),
            cell_filter: None,
            buffer_m: 1.5,
            atlas_max_px: DEFAULT_ATLAS_MAX_PX,
            max_buildings: None,
            merge_building_parts: true,
            force: false,
        }
    }
}

/// Summary returned by [`run_phase3_clip_buildings`].
#[derive(Debug, Clone)]
pub struct BuildingClipSummary {
    pub cells_processed: usize,
    pub buildings_targeted: usize,
    pub buildings_clipped: usize,
    pub buildings_skipped_cached: usize,
    pub buildings_empty_overlap: usize,
    pub total_triangles: u64,
    pub total_glb_bytes: u64,
    pub output_root: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, SystemSet)]
pub enum Phase3ClipSet {
    LoadTileSpatialIndex,
    PlanBuildingCells,
    ClipAndMeasureCells,
    PersistExtractions,
}

pub(super) struct PlannedCellWork {
    pub cell: CellKey,
    pub buildings: Vec<EntityRow>,
    pub parts_by_parent: HashMap<CanonicalEntityId, Vec<EntityRow>>,
}

#[derive(Default, Resource)]
struct ClipRuntimeData {
    tile_rtree: Option<Arc<RTree<IndexedAlignedTile>>>,
    dem: Option<Arc<DemGrid>>,
    cell_work: Vec<PlannedCellWork>,
    extractions: Vec<BuildingExtractionRow>,
    buildings_targeted: usize,
    buildings_skipped_cached: usize,
    buildings_empty_overlap: usize,
    fatal_error: Option<PipelineError>,
}

/// Runs the Phase 3 `bevy_ecs` building clipping, OBB rebasing, and roof/eave measurement schedule.
pub fn run_phase3_clip_buildings(
    paths: WorkspacePaths,
    frame: CoordinateFrame,
    config: BuildingClipConfig,
) -> PipelineResult<BuildingClipSummary> {
    let output_root = paths.phase3_buildings_dir.clone();

    let mut world = World::new();
    world.insert_resource(paths);
    world.insert_resource(frame);
    world.insert_resource(config);
    world.insert_resource(ClipRuntimeData::default());

    let mut schedule = Schedule::default();
    schedule.configure_sets(
        (
            Phase3ClipSet::LoadTileSpatialIndex,
            Phase3ClipSet::PlanBuildingCells,
            Phase3ClipSet::ClipAndMeasureCells,
            Phase3ClipSet::PersistExtractions,
        )
            .chain(),
    );
    schedule.add_systems((
        load_tile_spatial_index_system.in_set(Phase3ClipSet::LoadTileSpatialIndex),
        plan_building_cells_system.in_set(Phase3ClipSet::PlanBuildingCells),
        clip_and_measure_cells_system.in_set(Phase3ClipSet::ClipAndMeasureCells),
        persist_extractions_system.in_set(Phase3ClipSet::PersistExtractions),
    ));

    schedule.run(&mut world);

    let mut state = world
        .remove_resource::<ClipRuntimeData>()
        .unwrap_or_default();
    if let Some(err) = state.fatal_error.take() {
        return Err(err);
    }

    let total_triangles = state.extractions.iter().map(|r| r.triangle_count).sum();
    let total_glb_bytes = state.extractions.iter().map(|r| r.glb_bytes).sum();

    Ok(BuildingClipSummary {
        cells_processed: state.cell_work.len(),
        buildings_targeted: state.buildings_targeted,
        buildings_clipped: state.extractions.len(),
        buildings_skipped_cached: state.buildings_skipped_cached,
        buildings_empty_overlap: state.buildings_empty_overlap,
        total_triangles,
        total_glb_bytes,
        output_root,
    })
}

fn load_tile_spatial_index_system(paths: Res<WorkspacePaths>, mut state: ResMut<ClipRuntimeData>) {
    if state.fatal_error.is_some() {
        return;
    }
    let manifest = match AlignedTilesManifest::read_from_path(&paths.aligned_manifest_json) {
        Ok(m) => m,
        Err(err) => {
            state.fatal_error = Some(err.into());
            return;
        }
    };
    let dem = match DemGrid::load_npy(&paths.dem_npy) {
        Ok(d) => d,
        Err(err) => {
            state.fatal_error = Some(err.into());
            return;
        }
    };
    let rtree = build_tile_rtree(&manifest.tiles);
    info!(
        tiles = manifest.tiles.len(),
        "loaded aligned 3D tiles R*-tree and IGN DEM for Phase 3 building clipping"
    );
    state.tile_rtree = Some(Arc::new(rtree));
    state.dem = Some(Arc::new(dem));
}

fn plan_building_cells_system(
    paths: Res<WorkspacePaths>,
    frame: Res<CoordinateFrame>,
    config: Res<BuildingClipConfig>,
    mut state: ResMut<ClipRuntimeData>,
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

    let mut grouped: BTreeMap<CellKey, Vec<EntityRow>> = BTreeMap::new();

    if !config.entity_ids.is_empty() {
        let rows = match reg.load_entities_by_id_strs(&config.entity_ids) {
            Ok(v) => v,
            Err(err) => {
                state.fatal_error = Some(err.into());
                return;
            }
        };
        for r in rows {
            if r.kind == EntityKind::Building {
                grouped.entry(r.cell_id).or_default().push(r);
            }
        }
    } else if let Some(cell) = config.cell_filter {
        let rows = match reg.load_entities_in_cell(cell, &[EntityKind::Building]) {
            Ok(v) => v,
            Err(err) => {
                state.fatal_error = Some(err.into());
                return;
            }
        };
        if !rows.is_empty() {
            grouped.insert(cell, rows);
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
            let rows = match reg.load_entities_in_cell(cell, &[EntityKind::Building]) {
                Ok(v) => v,
                Err(err) => {
                    state.fatal_error = Some(err.into());
                    return;
                }
            };
            if !rows.is_empty() {
                grouped.insert(cell, rows);
            }
        }
    }

    let mut planned = Vec::with_capacity(grouped.len());
    let mut remaining = config.max_buildings;
    let mut total_targeted = 0usize;

    for (cell, mut bldgs) in grouped {
        if let Some(ref mut rem) = remaining {
            if *rem == 0 {
                break;
            }
            if bldgs.len() > *rem {
                bldgs.truncate(*rem);
            }
            *rem -= bldgs.len();
        }
        let mut parts_by_parent: HashMap<CanonicalEntityId, Vec<EntityRow>> = HashMap::new();
        if config.merge_building_parts {
            let parent_ids: Vec<CanonicalEntityId> = bldgs.iter().map(|b| b.entity_id).collect();
            match reg.load_building_parts_for_parents(&parent_ids) {
                Ok(parts) => {
                    for p in parts {
                        if let Some(pid) = p.parent_id {
                            parts_by_parent.entry(pid).or_default().push(p);
                        }
                    }
                }
                Err(err) => {
                    state.fatal_error = Some(err.into());
                    return;
                }
            }
        }
        total_targeted += bldgs.len();
        planned.push(PlannedCellWork {
            cell,
            buildings: bldgs,
            parts_by_parent,
        });
    }

    info!(
        cells = planned.len(),
        buildings = total_targeted,
        buffer_m = config.buffer_m,
        "planned Phase 3 cell-streamed building clipping work"
    );
    state.buildings_targeted = total_targeted;
    state.cell_work = planned;
}

fn clip_and_measure_cells_system(
    paths: Res<WorkspacePaths>,
    frame: Res<CoordinateFrame>,
    config: Res<BuildingClipConfig>,
    mut state: ResMut<ClipRuntimeData>,
) {
    if state.fatal_error.is_some() || state.cell_work.is_empty() {
        return;
    }

    let Some(tile_rtree) = state.tile_rtree.clone() else {
        return;
    };
    let Some(dem) = state.dem.clone() else {
        return;
    };

    let done_cells = AtomicUsize::new(0);
    let done_bldgs = AtomicUsize::new(0);
    let total_cells = state.cell_work.len();
    let total_bldgs = state.buildings_targeted;

    let worker_threads = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(4)
        .clamp(1, 8);
    let pool = match rayon::ThreadPoolBuilder::new()
        .num_threads(worker_threads)
        .build()
    {
        Ok(p) => p,
        Err(err) => {
            state.fatal_error = Some(PipelineError::Io {
                path: paths.phase3_buildings_dir.clone(),
                source: std::io::Error::other(format!("rayon thread pool init failed: {err}")),
            });
            return;
        }
    };

    let results: Vec<PipelineResult<CellClipResult>> = pool.install(|| {
        state
            .cell_work
            .par_iter()
            .map(|work| {
                let res = process_single_building_cell(
                    work,
                    &paths,
                    &frame,
                    &config,
                    &tile_rtree,
                    &dem,
                    &done_bldgs,
                );
                let c_done = done_cells.fetch_add(1, Ordering::Relaxed) + 1;
                if c_done.is_multiple_of(5) || c_done == total_cells {
                    info!(
                        cells = format!("{c_done}/{total_cells}"),
                        buildings = format!("{}/{total_bldgs}", done_bldgs.load(Ordering::Relaxed)),
                        "Phase 3 building clipping progress"
                    );
                }
                res
            })
            .collect()
    });

    for res in results {
        match res {
            Ok(cr) => {
                state.extractions.extend(cr.extractions);
                state.buildings_skipped_cached += cr.skipped_cached;
                state.buildings_empty_overlap += cr.empty_overlap;
            }
            Err(err) => {
                state.fatal_error = Some(err);
                return;
            }
        }
    }
}

fn persist_extractions_system(paths: Res<WorkspacePaths>, mut state: ResMut<ClipRuntimeData>) {
    if state.fatal_error.is_some() || state.extractions.is_empty() {
        return;
    }
    let mut reg = match WorldRegistry::open(&paths.world_db_path) {
        Ok(r) => r,
        Err(err) => {
            state.fatal_error = Some(err.into());
            return;
        }
    };
    if let Err(err) = reg.write_building_extractions_batch(&state.extractions) {
        state.fatal_error = Some(err.into());
        return;
    }
    info!(
        rows = state.extractions.len(),
        db = %paths.world_db_path.display(),
        "persisted Phase 3 building extractions & photogrammetry heights to SQLite"
    );
}
