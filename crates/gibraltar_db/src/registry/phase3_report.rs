//! Aggregate Phase 3 building extraction, KSR, facade, asset, and scene decomposition QA report.

use std::collections::BTreeMap;

use crate::error::{DbError, DbResult};
use crate::registry::WorldRegistry;
use crate::registry::rows::{LandmarkHeightSample, Phase3Report};

impl WorldRegistry {
    pub fn generate_phase3_report(&self) -> DbResult<Phase3Report> {
        let total_buildings = self
            .conn
            .query_row("SELECT COUNT(*) FROM entities WHERE kind = 0", [], |r| {
                r.get::<_, i64>(0)
            })
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?
            .max(0) as usize;

        let (
            extracted_buildings,
            total_building_tris,
            total_building_glb_bytes,
            measured_height_count,
        ) = self
            .conn
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(triangle_count), 0),
                        COALESCE(SUM(glb_bytes), 0), COUNT(photo_roof_height_m)
                 FROM building_extractions",
                [],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?.max(0) as usize,
                        r.get::<_, i64>(1)?.max(0) as u64,
                        r.get::<_, i64>(2)?.max(0) as u64,
                        r.get::<_, i64>(3)?.max(0) as usize,
                    ))
                },
            )
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?;

        let mut height_deltas = Vec::new();
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT photo_roof_height_m - height_m
                     FROM entities
                     WHERE kind = 0 AND photo_roof_height_m IS NOT NULL AND height_m IS NOT NULL",
                )
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            let rows = stmt
                .query_map([], |r| r.get::<_, f64>(0))
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            for r in rows {
                height_deltas.push(r.map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?);
            }
        }
        height_deltas.sort_by(f64::total_cmp);
        let median_photo_vs_overture_height_delta_m =
            (!height_deltas.is_empty()).then(|| height_deltas[height_deltas.len() / 2]);

        let mut assets_by_status = BTreeMap::new();
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT status, COUNT(*) FROM entity_assets GROUP BY status ORDER BY status",
                )
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            for r in rows {
                let (k, cnt) = r.map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
                assets_by_status.insert(k, cnt.max(0) as usize);
            }
        }

        let archetype_count = self
            .conn
            .query_row("SELECT COUNT(*) FROM asset_archetypes", [], |r| {
                r.get::<_, i64>(0)
            })
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?
            .max(0) as usize;

        let (
            decomposed_cells,
            total_vehicle_tris_stripped,
            total_vehicle_clusters,
            total_cliff_tris,
            total_cliff_area_m2,
        ) = self
            .conn
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(vehicle_tris_stripped), 0),
                        COALESCE(SUM(vehicle_clusters), 0),
                        COALESCE(SUM(cliff_tris), 0),
                        COALESCE(SUM(cliff_area_m2), 0.0)
                 FROM scene_decomposition_cells",
                [],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?.max(0) as usize,
                        r.get::<_, i64>(1)?.max(0) as u64,
                        r.get::<_, i64>(2)?.max(0) as u64,
                        r.get::<_, i64>(3)?.max(0) as u64,
                        r.get::<_, f64>(4)?,
                    ))
                },
            )
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?;

        let total_trees = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM entities WHERE kind = 8 AND COALESCE(subtype, 'tree') = 'tree'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?
            .max(0) as usize;

        let total_shrubs = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM entities WHERE kind = 8 AND subtype = 'shrub'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?
            .max(0) as usize;

        let mut trees_by_class = BTreeMap::new();
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT COALESCE(class, 'unknown'), COUNT(*)
                     FROM entities WHERE kind = 8
                     GROUP BY class ORDER BY COUNT(*) DESC",
                )
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            for r in rows {
                let (k, cnt) = r.map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
                trees_by_class.insert(k, cnt.max(0) as usize);
            }
        }

        let mut infra_segments_by_class = BTreeMap::new();
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT COALESCE(class, 'unknown'), COUNT(*)
                     FROM entities WHERE kind = 10 AND authority = 4
                     GROUP BY class ORDER BY COUNT(*) DESC",
                )
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            for r in rows {
                let (k, cnt) = r.map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
                infra_segments_by_class.insert(k, cnt.max(0) as usize);
            }
        }

        let cliff_mesh_count = self
            .conn
            .query_row("SELECT COUNT(*) FROM entities WHERE kind = 9", [], |r| {
                r.get::<_, i64>(0)
            })
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?
            .max(0) as usize;

        let mut bg_deltas = Vec::new();
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT bare_ground_dem_median_delta_m
                     FROM scene_decomposition_cells
                     WHERE bare_ground_dem_median_delta_m IS NOT NULL",
                )
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            let rows = stmt
                .query_map([], |r| r.get::<_, f64>(0))
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            for r in rows {
                bg_deltas.push(r.map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?);
            }
        }
        bg_deltas.sort_by(f64::total_cmp);
        let bare_ground_median_dem_delta_m =
            (!bg_deltas.is_empty()).then(|| bg_deltas[bg_deltas.len() / 2]);

        let mut landmark_heights_sample = Vec::new();
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT e.name, e.id_str, e.height_m, x.photo_roof_height_m,
                            x.photo_eave_height_m, x.triangle_count
                     FROM entities e
                     JOIN building_extractions x ON x.entity_id = e.entity_id
                     WHERE e.kind = 0 AND e.name IS NOT NULL AND length(trim(e.name)) > 0
                     ORDER BY e.area_m2 DESC
                     LIMIT 15",
                )
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            let rows = stmt
                .query_map([], |r| {
                    Ok(LandmarkHeightSample {
                        name: r.get(0)?,
                        id_str: r.get(1)?,
                        overture_height_m: r.get(2)?,
                        photo_roof_height_m: r.get(3)?,
                        photo_eave_height_m: r.get(4)?,
                        triangle_count: r.get::<_, i64>(5)?.max(0) as u64,
                    })
                })
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            for r in rows {
                landmark_heights_sample.push(r.map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?);
            }
        }

        let (reconstructed_buildings, total_ksr_tris) = self
            .conn
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(output_tris), 0) FROM building_reconstructions",
                [],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?.max(0) as usize,
                        r.get::<_, i64>(1)?.max(0) as u64,
                    ))
                },
            )
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?;

        let (
            facade_buildings,
            total_facade_tris,
            total_windows_stamped,
            total_doors_stamped,
            total_stairs_stepped,
        ) = self
            .conn
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(output_tris), 0),
                        COALESCE(SUM(windows_stamped + arches_stamped), 0),
                        COALESCE(SUM(doors_stamped), 0),
                        COALESCE(SUM(stairs_stepped), 0)
                 FROM building_facades",
                [],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?.max(0) as usize,
                        r.get::<_, i64>(1)?.max(0) as u64,
                        r.get::<_, i64>(2)?.max(0) as u64,
                        r.get::<_, i64>(3)?.max(0) as u64,
                        r.get::<_, i64>(4)?.max(0) as u64,
                    ))
                },
            )
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?;

        Ok(Phase3Report {
            total_buildings,
            extracted_buildings,
            reconstructed_buildings,
            total_ksr_tris,
            facade_buildings,
            total_facade_tris,
            total_windows_stamped,
            total_doors_stamped,
            total_stairs_stepped,
            total_building_tris,
            total_building_glb_bytes,
            measured_height_count,
            height_delta_sample_count: height_deltas.len(),
            median_photo_vs_overture_height_delta_m,
            assets_by_status,
            archetype_count,
            decomposed_cells,
            total_vehicle_tris_stripped,
            total_vehicle_clusters,
            total_trees,
            total_shrubs,
            trees_by_class,
            infra_segments_by_class,
            cliff_mesh_count,
            total_cliff_tris,
            total_cliff_area_m2,
            bare_ground_median_dem_delta_m,
            landmark_heights_sample,
        })
    }
}
