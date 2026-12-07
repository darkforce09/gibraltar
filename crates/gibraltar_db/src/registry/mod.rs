//! SQLite world entity registry (`gibraltar_world.db`), split by domain responsibility.

mod assets_store;
mod buildings_store;
mod entities_query;
mod entities_write;
mod phase3_report;
mod rows;
mod scene_store;
mod schema;
mod world_report;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use rusqlite::Connection;

pub use rows::{
    AssetArchetypeRow, BuildingExtractionRow, BuildingFacadeRow, BuildingReconstructionRow,
    ConflictRow, EntityAssetRow, EntityLookupRow, EntityRow, LandmarkHeightSample, Phase3Report,
    ProceduralEntityRow, ProvenanceRow, SceneDecompositionCellRow, TreePlacementRow,
    WorldRegistryReport,
};

/// Single-connection SQLite handle for `gibraltar_world.db`.
pub struct WorldRegistry {
    pub(super) path: PathBuf,
    pub(super) conn: Connection,
}

impl WorldRegistry {
    pub fn path(&self) -> &Path {
        &self.path
    }
}
