#![forbid(unsafe_code)]
//! Core coordinate transforms, declarative project/environment configuration, workspace paths,
//! and shared `bevy_ecs` components for the Gibraltar Arma 3 terrain pipeline.

pub mod config;
pub mod coords;
pub mod ecs;
pub mod error;

pub use config::{
    BenchmarkTierConfig, BenchmarkWrpConfig, BiomeVariantConfig, BlenderConfig,
    CoordinateFrameConfig, Dem24KmConfig, EnvConfig, HdrCalibrationConfig, KeyplaceConfig,
    KeyplaceCoordKind, ProjectConfig, ProjectMetaConfig, RoadTypeConfig, SecretString,
    SourcesConfig, UrbanZoneConfig, WorkspacePaths, World49KmConfig, ZoneBoxConfig,
};
pub use coords::{
    CoordinateFrame, Ecef, Geodetic, LocalBounds, LocalPoint, SubTileKey, Utm30N,
    deg_to_slippy_tile, ecef_to_geodetic, egm2008_undulation_m, geodetic_to_ecef,
    geodetic_to_utm30n, geodetic_to_web_mercator, utm30n_to_geodetic, web_mercator_to_geodetic,
};
pub use error::{CoreError, CoreResult};
