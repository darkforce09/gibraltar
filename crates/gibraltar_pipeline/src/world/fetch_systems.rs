//! Phase 1 `bevy_ecs` systems for 3D Tileset discovery, concurrent `.glb` download, and
//! parallel ECEF-to-local-UTM alignment.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bevy_ecs::prelude::*;
use gibraltar_cesium::{LandMaskFn, discover_tiles_in_region};
use gibraltar_core::config::WorkspacePaths;
use gibraltar_core::coords::CoordinateFrame;
use gibraltar_core::ecs::{
    TileAlignedOutput, TileContentUri, TileEcefTransform, TileEstimatedBounds, TileFetchConfig,
    TileGeometricError, TileId, TileRawCache,
};
use gibraltar_spatial::glb::{transform_tile_glb_to_local_utm, write_glb_file};
use rayon::prelude::*;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tracing::info;
use url::Url;

use crate::error::PipelineError;
use crate::world::{PipelineRuntime, PipelineState};

pub(super) fn discover_tiles_system(
    mut commands: Commands,
    frame: Res<CoordinateFrame>,
    config: Res<TileFetchConfig>,
    mut runtime: ResMut<PipelineRuntime>,
    mut state: ResMut<PipelineState>,
) {
    if state.fatal_error.is_some() {
        return;
    }

    let rt = Arc::clone(&runtime.rt);
    let client = runtime.client.clone();

    let endpoint = match rt.block_on(client.resolve_asset_endpoint(config.asset_id)) {
        Ok(ep) => ep,
        Err(err) => {
            state.fatal_error = Some(err.into());
            return;
        }
    };

    let mask_closure: Option<Box<LandMaskFn>> = match (&runtime.dem_grid, config.land_buffer_m) {
        (Some(dem), Some(buffer_m)) if buffer_m > 0.0 => {
            let dem_c = Arc::clone(dem);
            let extent = frame.extent_m;
            Some(Box::new(move |bounds| {
                dem_c.has_land_near_bounds(extent, bounds, buffer_m)
            }))
        }
        _ => None,
    };

    let report = match rt.block_on(discover_tiles_in_region(
        &client,
        &endpoint,
        &frame,
        config.target_bounds,
        config.max_geometric_error,
        config.concurrency,
        mask_closure.as_deref(),
    )) {
        Ok(r) => r,
        Err(err) => {
            state.fatal_error = Some(err.into());
            return;
        }
    };

    runtime.endpoint = Some(endpoint);

    for tile in &report.tiles {
        let mut entity_cmd = commands.spawn((
            TileId(tile.tile_id.clone()),
            TileContentUri {
                raw_uri: tile.raw_uri.clone(),
                resolved_url: tile.resolved_url.to_string(),
            },
            TileGeometricError(tile.geometric_error),
            TileEcefTransform {
                matrix: tile.ecef_transform,
                gltf_up_axis: tile.gltf_up_axis,
            },
        ));
        if let Some(est) = tile.estimated_local_bounds {
            entity_cmd.insert(TileEstimatedBounds(est));
        }
    }

    state.discovery = Some(report);
}

pub(super) fn fetch_raw_tiles_system(
    mut commands: Commands,
    config: Res<TileFetchConfig>,
    runtime: Res<PipelineRuntime>,
    mut state: ResMut<PipelineState>,
    query: Query<(Entity, &TileId, &TileContentUri)>,
) {
    if state.fatal_error.is_some() {
        return;
    }

    let Some(endpoint) = runtime.endpoint.clone() else {
        return;
    };

    if let Err(err) = runtime.cache.ensure_dirs() {
        state.fatal_error = Some(err.into());
        return;
    }

    let mut to_download: Vec<(Entity, String, String)> = Vec::new();
    let mut cached_count = 0usize;

    for (entity, tile_id, uri) in &query {
        match runtime.cache.read_if_cached(&tile_id.0) {
            Ok(Some((path, byte_len))) => {
                cached_count += 1;
                commands.entity(entity).insert(TileRawCache {
                    path,
                    byte_len,
                    was_cached: true,
                });
            }
            Ok(None) => {
                to_download.push((entity, tile_id.0.clone(), uri.resolved_url.clone()));
            }
            Err(err) => {
                state.fatal_error = Some(err.into());
                return;
            }
        }
    }

    state.reused_cached = cached_count;
    let total_to_download = to_download.len();
    info!(
        cached = cached_count,
        to_download = total_to_download,
        "fetching raw Google 3D Tiles"
    );

    if total_to_download == 0 {
        return;
    }

    let client = runtime.client.clone();
    let cache = runtime.cache.clone();
    let concurrency = config.concurrency.max(1);
    let completed = Arc::new(AtomicUsize::new(0));

    let download_result: Result<Vec<(Entity, TileRawCache)>, PipelineError> =
        runtime.rt.block_on(async move {
            let sem = Arc::new(Semaphore::new(concurrency));
            let mut join_set = JoinSet::new();

            for (entity, tile_id, url_str) in to_download {
                let sem_c = Arc::clone(&sem);
                let client_c = client.clone();
                let ep_c = endpoint.clone();
                let cache_c = cache.clone();
                let done_c = Arc::clone(&completed);

                join_set.spawn(async move {
                    let _permit = sem_c.acquire().await;
                    let url = Url::parse(&url_str).map_err(|source| {
                        gibraltar_cesium::CesiumError::InvalidUrl {
                            input: tile_id.clone(),
                            source,
                        }
                    })?;
                    let bytes = client_c.fetch_bytes(&ep_c, &url).await?;
                    let byte_len = bytes.len() as u64;
                    let path = cache_c.write_atomic(&tile_id, &bytes)?;

                    let n = done_c.fetch_add(1, Ordering::Relaxed) + 1;
                    if n.is_multiple_of(200) || n == total_to_download {
                        info!(
                            downloaded = n,
                            total = total_to_download,
                            "download progress"
                        );
                    }

                    Ok::<(Entity, TileRawCache), PipelineError>((
                        entity,
                        TileRawCache {
                            path,
                            byte_len,
                            was_cached: false,
                        },
                    ))
                });
            }

            let mut results = Vec::with_capacity(total_to_download);
            while let Some(joined) = join_set.join_next().await {
                match joined {
                    Ok(Ok(item)) => results.push(item),
                    Ok(Err(err)) => return Err(err),
                    Err(join_err) => {
                        return Err(gibraltar_cesium::CesiumError::UnexpectedEndpoint {
                            reason: format!("download worker panicked: {join_err}"),
                        }
                        .into());
                    }
                }
            }
            Ok(results)
        });

    match download_result {
        Ok(items) => {
            state.downloaded_new = items.len();
            for (entity, raw_cache) in items {
                commands.entity(entity).insert(raw_cache);
            }
        }
        Err(err) => {
            state.fatal_error = Some(err);
        }
    }
}

pub(super) fn transform_tiles_system(
    mut commands: Commands,
    paths: Res<WorkspacePaths>,
    frame: Res<CoordinateFrame>,
    mut state: ResMut<PipelineState>,
    query: Query<(Entity, &TileId, &TileRawCache, &TileEcefTransform)>,
) {
    if state.fatal_error.is_some() {
        return;
    }

    if let Err(source) = std::fs::create_dir_all(&paths.google_3d_aligned_dir) {
        state.fatal_error = Some(PipelineError::Io {
            path: paths.google_3d_aligned_dir.clone(),
            source,
        });
        return;
    }

    let work: Vec<(Entity, String, PathBuf, TileEcefTransform)> = query
        .iter()
        .map(|(e, id, raw, tf)| (e, id.0.clone(), raw.path.clone(), *tf))
        .collect();

    let total = work.len();
    info!(
        tiles = total,
        "transforming raw GLB tiles ECEF -> local EPSG:25830"
    );

    let frame_ref = &*frame;
    let aligned_dir = &paths.google_3d_aligned_dir;

    let outcomes: Result<Vec<(Entity, TileAlignedOutput)>, PipelineError> = work
        .into_par_iter()
        .map(|(entity, tile_id, raw_path, tf)| {
            let raw_bytes = std::fs::read(&raw_path).map_err(|source| PipelineError::Io {
                path: raw_path.clone(),
                source,
            })?;

            let transformed =
                transform_tile_glb_to_local_utm(&raw_bytes, frame_ref, tf.matrix, tf.gltf_up_axis)?;

            let out_path = aligned_dir.join(format!("{tile_id}.glb"));
            write_glb_file(&out_path, &transformed.glb_bytes)?;

            Ok((
                entity,
                TileAlignedOutput {
                    path: out_path,
                    byte_len: transformed.glb_bytes.len() as u64,
                    local_bounds: transformed.local_bounds,
                    uses_draco: transformed.uses_draco,
                    had_cesium_rtc: transformed.had_cesium_rtc,
                    vertex_count: transformed.vertex_count,
                    primitive_count: transformed.primitive_count,
                },
            ))
        })
        .collect();

    match outcomes {
        Ok(items) => {
            state.transformed_count = items.len();
            for (entity, aligned) in items {
                commands.entity(entity).insert(aligned);
            }
        }
        Err(err) => {
            state.fatal_error = Some(err);
        }
    }
}
