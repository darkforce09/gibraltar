//! Aggregate Phase 2 entity registry QA report generation.

use std::collections::BTreeMap;

use gibraltar_core::ecs::{EntityKind, IdAuthority};

use crate::error::{DbError, DbResult};
use crate::registry::WorldRegistry;
use crate::registry::rows::WorldRegistryReport;

impl WorldRegistry {
    pub fn generate_report(&self) -> DbResult<WorldRegistryReport> {
        let mut meta = BTreeMap::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT key, value FROM meta ORDER BY key")
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            for r in rows {
                let (k, v) = r.map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
                meta.insert(k, v);
            }
        }

        let total_entities = self
            .conn
            .query_row("SELECT COUNT(*) FROM entities", [], |r| r.get::<_, i64>(0))
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?
            .max(0) as usize;

        let distinct_cells = self
            .conn
            .query_row("SELECT COUNT(DISTINCT cell_id) FROM entities", [], |r| {
                r.get::<_, i64>(0)
            })
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?
            .max(0) as usize;

        let mut by_kind = BTreeMap::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT kind, COUNT(*) FROM entities GROUP BY kind ORDER BY kind")
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, u8>(0)?, r.get::<_, i64>(1)?)))
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            for r in rows {
                let (k, cnt) = r.map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
                let label = EntityKind::from_u8(k)
                    .map(EntityKind::label)
                    .unwrap_or("Unknown");
                by_kind.insert(label.to_owned(), cnt.max(0) as usize);
            }
        }

        let mut buildings_by_authority = BTreeMap::new();
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT authority, COUNT(*) FROM entities WHERE kind = 0 GROUP BY authority ORDER BY authority",
                )
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, u8>(0)?, r.get::<_, i64>(1)?)))
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            for r in rows {
                let (auth, cnt) = r.map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
                let label = IdAuthority::from_u8(auth)
                    .map(IdAuthority::label)
                    .unwrap_or("Unknown");
                buildings_by_authority.insert(label.to_owned(), cnt.max(0) as usize);
            }
        }

        let mut provenance_by_dataset_and_tier = BTreeMap::new();
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT dataset, match_tier, COUNT(*) FROM provenance GROUP BY dataset, match_tier ORDER BY dataset, match_tier",
                )
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, u8>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                })
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            for r in rows {
                let (ds, tier, cnt) = r.map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
                let tier_name = match tier {
                    0 => "Primary",
                    1 => "ExactOsmRecordId",
                    2 => "SpatialIoU",
                    3 => "SpatialContainment",
                    4 => "FallbackMinted",
                    _ => "Other",
                };
                provenance_by_dataset_and_tier
                    .insert(format!("{ds} ({tier_name})"), cnt.max(0) as usize);
            }
        }

        let building_parts_linked_to_parent = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM entities WHERE kind = 1 AND parent_id IS NOT NULL",
                [],
                |r| r.get::<_, i64>(0),
            )
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?
            .max(0) as usize;

        let mut conflict_counts_by_kind = BTreeMap::new();
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT kind, COUNT(*) FROM conflation_conflicts GROUP BY kind ORDER BY kind",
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
                conflict_counts_by_kind.insert(k, cnt.max(0) as usize);
            }
        }

        let mut named_landmarks_sample = Vec::new();
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT name, id_str, authority, height_m FROM entities
                     WHERE kind = 0 AND name IS NOT NULL AND length(trim(name)) > 0
                     ORDER BY area_m2 DESC LIMIT 20",
                )
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, u8>(2)?,
                        r.get::<_, Option<f64>>(3)?,
                    ))
                })
                .map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
            for r in rows {
                let (name, id_str, auth, h) = r.map_err(|source| DbError::Sqlite {
                    path: self.path.clone(),
                    source,
                })?;
                let auth_str = IdAuthority::from_u8(auth)
                    .map(IdAuthority::label)
                    .unwrap_or("Unknown")
                    .to_owned();
                named_landmarks_sample.push((name, id_str, auth_str, h));
            }
        }

        Ok(WorldRegistryReport {
            meta,
            total_entities,
            by_kind,
            buildings_by_authority,
            provenance_by_dataset_and_tier,
            building_parts_linked_to_parent,
            conflict_counts_by_kind,
            named_landmarks_sample,
            distinct_cells,
        })
    }
}
