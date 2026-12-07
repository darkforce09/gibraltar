//! Unit tests for `gibraltar_db::registry`, using repository-contained `.gibraltar/tmp/`.

use std::path::PathBuf;

use gibraltar_core::config::WorkspacePaths;
use gibraltar_core::ecs::{CanonicalEntityId, CellKey, EntityKind, IdAuthority, MatchTier};
use rusqlite::Connection;

use crate::codec::GeometryBlob;

use super::schema::SCHEMA_SQL;
use super::*;

fn repo_temp_dir() -> tempfile::TempDir {
    let paths = WorkspacePaths::discover_from(&PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    let base = paths.ensure_tmp_dir().expect("create .gibraltar/tmp");
    tempfile::tempdir_in(base).expect("create tempdir inside .gibraltar/tmp")
}

#[test]
fn sqlite_registry_roundtrips_entities_provenance_and_conflicts() {
    let dir = repo_temp_dir();
    let db_path = dir.path().join("gibraltar_db_unit_test.db");
    let mut reg = WorldRegistry::open(&db_path).expect("open db");

    let gers = CanonicalEntityId::from_overture_gers("08b39a81-2345-4abc-9def-1234567890ab")
        .expect("valid uuid");
    let entity = EntityRow {
        entity_id: gers,
        authority: IdAuthority::OvertureGers,
        kind: EntityKind::Building,
        cell_id: CellKey::from_local_xy(18_550.0, 8_800.0),
        parent_id: None,
        name: Some("Moorish Castle".to_owned()),
        class: Some("historic".to_owned()),
        subtype: None,
        district: Some("Gibraltar".to_owned()),
        min_x: 18_540.0,
        min_y: 8_790.0,
        max_x: 18_560.0,
        max_y: 8_810.0,
        centroid_x: 18_550.0,
        centroid_y: 8_800.0,
        area_m2: 400.0,
        height_m: Some(22.0),
        min_height_m: Some(0.0),
        num_floors: Some(4),
        roof_shape: Some("flat".to_owned()),
        roof_color: None,
        facade_color: None,
        obb_yaw_deg: Some(12.5),
        obb_width_m: Some(20.0),
        obb_length_m: Some(20.0),
        tags_json: "{}".to_owned(),
        geometry: GeometryBlob::polygon(
            vec![
                [18_540.0, 8_790.0],
                [18_560.0, 8_790.0],
                [18_560.0, 8_810.0],
                [18_540.0, 8_810.0],
                [18_540.0, 8_790.0],
            ],
            vec![],
        ),
    };
    let prov = ProvenanceRow {
        entity_id: gers,
        dataset: "OpenStreetMap".to_owned(),
        record_id: "w72487670".to_owned(),
        match_tier: MatchTier::ExactOsmRecordId,
        iou: Some(0.98),
    };
    reg.write_batch(&[entity], &[prov], &[])
        .expect("write batch");
    let report = reg.generate_report().expect("report");
    assert_eq!(report.total_entities, 1);
    assert_eq!(report.buildings_by_authority.get("OvertureGers"), Some(&1));
}

#[test]
fn phase3_migrations_extractions_assets_and_idempotent_procedural_replace() {
    let dir = repo_temp_dir();
    let db_path = dir.path().join("gibraltar_db_phase3_unit_test.db");

    {
        let conn = Connection::open(&db_path).expect("open raw phase2 db");
        conn.execute_batch(SCHEMA_SQL)
            .expect("create phase2 schema");
    }

    let mut reg = WorldRegistry::open(&db_path).expect("migrate & open phase3 db");
    let gers = CanonicalEntityId::from_overture_gers("08b39a81-2345-4abc-9def-1234567890ac")
        .expect("valid uuid");
    let cell = CellKey::from_local_xy(18_550.0, 8_800.0);
    let bldg = EntityRow {
        entity_id: gers,
        authority: IdAuthority::OvertureGers,
        kind: EntityKind::Building,
        cell_id: cell,
        parent_id: None,
        name: Some("Moorish Castle Tower".to_owned()),
        class: Some("historic".to_owned()),
        subtype: None,
        district: Some("Gibraltar".to_owned()),
        min_x: 18_540.0,
        min_y: 8_790.0,
        max_x: 18_560.0,
        max_y: 8_810.0,
        centroid_x: 18_550.0,
        centroid_y: 8_800.0,
        area_m2: 400.0,
        height_m: Some(20.0),
        min_height_m: Some(0.0),
        num_floors: Some(4),
        roof_shape: Some("flat".to_owned()),
        roof_color: None,
        facade_color: None,
        obb_yaw_deg: Some(15.0),
        obb_width_m: Some(20.0),
        obb_length_m: Some(20.0),
        tags_json: "{}".to_owned(),
        geometry: GeometryBlob::polygon(
            vec![
                [18_540.0, 8_790.0],
                [18_560.0, 8_790.0],
                [18_560.0, 8_810.0],
                [18_540.0, 8_810.0],
                [18_540.0, 8_790.0],
            ],
            vec![],
        ),
    };
    reg.write_batch(&[bldg], &[], &[]).expect("write bldg");

    let ext = BuildingExtractionRow {
        entity_id: gers,
        glb_path: "data/phase3/buildings/c36_17/bldg_test.glb".to_owned(),
        meta_path: "data/phase3/buildings/c36_17/bldg_test.meta.json".to_owned(),
        obb_cx: 18_550.0,
        obb_cy: 8_800.0,
        ground_z_m: 112.5,
        yaw_deg: 15.0,
        dem_min_z_m: 110.0,
        dem_max_z_m: 115.0,
        photo_base_z_m: Some(111.0),
        photo_eave_z_m: Some(132.0),
        photo_roof_z_m: Some(134.5),
        photo_max_z_m: Some(135.2),
        photo_roof_height_m: Some(22.0),
        photo_eave_height_m: Some(19.5),
        triangle_count: 850,
        vertex_count: 612,
        source_tile_count: 4,
        atlas_width: 512,
        atlas_height: 1024,
        glb_bytes: 95_000,
        buffer_m: 1.5,
    };
    reg.write_building_extractions_batch(&[ext])
        .expect("write extraction");

    reg.upsert_archetype(&AssetArchetypeRow {
        archetype_id: "gib_historic_keep".to_owned(),
        display_name: "Gibraltar Historic Keep".to_owned(),
        category: "building".to_owned(),
        p3d_path: "assets/p3d/archetypes/gib_historic_keep.p3d".to_owned(),
        blend_path: None,
        nominal_width_m: Some(20.0),
        nominal_length_m: Some(20.0),
        nominal_height_m: Some(22.0),
        lod_summary_json: "{}".to_owned(),
        tags_json: "{}".to_owned(),
    })
    .expect("upsert archetype");

    reg.assign_archetype_to_entities("gib_historic_keep", &[gers])
        .expect("assign archetype");

    let found = reg
        .find_entities_by_id_or_name("Moorish", 5)
        .expect("lookup");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].photo_roof_height_m, Some(22.0));
    assert_eq!(
        found[0]
            .asset
            .as_ref()
            .and_then(|a| a.archetype_id.as_deref()),
        Some("gib_historic_keep")
    );

    let tree_id = CanonicalEntityId::mint_procedural("tree", 1_855_000, 880_000);
    let tree_row = ProceduralEntityRow {
        entity: EntityRow {
            entity_id: tree_id,
            authority: IdAuthority::ProceduralVegetation,
            kind: EntityKind::Tree,
            cell_id: cell,
            parent_id: None,
            name: None,
            class: Some("mediterranean_pine".to_owned()),
            subtype: Some("tree".to_owned()),
            district: None,
            min_x: 18_545.0,
            min_y: 8_795.0,
            max_x: 18_555.0,
            max_y: 8_805.0,
            centroid_x: 18_550.0,
            centroid_y: 8_800.0,
            area_m2: 28.0,
            height_m: Some(9.5),
            min_height_m: None,
            num_floors: None,
            roof_shape: None,
            roof_color: None,
            facade_color: None,
            obb_yaw_deg: None,
            obb_width_m: Some(6.0),
            obb_length_m: Some(6.0),
            tags_json: "{}".to_owned(),
            geometry: GeometryBlob::point(18_550.0, 8_800.0),
        },
        ground_z_m: Some(112.5),
    };
    reg.replace_procedural_entities_in_cell(
        cell,
        &[EntityKind::Tree],
        &[IdAuthority::ProceduralVegetation],
        std::slice::from_ref(&tree_row),
        &[],
    )
    .expect("write procedural tree");
    reg.replace_procedural_entities_in_cell(
        cell,
        &[EntityKind::Tree],
        &[IdAuthority::ProceduralVegetation],
        &[tree_row],
        &[],
    )
    .expect("replace procedural tree");

    let trees = reg
        .load_tree_placements_in_extent(24_576.0)
        .expect("load trees");
    assert_eq!(trees.len(), 1);

    let p3 = reg.generate_phase3_report().expect("phase3 report");
    assert_eq!(p3.extracted_buildings, 1);
    assert_eq!(p3.total_trees, 1);
    assert_eq!(p3.archetype_count, 1);
    assert_eq!(p3.median_photo_vs_overture_height_delta_m, Some(2.0));
}
