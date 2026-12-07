//! Typed error definitions for `gibraltar_pipeline` schedules and build stages.

use std::path::PathBuf;
use thiserror::Error;

pub type PipelineResult<T> = Result<T, PipelineError>;

#[derive(Debug, Error)]
pub enum PipelineError {
    #[error(transparent)]
    Core(#[from] gibraltar_core::CoreError),

    #[error(transparent)]
    Spatial(#[from] gibraltar_spatial::SpatialError),

    #[error(transparent)]
    Cesium(#[from] gibraltar_cesium::CesiumError),

    #[error(transparent)]
    Db(#[from] gibraltar_db::DbError),

    #[error(transparent)]
    Ingest(#[from] gibraltar_ingest::IngestError),

    #[error(transparent)]
    Arma(#[from] gibraltar_arma::ArmaError),

    #[error("failed to create async runtime: {source}")]
    RuntimeBuild {
        #[source]
        source: std::io::Error,
    },

    #[error("pipeline I/O error at `{path}`: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("invalid NumPy DEM file `{path}`: {reason}")]
    InvalidDemNpy { path: PathBuf, reason: String },

    #[error("pipeline configuration error: {reason}")]
    Config { reason: String },

    #[error("external process `{tool}` failed: {reason}")]
    ProcessFailed { tool: String, reason: String },
}
