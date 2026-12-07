//! Procedural Phase 3 scene-decomposition persistence and tree placement queries.

use gibraltar_core::ecs::{CellKey, EntityKind, IdAuthority};
use rusqlite::params;

use crate::error::{DbError, DbResult};
use crate::registry::WorldRegistry;
use crate::registry::rows::{
    ProceduralEntityRow, ProvenanceRow, SceneDecompositionCellRow, TreePlacementRow,
};
use crate::registry::schema::utc_timestamp_str;

impl WorldRegistry {
    /// Idempotently replaces procedural Phase 3 entities (`Tree`, `CliffMesh`, linear infra `Prop`)
    /// inside a single `512 m` cell without touching Phase 2 entities or authored P3D rows.
    pub fn replace_procedural_entities_in_cell(
        &mut self,
        cell: CellKey,
        replace_kinds: &[EntityKind],
        replace_authorities: &[IdAuthority],
        entities: &[ProceduralEntityRow],
        provenance: &[ProvenanceRow],
    ) -> DbResult<()> {
        let tx = self.conn.transaction().map_err(|source| DbError::Sqlite {
            path: self.path.clone(),
            source,
        })?;

        if !replace_kinds.is_empty() && !replace_authorities.is_empty() {
            let k_list: String = replace_kinds
                .iter()
                .map(|k| k.as_u8().to_string())
                .collect::<Vec<_>>()
                .join(",");
            let a_list: String = replace_authorities
                .iter()
                .map(|a| a.as_u8().to_string())
                .collect::<Vec<_>>()
                .join(",");
            let del_sql = format!(
                "DELETE FROM entities
                 WHERE cell_id = ?1
                   AND kind IN ({k_list})
                   AND authority IN ({a_list})"
            );
            tx.execute(&del_sql, params![i64::from(cell.0)])
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
        }

        {
            let mut stmt_ent = tx
                .prepare_cached(
                    "INSERT INTO entities (
                        entity_id, id_str, authority, kind, cell_id, parent_id,
                        name, class, subtype, district,
                        min_x, min_y, max_x, max_y, centroid_x, centroid_y, area_m2,
                        height_m, min_height_m, num_floors, roof_shape, roof_color, facade_color,
                        obb_yaw_deg, obb_width_m, obb_length_m, tags_json, ground_z_m
                     ) VALUES (
                        ?1, ?2, ?3, ?4, ?5, ?6,
                        ?7, ?8, ?9, ?10,
                        ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                        ?18, ?19, ?20, ?21, ?22, ?23,
                        ?24, ?25, ?26, ?27, ?28
                     )
                     ON CONFLICT(entity_id) DO UPDATE SET
                        authority = excluded.authority,
                        kind = excluded.kind,
                        cell_id = excluded.cell_id,
                        parent_id = excluded.parent_id,
                        name = excluded.name,
                        class = excluded.class,
                        subtype = excluded.subtype,
                        min_x = excluded.min_x,
                        min_y = excluded.min_y,
                        max_x = excluded.max_x,
                        max_y = excluded.max_y,
                        centroid_x = excluded.centroid_x,
                        centroid_y = excluded.centroid_y,
                        area_m2 = excluded.area_m2,
                        height_m = excluded.height_m,
                        obb_yaw_deg = excluded.obb_yaw_deg,
                        obb_width_m = excluded.obb_width_m,
                        obb_length_m = excluded.obb_length_m,
                        tags_json = excluded.tags_json,
                        ground_z_m = excluded.ground_z_m",
                )
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;

            let mut stmt_geom = tx
                .prepare_cached(
                    "INSERT INTO geometries (entity_id, geom_type, coords_blob)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(entity_id) DO UPDATE SET
                        geom_type = excluded.geom_type,
                        coords_blob = excluded.coords_blob",
                )
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;

            for row in entities {
                let e = &row.entity;
                let id_bytes: &[u8] = e.entity_id.as_bytes();
                let id_str = e.entity_id.0.to_string();
                let parent_bytes = e.parent_id.map(|p| p.as_bytes().to_vec());
                stmt_ent
                    .execute(params![
                        id_bytes,
                        id_str,
                        i64::from(e.authority.as_u8()),
                        i64::from(e.kind.as_u8()),
                        i64::from(e.cell_id.0),
                        parent_bytes,
                        e.name,
                        e.class,
                        e.subtype,
                        e.district,
                        e.min_x,
                        e.min_y,
                        e.max_x,
                        e.max_y,
                        e.centroid_x,
                        e.centroid_y,
                        e.area_m2,
                        e.height_m,
                        e.min_height_m,
                        e.num_floors,
                        e.roof_shape,
                        e.roof_color,
                        e.facade_color,
                        e.obb_yaw_deg,
                        e.obb_width_m,
                        e.obb_length_m,
                        e.tags_json,
                        row.ground_z_m,
                    ])
                    .map_err(|source| DbError::Sqlite {
                        path: self.path.clone(),
                        source,
                    })?;

                let blob = e.geometry.encode();
                stmt_geom
                    .execute(params![
                        id_bytes,
                        i64::from(e.geometry.geom_type.as_u8()),
                        blob,
                    ])
                    .map_err(|source| DbError::Sqlite {
                        path: self.path.clone(),
                        source,
                    })?;
            }

            let mut stmt_prov = tx
                .prepare_cached(
                    "INSERT OR REPLACE INTO provenance (entity_id, dataset, record_id, match_tier, iou)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                )
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            for p in provenance {
                let id_bytes: &[u8] = p.entity_id.as_bytes();
                stmt_prov
                    .execute(params![
                        id_bytes,
                        p.dataset,
                        p.record_id,
                        i64::from(p.match_tier.as_u8()),
                        p.iou,
                    ])
                    .map_err(|source| DbError::Sqlite {
                        path: self.path.clone(),
                        source,
                    })?;
            }
        }

        tx.commit().map_err(|source| DbError::Sqlite {
            path: self.path.clone(),
            source,
        })
    }

    pub fn write_decomposition_cell(&mut self, row: &SceneDecompositionCellRow) -> DbResult<()> {
        let ts = utc_timestamp_str();
        self.conn
            .execute(
                "INSERT INTO scene_decomposition_cells (
                    cell_id, source_tile_count, total_source_tris, building_tris,
                    vehicle_tris_stripped, vehicle_clusters, vegetation_tris,
                    tree_clusters, shrub_clusters, infra_segments,
                    cliff_tris, cliff_area_m2, cliff_glb_path,
                    bare_ground_tris, bare_ground_dem_median_delta_m, bare_ground_glb_path,
                    processed_at
                 ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17
                 )
                 ON CONFLICT(cell_id) DO UPDATE SET
                    source_tile_count = excluded.source_tile_count,
                    total_source_tris = excluded.total_source_tris,
                    building_tris = excluded.building_tris,
                    vehicle_tris_stripped = excluded.vehicle_tris_stripped,
                    vehicle_clusters = excluded.vehicle_clusters,
                    vegetation_tris = excluded.vegetation_tris,
                    tree_clusters = excluded.tree_clusters,
                    shrub_clusters = excluded.shrub_clusters,
                    infra_segments = excluded.infra_segments,
                    cliff_tris = excluded.cliff_tris,
                    cliff_area_m2 = excluded.cliff_area_m2,
                    cliff_glb_path = excluded.cliff_glb_path,
                    bare_ground_tris = excluded.bare_ground_tris,
                    bare_ground_dem_median_delta_m = excluded.bare_ground_dem_median_delta_m,
                    bare_ground_glb_path = excluded.bare_ground_glb_path,
                    processed_at = excluded.processed_at",
                params![
                    i64::from(row.cell_id.0),
                    i64::from(row.source_tile_count),
                    row.total_source_tris as i64,
                    row.building_tris as i64,
                    row.vehicle_tris_stripped as i64,
                    i64::from(row.vehicle_clusters),
                    row.vegetation_tris as i64,
                    i64::from(row.tree_clusters),
                    i64::from(row.shrub_clusters),
                    i64::from(row.infra_segments),
                    row.cliff_tris as i64,
                    row.cliff_area_m2,
                    row.cliff_glb_path,
                    row.bare_ground_tris as i64,
                    row.bare_ground_dem_median_delta_m,
                    row.bare_ground_glb_path,
                    ts,
                ],
            )
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?;
        Ok(())
    }

    /// Loads curated tree centroids and biome classes within a local 2D extent for Arma 3 WRP assembly.
    pub fn load_tree_placements_in_extent(&self, extent_m: f64) -> DbResult<Vec<TreePlacementRow>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT centroid_x, centroid_y, class FROM entities
                 WHERE kind = 8 AND centroid_x BETWEEN 0 AND ?1 AND centroid_y BETWEEN 0 AND ?1",
            )
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?;
        let rows = stmt
            .query_map(params![extent_m], |r| {
                Ok(TreePlacementRow {
                    centroid_x: r.get(0)?,
                    centroid_y: r.get(1)?,
                    class: r.get(2)?,
                })
            })
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?);
        }
        Ok(out)
    }
}
