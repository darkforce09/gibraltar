//! Satellite orthophotography downloaders: Esri slippy tiles, Esri EPSG:25830 export, and IGN PNOA WMS.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use gibraltar_core::config::SourcesConfig;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::error::{IngestError, IngestResult};
use crate::rasters::{build_raster_http_client, download_cached_file};

/// Raw encoded image payload for a single Web Mercator slippy tile `(tx, ty)`.
#[derive(Debug, Clone)]
pub struct SlippyTileBytes {
    pub tx: u32,
    pub ty: u32,
    pub bytes: Vec<u8>,
}

/// Fetches a rectangular range of Esri World Imagery slippy tiles concurrently.
pub async fn download_esri_slippy_tiles(
    sources: &SourcesConfig,
    zoom: u32,
    x_min: u32,
    x_max: u32,
    y_min: u32,
    y_max: u32,
    concurrency: usize,
) -> IngestResult<Vec<SlippyTileBytes>> {
    let client = build_raster_http_client(30)?;
    let sem = Arc::new(Semaphore::new(concurrency.clamp(1, 24)));
    let template = sources.esri_tile_url.clone();
    let mut join_set = JoinSet::new();

    for ty in y_min..=y_max {
        for tx in x_min..=x_max {
            let sem_c = Arc::clone(&sem);
            let client_c = client.clone();
            let url = template
                .replace("{z}", &zoom.to_string())
                .replace("{y}", &ty.to_string())
                .replace("{x}", &tx.to_string());
            join_set.spawn(async move {
                let _permit = sem_c.acquire().await;
                let mut last_err: Option<IngestError> = None;
                for attempt in 1..=4usize {
                    match client_c.get(&url).send().await {
                        Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                            Ok(bytes) => {
                                return Ok(SlippyTileBytes {
                                    tx,
                                    ty,
                                    bytes: bytes.to_vec(),
                                });
                            }
                            Err(source) => {
                                last_err = Some(IngestError::Http {
                                    url: url.clone(),
                                    source,
                                });
                            }
                        },
                        Ok(resp) => {
                            last_err = Some(IngestError::HttpStatus {
                                url: url.clone(),
                                status: resp.status().as_u16(),
                            });
                        }
                        Err(source) => {
                            last_err = Some(IngestError::Http {
                                url: url.clone(),
                                source,
                            });
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(400 * attempt as u64)).await;
                }
                Err(last_err.unwrap_or_else(|| IngestError::Schema {
                    reason: format!("failed to fetch slippy tile `{url}`"),
                }))
            });
        }
    }

    let mut tiles = Vec::new();
    while let Some(joined) = join_set.join_next().await {
        match joined {
            Ok(Ok(tile)) => tiles.push(tile),
            Ok(Err(err)) => return Err(err),
            Err(join_err) => {
                return Err(IngestError::Schema {
                    reason: format!("slippy tile worker panicked: {join_err}"),
                });
            }
        }
    }
    Ok(tiles)
}

/// Downloads a single Esri World Imagery MapServer export JPEG directly in `EPSG:25830`.
pub async fn download_esri_epsg25830_export(
    sources: &SourcesConfig,
    utm_bbox: [f64; 4],
    out_px: u32,
    dst: &Path,
    force: bool,
) -> IngestResult<bool> {
    let [e0, n0, e1, n1] = utm_bbox;
    let client = build_raster_http_client(60)?;
    let url = format!(
        "{}?bbox={e0:.1},{n0:.1},{e1:.1},{n1:.1}&bboxSR=25830&imageSR=25830&size={out_px},{out_px}&format=jpg&f=image",
        sources.esri_export_url
    );
    download_cached_file(&client, &url, dst, 4_096, 4, force, true).await
}

/// Downloads a single cloud-free Spanish IGN PNOA WMS orthophoto JPEG in `EPSG:25830`.
pub async fn download_ign_pnoa_wms_tile(
    sources: &SourcesConfig,
    utm_bbox: [f64; 4],
    out_px: u32,
    dst: &Path,
    force: bool,
) -> IngestResult<bool> {
    let [e0, n0, e1, n1] = utm_bbox;
    let client = build_raster_http_client(60)?;
    let url = format!(
        "{}?SERVICE=WMS&VERSION=1.3.0&REQUEST=GetMap&LAYERS=OI.OrthoimageCoverage&STYLES=&CRS=EPSG:25830&BBOX={e0:.1},{n0:.1},{e1:.1},{n1:.1}&WIDTH={out_px}&HEIGHT={out_px}&FORMAT=image/jpeg",
        sources.pnoa_wms_url
    );
    download_cached_file(&client, &url, dst, 4_096, 3, force, true).await
}
