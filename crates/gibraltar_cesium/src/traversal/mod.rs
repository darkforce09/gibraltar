//! Concurrent OGC 3D Tileset hierarchy traversal and spatial bounding-volume culling.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gibraltar_core::coords::{CoordinateFrame, LocalBounds};
use gibraltar_core::ecs::GltfUpAxis;
use gibraltar_spatial::tileset::{Refine, TargetRegionEcef, Tile, Tileset};
use glam::DMat4;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tracing::{debug, info};
use url::Url;

use crate::cache::{spatial_tile_id, stable_tile_id};
use crate::client::{CesiumClient, CesiumEndpoint, query_param, redact_url, resolve_tile_url};
use crate::error::{CesiumError, CesiumResult};

/// Optional 2D land-presence predicate tested against tile `LocalBounds` during traversal
/// to cull pure open-ocean branches while retaining 100% of land, cliffs, piers, and coastline.
pub type LandMaskFn = dyn Fn(LocalBounds) -> bool + Send + Sync;

/// A renderable leaf (or ADD-refined) 3D Tile `.glb` discovered inside the target bounding box.
#[derive(Debug, Clone)]
pub struct DiscoveredTile {
    pub tile_id: String,
    pub raw_uri: String,
    pub resolved_url: Url,
    pub geometric_error: f64,
    pub ecef_transform: DMat4,
    pub gltf_up_axis: GltfUpAxis,
    pub estimated_local_bounds: Option<LocalBounds>,
}

#[derive(Debug, Clone)]
pub struct LodBandCount {
    pub label: &'static str,
    pub tile_count: usize,
}

#[derive(Debug, Clone)]
pub struct DiscoveryReport {
    pub sub_tilesets_fetched: usize,
    pub nodes_visited: usize,
    pub nodes_culled: usize,
    pub tiles: Vec<DiscoveredTile>,
    pub lod_histogram: Vec<LodBandCount>,
}

struct SubTilesetTask {
    url: Url,
    parent_transform: DMat4,
    parent_refine: Refine,
    session: Option<String>,
}

/// Traverses the OGC 3D Tileset hierarchy from `endpoint.root_tileset_url`, culling branches
/// outside `target_bounds` and collecting the exact non-overlapping cover at or below
/// `max_geometric_error` (set `0.0` to traverse all the way to the finest leaf LOD).
pub async fn discover_tiles_in_region(
    client: &CesiumClient,
    endpoint: &CesiumEndpoint,
    frame: &CoordinateFrame,
    target_bounds: LocalBounds,
    max_geometric_error: f64,
    concurrency: usize,
    land_mask: Option<&LandMaskFn>,
) -> CesiumResult<DiscoveryReport> {
    let target_region = TargetRegionEcef::from_local_bounds(frame, target_bounds);
    let semaphore = Arc::new(Semaphore::new(concurrency.max(1)));
    let initial_session = query_param(&endpoint.root_tileset_url, "session");

    let mut pending_subtilesets = vec![SubTilesetTask {
        url: endpoint.root_tileset_url.clone(),
        parent_transform: DMat4::IDENTITY,
        parent_refine: Refine::Replace,
        session: initial_session,
    }];

    let mut visited_tileset_ids: HashSet<String> = HashSet::new();
    let mut discovered_by_id: HashMap<String, DiscoveredTile> = HashMap::new();
    let mut sub_tilesets_fetched = 0usize;
    let mut nodes_visited = 0usize;
    let mut nodes_culled = 0usize;

    // Level-by-level concurrent sub-tileset expansion avoids recursive async boxing while keeping
    // network latency fully pipelined.
    while !pending_subtilesets.is_empty() {
        let wave = std::mem::take(&mut pending_subtilesets);
        let mut join_set = JoinSet::new();

        for task in wave {
            let ts_key = stable_tile_id(task.url.as_str());
            if !visited_tileset_ids.insert(ts_key) {
                continue;
            }
            let client_c = client.clone();
            let endpoint_c = endpoint.clone();
            let sem_c = Arc::clone(&semaphore);

            join_set.spawn(async move {
                let _permit = sem_c.acquire().await;
                let bytes = client_c.fetch_bytes(&endpoint_c, &task.url).await?;
                let tileset: Tileset =
                    serde_json::from_slice(&bytes).map_err(|source| CesiumError::TilesetJson {
                        url: redact_url(task.url.as_str()),
                        source,
                    })?;
                Ok::<(SubTilesetTask, Tileset), CesiumError>((task, tileset))
            });
        }

        while let Some(joined) = join_set.join_next().await {
            let (task, tileset) = match joined {
                Ok(res) => res?,
                Err(join_err) => {
                    return Err(CesiumError::UnexpectedEndpoint {
                        reason: format!("sub-tileset worker panicked: {join_err}"),
                    });
                }
            };

            sub_tilesets_fetched += 1;
            if sub_tilesets_fetched.is_multiple_of(25) {
                info!(
                    sub_tilesets_fetched,
                    discovered_tiles = discovered_by_id.len(),
                    "traversing 3D Tileset hierarchy..."
                );
            }

            let up_axis = tileset.asset.parsed_up_axis();
            let mut ctx = WalkContext {
                base_url: &task.url,
                inherited_key: endpoint.google_api_key.as_deref(),
                inherited_session: task.session.as_deref(),
                up_axis,
                frame,
                target_region: &target_region,
                land_mask,
                max_geometric_error,
                pending_subtilesets: &mut pending_subtilesets,
                discovered_by_id: &mut discovered_by_id,
                nodes_visited: &mut nodes_visited,
                nodes_culled: &mut nodes_culled,
            };

            walk_tile(
                &tileset.root,
                task.parent_transform,
                task.parent_refine,
                &mut ctx,
            )?;
        }
    }

    let mut tiles: Vec<DiscoveredTile> = discovered_by_id.into_values().collect();
    tiles.sort_by(|a, b| a.tile_id.cmp(&b.tile_id));

    let lod_histogram = build_lod_histogram(&tiles);

    info!(
        sub_tilesets_fetched,
        nodes_visited,
        nodes_culled,
        leaf_tiles = tiles.len(),
        "3D Tileset traversal complete"
    );

    Ok(DiscoveryReport {
        sub_tilesets_fetched,
        nodes_visited,
        nodes_culled,
        tiles,
        lod_histogram,
    })
}

struct WalkContext<'a> {
    base_url: &'a Url,
    inherited_key: Option<&'a str>,
    inherited_session: Option<&'a str>,
    up_axis: GltfUpAxis,
    frame: &'a CoordinateFrame,
    target_region: &'a TargetRegionEcef,
    land_mask: Option<&'a LandMaskFn>,
    max_geometric_error: f64,
    pending_subtilesets: &'a mut Vec<SubTilesetTask>,
    discovered_by_id: &'a mut HashMap<String, DiscoveredTile>,
    nodes_visited: &'a mut usize,
    nodes_culled: &'a mut usize,
}

fn walk_tile(
    tile: &Tile,
    parent_transform: DMat4,
    parent_refine: Refine,
    ctx: &mut WalkContext<'_>,
) -> CesiumResult<()> {
    *ctx.nodes_visited += 1;
    let world_transform = parent_transform * tile.local_transform();

    if !ctx
        .target_region
        .intersects_bounding_volume(&tile.bounding_volume, world_transform)
    {
        *ctx.nodes_culled += 1;
        return Ok(());
    }

    // Once tiles are down to local scale (<= 2 km across), cull pure open-ocean branches if a
    // DEM land-buffer mask is enabled.
    if let Some(has_land) = ctx.land_mask
        && tile.geometric_error <= 500.0
        && let Some(est) = TargetRegionEcef::estimate_local_bounds(
            ctx.frame,
            &tile.bounding_volume,
            world_transform,
        )
        && !has_land(est)
    {
        *ctx.nodes_culled += 1;
        return Ok(());
    }

    let refine = tile.refine.unwrap_or(parent_refine);
    let uris = tile.content_uris();

    // Separate external sub-tileset references (`.json`) from renderable geometry (`.glb`/`.b3dm`).
    let mut json_uris = Vec::new();
    let mut mesh_uris = Vec::new();
    for uri in uris {
        if is_json_tileset_uri(uri) {
            json_uris.push(uri);
        } else {
            mesh_uris.push(uri);
        }
    }

    // Always expand external sub-tilesets if we need higher detail than this tile's geometricError
    // or if this tile itself has no inline mesh content.
    let should_refine = tile.geometric_error > ctx.max_geometric_error || mesh_uris.is_empty();
    let mut expanded_external = false;

    if should_refine && !json_uris.is_empty() {
        expanded_external = true;
        for uri in json_uris {
            let (resolved, session) =
                resolve_tile_url(ctx.base_url, uri, ctx.inherited_key, ctx.inherited_session)?;
            debug!(sub_tileset = %redact_url(resolved.as_str()), "queuing external sub-tileset");
            ctx.pending_subtilesets.push(SubTilesetTask {
                url: resolved,
                parent_transform: world_transform,
                parent_refine: refine,
                session,
            });
        }
    }

    // Determine whether intersecting children exist when we want to refine inline children.
    let has_children = !tile.children.is_empty();
    if should_refine && has_children {
        if refine == Refine::Add {
            emit_mesh_uris(tile, world_transform, &mesh_uris, ctx)?;
        }

        let mut any_child_intersected = false;
        for child in &tile.children {
            let child_transform = world_transform * child.local_transform();
            if ctx
                .target_region
                .intersects_bounding_volume(&child.bounding_volume, child_transform)
            {
                any_child_intersected = true;
                walk_tile(child, world_transform, refine, ctx)?;
            } else {
                *ctx.nodes_culled += 1;
            }
        }

        // Under REPLACE semantics, if none of the tighter child bounding volumes intersect the
        // target region, this parent only loosely grazed the region and must not be emitted.
        let _ = any_child_intersected;
        return Ok(());
    }

    // If an external sub-tileset was queued under REPLACE semantics, do not also emit this
    // coarse parent tile's mesh.
    if expanded_external && refine == Refine::Replace {
        return Ok(());
    }

    // Leaf tile (or already meets `max_geometric_error` threshold): emit mesh content.
    if !mesh_uris.is_empty() {
        emit_mesh_uris(tile, world_transform, &mesh_uris, ctx)?;
    }

    Ok(())
}

fn emit_mesh_uris(
    tile: &Tile,
    world_transform: DMat4,
    mesh_uris: &[&str],
    ctx: &mut WalkContext<'_>,
) -> CesiumResult<()> {
    let est_bounds =
        TargetRegionEcef::estimate_local_bounds(ctx.frame, &tile.bounding_volume, world_transform);

    for &uri in mesh_uris {
        let (resolved_url, _) =
            resolve_tile_url(ctx.base_url, uri, ctx.inherited_key, ctx.inherited_session)?;
        let tile_id = spatial_tile_id(
            tile.bounding_volume.obb,
            tile.bounding_volume.sphere,
            tile.geometric_error,
            resolved_url.as_str(),
        );
        ctx.discovered_by_id
            .entry(tile_id.clone())
            .or_insert(DiscoveredTile {
                tile_id,
                raw_uri: uri.to_owned(),
                resolved_url,
                geometric_error: tile.geometric_error,
                ecef_transform: world_transform,
                gltf_up_axis: ctx.up_axis,
                estimated_local_bounds: est_bounds,
            });
    }
    Ok(())
}

fn is_json_tileset_uri(uri: &str) -> bool {
    let path_only = uri.split('?').next().unwrap_or(uri);
    path_only.to_ascii_lowercase().ends_with(".json")
}

fn build_lod_histogram(tiles: &[DiscoveredTile]) -> Vec<LodBandCount> {
    let mut b_0_5 = 0usize;
    let mut b_1 = 0usize;
    let mut b_2 = 0usize;
    let mut b_5 = 0usize;
    let mut b_20 = 0usize;
    let mut b_hi = 0usize;

    for t in tiles {
        let g = t.geometric_error;
        if g <= 0.5 {
            b_0_5 += 1;
        } else if g <= 1.0 {
            b_1 += 1;
        } else if g <= 2.0 {
            b_2 += 1;
        } else if g <= 5.0 {
            b_5 += 1;
        } else if g <= 20.0 {
            b_20 += 1;
        } else {
            b_hi += 1;
        }
    }

    vec![
        LodBandCount {
            label: "<= 0.5 m",
            tile_count: b_0_5,
        },
        LodBandCount {
            label: "0.5 - 1.0 m",
            tile_count: b_1,
        },
        LodBandCount {
            label: "1.0 - 2.0 m",
            tile_count: b_2,
        },
        LodBandCount {
            label: "2.0 - 5.0 m",
            tile_count: b_5,
        },
        LodBandCount {
            label: "5.0 - 20.0 m",
            tile_count: b_20,
        },
        LodBandCount {
            label: "> 20.0 m",
            tile_count: b_hi,
        },
    ]
}
