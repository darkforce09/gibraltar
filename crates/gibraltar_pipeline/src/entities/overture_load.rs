//! Phase 2 ECS system for seeding canonical Overture Maps GERS entities and spatial indices.

use bevy_ecs::prelude::*;
use gibraltar_core::ecs::{CanonicalEntityId, CellKey, EntityKind, IdAuthority, MatchTier};
use gibraltar_db::{EntityRow, ProvenanceRow};
use gibraltar_ingest::{OvertureFeatureRecord, parse_osm_numeric_id};
use rstar::AABB;
use serde_json::json;
use tracing::info;

use crate::entities::geom::analyze_local_geom;
use crate::entities::{
    CanonicalEntityComponent, ConflationIndices, ConflationInputs, IndexedBuilding,
};

pub(super) fn load_overture_gers_system(
    mut commands: Commands,
    inputs: Res<ConflationInputs>,
    mut indices: ResMut<ConflationIndices>,
) {
    let ov = &inputs.overture;
    for rec in &ov.buildings {
        spawn_overture_feature(&mut commands, &mut indices, rec, EntityKind::Building, true);
    }
    for rec in &ov.building_parts {
        spawn_overture_feature(
            &mut commands,
            &mut indices,
            rec,
            EntityKind::BuildingPart,
            false,
        );
    }
    for rec in &ov.transportation_segments {
        spawn_overture_feature(
            &mut commands,
            &mut indices,
            rec,
            EntityKind::RoadSegment,
            false,
        );
    }
    for rec in &ov.land_cover {
        spawn_overture_feature(
            &mut commands,
            &mut indices,
            rec,
            EntityKind::LandCover,
            false,
        );
    }
    for rec in &ov.land_use {
        spawn_overture_feature(&mut commands, &mut indices, rec, EntityKind::LandUse, false);
    }
    for rec in &ov.infrastructure {
        spawn_overture_feature(
            &mut commands,
            &mut indices,
            rec,
            EntityKind::Infrastructure,
            false,
        );
    }

    info!(
        gers_entities = indices.gers_to_entity.len(),
        osm_id_links = indices.osm_id_to_entity.len(),
        indexed_buildings = indices.building_rtree.size(),
        "seeded bevy_ecs World from Overture Maps GERS"
    );
}

fn spawn_overture_feature(
    commands: &mut Commands,
    indices: &mut ConflationIndices,
    rec: &OvertureFeatureRecord,
    kind: EntityKind,
    index_as_building: bool,
) {
    let Some(canonical_id) = CanonicalEntityId::from_overture_gers(&rec.id) else {
        return;
    };
    if indices.gers_to_entity.contains_key(&canonical_id) {
        return;
    }
    let Some(metrics) = analyze_local_geom(&rec.geometry) else {
        return;
    };

    let parent_id = rec
        .building_id
        .as_deref()
        .and_then(CanonicalEntityId::from_overture_gers);
    let cell_id = CellKey::from_local_xy(metrics.centroid_x, metrics.centroid_y);

    let mut provenance = Vec::with_capacity(1 + rec.sources.len());
    provenance.push(ProvenanceRow {
        entity_id: canonical_id,
        dataset: "OvertureMaps".to_owned(),
        record_id: rec.id.clone(),
        match_tier: MatchTier::Primary,
        iou: Some(1.0),
    });

    let mut osm_ids_found = Vec::new();
    for src in &rec.sources {
        let rid = src.record_id.clone().unwrap_or_default();
        if src.dataset.eq_ignore_ascii_case("OpenStreetMap")
            && let Some(num) = parse_osm_numeric_id(&rid)
        {
            osm_ids_found.push(num);
        }
        provenance.push(ProvenanceRow {
            entity_id: canonical_id,
            dataset: src.dataset.clone(),
            record_id: rid,
            match_tier: MatchTier::Primary,
            iou: None,
        });
    }

    let tags_json = json!({
        "overture_theme": rec.theme,
        "overture_type": rec.feature_type,
        "sources": rec.sources,
    })
    .to_string();

    let row = EntityRow {
        entity_id: canonical_id,
        authority: IdAuthority::OvertureGers,
        kind,
        cell_id,
        parent_id,
        name: rec.name.clone(),
        class: rec.class.clone(),
        subtype: rec.subtype.clone(),
        district: None,
        min_x: metrics.min_x,
        min_y: metrics.min_y,
        max_x: metrics.max_x,
        max_y: metrics.max_y,
        centroid_x: metrics.centroid_x,
        centroid_y: metrics.centroid_y,
        area_m2: metrics.area_m2,
        height_m: rec.height_m,
        min_height_m: rec.min_height_m,
        num_floors: rec.num_floors,
        roof_shape: rec.roof_shape.clone(),
        roof_color: rec.roof_color.clone(),
        facade_color: rec.facade_color.clone(),
        obb_yaw_deg: metrics.obb.map(|o| o.yaw_deg),
        obb_width_m: metrics.obb.map(|o| o.width_m),
        obb_length_m: metrics.obb.map(|o| o.length_m),
        tags_json,
        geometry: metrics.db_blob,
    };

    let envelope = AABB::from_corners(
        [metrics.min_x, metrics.min_y],
        [metrics.max_x, metrics.max_y],
    );
    let ecs_entity = commands
        .spawn((
            canonical_id,
            IdAuthority::OvertureGers,
            kind,
            cell_id,
            CanonicalEntityComponent {
                row,
                geo_polygon: metrics.geo_polygon,
                provenance,
            },
        ))
        .id();

    indices.gers_to_entity.insert(canonical_id, ecs_entity);
    if index_as_building {
        for osm_id in osm_ids_found {
            indices.osm_id_to_entity.entry(osm_id).or_insert(ecs_entity);
        }
        indices.building_rtree.insert(IndexedBuilding {
            ecs_entity,
            canonical_id,
            envelope,
        });
    }
}
