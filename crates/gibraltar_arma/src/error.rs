//! Structured error types for Arma 3 binary formats, imagery generation, and toolchain commands.

use std::path::PathBuf;

use thiserror::Error;

pub type ArmaResult<T> = Result<T, ArmaError>;

#[derive(Debug, Error)]
pub enum ArmaError {
    #[error("file I/O error at `{path}`: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("image error at `{context}`: {reason}")]
    Image { context: String, reason: String },

    #[error("invalid WRP/OPRW format at `{path}`: {reason}")]
    InvalidWrp { path: PathBuf, reason: String },

    #[error("invalid shapefile input: {reason}")]
    InvalidShapefile { reason: String },

    #[error("external tool `{tool}` failed (exit {exit_code:?}): {stderr}")]
    ToolFailed {
        tool: String,
        exit_code: Option<i32>,
        stderr: String,
    },

    #[error("JSON parse error at `{path}`: {source}")]
    Json {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
}
