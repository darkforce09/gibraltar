//! Phase 1 `bevy_ecs` schedule: Google Photorealistic 3D Tiles discovery, caching, ECEF-to-UTM
//! alignment, Blender chunk packing, and manifest emission.

mod chunk_systems;
mod fetch_systems;

use std::path::PathBuf;
use std::sync::Arc;

use bevy_ecs::prelude::*;
use gibraltar_cesium::{CesiumClient, CesiumEndpoint, DiscoveryReport, TileDiskCache};
use gibraltar_core::config::{EnvConfig, WorkspacePaths};
use gibraltar_core::coords::CoordinateFrame;
use gibraltar_core::ecs::TileFetchConfig;
use gibraltar_spatial::DemGrid;
use gibraltar_spatial::manifest::AlignedTilesManifest;
use gibraltar_spatial::merge::MergedChunkEntry;
use tokio::runtime::Runtime;
use tracing::info;

use crate::error::{PipelineError, PipelineResult};
use crate::world::chunk_systems::{
    assign_sub_grid_buckets_system, merge_blender_chunks_system, write_manifest_system,
};
use crate::world::fetch_systems::{
    discover_tiles_system, fetch_raw_tiles_system, transform_tiles_system,
};

pub use chunk_systems::rebuild_blender_chunks_offline;

/// Ordered Phase 1 ECS system sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, SystemSet)]
pub enum Phase1Set {
    DiscoverTiles,
    FetchRawTiles,
    TransformTiles,
    AssignSubGridBuckets,
    MergeBlenderChunks,
    WriteManifest,
}

#[derive(Resource)]
pub(super) struct PipelineRuntime {
    pub rt: Arc<Runtime>,
    pub client: CesiumClient,
    pub endpoint: Option<CesiumEndpoint>,
    pub cache: TileDiskCache,
    pub dem_grid: Option<Arc<DemGrid>>,
}

#[derive(Default, Resource)]
pub(super) struct PipelineState {
    pub discovery: Option<DiscoveryReport>,
    pub downloaded_new: usize,
    pub reused_cached: usize,
    pub transformed_count: usize,
    pub blender_chunks: Vec<MergedChunkEntry>,
    pub manifest: Option<AlignedTilesManifest>,
    pub fatal_error: Option<PipelineError>,
}

/// Summary returned by [`run_phase1_fetch`].
#[derive(Debug, Clone)]
pub struct Phase1Summary {
    pub sub_tilesets_fetched: usize,
    pub discovered_tiles: usize,
    pub downloaded_new: usize,
    pub reused_cached: usize,
    pub transformed_count: usize,
    pub blender_chunks_written: usize,
    pub total_vertices: u64,
    pub total_aligned_bytes: u64,
    pub manifest_path: PathBuf,
}

fn load_optional_dem(
    paths: &WorkspacePaths,
    config: &TileFetchConfig,
) -> PipelineResult<Option<Arc<DemGrid>>> {
    if config.land_buffer_m.is_some() && paths.dem_npy.is_file() {
        info!(path = %paths.dem_npy.display(), "loading IGN DEM for land-buffer ocean culling");
        Ok(Some(Arc::new(DemGrid::load_npy(&paths.dem_npy)?)))
    } else {
        Ok(None)
    }
}

/// Runs metadata-only 3D Tileset discovery (no `.glb` downloads) inside a `bevy_ecs` World.
pub fn inspect_tiles(
    paths: WorkspacePaths,
    env: EnvConfig,
    frame: CoordinateFrame,
    config: TileFetchConfig,
) -> PipelineResult<DiscoveryReport> {
    let rt = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|source| PipelineError::RuntimeBuild { source })?,
    );
    let token = env.require_cesium_token()?.clone();
    let client = CesiumClient::new(token)?;
    let cache = TileDiskCache::new(&paths.google_3d_raw_dir);
    let dem_grid = load_optional_dem(&paths, &config)?;

    let mut world = World::new();
    world.insert_resource(paths);
    world.insert_resource(frame);
    world.insert_resource(config);
    world.insert_resource(PipelineRuntime {
        rt,
        client,
        endpoint: None,
        cache,
        dem_grid,
    });
    world.insert_resource(PipelineState::default());

    let mut schedule = Schedule::default();
    schedule.add_systems(discover_tiles_system.in_set(Phase1Set::DiscoverTiles));
    schedule.run(&mut world);

    let mut state = world.remove_resource::<PipelineState>().unwrap_or_default();
    if let Some(err) = state.fatal_error.take() {
        return Err(err);
    }

    Ok(state.discovery.unwrap_or(DiscoveryReport {
        sub_tilesets_fetched: 0,
        nodes_visited: 0,
        nodes_culled: 0,
        tiles: Vec::new(),
        lod_histogram: Vec::new(),
    }))
}

/// Runs the full Phase 1 `bevy_ecs` schedule:
/// `DiscoverTiles -> FetchRawTiles -> TransformTiles -> AssignSubGridBuckets -> MergeBlenderChunks -> WriteManifest`.
pub fn run_phase1_fetch(
    paths: WorkspacePaths,
    env: EnvConfig,
    frame: CoordinateFrame,
    config: TileFetchConfig,
) -> PipelineResult<Phase1Summary> {
    let rt = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|source| PipelineError::RuntimeBuild { source })?,
    );
    let token = env.require_cesium_token()?.clone();
    let client = CesiumClient::new(token)?;
    let cache = TileDiskCache::new(&paths.google_3d_raw_dir);
    let dem_grid = load_optional_dem(&paths, &config)?;
    let manifest_path = paths.aligned_manifest_json.clone();

    let mut world = World::new();
    world.insert_resource(paths);
    world.insert_resource(frame);
    world.insert_resource(config);
    world.insert_resource(PipelineRuntime {
        rt,
        client,
        endpoint: None,
        cache,
        dem_grid,
    });
    world.insert_resource(PipelineState::default());

    let mut schedule = Schedule::default();
    schedule.configure_sets(
        (
            Phase1Set::DiscoverTiles,
            Phase1Set::FetchRawTiles,
            Phase1Set::TransformTiles,
            Phase1Set::AssignSubGridBuckets,
            Phase1Set::MergeBlenderChunks,
            Phase1Set::WriteManifest,
        )
            .chain(),
    );
    schedule.add_systems((
        discover_tiles_system.in_set(Phase1Set::DiscoverTiles),
        fetch_raw_tiles_system.in_set(Phase1Set::FetchRawTiles),
        transform_tiles_system.in_set(Phase1Set::TransformTiles),
        assign_sub_grid_buckets_system.in_set(Phase1Set::AssignSubGridBuckets),
        merge_blender_chunks_system.in_set(Phase1Set::MergeBlenderChunks),
        write_manifest_system.in_set(Phase1Set::WriteManifest),
    ));

    schedule.run(&mut world);

    let mut state = world.remove_resource::<PipelineState>().unwrap_or_default();
    if let Some(err) = state.fatal_error.take() {
        return Err(err);
    }

    let manifest = state.manifest;
    let discovery = state.discovery;

    Ok(Phase1Summary {
        sub_tilesets_fetched: discovery
            .as_ref()
            .map(|d| d.sub_tilesets_fetched)
            .unwrap_or(0),
        discovered_tiles: discovery.as_ref().map(|d| d.tiles.len()).unwrap_or(0),
        downloaded_new: state.downloaded_new,
        reused_cached: state.reused_cached,
        transformed_count: state.transformed_count,
        blender_chunks_written: state.blender_chunks.len(),
        total_vertices: manifest.as_ref().map(|m| m.total_vertices).unwrap_or(0),
        total_aligned_bytes: manifest
            .as_ref()
            .map(|m| m.total_aligned_bytes)
            .unwrap_or(0),
        manifest_path,
    })
}
