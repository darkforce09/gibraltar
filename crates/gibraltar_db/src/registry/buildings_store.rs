//! Phase 3 per-building extraction, CGAL KSR reconstruction, and facade table persistence.

use gibraltar_core::ecs::CanonicalEntityId;
use rusqlite::{OptionalExtension, params};

use crate::error::{DbError, DbResult};
use crate::registry::WorldRegistry;
use crate::registry::rows::{BuildingExtractionRow, BuildingFacadeRow, BuildingReconstructionRow};
use crate::registry::schema::utc_timestamp_str;

impl WorldRegistry {
    pub fn get_building_extraction(
        &self,
        entity_id: CanonicalEntityId,
    ) -> DbResult<Option<BuildingExtractionRow>> {
        let id_bytes: &[u8] = entity_id.as_bytes();
        self.conn
            .query_row(
                "SELECT glb_path, meta_path, obb_cx, obb_cy, ground_z_m, yaw_deg,
                        dem_min_z_m, dem_max_z_m, photo_base_z_m, photo_eave_z_m,
                        photo_roof_z_m, photo_max_z_m, photo_roof_height_m, photo_eave_height_m,
                        triangle_count, vertex_count, source_tile_count, atlas_width, atlas_height,
                        glb_bytes, buffer_m
                 FROM building_extractions
                 WHERE entity_id = ?1",
                params![id_bytes],
                |r| {
                    Ok(BuildingExtractionRow {
                        entity_id,
                        glb_path: r.get(0)?,
                        meta_path: r.get(1)?,
                        obb_cx: r.get(2)?,
                        obb_cy: r.get(3)?,
                        ground_z_m: r.get(4)?,
                        yaw_deg: r.get(5)?,
                        dem_min_z_m: r.get(6)?,
                        dem_max_z_m: r.get(7)?,
                        photo_base_z_m: r.get(8)?,
                        photo_eave_z_m: r.get(9)?,
                        photo_roof_z_m: r.get(10)?,
                        photo_max_z_m: r.get(11)?,
                        photo_roof_height_m: r.get(12)?,
                        photo_eave_height_m: r.get(13)?,
                        triangle_count: r.get::<_, i64>(14)?.max(0) as u64,
                        vertex_count: r.get::<_, i64>(15)?.max(0) as u64,
                        source_tile_count: r.get::<_, i64>(16)?.max(0) as u32,
                        atlas_width: r.get::<_, i64>(17)?.max(0) as u32,
                        atlas_height: r.get::<_, i64>(18)?.max(0) as u32,
                        glb_bytes: r.get::<_, i64>(19)?.max(0) as u64,
                        buffer_m: r.get(20)?,
                    })
                },
            )
            .optional()
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })
    }

    pub fn write_building_extractions_batch(
        &mut self,
        rows: &[BuildingExtractionRow],
    ) -> DbResult<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let ts = utc_timestamp_str();
        let tx = self.conn.transaction().map_err(|source| DbError::Sqlite {
            path: self.path.clone(),
            source,
        })?;

        {
            let mut stmt_ext = tx
                .prepare_cached(
                    "INSERT INTO building_extractions (
                        entity_id, glb_path, meta_path, obb_cx, obb_cy, ground_z_m, yaw_deg,
                        dem_min_z_m, dem_max_z_m, photo_base_z_m, photo_eave_z_m,
                        photo_roof_z_m, photo_max_z_m, photo_roof_height_m, photo_eave_height_m,
                        triangle_count, vertex_count, source_tile_count, atlas_width, atlas_height,
                        glb_bytes, buffer_m, extracted_at
                     ) VALUES (
                        ?1, ?2, ?3, ?4, ?5, ?6, ?7,
                        ?8, ?9, ?10, ?11,
                        ?12, ?13, ?14, ?15,
                        ?16, ?17, ?18, ?19, ?20,
                        ?21, ?22, ?23
                     )
                     ON CONFLICT(entity_id) DO UPDATE SET
                        glb_path = excluded.glb_path,
                        meta_path = excluded.meta_path,
                        obb_cx = excluded.obb_cx,
                        obb_cy = excluded.obb_cy,
                        ground_z_m = excluded.ground_z_m,
                        yaw_deg = excluded.yaw_deg,
                        dem_min_z_m = excluded.dem_min_z_m,
                        dem_max_z_m = excluded.dem_max_z_m,
                        photo_base_z_m = excluded.photo_base_z_m,
                        photo_eave_z_m = excluded.photo_eave_z_m,
                        photo_roof_z_m = excluded.photo_roof_z_m,
                        photo_max_z_m = excluded.photo_max_z_m,
                        photo_roof_height_m = excluded.photo_roof_height_m,
                        photo_eave_height_m = excluded.photo_eave_height_m,
                        triangle_count = excluded.triangle_count,
                        vertex_count = excluded.vertex_count,
                        source_tile_count = excluded.source_tile_count,
                        atlas_width = excluded.atlas_width,
                        atlas_height = excluded.atlas_height,
                        glb_bytes = excluded.glb_bytes,
                        buffer_m = excluded.buffer_m,
                        extracted_at = excluded.extracted_at",
                )
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;

            let mut stmt_ent = tx
                .prepare_cached(
                    "UPDATE entities
                     SET ground_z_m = ?2,
                         photo_roof_height_m = ?3,
                         photo_eave_height_m = ?4
                     WHERE entity_id = ?1",
                )
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;

            let mut stmt_asset = tx
                .prepare_cached(
                    "INSERT INTO entity_assets (entity_id, status, updated_at)
                     VALUES (?1, 'extracted', ?2)
                     ON CONFLICT(entity_id) DO NOTHING",
                )
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;

            for r in rows {
                let id_bytes: &[u8] = r.entity_id.as_bytes();
                stmt_ext
                    .execute(params![
                        id_bytes,
                        r.glb_path,
                        r.meta_path,
                        r.obb_cx,
                        r.obb_cy,
                        r.ground_z_m,
                        r.yaw_deg,
                        r.dem_min_z_m,
                        r.dem_max_z_m,
                        r.photo_base_z_m,
                        r.photo_eave_z_m,
                        r.photo_roof_z_m,
                        r.photo_max_z_m,
                        r.photo_roof_height_m,
                        r.photo_eave_height_m,
                        r.triangle_count as i64,
                        r.vertex_count as i64,
                        i64::from(r.source_tile_count),
                        i64::from(r.atlas_width),
                        i64::from(r.atlas_height),
                        r.glb_bytes as i64,
                        r.buffer_m,
                        ts,
                    ])
                    .map_err(|source| DbError::Sqlite {
                        path: self.path.clone(),
                        source,
                    })?;

                stmt_ent
                    .execute(params![
                        id_bytes,
                        r.ground_z_m,
                        r.photo_roof_height_m,
                        r.photo_eave_height_m,
                    ])
                    .map_err(|source| DbError::Sqlite {
                        path: self.path.clone(),
                        source,
                    })?;

                stmt_asset
                    .execute(params![id_bytes, ts])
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

    pub fn get_building_reconstruction(
        &self,
        entity_id: CanonicalEntityId,
    ) -> DbResult<Option<BuildingReconstructionRow>> {
        let id_bytes: &[u8] = entity_id.as_bytes();
        self.conn
            .query_row(
                "SELECT ksr_glb_path, recon_json_path, input_tris, output_polys, output_tris,
                        plane_count, wall_count, roof_count, overhang_count, stair_ramp_count,
                        is_watertight, elapsed_ms, params_json
                 FROM building_reconstructions
                 WHERE entity_id = ?1",
                params![id_bytes],
                |r| {
                    Ok(BuildingReconstructionRow {
                        entity_id,
                        ksr_glb_path: r.get(0)?,
                        recon_json_path: r.get(1)?,
                        input_tris: r.get::<_, i64>(2)?.max(0) as u64,
                        output_polys: r.get::<_, i64>(3)?.max(0) as u64,
                        output_tris: r.get::<_, i64>(4)?.max(0) as u64,
                        plane_count: r.get::<_, i64>(5)?.max(0) as u32,
                        wall_count: r.get::<_, i64>(6)?.max(0) as u32,
                        roof_count: r.get::<_, i64>(7)?.max(0) as u32,
                        overhang_count: r.get::<_, i64>(8)?.max(0) as u32,
                        stair_ramp_count: r.get::<_, i64>(9)?.max(0) as u32,
                        is_watertight: r.get::<_, i64>(10)? != 0,
                        elapsed_ms: r.get::<_, i64>(11)?.max(0) as u64,
                        params_json: r.get(12)?,
                    })
                },
            )
            .optional()
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })
    }

    pub fn write_building_reconstructions_batch(
        &mut self,
        rows: &[BuildingReconstructionRow],
    ) -> DbResult<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let ts = utc_timestamp_str();
        let tx = self.conn.transaction().map_err(|source| DbError::Sqlite {
            path: self.path.clone(),
            source,
        })?;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO building_reconstructions (
                        entity_id, ksr_glb_path, recon_json_path, input_tris, output_polys,
                        output_tris, plane_count, wall_count, roof_count, overhang_count,
                        stair_ramp_count, is_watertight, elapsed_ms, params_json, reconstructed_at
                     ) VALUES (
                        ?1, ?2, ?3, ?4, ?5,
                        ?6, ?7, ?8, ?9, ?10,
                        ?11, ?12, ?13, ?14, ?15
                     )
                     ON CONFLICT(entity_id) DO UPDATE SET
                        ksr_glb_path = excluded.ksr_glb_path,
                        recon_json_path = excluded.recon_json_path,
                        input_tris = excluded.input_tris,
                        output_polys = excluded.output_polys,
                        output_tris = excluded.output_tris,
                        plane_count = excluded.plane_count,
                        wall_count = excluded.wall_count,
                        roof_count = excluded.roof_count,
                        overhang_count = excluded.overhang_count,
                        stair_ramp_count = excluded.stair_ramp_count,
                        is_watertight = excluded.is_watertight,
                        elapsed_ms = excluded.elapsed_ms,
                        params_json = excluded.params_json,
                        reconstructed_at = excluded.reconstructed_at",
                )
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;

            for r in rows {
                let id_bytes: &[u8] = r.entity_id.as_bytes();
                stmt.execute(params![
                    id_bytes,
                    r.ksr_glb_path,
                    r.recon_json_path,
                    r.input_tris as i64,
                    r.output_polys as i64,
                    r.output_tris as i64,
                    i64::from(r.plane_count),
                    i64::from(r.wall_count),
                    i64::from(r.roof_count),
                    i64::from(r.overhang_count),
                    i64::from(r.stair_ramp_count),
                    i64::from(r.is_watertight),
                    r.elapsed_ms as i64,
                    r.params_json,
                    ts,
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

    pub fn get_building_facade(
        &self,
        entity_id: CanonicalEntityId,
    ) -> DbResult<Option<BuildingFacadeRow>> {
        let id_bytes: &[u8] = entity_id.as_bytes();
        self.conn
            .query_row(
                "SELECT facade_glb_path, facade_json_path, interior_mode, facades_analyzed,
                        windows_stamped, doors_stamped, arches_stamped, shutters_stamped,
                        stairs_stepped, floor_slabs_built, output_tris, elapsed_ms, params_json
                 FROM building_facades
                 WHERE entity_id = ?1",
                params![id_bytes],
                |r| {
                    Ok(BuildingFacadeRow {
                        entity_id,
                        facade_glb_path: r.get(0)?,
                        facade_json_path: r.get(1)?,
                        interior_mode: r.get(2)?,
                        facades_analyzed: r.get::<_, i64>(3)?.max(0) as u32,
                        windows_stamped: r.get::<_, i64>(4)?.max(0) as u32,
                        doors_stamped: r.get::<_, i64>(5)?.max(0) as u32,
                        arches_stamped: r.get::<_, i64>(6)?.max(0) as u32,
                        shutters_stamped: r.get::<_, i64>(7)?.max(0) as u32,
                        stairs_stepped: r.get::<_, i64>(8)?.max(0) as u32,
                        floor_slabs_built: r.get::<_, i64>(9)?.max(0) as u32,
                        output_tris: r.get::<_, i64>(10)?.max(0) as u64,
                        elapsed_ms: r.get::<_, i64>(11)?.max(0) as u64,
                        params_json: r.get(12)?,
                    })
                },
            )
            .optional()
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })
    }

    pub fn write_building_facades_batch(&mut self, rows: &[BuildingFacadeRow]) -> DbResult<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let ts = utc_timestamp_str();
        let tx = self.conn.transaction().map_err(|source| DbError::Sqlite {
            path: self.path.clone(),
            source,
        })?;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO building_facades (
                        entity_id, facade_glb_path, facade_json_path, interior_mode,
                        facades_analyzed, windows_stamped, doors_stamped, arches_stamped,
                        shutters_stamped, stairs_stepped, floor_slabs_built, output_tris,
                        elapsed_ms, params_json, processed_at
                     ) VALUES (
                        ?1, ?2, ?3, ?4,
                        ?5, ?6, ?7, ?8,
                        ?9, ?10, ?11, ?12,
                        ?13, ?14, ?15
                     )
                     ON CONFLICT(entity_id) DO UPDATE SET
                        facade_glb_path = excluded.facade_glb_path,
                        facade_json_path = excluded.facade_json_path,
                        interior_mode = excluded.interior_mode,
                        facades_analyzed = excluded.facades_analyzed,
                        windows_stamped = excluded.windows_stamped,
                        doors_stamped = excluded.doors_stamped,
                        arches_stamped = excluded.arches_stamped,
                        shutters_stamped = excluded.shutters_stamped,
                        stairs_stepped = excluded.stairs_stepped,
                        floor_slabs_built = excluded.floor_slabs_built,
                        output_tris = excluded.output_tris,
                        elapsed_ms = excluded.elapsed_ms,
                        params_json = excluded.params_json,
                        processed_at = excluded.processed_at",
                )
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;

            for r in rows {
                let id_bytes: &[u8] = r.entity_id.as_bytes();
                stmt.execute(params![
                    id_bytes,
                    r.facade_glb_path,
                    r.facade_json_path,
                    r.interior_mode,
                    i64::from(r.facades_analyzed),
                    i64::from(r.windows_stamped),
                    i64::from(r.doors_stamped),
                    i64::from(r.arches_stamped),
                    i64::from(r.shutters_stamped),
                    i64::from(r.stairs_stepped),
                    i64::from(r.floor_slabs_built),
                    r.output_tris as i64,
                    r.elapsed_ms as i64,
                    r.params_json,
                    ts,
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
}
