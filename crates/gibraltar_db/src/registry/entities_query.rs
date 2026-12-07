//! Spatial cell, bounding-box, parent-child, and ID/name entity queries over `entities`.

use std::collections::HashSet;

use gibraltar_core::coords::LocalBounds;
use gibraltar_core::ecs::{CanonicalEntityId, CellKey, EntityKind, IdAuthority};
use rusqlite::{Row, params};

use crate::codec::{GeometryBlob, GeometryType};
use crate::error::{DbError, DbResult};
use crate::registry::WorldRegistry;
use crate::registry::rows::{EntityLookupRow, EntityRow};

type MappedEntityWithHeights = (EntityRow, Option<f64>, Option<f64>, Option<f64>);

const ENTITY_SELECT_COLS: &str = "
    e.entity_id, e.authority, e.kind, e.cell_id, e.parent_id,
    e.name, e.class, e.subtype, e.district,
    e.min_x, e.min_y, e.max_x, e.max_y, e.centroid_x, e.centroid_y, e.area_m2,
    e.height_m, e.min_height_m, e.num_floors, e.roof_shape, e.roof_color, e.facade_color,
    e.obb_yaw_deg, e.obb_width_m, e.obb_length_m, e.tags_json,
    g.geom_type, g.coords_blob,
    e.ground_z_m, e.photo_roof_height_m, e.photo_eave_height_m
";

fn map_entity_row_from_sql(row: &Row<'_>) -> rusqlite::Result<MappedEntityWithHeights> {
    let id_vec: Vec<u8> = row.get(0)?;
    let mut id_arr = [0u8; 16];
    if id_vec.len() == 16 {
        id_arr.copy_from_slice(&id_vec);
    }
    let entity_id = CanonicalEntityId::from_bytes(id_arr);

    let auth_u8: u8 = row.get(1)?;
    let kind_u8: u8 = row.get(2)?;
    let cell_u32: u32 = row.get(3)?;
    let parent_opt: Option<Vec<u8>> = row.get(4)?;
    let parent_id = parent_opt.and_then(|v| {
        if v.len() == 16 {
            let mut arr = [0u8; 16];
            arr.copy_from_slice(&v);
            Some(CanonicalEntityId::from_bytes(arr))
        } else {
            None
        }
    });

    let geom_type_u8: u8 = row.get(26)?;
    let geom_bytes: Vec<u8> = row.get(27)?;
    let geom_type = GeometryType::from_u8(geom_type_u8).unwrap_or(GeometryType::Polygon2D);
    let geometry = GeometryBlob::decode(geom_type, &geom_bytes)
        .unwrap_or_else(|_| GeometryBlob::point(0.0, 0.0));

    let entity = EntityRow {
        entity_id,
        authority: IdAuthority::from_u8(auth_u8).unwrap_or(IdAuthority::ManualCustom),
        kind: EntityKind::from_u8(kind_u8).unwrap_or(EntityKind::Prop),
        cell_id: CellKey(cell_u32),
        parent_id,
        name: row.get(5)?,
        class: row.get(6)?,
        subtype: row.get(7)?,
        district: row.get(8)?,
        min_x: row.get(9)?,
        min_y: row.get(10)?,
        max_x: row.get(11)?,
        max_y: row.get(12)?,
        centroid_x: row.get(13)?,
        centroid_y: row.get(14)?,
        area_m2: row.get(15)?,
        height_m: row.get(16)?,
        min_height_m: row.get(17)?,
        num_floors: row.get(18)?,
        roof_shape: row.get(19)?,
        roof_color: row.get(20)?,
        facade_color: row.get(21)?,
        obb_yaw_deg: row.get(22)?,
        obb_width_m: row.get(23)?,
        obb_length_m: row.get(24)?,
        tags_json: row.get(25)?,
        geometry,
    };

    let ground_z_m: Option<f64> = row.get(28)?;
    let photo_roof_height_m: Option<f64> = row.get(29)?;
    let photo_eave_height_m: Option<f64> = row.get(30)?;

    Ok((entity, ground_z_m, photo_roof_height_m, photo_eave_height_m))
}

impl WorldRegistry {
    /// Lists all distinct occupied `512 m` cells in deterministic order, optionally filtered by kind.
    pub fn list_occupied_cells(&self, kind_filter: Option<EntityKind>) -> DbResult<Vec<CellKey>> {
        let mut cells = Vec::new();
        if let Some(kind) = kind_filter {
            let mut stmt = self
                .conn
                .prepare("SELECT DISTINCT cell_id FROM entities WHERE kind = ?1 ORDER BY cell_id")
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            let rows = stmt
                .query_map(params![i64::from(kind.as_u8())], |r| r.get::<_, u32>(0))
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            for r in rows {
                cells.push(CellKey(r.map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?));
            }
        } else {
            let mut stmt = self
                .conn
                .prepare("SELECT DISTINCT cell_id FROM entities ORDER BY cell_id")
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            let rows = stmt
                .query_map([], |r| r.get::<_, u32>(0))
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            for r in rows {
                cells.push(CellKey(r.map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?));
            }
        }
        Ok(cells)
    }

    /// Loads all entities of `kinds` assigned to a specific `512 m` cell, decoding their geometries.
    pub fn load_entities_in_cell(
        &self,
        cell: CellKey,
        kinds: &[EntityKind],
    ) -> DbResult<Vec<EntityRow>> {
        if kinds.is_empty() {
            return Ok(Vec::new());
        }
        let kind_list: String = kinds
            .iter()
            .map(|k| k.as_u8().to_string())
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!(
            "SELECT {ENTITY_SELECT_COLS}
             FROM entities e
             JOIN geometries g ON g.entity_id = e.entity_id
             WHERE e.cell_id = ?1 AND e.kind IN ({kind_list})
             ORDER BY e.area_m2 DESC, e.id_str ASC"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(|source| DbError::Sqlite {
            path: self.path.clone(),
            source,
        })?;
        let rows = stmt
            .query_map(params![i64::from(cell.0)], map_entity_row_from_sql)
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?;
        let mut out = Vec::new();
        for r in rows {
            let (entity, _, _, _) = r.map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?;
            out.push(entity);
        }
        Ok(out)
    }

    /// Loads all entities of `kinds` whose 2D bounding box intersects `bounds`.
    pub fn load_entities_in_bbox(
        &self,
        bounds: LocalBounds,
        kinds: &[EntityKind],
    ) -> DbResult<Vec<EntityRow>> {
        if kinds.is_empty() {
            return Ok(Vec::new());
        }
        let kind_list: String = kinds
            .iter()
            .map(|k| k.as_u8().to_string())
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!(
            "SELECT {ENTITY_SELECT_COLS}
             FROM entities e
             JOIN geometries g ON g.entity_id = e.entity_id
             WHERE e.kind IN ({kind_list})
               AND e.max_x >= ?1 AND e.min_x <= ?2
               AND e.max_y >= ?3 AND e.min_y <= ?4"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(|source| DbError::Sqlite {
            path: self.path.clone(),
            source,
        })?;
        let rows = stmt
            .query_map(
                params![bounds.min_x, bounds.max_x, bounds.min_y, bounds.max_y],
                map_entity_row_from_sql,
            )
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?;
        let mut out = Vec::new();
        for r in rows {
            let (entity, _, _, _) = r.map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?;
            out.push(entity);
        }
        Ok(out)
    }

    /// Loads all `EntityKind::BuildingPart` rows linked to the supplied parent building IDs.
    pub fn load_building_parts_for_parents(
        &self,
        parent_ids: &[CanonicalEntityId],
    ) -> DbResult<Vec<EntityRow>> {
        if parent_ids.is_empty() {
            return Ok(Vec::new());
        }
        let sql = format!(
            "SELECT {ENTITY_SELECT_COLS}
             FROM entities e
             JOIN geometries g ON g.entity_id = e.entity_id
             WHERE e.kind = 1 AND e.parent_id = ?1"
        );
        let mut stmt = self
            .conn
            .prepare_cached(&sql)
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?;
        let mut out = Vec::new();
        for pid in parent_ids {
            let pid_bytes: &[u8] = pid.as_bytes();
            let rows = stmt
                .query_map(params![pid_bytes], map_entity_row_from_sql)
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            for r in rows {
                let (entity, _, _, _) = r.map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
                out.push(entity);
            }
        }
        Ok(out)
    }

    /// Loads entities matching exact `id_str` values or unambiguous UUID prefixes.
    pub fn load_entities_by_id_strs(&self, queries: &[String]) -> DbResult<Vec<EntityRow>> {
        if queries.is_empty() {
            return Ok(Vec::new());
        }
        let sql = format!(
            "SELECT {ENTITY_SELECT_COLS}
             FROM entities e
             JOIN geometries g ON g.entity_id = e.entity_id
             WHERE e.id_str = ?1 OR e.id_str LIKE ?2
             LIMIT 16"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(|source| DbError::Sqlite {
            path: self.path.clone(),
            source,
        })?;
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for q in queries {
            let trimmed = q.trim();
            if trimmed.is_empty() {
                continue;
            }
            let prefix = format!("{trimmed}%");
            let rows = stmt
                .query_map(params![trimmed, prefix], map_entity_row_from_sql)
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            for r in rows {
                let (entity, _, _, _) = r.map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
                if seen.insert(entity.entity_id) {
                    out.push(entity);
                }
            }
        }
        Ok(out)
    }

    /// Searches entities by exact UUID, UUID prefix, or case-insensitive landmark name substring,
    /// returning enriched Phase 3 extraction & authoring metadata.
    pub fn find_entities_by_id_or_name(
        &self,
        query: &str,
        limit: usize,
    ) -> DbResult<Vec<EntityLookupRow>> {
        let q = query.trim();
        let prefix = format!("{q}%");
        let like_name = format!("%{q}%");
        let sql = format!(
            "SELECT {ENTITY_SELECT_COLS}
             FROM entities e
             JOIN geometries g ON g.entity_id = e.entity_id
             WHERE e.id_str = ?1
                OR e.id_str LIKE ?2
                OR (e.name IS NOT NULL AND lower(e.name) LIKE lower(?3))
             ORDER BY
                CASE WHEN e.id_str = ?1 THEN 0 WHEN e.id_str LIKE ?2 THEN 1 ELSE 2 END,
                e.area_m2 DESC
             LIMIT ?4"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(|source| DbError::Sqlite {
            path: self.path.clone(),
            source,
        })?;
        let rows = stmt
            .query_map(
                params![q, prefix, like_name, limit as i64],
                map_entity_row_from_sql,
            )
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?;
        let mut out = Vec::new();
        for r in rows {
            let (entity, ground_z_m, photo_roof_height_m, photo_eave_height_m) =
                r.map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            let extraction = self.get_building_extraction(entity.entity_id)?;
            let reconstruction = self.get_building_reconstruction(entity.entity_id)?;
            let facade = self.get_building_facade(entity.entity_id)?;
            let asset = self.get_entity_asset(entity.entity_id)?;
            out.push(EntityLookupRow {
                entity,
                ground_z_m,
                photo_roof_height_m,
                photo_eave_height_m,
                extraction,
                reconstruction,
                facade,
                asset,
            });
        }
        Ok(out)
    }
}
