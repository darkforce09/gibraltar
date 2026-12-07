//! Repository path resolution, declarative `gibraltar.toml` project config, and centralized `.env` config.

pub mod env;
pub mod paths;
pub mod project;

#[cfg(test)]
mod tests;

pub use env::{EnvConfig, SecretString};
pub use paths::WorkspacePaths;
pub use project::{
    BenchmarkTierConfig, BenchmarkWrpConfig, BiomeVariantConfig, BlenderConfig,
    CoordinateFrameConfig, Dem24KmConfig, HdrCalibrationConfig, KeyplaceConfig, KeyplaceCoordKind,
    ProjectConfig, ProjectMetaConfig, RoadTypeConfig, SourcesConfig, UrbanZoneConfig,
    WorkshopConfig, World49KmConfig, ZoneBoxConfig,
};
