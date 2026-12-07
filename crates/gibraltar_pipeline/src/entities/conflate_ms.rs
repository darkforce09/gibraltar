//! Phase 2 ECS systems for Microsoft Global ML Building Footprints conflation and
//! spatial `building_part` -> parent building resolution.

use std::collections::HashMap;

use bevy_ecs::prelude::*;
use geo::Polygon;
use gibraltar_core::ecs::{CanonicalEntityId, CellKey, EntityKind, IdAuthority, MatchTier};
use gibraltar_db::{EntityRow, ProvenanceRow};
use gibraltar_ingest::LocalGeom2D;
use rstar::AABB;
use serde_json::json;
use tracing::info;

use crate::entities::geom::{analyze_local_geom, polygon_overlap_metrics};
use crate::entities::{
    CanonicalEntityComponent, ConflationIndices, ConflationInputs, ConflationState, IndexedBuilding,
};

const MS_MIN_NEW_AREA_M2: f64 = 12.0;

pub(super) fn conflate_microsoft_buildings_system(
    mut commands: Commands,
    inputs: Res<ConflationInputs>,
    mut indices: ResMut<ConflationIndices>,
    mut state: ResMut<ConflationState>,
    mut query: Query<&mut CanonicalEntityComponent>,
) {
    let mut recovered_new = 0usize;

    for ms in &inputs.ms_buildings {
        let local_geom = LocalGeom2D::Polygon {
            outer: ms.outer_ring.clone(),
            holes: Vec::new(),
        };
        let Some(metrics) = analyze_local_geom(&local_geom) else {
            continue;
        };
        let Some(ms_poly) = metrics.geo_polygon.as_ref() else {
            continue;
        };

        let env = AABB::from_corners(
            [metrics.min_x, metrics.min_y],
            [metrics.max_x, metrics.max_y],
        );
        let mut best_match: Option<(Entity, f64)> = None;
        let mut total_covered = 0.0f64;

        for cand in indices.building_rtree.locate_in_envelope_intersecting(env) {
            if let Ok(comp) = query.get(cand.ecs_entity)
                && let Some(gp) = comp.geo_polygon.as_ref()
            {
                let (iou, _, cov_ms) =
                    polygon_overlap_metrics(ms_poly, metrics.area_m2, gp, comp.row.area_m2);
                total_covered = (total_covered + cov_ms).min(1.0);
                if (iou >= 0.35 || cov_ms >= 0.50)
                    && best_match.is_none_or(|(_, best_iou)| iou > best_iou)
                {
                    best_match = Some((cand.ecs_entity, iou));
                }
            }
        }

        if let Some((target_ecs, iou)) = best_match {
            if let Ok(mut comp) = query.get_mut(target_ecs) {
                if comp.row.height_m.is_none() && ms.height_m.is_some() {
                    comp.row.height_m = ms.height_m;
                }
                let rec_id = format!(
                    "ms:{}:{}:{}",
                    ms.quadkey,
                    (metrics.centroid_x * 10.0).round() as i64,
                    (metrics.centroid_y * 10.0).round() as i64
                );
                let eid = comp.row.entity_id;
                comp.provenance.push(ProvenanceRow {
                    entity_id: eid,
                    dataset: "MicrosoftMLBuildings".to_owned(),
                    record_id: rec_id,
                    match_tier: MatchTier::SpatialIoU,
                    iou: Some(iou),
                });
                state.ms_matched_existing += 1;
            }
            continue;
        }

        if total_covered < 0.30 && metrics.area_m2 >= MS_MIN_NEW_AREA_M2 {
            let canonical_id = CanonicalEntityId::mint_ms_fallback(
                metrics.centroid_x,
                metrics.centroid_y,
                metrics.area_m2,
            );
            let cell_id = CellKey::from_local_xy(metrics.centroid_x, metrics.centroid_y);
            let rec_id = format!(
                "ms:{}:{}:{}",
                ms.quadkey,
                (metrics.centroid_x * 10.0).round() as i64,
                (metrics.centroid_y * 10.0).round() as i64
            );
            let row = EntityRow {
                entity_id: canonical_id,
                authority: IdAuthority::MicrosoftFallback,
                kind: EntityKind::Building,
                cell_id,
                parent_id: None,
                name: None,
                class: Some("yes".to_owned()),
                subtype: None,
                district: None,
                min_x: metrics.min_x,
                min_y: metrics.min_y,
                max_x: metrics.max_x,
                max_y: metrics.max_y,
                centroid_x: metrics.centroid_x,
                centroid_y: metrics.centroid_y,
                area_m2: metrics.area_m2,
                height_m: ms.height_m,
                min_height_m: None,
                num_floors: None,
                roof_shape: None,
                roof_color: None,
                facade_color: None,
                obb_yaw_deg: metrics.obb.map(|o| o.yaw_deg),
                obb_width_m: metrics.obb.map(|o| o.width_m),
                obb_length_m: metrics.obb.map(|o| o.length_m),
                tags_json: json!({
                    "quadkey": ms.quadkey,
                    "confidence": ms.confidence,
                })
                .to_string(),
                geometry: metrics.db_blob,
            };
            let ecs_entity = commands
                .spawn((
                    canonical_id,
                    IdAuthority::MicrosoftFallback,
                    EntityKind::Building,
                    cell_id,
                    CanonicalEntityComponent {
                        row,
                        geo_polygon: metrics.geo_polygon,
                        provenance: vec![ProvenanceRow {
                            entity_id: canonical_id,
                            dataset: "MicrosoftMLBuildings".to_owned(),
                            record_id: rec_id,
                            match_tier: MatchTier::FallbackMinted,
                            iou: None,
                        }],
                    },
                ))
                .id();
            indices.building_rtree.insert(IndexedBuilding {
                ecs_entity,
                canonical_id,
                envelope: env,
            });
            recovered_new += 1;
        }
    }

    info!(
        ms_matched_existing = state.ms_matched_existing,
        ms_recovered_new = recovered_new,
        "conflated Microsoft Global ML Building Footprints"
    );
}

pub(super) fn resolve_building_part_parents_system(
    indices: Res<ConflationIndices>,
    mut parts_q: Query<(&EntityKind, &mut CanonicalEntityComponent)>,
) {
    let mut parent_polys: HashMap<Entity, (CanonicalEntityId, Polygon<f64>, f64)> = HashMap::new();
    for (kind, comp) in &parts_q {
        if *kind == EntityKind::Building
            && let Some(poly) = &comp.geo_polygon
            && let Some(&ecs_e) = indices.gers_to_entity.get(&comp.row.entity_id)
        {
            parent_polys.insert(ecs_e, (comp.row.entity_id, poly.clone(), comp.row.area_m2));
        }
    }

    let mut spatial_linked = 0usize;
    for (kind, mut comp) in &mut parts_q {
        if *kind != EntityKind::BuildingPart || comp.row.parent_id.is_some() {
            continue;
        }
        let Some(part_poly) = comp.geo_polygon.as_ref() else {
            continue;
        };
        let env = AABB::from_corners(
            [comp.row.min_x, comp.row.min_y],
            [comp.row.max_x, comp.row.max_y],
        );
        let mut best_parent: Option<(CanonicalEntityId, f64)> = None;
        for cand in indices.building_rtree.locate_in_envelope_intersecting(env) {
            if let Some((pid, ppoly, parea)) = parent_polys.get(&cand.ecs_entity) {
                let (_, _, cov_part) =
                    polygon_overlap_metrics(part_poly, comp.row.area_m2, ppoly, *parea);
                if cov_part >= 0.50 && best_parent.is_none_or(|(_, best)| cov_part > best) {
                    best_parent = Some((*pid, cov_part));
                }
            }
        }
        if let Some((pid, _)) = best_parent {
            comp.row.parent_id = Some(pid);
            spatial_linked += 1;
        }
    }

    if spatial_linked > 0 {
        info!(
            spatial_linked,
            "resolved unlinked building_part parent GERS links"
        );
    }
}
