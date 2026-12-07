//! Disk-cached HTTP downloaders for elevation GeoTIFFs (IGN WCS, Copernicus GLO-30) and
//! satellite orthophotography tiles (Esri World Imagery slippy/export, Spanish IGN PNOA WMS).

pub mod elevation;
pub mod imagery;

use std::path::Path;
use std::time::Duration;

use reqwest::Client;

use crate::error::{IngestError, IngestResult};

pub use elevation::{
    CopernicusTileFile, download_copernicus_glo30_tiles, download_ign_mdt05_quadrants,
};
pub use imagery::{
    SlippyTileBytes, download_esri_epsg25830_export, download_esri_slippy_tiles,
    download_ign_pnoa_wms_tile,
};

pub(crate) fn build_raster_http_client(timeout_secs: u64) -> IngestResult<Client> {
    Client::builder()
        .user_agent("GibraltarArma3Pipeline/1.0")
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(timeout_secs))
        .pool_max_idle_per_host(24)
        .build()
        .map_err(|source| IngestError::ClientBuild { source })
}

/// Downloads `url` to `dst` atomically via a `.part` sibling file unless already cached and
/// at least `min_bytes` long. Returns `Ok(true)` if the file is valid and on disk, or `Ok(false)`
/// if all retries failed when `allow_missing` is set.
pub async fn download_cached_file(
    client: &Client,
    url: &str,
    dst: &Path,
    min_bytes: u64,
    retries: usize,
    force: bool,
    allow_missing: bool,
) -> IngestResult<bool> {
    if !force
        && dst.is_file()
        && let Ok(meta) = std::fs::metadata(dst)
        && meta.len() >= min_bytes
    {
        return Ok(true);
    }

    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|source| IngestError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    let tmp = dst.with_extension(format!(
        "{}.part",
        dst.extension().and_then(|e| e.to_str()).unwrap_or("bin")
    ));

    let mut last_err: Option<IngestError> = None;
    for attempt in 1..=retries.max(1) {
        match client.get(url).send().await {
            Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                Ok(bytes) if (bytes.len() as u64) >= min_bytes => {
                    std::fs::write(&tmp, &bytes).map_err(|source| IngestError::Io {
                        path: tmp.clone(),
                        source,
                    })?;
                    std::fs::rename(&tmp, dst).map_err(|source| IngestError::Io {
                        path: dst.to_path_buf(),
                        source,
                    })?;
                    return Ok(true);
                }
                Ok(_) => {
                    last_err = Some(IngestError::Schema {
                        reason: format!("short response body from `{url}` (< {min_bytes} bytes)"),
                    });
                }
                Err(source) => {
                    last_err = Some(IngestError::Http {
                        url: url.to_owned(),
                        source,
                    });
                }
            },
            Ok(resp) => {
                last_err = Some(IngestError::HttpStatus {
                    url: url.to_owned(),
                    status: resp.status().as_u16(),
                });
            }
            Err(source) => {
                last_err = Some(IngestError::Http {
                    url: url.to_owned(),
                    source,
                });
            }
        }
        if attempt < retries {
            tokio::time::sleep(Duration::from_millis(750 * attempt as u64)).await;
        }
    }

    let _ = std::fs::remove_file(&tmp);
    if allow_missing {
        Ok(false)
    } else {
        Err(last_err.unwrap_or_else(|| IngestError::Schema {
            reason: format!("failed to download `{url}`"),
        }))
    }
}
