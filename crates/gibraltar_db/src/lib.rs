#![forbid(unsafe_code)]
//! Exclusive SQLite storage firewall (`gibraltar_world.db`) for canonical GERS entities,
//! binary 2D geometries, provenance links, Phase 3 building/scene assets, and QA reports.

pub mod codec;
pub mod error;
pub mod registry;

pub use codec::{GeometryBlob, GeometryType};
pub use error::{DbError, DbResult};
pub use registry::{
    AssetArchetypeRow, BuildingExtractionRow, BuildingFacadeRow, BuildingReconstructionRow,
    ConflictRow, EntityAssetRow, EntityLookupRow, EntityRow, LandmarkHeightSample, Phase3Report,
    ProceduralEntityRow, ProvenanceRow, SceneDecompositionCellRow, TreePlacementRow, WorldRegistry,
    WorldRegistryReport,
};
