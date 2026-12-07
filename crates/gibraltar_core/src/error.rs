//! Structured error types for `gibraltar_core`.

use std::path::PathBuf;
use thiserror::Error;

pub type CoreResult<T> = Result<T, CoreError>;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error(
        "missing required environment variable `{name}`; set it in `.env` or the process environment"
    )]
    MissingEnvVar { name: &'static str },

    #[error("failed to read or write file `{path}`: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to parse JSON from `{path}`: {source}")]
    Json {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },

    #[error("failed to parse TOML configuration from `{path}`: {source}")]
    Toml {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },

    #[error("invalid project configuration: {reason}")]
    ConfigValidation { reason: String },

    #[error("invalid coordinate bounds: {reason}")]
    InvalidBounds { reason: String },
}
