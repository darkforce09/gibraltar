//! Structured error types for `gibraltar_spatial`.

use std::path::PathBuf;
use thiserror::Error;

pub type SpatialResult<T> = Result<T, SpatialError>;

#[derive(Debug, Error)]
pub enum SpatialError {
    #[error("unsupported or corrupted 3D tile binary payload: {reason}")]
    InvalidBinary { reason: String },

    #[error("invalid glTF JSON inside GLB: {source}")]
    InvalidGltfJson {
        #[source]
        source: serde_json::Error,
    },

    #[error("failed to read or write spatial file `{path}`: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to serialize or deserialize manifest `{path}`: {source}")]
    ManifestJson {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },

    #[error("invalid NumPy DEM file `{path}`: {reason}")]
    InvalidDemNpy { path: PathBuf, reason: String },

    #[error("invalid GeoTIFF raster `{path}`: {reason}")]
    InvalidGeoTiff { path: PathBuf, reason: String },
}
