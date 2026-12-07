//! Per-cell Phase 3 scene decomposition worker: loads context entities from SQLite,
//! decomposes photogrammetry meshes, writes cliff/ground `.glb` chunks, and maps rows.

use geo::MultiPolygon;
use geo::algorithm::buffer::Buffer;
use gibraltar_core::config::WorkspacePaths;
use gibraltar_core::coords::CoordinateFrame;
use gibraltar_core::ecs::{CanonicalEntityId, CellKey, EntityKind, IdAuthority, MatchTier};
use gibraltar_db::{
    EntityRow, GeometryBlob, GeometryType, ProceduralEntityRow, ProvenanceRow,
    SceneDecompositionCellRow, WorldRegistry,
};
use gibraltar_spatial::{
    CellDecomposeOutput, DecodedTileMesh, DemGrid, LinearInfraInput, RoadLineInput, VegPriorKind,
    VegPriorPolygon, decompose_cell, linear_infra_spec, rings_to_geo_polygon,
    road_class_half_width_m,
};
use rstar::{AABB, RTree};
use serde_json::json;
use tracing::warn;

use crate::error::{PipelineError, PipelineResult};
use crate::phase3::IndexedAlignedTile;
use crate::phase3::decompose::{CellPersistBundle, SceneDecomposeConfig};

pub(super) fn process_single_decompose_cell(
    cell: CellKey,
    paths: &WorkspacePaths,
    frame: &CoordinateFrame,
    config: &SceneDecomposeConfig,
    tile_rtree: &RTree<IndexedAlignedTile>,
    dem: &DemGrid,
) -> PipelineResult<Option<CellPersistBundle>> {
    let tile_query_bounds = cell.bounds_local(4.0);
    let query_env = AABB::from_corners(
        [tile_query_bounds.min_x, tile_query_bounds.min_y],
        [tile_query_bounds.max_x, tile_query_bounds.max_y],
    );

    let mut decoded_tiles: Vec<DecodedTileMesh> = Vec::new();
    for entry in tile_rtree.locate_in_envelope_intersecting(query_env) {
        match DecodedTileMesh::load_aligned_glb(&entry.tile_id, &entry.path) {
            Ok(tm) => decoded_tiles.push(tm),
            Err(err) => {
                warn!(tile = %entry.tile_id, error = %err, "failed loading tile in decomposition");
            }
        }
    }
    if decoded_tiles.is_empty() {
        return Ok(None);
    }

    let reg = WorldRegistry::open(&paths.world_db_path)?;
    let ctx_bounds = cell.bounds_local(32.0);
    let ctx_entities = reg.load_entities_in_bbox(
        ctx_bounds,
        &[
            EntityKind::Building,
            EntityKind::BuildingPart,
            EntityKind::RoadSegment,
            EntityKind::LandCover,
            EntityKind::LandUse,
            EntityKind::Infrastructure,
        ],
    )?;

    let mut building_polys: Vec<MultiPolygon<f64>> = Vec::new();
    let mut roads: Vec<RoadLineInput> = Vec::new();
    let mut veg_priors: Vec<VegPriorPolygon> = Vec::new();
    let mut infra_lines: Vec<LinearInfraInput> = Vec::new();

    for e in ctx_entities {
        match e.kind {
            EntityKind::Building | EntityKind::BuildingPart => {
                if let Some(poly) = entity_blob_to_polygon(&e) {
                    building_polys.push(poly.buffer(0.8));
                }
            }
            EntityKind::RoadSegment => {
                if e.geometry.geom_type == GeometryType::LineString2D
                    && let Some(pts) = e.geometry.rings.first()
                    && let Some(cls) = e.class.as_deref()
                    && let Some(hw) = road_class_half_width_m(cls)
                {
                    roads.push(RoadLineInput {
                        class: cls.to_owned(),
                        half_width_m: hw,
                        points: pts.clone(),
                    });
                }
            }
            EntityKind::LandCover => {
                let kind_tag = match e.subtype.as_deref() {
                    Some("forest") => Some(VegPriorKind::Forest),
                    Some("shrub") => Some(VegPriorKind::Shrub),
                    Some("grass") => Some(VegPriorKind::GrassOrMeadow),
                    _ => None,
                };
                if let Some(tag) = kind_tag
                    && let Some(poly) = entity_blob_to_polygon(&e)
                {
                    veg_priors.push(VegPriorPolygon {
                        kind_tag: tag,
                        poly,
                    });
                }
            }
            EntityKind::LandUse => {
                let kind_tag = match e.class.as_deref() {
                    Some("park" | "garden" | "cemetery" | "flowerbed" | "recreation_ground") => {
                        Some(VegPriorKind::ParkOrGarden)
                    }
                    Some("meadow" | "grass") => Some(VegPriorKind::GrassOrMeadow),
                    _ => None,
                };
                if let Some(tag) = kind_tag
                    && let Some(poly) = entity_blob_to_polygon(&e)
                {
                    veg_priors.push(VegPriorPolygon {
                        kind_tag: tag,
                        poly,
                    });
                }
            }
            EntityKind::Infrastructure => {
                if e.geometry.geom_type == GeometryType::LineString2D
                    && let Some(pts) = e.geometry.rings.first()
                    && let Some(cls) = e.class.as_deref()
                    && linear_infra_spec(cls).is_some()
                {
                    infra_lines.push(LinearInfraInput {
                        entity_id_bytes: *e.entity_id.as_bytes(),
                        id_str: e.entity_id.0.to_string(),
                        class: cls.to_owned(),
                        subtype: e.subtype.clone(),
                        name: e.name.clone(),
                        points: pts.clone(),
                    });
                }
            }
            _ => {}
        }
    }

    let tile_refs: Vec<&DecodedTileMesh> = decoded_tiles.iter().collect();
    let out: CellDecomposeOutput = decompose_cell(
        cell,
        &tile_refs,
        &building_polys,
        &roads,
        &veg_priors,
        &infra_lines,
        dem,
        frame.extent_m,
        &config.decompose,
    )?;

    let cell_label = cell.folder_name();
    let mut entities: Vec<ProceduralEntityRow> = Vec::new();
    let mut provenance: Vec<ProvenanceRow> = Vec::new();

    let mut trees_count = 0usize;
    let mut shrubs_count = 0usize;
    for t in &out.trees {
        let x_cm = (t.x * 100.0).round() as i64;
        let y_cm = (t.y * 100.0).round() as i64;
        let tag = if t.is_shrub { "shrub" } else { "tree" };
        let id = CanonicalEntityId::mint_procedural(tag, x_cm, y_cm);
        if t.is_shrub {
            shrubs_count += 1;
        } else {
            trees_count += 1;
        }
        let diam = t.crown_radius_m * 2.0;
        let area = std::f64::consts::PI * t.crown_radius_m * t.crown_radius_m;
        let tags_json = json!({
            "crown_radius_m": (t.crown_radius_m * 100.0).round() / 100.0,
            "mean_greenness": (t.mean_greenness * 1000.0).round() / 1000.0,
            "source_cell": cell_label,
        })
        .to_string();

        entities.push(ProceduralEntityRow {
            entity: EntityRow {
                entity_id: id,
                authority: IdAuthority::ProceduralVegetation,
                kind: EntityKind::Tree,
                cell_id: cell,
                parent_id: None,
                name: None,
                class: Some(t.biome_class.clone()),
                subtype: Some(tag.to_owned()),
                district: None,
                min_x: t.x - t.crown_radius_m,
                min_y: t.y - t.crown_radius_m,
                max_x: t.x + t.crown_radius_m,
                max_y: t.y + t.crown_radius_m,
                centroid_x: t.x,
                centroid_y: t.y,
                area_m2: area,
                height_m: Some(t.canopy_height_m),
                min_height_m: None,
                num_floors: None,
                roof_shape: None,
                roof_color: None,
                facade_color: None,
                obb_yaw_deg: None,
                obb_width_m: Some(diam),
                obb_length_m: Some(diam),
                tags_json,
                geometry: GeometryBlob::point(t.x, t.y),
            },
            ground_z_m: Some(t.ground_z_m),
        });
        provenance.push(ProvenanceRow {
            entity_id: id,
            dataset: "Phase3_PhotogrammetryCHM".to_owned(),
            record_id: format!("{cell_label}:{tag}:{x_cm}:{y_cm}"),
            match_tier: MatchTier::FallbackMinted,
            iou: None,
        });
    }

    let infra_count = out.infra_segments.len();
    for seg in &out.infra_segments {
        let x_cm = (seg.mid_x * 100.0).round() as i64;
        let y_cm = (seg.mid_y * 100.0).round() as i64;
        let tag = format!("infra:{}:{}", seg.class, seg.segment_idx);
        let id = CanonicalEntityId::mint_procedural(&tag, x_cm, y_cm);
        let parent = CanonicalEntityId::from_bytes(seg.parent_entity_id_bytes);
        let tags_json = json!({
            "segment_idx": seg.segment_idx,
            "pitch_deg": (seg.pitch_deg * 100.0).round() / 100.0,
            "start_z_m": (seg.start_z * 100.0).round() / 100.0,
            "end_z_m": (seg.end_z * 100.0).round() / 100.0,
            "archetype_hint": seg.archetype_hint,
        })
        .to_string();

        entities.push(ProceduralEntityRow {
            entity: EntityRow {
                entity_id: id,
                authority: IdAuthority::ProceduralProp,
                kind: EntityKind::Prop,
                cell_id: cell,
                parent_id: Some(parent),
                name: None,
                class: Some(seg.class.clone()),
                subtype: seg.subtype.clone(),
                district: None,
                min_x: seg.start_x.min(seg.end_x),
                min_y: seg.start_y.min(seg.end_y),
                max_x: seg.start_x.max(seg.end_x),
                max_y: seg.start_y.max(seg.end_y),
                centroid_x: seg.mid_x,
                centroid_y: seg.mid_y,
                area_m2: seg.length_m * seg.width_m,
                height_m: Some(seg.measured_height_m),
                min_height_m: None,
                num_floors: None,
                roof_shape: None,
                roof_color: None,
                facade_color: None,
                obb_yaw_deg: Some(seg.yaw_deg),
                obb_width_m: Some(seg.width_m),
                obb_length_m: Some(seg.length_m),
                tags_json,
                geometry: GeometryBlob::linestring(vec![
                    [seg.start_x, seg.start_y],
                    [seg.end_x, seg.end_y],
                ]),
            },
            ground_z_m: Some(seg.mid_z),
        });
        provenance.push(ProvenanceRow {
            entity_id: id,
            dataset: "Phase3_LinearInfra".to_owned(),
            record_id: format!("{}:{}", seg.parent_id_str, seg.segment_idx),
            match_tier: MatchTier::FallbackMinted,
            iou: None,
        });
    }

    let mut first_cliff_rel: Option<String> = None;
    let cliff_chunks_written = out.cliff_chunks.len();
    for chunk in &out.cliff_chunks {
        let stem = if out.cliff_chunks.len() > 1 {
            format!("cliff_{cell_label}_p{}", chunk.part_index)
        } else {
            format!("cliff_{cell_label}")
        };
        let glb_path = paths.phase3_cliffs_dir.join(format!("{stem}.glb"));
        let meta_path = paths.phase3_cliffs_dir.join(format!("{stem}.meta.json"));
        std::fs::write(&glb_path, &chunk.packed.glb_bytes).map_err(|source| PipelineError::Io {
            path: glb_path.clone(),
            source,
        })?;
        let rel_glb = glb_path
            .strip_prefix(&paths.root)
            .unwrap_or(&glb_path)
            .to_string_lossy()
            .into_owned();
        if first_cliff_rel.is_none() {
            first_cliff_rel = Some(rel_glb.clone());
        }

        let meta_val = json!({
            "chunk_id": stem,
            "cell": cell_label,
            "world_origin_zup": chunk.world_origin_zup,
            "world_bounds": chunk.world_bounds,
            "triangle_count": chunk.packed.triangle_count,
            "vertex_count": chunk.packed.vertex_count,
            "surface_area_m2": chunk.surface_area_m2,
            "max_slope_deg": chunk.max_slope_deg,
            "atlas_width": chunk.packed.atlas_width,
            "atlas_height": chunk.packed.atlas_height,
            "glb_path": rel_glb,
        });
        let meta_bytes = serde_json::to_vec_pretty(&meta_val).map_err(|e| PipelineError::Io {
            path: meta_path.clone(),
            source: std::io::Error::other(e.to_string()),
        })?;
        std::fs::write(&meta_path, meta_bytes).map_err(|source| PipelineError::Io {
            path: meta_path.clone(),
            source,
        })?;

        let b = chunk.world_bounds;
        let x_cm = (chunk.world_origin_zup[0] * 100.0).round() as i64;
        let y_cm = (chunk.world_origin_zup[1] * 100.0).round() as i64;
        let id = CanonicalEntityId::mint_procedural(&stem, x_cm, y_cm);
        entities.push(ProceduralEntityRow {
            entity: EntityRow {
                entity_id: id,
                authority: IdAuthority::ProceduralProp,
                kind: EntityKind::CliffMesh,
                cell_id: cell,
                parent_id: None,
                name: Some(stem.clone()),
                class: Some("rock_cliff_55deg".to_owned()),
                subtype: Some("limestone_cliff".to_owned()),
                district: None,
                min_x: b.min_x,
                min_y: b.min_y,
                max_x: b.max_x,
                max_y: b.max_y,
                centroid_x: chunk.world_origin_zup[0],
                centroid_y: chunk.world_origin_zup[1],
                area_m2: chunk.surface_area_m2,
                height_m: Some((b.max_z - b.min_z).max(0.0)),
                min_height_m: None,
                num_floors: None,
                roof_shape: None,
                roof_color: None,
                facade_color: None,
                obb_yaw_deg: Some(0.0),
                obb_width_m: Some(b.max_y - b.min_y),
                obb_length_m: Some(b.max_x - b.min_x),
                tags_json: meta_val.to_string(),
                geometry: GeometryBlob::polygon(
                    vec![
                        [b.min_x, b.min_y],
                        [b.max_x, b.min_y],
                        [b.max_x, b.max_y],
                        [b.min_x, b.max_y],
                        [b.min_x, b.min_y],
                    ],
                    Vec::new(),
                ),
            },
            ground_z_m: Some(b.min_z),
        });
        provenance.push(ProvenanceRow {
            entity_id: id,
            dataset: "Phase3_CliffIsolation".to_owned(),
            record_id: stem,
            match_tier: MatchTier::FallbackMinted,
            iou: None,
        });
    }

    let mut first_bg_rel: Option<String> = None;
    let bare_ground_chunks_written = out.bare_ground_chunks.len();
    for chunk in &out.bare_ground_chunks {
        let stem = if out.bare_ground_chunks.len() > 1 {
            format!("ground_{cell_label}_p{}", chunk.part_index)
        } else {
            format!("ground_{cell_label}")
        };
        let glb_path = paths.phase3_bare_ground_dir.join(format!("{stem}.glb"));
        std::fs::write(&glb_path, &chunk.packed.glb_bytes).map_err(|source| PipelineError::Io {
            path: glb_path.clone(),
            source,
        })?;
        if first_bg_rel.is_none() {
            first_bg_rel = Some(
                glb_path
                    .strip_prefix(&paths.root)
                    .unwrap_or(&glb_path)
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }

    let cell_row = SceneDecompositionCellRow {
        cell_id: cell,
        source_tile_count: out.source_tile_count,
        total_source_tris: out.total_source_tris,
        building_tris: out.building_tris,
        vehicle_tris_stripped: out.vehicle_tris_stripped,
        vehicle_clusters: out.vehicle_clusters,
        vegetation_tris: out.vegetation_tris,
        tree_clusters: trees_count as u32,
        shrub_clusters: shrubs_count as u32,
        infra_segments: infra_count as u32,
        cliff_tris: out.cliff_tris,
        cliff_area_m2: out.cliff_area_m2,
        cliff_glb_path: first_cliff_rel,
        bare_ground_tris: out.bare_ground_tris,
        bare_ground_dem_median_delta_m: out.bare_ground_dem_median_delta_m,
        bare_ground_glb_path: first_bg_rel,
    };

    Ok(Some(CellPersistBundle {
        cell,
        cell_row,
        entities,
        provenance,
        cliff_chunks_written,
        bare_ground_chunks_written,
        trees_count,
        shrubs_count,
        infra_count,
    }))
}

fn entity_blob_to_polygon(e: &EntityRow) -> Option<geo::Polygon<f64>> {
    if !matches!(
        e.geometry.geom_type,
        GeometryType::Polygon2D | GeometryType::MultiPolygon2D
    ) || e.geometry.rings.is_empty()
    {
        return None;
    }
    let outer = &e.geometry.rings[0];
    let holes = if e.geometry.geom_type == GeometryType::Polygon2D && e.geometry.rings.len() > 1 {
        &e.geometry.rings[1..]
    } else {
        &[]
    };
    rings_to_geo_polygon(outer, holes)
}
