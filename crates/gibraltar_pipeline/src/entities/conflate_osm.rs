//! Phase 2 ECS system for 3-tier conflation of local 2026 OSM buildings and tunnels against
//! Overture Maps GERS entities.

use bevy_ecs::prelude::*;
use gibraltar_core::ecs::{CanonicalEntityId, CellKey, EntityKind, IdAuthority, MatchTier};
use gibraltar_db::{ConflictRow, EntityRow, ProvenanceRow};
use gibraltar_ingest::{LocalGeom2D, OsmBuildingRecord};
use rstar::AABB;
use serde_json::json;
use tracing::info;

use crate::entities::geom::{analyze_local_geom, polygon_overlap_metrics};
use crate::entities::{
    CanonicalEntityComponent, ConflationIndices, ConflationInputs, ConflationState, IndexedBuilding,
};

const IOU_STRONG_THRESHOLD: f64 = 0.50;
const CONTAINMENT_STRONG_THRESHOLD: f64 = 0.75;

pub(super) fn conflate_local_osm_system(
    mut commands: Commands,
    inputs: Res<ConflationInputs>,
    mut indices: ResMut<ConflationIndices>,
    mut state: ResMut<ConflationState>,
    mut query: Query<&mut CanonicalEntityComponent>,
) {
    for osm in &inputs.osm.buildings {
        let local_geom = LocalGeom2D::Polygon {
            outer: osm.footprint.clone(),
            holes: Vec::new(),
        };
        let Some(metrics) = analyze_local_geom(&local_geom) else {
            continue;
        };
        let Some(osm_poly) = metrics.geo_polygon.as_ref() else {
            continue;
        };

        if let Some(&target_ecs) = indices.osm_id_to_entity.get(&osm.osm_id)
            && let Ok(mut comp) = query.get_mut(target_ecs)
        {
            let iou = comp.geo_polygon.as_ref().map(|gp| {
                polygon_overlap_metrics(osm_poly, metrics.area_m2, gp, comp.row.area_m2).0
            });
            enrich_building_from_osm(&mut comp, osm, MatchTier::ExactOsmRecordId, iou);
            state.osm_matched_exact_id += 1;
            continue;
        }

        let env = AABB::from_corners(
            [metrics.min_x, metrics.min_y],
            [metrics.max_x, metrics.max_y],
        );
        let mut strong_matches: Vec<(Entity, CanonicalEntityId, f64, f64, f64)> = Vec::new();
        let mut total_covered = 0.0f64;

        for cand in indices.building_rtree.locate_in_envelope_intersecting(env) {
            if let Ok(comp) = query.get(cand.ecs_entity)
                && let Some(gp) = comp.geo_polygon.as_ref()
            {
                let (iou, cont, cov_osm) =
                    polygon_overlap_metrics(osm_poly, metrics.area_m2, gp, comp.row.area_m2);
                total_covered = (total_covered + cov_osm).min(1.0);
                if iou >= IOU_STRONG_THRESHOLD || cont >= CONTAINMENT_STRONG_THRESHOLD {
                    strong_matches.push((cand.ecs_entity, cand.canonical_id, iou, cont, cov_osm));
                }
            }
        }

        if strong_matches.len() == 1 {
            let (target_ecs, _, iou, _, _) = strong_matches[0];
            if let Ok(mut comp) = query.get_mut(target_ecs) {
                let tier = if iou >= IOU_STRONG_THRESHOLD {
                    MatchTier::SpatialIoU
                } else {
                    MatchTier::SpatialContainment
                };
                enrich_building_from_osm(&mut comp, osm, tier, Some(iou));
                indices.osm_id_to_entity.insert(osm.osm_id, target_ecs);
                state.osm_matched_spatial += 1;
            }
            continue;
        }

        if strong_matches.len() >= 2 {
            let cand_json = serde_json::to_string(
                &strong_matches
                    .iter()
                    .map(|(_, cid, iou, cont, _)| {
                        json!({
                            "gers_id": cid.0.to_string(),
                            "iou": (iou * 1000.0).round() / 1000.0,
                            "containment": (cont * 1000.0).round() / 1000.0,
                        })
                    })
                    .collect::<Vec<_>>(),
            )
            .unwrap_or_else(|_| "[]".to_owned());

            state.conflicts.push(ConflictRow {
                cell_id: CellKey::from_local_xy(metrics.centroid_x, metrics.centroid_y),
                kind: "ManyToManyOverlap".to_owned(),
                source_dataset: "OpenStreetMap".to_owned(),
                source_record_id: format!("w{}", osm.osm_id),
                candidate_ids_json: cand_json,
                centroid_x: metrics.centroid_x,
                centroid_y: metrics.centroid_y,
                area_m2: metrics.area_m2,
                details: format!(
                    "OSM building w{} ({}) overlapped {} Overture GERS buildings (covered={:.2})",
                    osm.osm_id,
                    osm.name.as_deref().unwrap_or("unnamed"),
                    strong_matches.len(),
                    total_covered
                ),
            });
            continue;
        }

        if total_covered >= 0.50 {
            state.conflicts.push(ConflictRow {
                cell_id: CellKey::from_local_xy(metrics.centroid_x, metrics.centroid_y),
                kind: "PartialOverlapUnmatched".to_owned(),
                source_dataset: "OpenStreetMap".to_owned(),
                source_record_id: format!("w{}", osm.osm_id),
                candidate_ids_json: "[]".to_owned(),
                centroid_x: metrics.centroid_x,
                centroid_y: metrics.centroid_y,
                area_m2: metrics.area_m2,
                details: format!(
                    "OSM w{} covered {:.1}% by existing Overture buildings without strong IoU match",
                    osm.osm_id,
                    total_covered * 100.0
                ),
            });
            continue;
        }

        let canonical_id = CanonicalEntityId::mint_osm_fallback("way", osm.osm_id);
        let cell_id = CellKey::from_local_xy(metrics.centroid_x, metrics.centroid_y);
        let row = EntityRow {
            entity_id: canonical_id,
            authority: IdAuthority::OsmFallback,
            kind: EntityKind::Building,
            cell_id,
            parent_id: None,
            name: osm.name.clone(),
            class: Some(osm.building_type.clone()),
            subtype: None,
            district: Some(osm.district.clone()),
            min_x: metrics.min_x,
            min_y: metrics.min_y,
            max_x: metrics.max_x,
            max_y: metrics.max_y,
            centroid_x: metrics.centroid_x,
            centroid_y: metrics.centroid_y,
            area_m2: metrics.area_m2,
            height_m: (osm.height_m > 0.0).then_some(osm.height_m),
            min_height_m: (osm.min_height_m > 0.0).then_some(osm.min_height_m),
            num_floors: None,
            roof_shape: Some(osm.roof_shape.clone()),
            roof_color: None,
            facade_color: None,
            obb_yaw_deg: metrics.obb.map(|o| o.yaw_deg),
            obb_width_m: metrics.obb.map(|o| o.width_m),
            obb_length_m: metrics.obb.map(|o| o.length_m),
            tags_json: json!({
                "osm_id": osm.osm_id,
                "roof_height_m": osm.roof_height_m,
            })
            .to_string(),
            geometry: metrics.db_blob,
        };
        let prov = vec![ProvenanceRow {
            entity_id: canonical_id,
            dataset: "OpenStreetMap".to_owned(),
            record_id: format!("w{}", osm.osm_id),
            match_tier: MatchTier::FallbackMinted,
            iou: None,
        }];
        let ecs_entity = commands
            .spawn((
                canonical_id,
                IdAuthority::OsmFallback,
                EntityKind::Building,
                cell_id,
                CanonicalEntityComponent {
                    row,
                    geo_polygon: metrics.geo_polygon,
                    provenance: prov,
                },
            ))
            .id();
        indices.osm_id_to_entity.insert(osm.osm_id, ecs_entity);
        indices.building_rtree.insert(IndexedBuilding {
            ecs_entity,
            canonical_id,
            envelope: env,
        });
    }

    for tun in &inputs.osm.tunnels {
        let local_geom = LocalGeom2D::LineString(tun.points.clone());
        let Some(metrics) = analyze_local_geom(&local_geom) else {
            continue;
        };
        let canonical_id = CanonicalEntityId::mint_osm_fallback("tunnel", tun.osm_id);
        let cell_id = CellKey::from_local_xy(metrics.centroid_x, metrics.centroid_y);
        let row = EntityRow {
            entity_id: canonical_id,
            authority: IdAuthority::OsmFallback,
            kind: EntityKind::Tunnel,
            cell_id,
            parent_id: None,
            name: tun.name.clone(),
            class: Some(tun.highway.clone()),
            subtype: Some(tun.layer.clone()),
            district: Some("Gibraltar".to_owned()),
            min_x: metrics.min_x,
            min_y: metrics.min_y,
            max_x: metrics.max_x,
            max_y: metrics.max_y,
            centroid_x: metrics.centroid_x,
            centroid_y: metrics.centroid_y,
            area_m2: 0.0,
            height_m: None,
            min_height_m: None,
            num_floors: None,
            roof_shape: None,
            roof_color: None,
            facade_color: None,
            obb_yaw_deg: None,
            obb_width_m: Some(tun.width_m),
            obb_length_m: None,
            tags_json: json!({
                "osm_id": tun.osm_id,
                "layer": tun.layer,
                "width_m": tun.width_m,
            })
            .to_string(),
            geometry: metrics.db_blob,
        };
        commands.spawn((
            canonical_id,
            IdAuthority::OsmFallback,
            EntityKind::Tunnel,
            cell_id,
            CanonicalEntityComponent {
                row,
                geo_polygon: None,
                provenance: vec![ProvenanceRow {
                    entity_id: canonical_id,
                    dataset: "OpenStreetMap".to_owned(),
                    record_id: format!("w{}", tun.osm_id),
                    match_tier: MatchTier::FallbackMinted,
                    iou: None,
                }],
            },
        ));
    }

    info!(
        exact_osm_id = state.osm_matched_exact_id,
        spatial_osm = state.osm_matched_spatial,
        conflicts = state.conflicts.len(),
        "conflated local 2026 OSM buildings & tunnels against Overture GERS"
    );
}

fn enrich_building_from_osm(
    comp: &mut CanonicalEntityComponent,
    osm: &OsmBuildingRecord,
    tier: MatchTier,
    iou: Option<f64>,
) {
    if comp.row.name.is_none() && osm.name.is_some() {
        comp.row.name = osm.name.clone();
    }
    if comp.row.district.is_none() {
        comp.row.district = Some(osm.district.clone());
    }
    if comp.row.height_m.is_none() && osm.height_m > 0.0 {
        comp.row.height_m = Some(osm.height_m);
    }
    if comp.row.min_height_m.is_none() && osm.min_height_m > 0.0 {
        comp.row.min_height_m = Some(osm.min_height_m);
    }
    if comp.row.roof_shape.is_none() && !osm.roof_shape.is_empty() {
        comp.row.roof_shape = Some(osm.roof_shape.clone());
    }
    comp.provenance.push(ProvenanceRow {
        entity_id: comp.row.entity_id,
        dataset: "OpenStreetMap2026".to_owned(),
        record_id: format!("w{}", osm.osm_id),
        match_tier: tier,
        iou,
    });
}
