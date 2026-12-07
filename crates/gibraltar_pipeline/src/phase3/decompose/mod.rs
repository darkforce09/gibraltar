//! Phase 3 Scene Decomposition & Filtering `bevy_ecs` schedule: road vehicle stripping,
//! vegetation CHM tree extraction, linear infrastructure, steep Rock cliffs, and bare ground.

mod worker;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bevy_ecs::prelude::*;
use gibraltar_core::config::WorkspacePaths;
use gibraltar_core::coords::CoordinateFrame;
use gibraltar_core::ecs::{CellKey, EntityKind, EntityScope, IdAuthority};
use gibraltar_db::{ProceduralEntityRow, ProvenanceRow, SceneDecompositionCellRow, WorldRegistry};
use gibraltar_spatial::{AlignedTilesManifest, DecomposeConfig, DemGrid};
use rayon::prelude::*;
use rstar::RTree;
use tracing::info;

use crate::error::{PipelineError, PipelineResult};
use crate::phase3::decompose::worker::process_single_decompose_cell;
use crate::phase3::{IndexedAlignedTile, build_tile_rtree};

/// Runtime configuration for Phase 3 Scene Decomposition & Filtering.
#[derive(Debug, Clone, Resource)]
pub struct SceneDecomposeConfig {
    pub scope: EntityScope,
    pub cell_filter: Option<CellKey>,
    pub decompose: DecomposeConfig,
}

impl Default for SceneDecomposeConfig {
    fn default() -> Self {
        Self {
            scope: EntityScope::Gibraltar,
            cell_filter: None,
            decompose: DecomposeConfig::default(),
        }
    }
}

/// Summary returned by [`run_phase3_decompose_scene`].
#[derive(Debug, Clone)]
pub struct SceneDecomposeSummary {
    pub cells_processed: usize,
    pub total_source_tris: u64,
    pub building_tris: u64,
    pub vehicle_tris_stripped: u64,
    pub vehicle_clusters: u64,
    pub trees_extracted: usize,
    pub shrubs_extracted: usize,
    pub infra_segments_extracted: usize,
    pub cliff_chunks_written: usize,
    pub cliff_tris: u64,
    pub cliff_area_m2: f64,
    pub bare_ground_chunks_written: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, SystemSet)]
pub enum Phase3DecomposeSet {
    LoadCellIndexAndDem,
    DecomposeCellsParallel,
    PersistDecomposition,
}

pub(super) struct CellPersistBundle {
    pub cell: CellKey,
    pub cell_row: SceneDecompositionCellRow,
    pub entities: Vec<ProceduralEntityRow>,
    pub provenance: Vec<ProvenanceRow>,
    pub cliff_chunks_written: usize,
    pub bare_ground_chunks_written: usize,
    pub trees_count: usize,
    pub shrubs_count: usize,
    pub infra_count: usize,
}

#[derive(Default, Resource)]
struct DecomposeRuntimeData {
    tile_rtree: Option<Arc<RTree<IndexedAlignedTile>>>,
    dem: Option<Arc<DemGrid>>,
    target_cells: Vec<CellKey>,
    bundles: Vec<CellPersistBundle>,
    fatal_error: Option<PipelineError>,
}

/// Runs the Phase 3 `bevy_ecs` Scene Decomposition & Filtering schedule across target `512 m` cells.
pub fn run_phase3_decompose_scene(
    paths: WorkspacePaths,
    frame: CoordinateFrame,
    config: SceneDecomposeConfig,
) -> PipelineResult<SceneDecomposeSummary> {
    let mut world = World::new();
    world.insert_resource(paths);
    world.insert_resource(frame);
    world.insert_resource(config);
    world.insert_resource(DecomposeRuntimeData::default());

    let mut schedule = Schedule::default();
    schedule.configure_sets(
        (
            Phase3DecomposeSet::LoadCellIndexAndDem,
            Phase3DecomposeSet::DecomposeCellsParallel,
            Phase3DecomposeSet::PersistDecomposition,
        )
            .chain(),
    );
    schedule.add_systems((
        load_cell_index_and_dem_system.in_set(Phase3DecomposeSet::LoadCellIndexAndDem),
        decompose_cells_parallel_system.in_set(Phase3DecomposeSet::DecomposeCellsParallel),
        persist_decomposition_system.in_set(Phase3DecomposeSet::PersistDecomposition),
    ));

    schedule.run(&mut world);

    let mut state = world
        .remove_resource::<DecomposeRuntimeData>()
        .unwrap_or_default();
    if let Some(err) = state.fatal_error.take() {
        return Err(err);
    }

    let mut summary = SceneDecomposeSummary {
        cells_processed: state.bundles.len(),
        total_source_tris: 0,
        building_tris: 0,
        vehicle_tris_stripped: 0,
        vehicle_clusters: 0,
        trees_extracted: 0,
        shrubs_extracted: 0,
        infra_segments_extracted: 0,
        cliff_chunks_written: 0,
        cliff_tris: 0,
        cliff_area_m2: 0.0,
        bare_ground_chunks_written: 0,
    };

    for b in &state.bundles {
        summary.total_source_tris += b.cell_row.total_source_tris;
        summary.building_tris += b.cell_row.building_tris;
        summary.vehicle_tris_stripped += b.cell_row.vehicle_tris_stripped;
        summary.vehicle_clusters += u64::from(b.cell_row.vehicle_clusters);
        summary.trees_extracted += b.trees_count;
        summary.shrubs_extracted += b.shrubs_count;
        summary.infra_segments_extracted += b.infra_count;
        summary.cliff_chunks_written += b.cliff_chunks_written;
        summary.cliff_tris += b.cell_row.cliff_tris;
        summary.cliff_area_m2 += b.cell_row.cliff_area_m2;
        summary.bare_ground_chunks_written += b.bare_ground_chunks_written;
    }

    Ok(summary)
}

fn load_cell_index_and_dem_system(
    paths: Res<WorkspacePaths>,
    frame: Res<CoordinateFrame>,
    config: Res<SceneDecomposeConfig>,
    mut state: ResMut<DecomposeRuntimeData>,
) {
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

    let target_cells = if let Some(cell) = config.cell_filter {
        vec![cell]
    } else {
        let scope_bounds = config.scope.local_bounds(&frame);
        let mut cell_set = BTreeSet::new();
        for t in &manifest.tiles {
            if !t.local_bounds.intersects_2d(&scope_bounds) {
                continue;
            }
            let c0 = CellKey::from_local_xy(t.local_bounds.min_x, t.local_bounds.min_y);
            let c1 = CellKey::from_local_xy(t.local_bounds.max_x, t.local_bounds.max_y);
            for cx in c0.cell_x()..=c1.cell_x() {
                for cy in c0.cell_y()..=c1.cell_y() {
                    let ck = CellKey::from_coords(cx, cy);
                    if ck.bounds_local(0.0).intersects_2d(&scope_bounds) {
                        cell_set.insert(ck);
                    }
                }
            }
        }
        cell_set.into_iter().collect()
    };

    let rtree = build_tile_rtree(&manifest.tiles);
    info!(
        tiles = manifest.tiles.len(),
        cells = target_cells.len(),
        "loaded tile R*-tree and planned Phase 3 scene decomposition cells"
    );
    state.tile_rtree = Some(Arc::new(rtree));
    state.dem = Some(Arc::new(dem));
    state.target_cells = target_cells;
}

fn decompose_cells_parallel_system(
    paths: Res<WorkspacePaths>,
    frame: Res<CoordinateFrame>,
    config: Res<SceneDecomposeConfig>,
    mut state: ResMut<DecomposeRuntimeData>,
) {
    if state.fatal_error.is_some() || state.target_cells.is_empty() {
        return;
    }

    let Some(tile_rtree) = state.tile_rtree.clone() else {
        return;
    };
    let Some(dem) = state.dem.clone() else {
        return;
    };

    if config.decompose.enable_cliffs
        && let Err(source) = std::fs::create_dir_all(&paths.phase3_cliffs_dir)
    {
        state.fatal_error = Some(PipelineError::Io {
            path: paths.phase3_cliffs_dir.clone(),
            source,
        });
        return;
    }
    if config.decompose.emit_bare_ground
        && let Err(source) = std::fs::create_dir_all(&paths.phase3_bare_ground_dir)
    {
        state.fatal_error = Some(PipelineError::Io {
            path: paths.phase3_bare_ground_dir.clone(),
            source,
        });
        return;
    }

    let total_cells = state.target_cells.len();
    let done = AtomicUsize::new(0);

    let worker_threads = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(4)
        .clamp(1, 6);
    let pool = match rayon::ThreadPoolBuilder::new()
        .num_threads(worker_threads)
        .build()
    {
        Ok(p) => p,
        Err(err) => {
            state.fatal_error = Some(PipelineError::Io {
                path: paths.phase3_dir.clone(),
                source: std::io::Error::other(format!("rayon thread pool init failed: {err}")),
            });
            return;
        }
    };

    let results: Vec<PipelineResult<Option<CellPersistBundle>>> = pool.install(|| {
        state
            .target_cells
            .par_iter()
            .map(|&cell| {
                let r =
                    process_single_decompose_cell(cell, &paths, &frame, &config, &tile_rtree, &dem);
                let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                if n.is_multiple_of(5) || n == total_cells {
                    info!(
                        progress = format!("{n}/{total_cells}"),
                        "Phase 3 scene decomposition cell progress"
                    );
                }
                r
            })
            .collect()
    });

    for res in results {
        match res {
            Ok(Some(bundle)) => state.bundles.push(bundle),
            Ok(None) => {}
            Err(err) => {
                state.fatal_error = Some(err);
                return;
            }
        }
    }
}

fn persist_decomposition_system(
    paths: Res<WorkspacePaths>,
    config: Res<SceneDecomposeConfig>,
    mut state: ResMut<DecomposeRuntimeData>,
) {
    if state.fatal_error.is_some() || state.bundles.is_empty() {
        return;
    }

    let mut reg = match WorldRegistry::open(&paths.world_db_path) {
        Ok(r) => r,
        Err(err) => {
            state.fatal_error = Some(err.into());
            return;
        }
    };

    let mut replace_kinds = Vec::new();
    let mut replace_auths = Vec::new();
    if config.decompose.enable_trees {
        replace_kinds.push(EntityKind::Tree);
        replace_auths.push(IdAuthority::ProceduralVegetation);
    }
    if config.decompose.enable_infra {
        replace_kinds.push(EntityKind::Prop);
        replace_auths.push(IdAuthority::ProceduralProp);
    }
    if config.decompose.enable_cliffs {
        replace_kinds.push(EntityKind::CliffMesh);
        if !replace_auths.contains(&IdAuthority::ProceduralProp) {
            replace_auths.push(IdAuthority::ProceduralProp);
        }
    }

    for bundle in &state.bundles {
        if let Err(err) = reg.replace_procedural_entities_in_cell(
            bundle.cell,
            &replace_kinds,
            &replace_auths,
            &bundle.entities,
            &bundle.provenance,
        ) {
            state.fatal_error = Some(err.into());
            return;
        }
        if let Err(err) = reg.write_decomposition_cell(&bundle.cell_row) {
            state.fatal_error = Some(err.into());
            return;
        }
    }

    info!(
        cells = state.bundles.len(),
        db = %paths.world_db_path.display(),
        "persisted Phase 3 scene decomposition entities & cell telemetry to SQLite"
    );
}
