//! Error types for remote geospatial ingestion, GeoParquet streaming, and local OSM parsing.

use std::path::PathBuf;
use thiserror::Error;

pub type IngestResult<T> = Result<T, IngestError>;

#[derive(Debug, Error)]
pub enum IngestError {
    #[error("HTTP client construction failed: {source}")]
    ClientBuild {
        #[source]
        source: reqwest::Error,
    },

    #[error("HTTP request failed for `{url}`: {source}")]
    Http {
        url: String,
        #[source]
        source: reqwest::Error,
    },

    #[error("HTTP {status} from `{url}`")]
    HttpStatus { url: String, status: u16 },

    #[error("file I/O error at `{path}`: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("JSON parse error at `{context}`: {source}")]
    Json {
        context: String,
        #[source]
        source: serde_json::Error,
    },

    #[error("Parquet error reading `{url}`: {reason}")]
    Parquet { url: String, reason: String },

    #[error("unexpected remote schema: {reason}")]
    Schema { reason: String },
}
