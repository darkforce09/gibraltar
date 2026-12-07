#![forbid(unsafe_code)]
//! Cesium ion REST endpoint client, OGC 3D Tileset spatial traversal with Google key/session
//! propagation, and deterministic disk caching.

pub mod cache;
pub mod client;
pub mod error;
pub mod traversal;

pub use cache::TileDiskCache;
pub use client::{CesiumClient, CesiumEndpoint};
pub use error::{CesiumError, CesiumResult};
pub use traversal::{
    DiscoveredTile, DiscoveryReport, LandMaskFn, LodBandCount, discover_tiles_in_region,
};
