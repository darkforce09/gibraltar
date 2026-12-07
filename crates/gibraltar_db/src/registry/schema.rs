//! SQLite DDL schema, idempotent Phase 3 migrations, and connection lifecycle.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, params};

use crate::error::{DbError, DbResult};
use crate::registry::WorldRegistry;

pub(super) const SCHEMA_SQL: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;
PRAGMA temp_store = MEMORY;

CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS entities (
    entity_id    BLOB PRIMARY KEY,
    id_str       TEXT NOT NULL UNIQUE,
    authority    INTEGER NOT NULL,
    kind         INTEGER NOT NULL,
    cell_id      INTEGER NOT NULL,
    parent_id    BLOB,
    name         TEXT,
    class        TEXT,
    subtype      TEXT,
    district     TEXT,
    min_x        REAL NOT NULL,
    min_y        REAL NOT NULL,
    max_x        REAL NOT NULL,
    max_y        REAL NOT NULL,
    centroid_x   REAL NOT NULL,
    centroid_y   REAL NOT NULL,
    area_m2      REAL NOT NULL,
    height_m     REAL,
    min_height_m REAL,
    num_floors   INTEGER,
    roof_shape   TEXT,
    roof_color   TEXT,
    facade_color TEXT,
    obb_yaw_deg  REAL,
    obb_width_m  REAL,
    obb_length_m REAL,
    tags_json    TEXT NOT NULL DEFAULT '{}'
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS geometries (
    entity_id   BLOB PRIMARY KEY,
    geom_type   INTEGER NOT NULL,
    coords_blob BLOB NOT NULL,
    FOREIGN KEY (entity_id) REFERENCES entities(entity_id) ON DELETE CASCADE
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS provenance (
    entity_id  BLOB NOT NULL,
    dataset    TEXT NOT NULL,
    record_id  TEXT NOT NULL,
    match_tier INTEGER NOT NULL,
    iou        REAL,
    PRIMARY KEY (entity_id, dataset, record_id),
    FOREIGN KEY (entity_id) REFERENCES entities(entity_id) ON DELETE CASCADE
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS conflation_conflicts (
    conflict_id          INTEGER PRIMARY KEY AUTOINCREMENT,
    cell_id              INTEGER NOT NULL,
    kind                 TEXT NOT NULL,
    source_dataset       TEXT NOT NULL,
    source_record_id     TEXT NOT NULL,
    candidate_ids_json   TEXT NOT NULL,
    centroid_x           REAL NOT NULL,
    centroid_y           REAL NOT NULL,
    area_m2              REAL NOT NULL,
    details              TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_entities_cell_kind ON entities(cell_id, kind);
CREATE INDEX IF NOT EXISTS idx_entities_authority_kind ON entities(authority, kind);
CREATE INDEX IF NOT EXISTS idx_entities_parent ON entities(parent_id) WHERE parent_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_entities_name ON entities(name) WHERE name IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_provenance_source ON provenance(dataset, record_id);
CREATE INDEX IF NOT EXISTS idx_conflicts_cell ON conflation_conflicts(cell_id);
"#;

const PHASE3_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS building_extractions (
    entity_id            BLOB PRIMARY KEY,
    glb_path             TEXT NOT NULL,
    meta_path            TEXT NOT NULL,
    obb_cx               REAL NOT NULL,
    obb_cy               REAL NOT NULL,
    ground_z_m           REAL NOT NULL,
    yaw_deg              REAL NOT NULL,
    dem_min_z_m          REAL NOT NULL,
    dem_max_z_m          REAL NOT NULL,
    photo_base_z_m       REAL,
    photo_eave_z_m       REAL,
    photo_roof_z_m       REAL,
    photo_max_z_m        REAL,
    photo_roof_height_m  REAL,
    photo_eave_height_m  REAL,
    triangle_count       INTEGER NOT NULL,
    vertex_count         INTEGER NOT NULL,
    source_tile_count    INTEGER NOT NULL,
    atlas_width          INTEGER NOT NULL,
    atlas_height         INTEGER NOT NULL,
    glb_bytes            INTEGER NOT NULL,
    buffer_m             REAL NOT NULL,
    extracted_at         TEXT NOT NULL,
    FOREIGN KEY (entity_id) REFERENCES entities(entity_id) ON DELETE CASCADE
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS asset_archetypes (
    archetype_id     TEXT PRIMARY KEY,
    display_name     TEXT NOT NULL,
    category         TEXT NOT NULL,
    p3d_path         TEXT NOT NULL,
    blend_path       TEXT,
    nominal_width_m  REAL,
    nominal_length_m REAL,
    nominal_height_m REAL,
    lod_summary_json TEXT NOT NULL DEFAULT '{}',
    tags_json        TEXT NOT NULL DEFAULT '{}',
    updated_at       TEXT NOT NULL
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS entity_assets (
    entity_id      BLOB PRIMARY KEY,
    status         TEXT NOT NULL,
    archetype_id   TEXT,
    p3d_path       TEXT,
    blend_path     TEXT,
    offset_x       REAL NOT NULL DEFAULT 0.0,
    offset_y       REAL NOT NULL DEFAULT 0.0,
    offset_z       REAL NOT NULL DEFAULT 0.0,
    yaw_offset_deg REAL NOT NULL DEFAULT 0.0,
    scale          REAL NOT NULL DEFAULT 1.0,
    notes          TEXT,
    updated_at     TEXT NOT NULL,
    FOREIGN KEY (entity_id) REFERENCES entities(entity_id) ON DELETE CASCADE,
    FOREIGN KEY (archetype_id) REFERENCES asset_archetypes(archetype_id) ON DELETE SET NULL
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS scene_decomposition_cells (
    cell_id                        INTEGER PRIMARY KEY,
    source_tile_count              INTEGER NOT NULL,
    total_source_tris              INTEGER NOT NULL,
    building_tris                  INTEGER NOT NULL,
    vehicle_tris_stripped          INTEGER NOT NULL,
    vehicle_clusters               INTEGER NOT NULL,
    vegetation_tris                INTEGER NOT NULL,
    tree_clusters                  INTEGER NOT NULL,
    shrub_clusters                 INTEGER NOT NULL,
    infra_segments                 INTEGER NOT NULL,
    cliff_tris                     INTEGER NOT NULL,
    cliff_area_m2                  REAL NOT NULL,
    cliff_glb_path                 TEXT,
    bare_ground_tris               INTEGER NOT NULL,
    bare_ground_dem_median_delta_m REAL,
    bare_ground_glb_path           TEXT,
    processed_at                   TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS building_reconstructions (
    entity_id         BLOB PRIMARY KEY,
    ksr_glb_path      TEXT NOT NULL,
    recon_json_path   TEXT NOT NULL,
    input_tris        INTEGER NOT NULL,
    output_polys      INTEGER NOT NULL,
    output_tris       INTEGER NOT NULL,
    plane_count       INTEGER NOT NULL,
    wall_count        INTEGER NOT NULL,
    roof_count        INTEGER NOT NULL,
    overhang_count    INTEGER NOT NULL,
    stair_ramp_count  INTEGER NOT NULL,
    is_watertight     INTEGER NOT NULL,
    elapsed_ms        INTEGER NOT NULL,
    params_json       TEXT NOT NULL DEFAULT '{}',
    reconstructed_at  TEXT NOT NULL,
    FOREIGN KEY (entity_id) REFERENCES entities(entity_id) ON DELETE CASCADE
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS building_facades (
    entity_id         BLOB PRIMARY KEY,
    facade_glb_path   TEXT NOT NULL,
    facade_json_path  TEXT NOT NULL,
    interior_mode     TEXT NOT NULL,
    facades_analyzed  INTEGER NOT NULL,
    windows_stamped   INTEGER NOT NULL,
    doors_stamped     INTEGER NOT NULL,
    arches_stamped    INTEGER NOT NULL,
    shutters_stamped  INTEGER NOT NULL,
    stairs_stepped    INTEGER NOT NULL,
    floor_slabs_built INTEGER NOT NULL,
    output_tris       INTEGER NOT NULL,
    elapsed_ms        INTEGER NOT NULL,
    params_json       TEXT NOT NULL DEFAULT '{}',
    processed_at      TEXT NOT NULL,
    FOREIGN KEY (entity_id) REFERENCES entities(entity_id) ON DELETE CASCADE
) WITHOUT ROWID;

CREATE INDEX IF NOT EXISTS idx_entities_bbox ON entities(kind, min_x, max_x, min_y, max_y);
CREATE INDEX IF NOT EXISTS idx_entity_assets_status ON entity_assets(status);
CREATE INDEX IF NOT EXISTS idx_entity_assets_archetype ON entity_assets(archetype_id) WHERE archetype_id IS NOT NULL;
"#;

pub(super) fn utc_timestamp_str() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("unix:{secs}")
}

fn ensure_phase3_migrations(conn: &Connection, path: &Path) -> DbResult<()> {
    let mut existing_cols = HashSet::new();
    {
        let mut stmt = conn
            .prepare("PRAGMA table_info(entities)")
            .map_err(|source| DbError::Sqlite {
                path: path.to_path_buf(),
                source,
            })?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(|source| DbError::Sqlite {
                path: path.to_path_buf(),
                source,
            })?;
        for col in rows {
            existing_cols.insert(col.map_err(|source| DbError::Sqlite {
                path: path.to_path_buf(),
                source,
            })?);
        }
    }

    for (col_name, col_type) in [
        ("ground_z_m", "REAL"),
        ("photo_roof_height_m", "REAL"),
        ("photo_eave_height_m", "REAL"),
    ] {
        if !existing_cols.contains(col_name) {
            let sql = format!("ALTER TABLE entities ADD COLUMN {col_name} {col_type}");
            conn.execute_batch(&sql).map_err(|source| DbError::Sqlite {
                path: path.to_path_buf(),
                source,
            })?;
        }
    }

    conn.execute_batch(PHASE3_SCHEMA_SQL)
        .map_err(|source| DbError::Sqlite {
            path: path.to_path_buf(),
            source,
        })
}

impl WorldRegistry {
    pub fn open(path: impl Into<PathBuf>) -> DbResult<Self> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| DbError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let conn = Connection::open(&path).map_err(|source| DbError::Sqlite {
            path: path.clone(),
            source,
        })?;
        conn.execute_batch(SCHEMA_SQL)
            .map_err(|source| DbError::Sqlite {
                path: path.clone(),
                source,
            })?;
        ensure_phase3_migrations(&conn, &path)?;
        Ok(Self { path, conn })
    }

    pub fn clear_all(&mut self) -> DbResult<()> {
        self.conn
            .execute_batch(
                "DELETE FROM conflation_conflicts;
                 DELETE FROM provenance;
                 DELETE FROM geometries;
                 DELETE FROM entities;",
            )
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })
    }

    pub fn set_meta(&mut self, key: &str, value: &str) -> DbResult<()> {
        self.conn
            .execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map_err(|source| DbError::Sqlite {
                path: self.path.clone(),
                source,
            })?;
        Ok(())
    }
}
