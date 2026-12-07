//! Deterministic session-independent disk caching for immutable raw 3D Tile `.glb` payloads.

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use url::Url;

use crate::error::{CesiumError, CesiumResult};

/// Deterministic disk cache for immutable raw Google 3D Tiles `.glb` payloads.
#[derive(Debug, Clone)]
pub struct TileDiskCache {
    raw_dir: PathBuf,
}

impl TileDiskCache {
    pub fn new(raw_dir: impl Into<PathBuf>) -> Self {
        Self {
            raw_dir: raw_dir.into(),
        }
    }

    pub fn raw_dir(&self) -> &Path {
        &self.raw_dir
    }

    pub fn ensure_dirs(&self) -> CesiumResult<()> {
        std::fs::create_dir_all(&self.raw_dir).map_err(|source| CesiumError::CacheIo {
            path: self.raw_dir.clone(),
            source,
        })
    }

    pub fn raw_glb_path(&self, tile_id: &str) -> PathBuf {
        self.raw_dir.join(format!("{tile_id}.glb"))
    }

    pub fn read_if_cached(&self, tile_id: &str) -> CesiumResult<Option<(PathBuf, u64)>> {
        let path = self.raw_glb_path(tile_id);
        match std::fs::metadata(&path) {
            Ok(meta) if meta.is_file() && meta.len() >= 20 => Ok(Some((path, meta.len()))),
            Ok(_) => Ok(None),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(CesiumError::CacheIo { path, source }),
        }
    }

    pub fn write_atomic(&self, tile_id: &str, bytes: &[u8]) -> CesiumResult<PathBuf> {
        self.ensure_dirs()?;
        let final_path = self.raw_glb_path(tile_id);
        let tmp_path = self.raw_dir.join(format!("{tile_id}.glb.part"));
        std::fs::write(&tmp_path, bytes).map_err(|source| CesiumError::CacheIo {
            path: tmp_path.clone(),
            source,
        })?;
        std::fs::rename(&tmp_path, &final_path).map_err(|source| CesiumError::CacheIo {
            path: final_path.clone(),
            source,
        })?;
        Ok(final_path)
    }
}

/// Computes a deterministic, session-independent `TileId` from the tile's geometric bounding
/// volume in ECEF and `geometricError` (falling back to canonical URL hash if BV is absent).
///
/// Google Photorealistic 3D Tiles embeds session tokens inside `.glb` URL path segments; keying
/// by quantized spatial geometry ensures 100% cache hits across separate Cesium ion sessions.
pub fn spatial_tile_id(
    bv_box: Option<[f64; 12]>,
    bv_sphere: Option<[f64; 4]>,
    geometric_error: f64,
    fallback_url: &str,
) -> String {
    let mut hasher = Sha256::new();
    if let Some(b) = bv_box {
        hasher.update(b"box:");
        for v in b {
            let q = (v * 10.0).round() as i64;
            hasher.update(q.to_le_bytes());
        }
        let ge_q = (geometric_error * 1000.0).round() as i64;
        hasher.update(ge_q.to_le_bytes());
    } else if let Some(s) = bv_sphere {
        hasher.update(b"sph:");
        for v in s {
            let q = (v * 10.0).round() as i64;
            hasher.update(q.to_le_bytes());
        }
        let ge_q = (geometric_error * 1000.0).round() as i64;
        hasher.update(ge_q.to_le_bytes());
    } else {
        return stable_tile_id(fallback_url);
    }
    let digest = hasher.finalize();
    format!("tile_{}", hex::encode(&digest[..10]))
}

/// Computes a stable, session-independent `TileId` from a resolved tile URL by stripping ephemeral
/// authentication query parameters (`key`, `session`, `access_token`).
pub fn stable_tile_id(resolved_url: &str) -> String {
    let canonical = match Url::parse(resolved_url) {
        Ok(mut parsed) => {
            let kept: Vec<(String, String)> = parsed
                .query_pairs()
                .filter(|(k, _)| {
                    !matches!(k.as_ref(), "key" | "session" | "access_token" | "token")
                })
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect();
            parsed.set_query(None);
            if !kept.is_empty() {
                let mut pairs = parsed.query_pairs_mut();
                for (k, v) in kept {
                    pairs.append_pair(&k, &v);
                }
            }
            parsed.to_string()
        }
        Err(_) => resolved_url.to_owned(),
    };

    let mut hasher = Sha256::new();
    hasher.update(canonical.as_bytes());
    let digest = hasher.finalize();
    format!("tile_{}", hex::encode(&digest[..10]))
}
