//! Authoring asset & reusable P3D archetype persistence (`entity_assets`, `asset_archetypes`).

use gibraltar_core::ecs::{AuthoringStatus, CanonicalEntityId};
use rusqlite::{OptionalExtension, params};

use crate::error::{DbError, DbResult};
use crate::registry::WorldRegistry;
use crate::registry::rows::{AssetArchetypeRow, EntityAssetRow};
use crate::registry::schema::utc_timestamp_str;

impl WorldRegistry {
    pub fn get_entity_asset(
        &self,
        entity_id: CanonicalEntityId,
    ) -> DbResult<Option<EntityAssetRow>> {
        let id_bytes: &[u8] = entity_id.as_bytes();
        self.conn
            .query_row(
                "SELECT status, archetype_id, p3d_path, blend_path,
                        offset_x, offset_y, offset_z, yaw_offset_deg, scale, notes
                 FROM entity_assets
                 WHERE entity_id = ?1",
                params![id_bytes],
                |r| {
                    let status_s: String = r.get(0)?;
                    Ok(EntityAssetRow {
                        entity_id,
                        status: AuthoringStatus::parse(&status_s)
                            .unwrap_or(AuthoringStatus::Extracted),
                        archetype_id: r.get(1)?,
                        p3d_path: r.get(2)?,
                        blend_path: r.get(3)?,
                        offset_x: r.get(4)?,
                        offset_y: r.get(5)?,
                        offset_z: r.get(6)?,
                        yaw_offset_deg: r.get(7)?,
                        scale: r.get(8)?,
                        notes: r.get(9)?,
                    })
                },
            )
            .optional()
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })
    }

    pub fn upsert_archetype(&mut self, row: &AssetArchetypeRow) -> DbResult<()> {
        let ts = utc_timestamp_str();
        self.conn
            .execute(
                "INSERT INTO asset_archetypes (
                    archetype_id, display_name, category, p3d_path, blend_path,
                    nominal_width_m, nominal_length_m, nominal_height_m,
                    lod_summary_json, tags_json, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(archetype_id) DO UPDATE SET
                    display_name = excluded.display_name,
                    category = excluded.category,
                    p3d_path = excluded.p3d_path,
                    blend_path = COALESCE(excluded.blend_path, asset_archetypes.blend_path),
                    nominal_width_m = COALESCE(excluded.nominal_width_m, asset_archetypes.nominal_width_m),
                    nominal_length_m = COALESCE(excluded.nominal_length_m, asset_archetypes.nominal_length_m),
                    nominal_height_m = COALESCE(excluded.nominal_height_m, asset_archetypes.nominal_height_m),
                    lod_summary_json = excluded.lod_summary_json,
                    tags_json = excluded.tags_json,
                    updated_at = excluded.updated_at",
                params![
                    row.archetype_id,
                    row.display_name,
                    row.category,
                    row.p3d_path,
                    row.blend_path,
                    row.nominal_width_m,
                    row.nominal_length_m,
                    row.nominal_height_m,
                    row.lod_summary_json,
                    row.tags_json,
                    ts,
                ],
            )
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?;
        Ok(())
    }

    pub fn register_entity_asset(&mut self, row: &EntityAssetRow) -> DbResult<()> {
        let ts = utc_timestamp_str();
        let id_bytes: &[u8] = row.entity_id.as_bytes();
        self.conn
            .execute(
                "INSERT INTO entity_assets (
                    entity_id, status, archetype_id, p3d_path, blend_path,
                    offset_x, offset_y, offset_z, yaw_offset_deg, scale, notes, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT(entity_id) DO UPDATE SET
                    status = excluded.status,
                    archetype_id = COALESCE(excluded.archetype_id, entity_assets.archetype_id),
                    p3d_path = COALESCE(excluded.p3d_path, entity_assets.p3d_path),
                    blend_path = COALESCE(excluded.blend_path, entity_assets.blend_path),
                    offset_x = excluded.offset_x,
                    offset_y = excluded.offset_y,
                    offset_z = excluded.offset_z,
                    yaw_offset_deg = excluded.yaw_offset_deg,
                    scale = excluded.scale,
                    notes = COALESCE(excluded.notes, entity_assets.notes),
                    updated_at = excluded.updated_at",
                params![
                    id_bytes,
                    row.status.as_str(),
                    row.archetype_id,
                    row.p3d_path,
                    row.blend_path,
                    row.offset_x,
                    row.offset_y,
                    row.offset_z,
                    row.yaw_offset_deg,
                    row.scale,
                    row.notes,
                    ts,
                ],
            )
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?;
        Ok(())
    }

    pub fn assign_archetype_to_entities(
        &mut self,
        archetype_id: &str,
        entity_ids: &[CanonicalEntityId],
    ) -> DbResult<usize> {
        let p3d_path: String = self
            .conn
            .query_row(
                "SELECT p3d_path FROM asset_archetypes WHERE archetype_id = ?1",
                params![archetype_id],
                |r| r.get(0),
            )
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?;
        let ts = utc_timestamp_str();
        let tx = self.conn.transaction().map_err(|source| DbError::Sqlite {
            path: self.path.clone(),
            source,
        })?;
        let mut updated = 0usize;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO entity_assets (entity_id, status, archetype_id, p3d_path, updated_at)
                     VALUES (?1, 'archetype_assigned', ?2, ?3, ?4)
                     ON CONFLICT(entity_id) DO UPDATE SET
                        status = 'archetype_assigned',
                        archetype_id = excluded.archetype_id,
                        p3d_path = excluded.p3d_path,
                        updated_at = excluded.updated_at",
                )
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            for id in entity_ids {
                let id_bytes: &[u8] = id.as_bytes();
                stmt.execute(params![id_bytes, archetype_id, p3d_path, ts])
                    .map_err(|source| DbError::Sqlite {
                        path: self.path.clone(),
                        source,
                    })?;
                updated += 1;
            }
        }
        tx.commit().map_err(|source| DbError::Sqlite {
            path: self.path.clone(),
            source,
        })?;
        Ok(updated)
    }

    pub fn list_archetypes(&self) -> DbResult<Vec<AssetArchetypeRow>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT archetype_id, display_name, category, p3d_path, blend_path,
                        nominal_width_m, nominal_length_m, nominal_height_m,
                        lod_summary_json, tags_json
                 FROM asset_archetypes
                 ORDER BY category, archetype_id",
            )
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?;
        let rows = stmt
            .query_map([], |r| {
                Ok(AssetArchetypeRow {
                    archetype_id: r.get(0)?,
                    display_name: r.get(1)?,
                    category: r.get(2)?,
                    p3d_path: r.get(3)?,
                    blend_path: r.get(4)?,
                    nominal_width_m: r.get(5)?,
                    nominal_length_m: r.get(6)?,
                    nominal_height_m: r.get(7)?,
                    lod_summary_json: r.get(8)?,
                    tags_json: r.get(9)?,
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

    pub fn list_entity_assets(
        &self,
        status_filter: Option<&str>,
        archetype_filter: Option<&str>,
        limit: usize,
    ) -> DbResult<Vec<(String, Option<String>, EntityAssetRow)>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT e.id_str, e.name, a.entity_id, a.status, a.archetype_id,
                        a.p3d_path, a.blend_path, a.offset_x, a.offset_y, a.offset_z,
                        a.yaw_offset_deg, a.scale, a.notes
                 FROM entity_assets a
                 JOIN entities e ON e.entity_id = a.entity_id
                 WHERE (?1 IS NULL OR a.status = ?1)
                   AND (?2 IS NULL OR a.archetype_id = ?2)
                 ORDER BY a.updated_at DESC, e.area_m2 DESC
                 LIMIT ?3",
            )
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?;
        let rows = stmt
            .query_map(
                params![status_filter, archetype_filter, limit as i64],
                |r| {
                    let id_str: String = r.get(0)?;
                    let name: Option<String> = r.get(1)?;
                    let id_vec: Vec<u8> = r.get(2)?;
                    let mut id_arr = [0u8; 16];
                    if id_vec.len() == 16 {
                        id_arr.copy_from_slice(&id_vec);
                    }
                    let status_s: String = r.get(3)?;
                    Ok((
                        id_str,
                        name,
                        EntityAssetRow {
                            entity_id: CanonicalEntityId::from_bytes(id_arr),
                            status: AuthoringStatus::parse(&status_s)
                                .unwrap_or(AuthoringStatus::Extracted),
                            archetype_id: r.get(4)?,
                            p3d_path: r.get(5)?,
                            blend_path: r.get(6)?,
                            offset_x: r.get(7)?,
                            offset_y: r.get(8)?,
                            offset_z: r.get(9)?,
                            yaw_offset_deg: r.get(10)?,
                            scale: r.get(11)?,
                            notes: r.get(12)?,
                        },
                    ))
                },
            )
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
