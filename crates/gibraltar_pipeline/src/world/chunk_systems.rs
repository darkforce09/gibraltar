//! Phase 1 `bevy_ecs` systems for HD sub-grid bucketing, single-atlas Blender chunk packing,
//! manifest emission, and offline chunk re-packing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::*;
use gibraltar_core::config::WorkspacePaths;
use gibraltar_core::coords::CoordinateFrame;
use gibraltar_core::ecs::{
    TileAlignedOutput, TileFetchConfig, TileGeometricError, TileId, TileRawCache, TileSubGridBucket,
};
use gibraltar_spatial::manifest::{AlignedTileEntry, AlignedTilesManifest};
use gibraltar_spatial::merge::{
    DEFAULT_ATLAS_MAX_PX, DEFAULT_MAX_TILES_PER_ATLAS, MergedChunkEntry,
    merge_aligned_glbs_to_chunk,
};
use rayon::prelude::*;
use tracing::info;

use crate::error::{PipelineError, PipelineResult};
use crate::world::PipelineState;

const BLENDER_CHUNK_SIZE_M: f64 = 512.0;

struct CellTileRef {
    z: f64,
    x: f64,
    path: PathBuf,
}

type CellTileGroups = BTreeMap<(String, i32, i32), Vec<CellTileRef>>;

pub(super) fn assign_sub_grid_buckets_system(
    mut commands: Commands,
    frame: Res<CoordinateFrame>,
    state: Res<PipelineState>,
    query: Query<(Entity, &TileAlignedOutput)>,
) {
    if state.fatal_error.is_some() {
        return;
    }
    for (entity, aligned) in &query {
        let center = aligned.local_bounds.center();
        let bucket = frame.hd_sub_tile_for_local(center.x, center.y);
        commands.entity(entity).insert(TileSubGridBucket(bucket));
    }
}

pub(super) fn merge_blender_chunks_system(
    paths: Res<WorkspacePaths>,
    mut state: ResMut<PipelineState>,
    query: Query<(&TileAlignedOutput, &TileSubGridBucket)>,
) {
    if state.fatal_error.is_some() {
        return;
    }

    if let Err(source) = std::fs::create_dir_all(&paths.google_3d_blender_chunks_dir) {
        state.fatal_error = Some(PipelineError::Io {
            path: paths.google_3d_blender_chunks_dir.clone(),
            source,
        });
        return;
    }

    let mut groups: CellTileGroups = BTreeMap::new();
    for (aligned, bucket) in &query {
        let bucket_name = bucket
            .0
            .map(|k| k.label())
            .unwrap_or_else(|| "other".to_owned());
        let c = aligned.local_bounds.center();
        let gx = (c.x / BLENDER_CHUNK_SIZE_M).floor() as i32;
        let gy = (c.y / BLENDER_CHUNK_SIZE_M).floor() as i32;
        groups
            .entry((bucket_name, gx, gy))
            .or_default()
            .push(CellTileRef {
                z: c.z,
                x: c.x,
                path: aligned.path.clone(),
            });
    }

    let chunk_jobs = build_split_chunk_jobs(
        groups,
        &paths.google_3d_blender_chunks_dir,
        DEFAULT_MAX_TILES_PER_ATLAS,
    );

    info!(
        chunks = chunk_jobs.len(),
        max_tiles_per_atlas = DEFAULT_MAX_TILES_PER_ATLAS,
        atlas_px = DEFAULT_ATLAS_MAX_PX,
        "merging aligned tiles into native-resolution spatial GLB chunks for Blender"
    );

    let merged_res: Result<Vec<Option<MergedChunkEntry>>, PipelineError> = chunk_jobs
        .into_par_iter()
        .map(|(chunk_id, bucket_name, tile_paths, out_path)| {
            Ok(merge_aligned_glbs_to_chunk(
                &chunk_id,
                &bucket_name,
                &tile_paths,
                &out_path,
                DEFAULT_ATLAS_MAX_PX,
            )?)
        })
        .collect();

    match merged_res {
        Ok(items) => {
            let mut chunks: Vec<MergedChunkEntry> = items.into_iter().flatten().collect();
            chunks.sort_by(|a, b| a.chunk_id.cmp(&b.chunk_id));
            info!(
                chunks_written = chunks.len(),
                "merged spatial GLB chunks ready for Blender"
            );
            state.blender_chunks = chunks;
        }
        Err(err) => {
            state.fatal_error = Some(err);
        }
    }
}

pub(super) fn write_manifest_system(
    paths: Res<WorkspacePaths>,
    frame: Res<CoordinateFrame>,
    config: Res<TileFetchConfig>,
    mut state: ResMut<PipelineState>,
    query: Query<(
        &TileId,
        &TileRawCache,
        &TileAlignedOutput,
        &TileSubGridBucket,
        &TileGeometricError,
    )>,
) {
    if state.fatal_error.is_some() {
        return;
    }

    let mut entries: Vec<AlignedTileEntry> = query
        .iter()
        .map(|(id, raw, aligned, bucket, geo_err)| {
            let sub_tile_bucket = bucket
                .0
                .map(|k| k.label())
                .unwrap_or_else(|| "other".to_owned());
            AlignedTileEntry {
                tile_id: id.0.clone(),
                aligned_glb_path: aligned.path.to_string_lossy().into_owned(),
                raw_glb_path: raw.path.to_string_lossy().into_owned(),
                sub_tile_bucket,
                geometric_error: geo_err.0,
                local_bounds: aligned.local_bounds,
                vertex_count: aligned.vertex_count,
                primitive_count: aligned.primitive_count,
                uses_draco: aligned.uses_draco,
                had_cesium_rtc: aligned.had_cesium_rtc,
                aligned_bytes: aligned.byte_len,
            }
        })
        .collect();

    entries.sort_by(|a, b| a.tile_id.cmp(&b.tile_id));

    let manifest = AlignedTilesManifest::new(
        config.asset_id,
        &frame,
        config.target_bounds,
        config.max_geometric_error,
        entries,
        state.blender_chunks.clone(),
    );

    if let Err(err) = manifest.write_to_path(&paths.aligned_manifest_json) {
        state.fatal_error = Some(err.into());
        return;
    }

    info!(
        path = %paths.aligned_manifest_json.display(),
        tiles = manifest.tile_count,
        chunks = manifest.blender_chunks.len(),
        total_vertices = manifest.total_vertices,
        "wrote aligned tiles manifest"
    );

    state.manifest = Some(manifest);
}

fn build_split_chunk_jobs(
    groups: CellTileGroups,
    out_dir: &Path,
    max_tiles_per_atlas: usize,
) -> Vec<(String, String, Vec<PathBuf>, PathBuf)> {
    let cap = max_tiles_per_atlas.max(1);
    let mut jobs = Vec::new();
    for ((bucket_name, gx, gy), mut items) in groups {
        items.sort_by(|a, b| {
            a.z.total_cmp(&b.z)
                .then_with(|| a.x.total_cmp(&b.x))
                .then_with(|| a.path.cmp(&b.path))
        });
        let total_parts = items.len().div_ceil(cap);
        for (part_idx, chunk) in items.chunks(cap).enumerate() {
            let chunk_id = if total_parts == 1 {
                format!("{bucket_name}_c{gx}_{gy}")
            } else {
                format!("{bucket_name}_c{gx}_{gy}_p{part_idx}")
            };
            let paths: Vec<PathBuf> = chunk.iter().map(|t| t.path.clone()).collect();
            let out_path = out_dir.join(format!("{chunk_id}.glb"));
            jobs.push((chunk_id, bucket_name.clone(), paths, out_path));
        }
    }
    jobs
}

/// Offline re-merge of already-aligned `.glb` tiles listed in `tiles_manifest.json` into
/// native-resolution rectangular-slot single-atlas spatial chunks for Blender.
pub fn rebuild_blender_chunks_offline(
    paths: &WorkspacePaths,
    atlas_px: u32,
    max_tiles_per_atlas: usize,
) -> PipelineResult<Vec<MergedChunkEntry>> {
    let mut manifest = AlignedTilesManifest::read_from_path(&paths.aligned_manifest_json)?;

    if paths.google_3d_blender_chunks_dir.is_dir() {
        let _ = std::fs::remove_dir_all(&paths.google_3d_blender_chunks_dir);
    }
    std::fs::create_dir_all(&paths.google_3d_blender_chunks_dir).map_err(|source| {
        PipelineError::Io {
            path: paths.google_3d_blender_chunks_dir.clone(),
            source,
        }
    })?;

    let mut groups: CellTileGroups = BTreeMap::new();
    for entry in &manifest.tiles {
        let c = entry.local_bounds.center();
        let gx = (c.x / BLENDER_CHUNK_SIZE_M).floor() as i32;
        let gy = (c.y / BLENDER_CHUNK_SIZE_M).floor() as i32;
        groups
            .entry((entry.sub_tile_bucket.clone(), gx, gy))
            .or_default()
            .push(CellTileRef {
                z: c.z,
                x: c.x,
                path: PathBuf::from(&entry.aligned_glb_path),
            });
    }

    let jobs = build_split_chunk_jobs(
        groups,
        &paths.google_3d_blender_chunks_dir,
        max_tiles_per_atlas,
    );

    info!(
        chunks = jobs.len(),
        atlas_px,
        max_tiles_per_atlas,
        "offline packing aligned tiles into native 256x512 rectangular-slot GLB chunks"
    );

    let merged_res: Result<Vec<Option<MergedChunkEntry>>, PipelineError> = jobs
        .into_par_iter()
        .map(|(chunk_id, bucket_name, tile_paths, out_path)| {
            Ok(merge_aligned_glbs_to_chunk(
                &chunk_id,
                &bucket_name,
                &tile_paths,
                &out_path,
                atlas_px,
            )?)
        })
        .collect();

    let mut chunks: Vec<MergedChunkEntry> = merged_res?.into_iter().flatten().collect();
    chunks.sort_by(|a, b| a.chunk_id.cmp(&b.chunk_id));

    manifest.blender_chunks = chunks.clone();
    manifest.write_to_path(&paths.aligned_manifest_json)?;

    info!(
        chunks_written = chunks.len(),
        "updated tiles_manifest.json with single-atlas chunks"
    );

    Ok(chunks)
}
