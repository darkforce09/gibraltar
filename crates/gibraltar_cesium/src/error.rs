//! Structured error types for `gibraltar_cesium`.

use std::path::PathBuf;
use thiserror::Error;

pub type CesiumResult<T> = Result<T, CesiumError>;

#[derive(Debug, Error)]
pub enum CesiumError {
    #[error("HTTP client construction failed: {source}")]
    ClientBuild {
        #[source]
        source: reqwest::Error,
    },

    #[error("HTTP request to `{url}` failed: {source}")]
    HttpRequest {
        url: String,
        #[source]
        source: reqwest::Error,
    },

    #[error("HTTP {status} from `{url}`: {body_preview}")]
    HttpStatus {
        url: String,
        status: u16,
        body_preview: String,
    },

    #[error("invalid URL `{input}`: {source}")]
    InvalidUrl {
        input: String,
        #[source]
        source: url::ParseError,
    },

    #[error("unexpected Cesium ion endpoint payload: {reason}")]
    UnexpectedEndpoint { reason: String },

    #[error("failed to parse 3D tileset JSON from `{url}`: {source}")]
    TilesetJson {
        url: String,
        #[source]
        source: serde_json::Error,
    },

    #[error("tile cache I/O error at `{path}`: {source}")]
    CacheIo {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}
