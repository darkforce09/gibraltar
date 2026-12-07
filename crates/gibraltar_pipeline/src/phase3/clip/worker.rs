//! Per-cell building clipping worker executed on bounded Rayon worker pools.

use std::sync::atomic::{AtomicUsize, Ordering};

use gibraltar_core::config::WorkspacePaths;
use gibraltar_core::coords::CoordinateFrame;
use gibraltar_db::{BuildingExtractionRow, EntityRow, GeometryType};
use gibraltar_spatial::{
    BuildingClipInput, DecodedTileMesh, DemGrid, PolygonPartRings, clip_building_from_tiles,
};
use rstar::{AABB, RTree};
use tracing::warn;

use crate::error::{PipelineError, PipelineResult};
use crate::phase3::IndexedAlignedTile;
use crate::phase3::clip::{BuildingClipConfig, PlannedCellWork};

pub(super) struct CellClipResult {
    pub extractions: Vec<BuildingExtractionRow>,
    pub skipped_cached: usize,
    pub empty_overlap: usize,
}

pub(super) fn process_single_building_cell(
    work: &PlannedCellWork,
    paths: &WorkspacePaths,
    frame: &CoordinateFrame,
    config: &BuildingClipConfig,
    tile_rtree: &RTree<IndexedAlignedTile>,
    dem: &DemGrid,
    done_bldgs: &AtomicUsize,
) -> PipelineResult<CellClipResult> {
    let cell_label = work.cell.folder_name();
    let cell_dir = paths.building_cell_dir(&cell_label);
    std::fs::create_dir_all(&cell_dir).map_err(|source| PipelineError::Io {
        path: cell_dir.clone(),
        source,
    })?;

    let mut to_clip: Vec<&EntityRow> = Vec::with_capacity(work.buildings.len());
    let mut skipped_cached = 0usize;

    for b in &work.buildings {
        let id_str = b.entity_id.0.to_string();
        let glb_path = paths.building_glb_path(&cell_label, &id_str);
        let meta_path = paths.building_meta_path(&cell_label, &id_str);
        if !config.force && glb_path.is_file() && meta_path.is_file() {
            skipped_cached += 1;
            done_bldgs.fetch_add(1, Ordering::Relaxed);
            continue;
        }
        to_clip.push(b);
    }

    if to_clip.is_empty() {
        return Ok(CellClipResult {
            extractions: Vec::new(),
            skipped_cached,
            empty_overlap: 0,
        });
    }

    let mut u_min_x = f64::INFINITY;
    let mut u_min_y = f64::INFINITY;
    let mut u_max_x = f64::NEG_INFINITY;
    let mut u_max_y = f64::NEG_INFINITY;
    let pad = config.buffer_m + 2.0;

    for b in &to_clip {
        u_min_x = u_min_x.min(b.min_x - pad);
        u_min_y = u_min_y.min(b.min_y - pad);
        u_max_x = u_max_x.max(b.max_x + pad);
        u_max_y = u_max_y.max(b.max_y + pad);
        if let Some(parts) = work.parts_by_parent.get(&b.entity_id) {
            for p in parts {
                u_min_x = u_min_x.min(p.min_x - pad);
                u_min_y = u_min_y.min(p.min_y - pad);
                u_max_x = u_max_x.max(p.max_x + pad);
                u_max_y = u_max_y.max(p.max_y + pad);
            }
        }
    }

    let query_env = AABB::from_corners([u_min_x, u_min_y], [u_max_x, u_max_y]);
    let mut decoded_tiles: Vec<DecodedTileMesh> = Vec::new();
    for entry in tile_rtree.locate_in_envelope_intersecting(query_env) {
        match DecodedTileMesh::load_aligned_glb(&entry.tile_id, &entry.path) {
            Ok(tm) => decoded_tiles.push(tm),
            Err(err) => {
                warn!(tile = %entry.tile_id, error = %err, "failed to load aligned GLB tile");
            }
        }
    }

    let tile_refs: Vec<&DecodedTileMesh> = decoded_tiles.iter().collect();
    let mut extractions = Vec::with_capacity(to_clip.len());
    let mut empty_overlap = 0usize;

    for b in to_clip {
        let id_str = b.entity_id.0.to_string();
        if !matches!(
            b.geometry.geom_type,
            GeometryType::Polygon2D | GeometryType::MultiPolygon2D
        ) || b.geometry.rings.is_empty()
        {
            empty_overlap += 1;
            done_bldgs.fetch_add(1, Ordering::Relaxed);
            continue;
        }

        let outer_ring = &b.geometry.rings[0];
        let holes = if b.geometry.geom_type == GeometryType::Polygon2D && b.geometry.rings.len() > 1
        {
            &b.geometry.rings[1..]
        } else {
            &[]
        };

        let mut extra_parts: Vec<PolygonPartRings> = Vec::new();
        if b.geometry.geom_type == GeometryType::MultiPolygon2D && b.geometry.rings.len() > 1 {
            for ring in &b.geometry.rings[1..] {
                extra_parts.push((ring.clone(), Vec::new()));
            }
        }
        if let Some(parts) = work.parts_by_parent.get(&b.entity_id) {
            for p in parts {
                if !p.geometry.rings.is_empty() {
                    let p_holes = if p.geometry.geom_type == GeometryType::Polygon2D
                        && p.geometry.rings.len() > 1
                    {
                        p.geometry.rings[1..].to_vec()
                    } else {
                        Vec::new()
                    };
                    extra_parts.push((p.geometry.rings[0].clone(), p_holes));
                }
            }
        }

        let clip_input = BuildingClipInput {
            gers_id: &id_str,
            name: b.name.as_deref(),
            class: b.class.as_deref(),
            subtype: b.subtype.as_deref(),
            outer_ring,
            holes,
            extra_parts: &extra_parts,
            obb_yaw_deg: b.obb_yaw_deg.unwrap_or(0.0),
            obb_width_m: b.obb_width_m.unwrap_or((b.max_y - b.min_y).max(1.0)),
            obb_length_m: b.obb_length_m.unwrap_or((b.max_x - b.min_x).max(1.0)),
            buffer_m: config.buffer_m,
            atlas_max_px: config.atlas_max_px,
        };

        let Some(clipped) = clip_building_from_tiles(&clip_input, &tile_refs, dem, frame.extent_m)?
        else {
            empty_overlap += 1;
            done_bldgs.fetch_add(1, Ordering::Relaxed);
            continue;
        };

        let glb_path = paths.building_glb_path(&cell_label, &id_str);
        let meta_path = paths.building_meta_path(&cell_label, &id_str);

        std::fs::write(&glb_path, &clipped.glb_bytes).map_err(|source| PipelineError::Io {
            path: glb_path.clone(),
            source,
        })?;
        let meta_json =
            serde_json::to_vec_pretty(&clipped.sidecar).map_err(|e| PipelineError::Io {
                path: meta_path.clone(),
                source: std::io::Error::other(format!("sidecar JSON serialize error: {e}")),
            })?;
        std::fs::write(&meta_path, meta_json).map_err(|source| PipelineError::Io {
            path: meta_path.clone(),
            source,
        })?;

        let wt = clipped.sidecar.world_transform;
        let h = clipped.sidecar.heights;
        let glb_rel = glb_path
            .strip_prefix(&paths.root)
            .unwrap_or(&glb_path)
            .to_string_lossy()
            .into_owned();
        let meta_rel = meta_path
            .strip_prefix(&paths.root)
            .unwrap_or(&meta_path)
            .to_string_lossy()
            .into_owned();

        extractions.push(BuildingExtractionRow {
            entity_id: b.entity_id,
            glb_path: glb_rel,
            meta_path: meta_rel,
            obb_cx: wt.obb_cx,
            obb_cy: wt.obb_cy,
            ground_z_m: wt.ground_z_m,
            yaw_deg: wt.yaw_deg,
            dem_min_z_m: h.dem_min_z_m,
            dem_max_z_m: h.dem_max_z_m,
            photo_base_z_m: h.photo_base_z_m,
            photo_eave_z_m: h.photo_eave_z_m,
            photo_roof_z_m: h.photo_roof_z_m,
            photo_max_z_m: h.photo_max_z_m,
            photo_roof_height_m: h.photo_roof_height_m,
            photo_eave_height_m: h.photo_eave_height_m,
            triangle_count: clipped.sidecar.triangle_count,
            vertex_count: clipped.sidecar.vertex_count,
            source_tile_count: clipped.sidecar.source_tile_count,
            atlas_width: clipped.sidecar.atlas_width,
            atlas_height: clipped.sidecar.atlas_height,
            glb_bytes: clipped.glb_bytes.len() as u64,
            buffer_m: config.buffer_m,
        });

        done_bldgs.fetch_add(1, Ordering::Relaxed);
    }

    Ok(CellClipResult {
        extractions,
        skipped_cached,
        empty_overlap,
    })
}
