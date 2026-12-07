//! Microsoft Global ML Building Footprints QuadKey resolver and GeoJSONL.gz downloader.

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::time::Duration;

use flate2::read::GzDecoder;
use gibraltar_core::coords::{CoordinateFrame, LocalBounds, geodetic_to_utm30n};
use reqwest::Client;
use serde_json::Value;
use tracing::info;

use crate::error::{IngestError, IngestResult};
use crate::model::{MsBuildingRecord, Wgs84Bbox};

const MS_DATASET_LINKS_URL: &str =
    "https://minedbuildings.z5.web.core.windows.net/global-buildings/dataset-links.csv";

/// Computes Bing Maps QuadKeys at zoom level `z` covering `bbox`.
pub fn quadkeys_for_bbox(bbox: Wgs84Bbox, zoom: u32) -> Vec<String> {
    let n = (1u32 << zoom) as f64;
    let lon_to_x = |lon: f64| ((lon + 180.0) / 360.0 * n).floor().clamp(0.0, n - 1.0) as u32;
    let lat_to_y = |lat: f64| {
        let s = lat.to_radians().sin();
        let y = (0.5 - ((1.0 + s) / (1.0 - s)).ln() / (4.0 * std::f64::consts::PI)) * n;
        y.floor().clamp(0.0, n - 1.0) as u32
    };

    let x0 = lon_to_x(bbox.west);
    let x1 = lon_to_x(bbox.east);
    let y0 = lat_to_y(bbox.north);
    let y1 = lat_to_y(bbox.south);

    let mut keys = BTreeSet::new();
    for x in x0..=x1 {
        for y in y0..=y1 {
            let mut qk = String::with_capacity(zoom as usize);
            for i in (1..=zoom).rev() {
                let mask = 1u32 << (i - 1);
                let mut d = 0u8;
                if (x & mask) != 0 {
                    d += 1;
                }
                if (y & mask) != 0 {
                    d += 2;
                }
                qk.push(char::from(b'0' + d));
            }
            keys.insert(qk);
        }
    }
    keys.into_iter().collect()
}

/// Downloads (with local disk caching) and parses Microsoft Global ML Building Footprints
/// intersecting `target_bounds` into local `EPSG:25830` metres.
pub async fn ingest_ms_buildings(
    cache_dir: &Path,
    frame: &CoordinateFrame,
    target_bounds: LocalBounds,
) -> IngestResult<Vec<MsBuildingRecord>> {
    std::fs::create_dir_all(cache_dir).map_err(|source| IngestError::Io {
        path: cache_dir.to_path_buf(),
        source,
    })?;

    let wgs_bbox = Wgs84Bbox::from_local_bounds(frame, target_bounds);
    let quadkeys = quadkeys_for_bbox(wgs_bbox, 9);
    info!(quadkeys = ?quadkeys, "resolving Microsoft Global ML Building Footprints");

    let client = Client::builder()
        .user_agent("gibraltar-arma3-pipeline/0.1")
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|source| IngestError::ClientBuild { source })?;

    let links_path = cache_dir.join("dataset-links.csv");
    let csv_text = if links_path.is_file() {
        std::fs::read_to_string(&links_path).map_err(|source| IngestError::Io {
            path: links_path.clone(),
            source,
        })?
    } else {
        let resp = client
            .get(MS_DATASET_LINKS_URL)
            .send()
            .await
            .map_err(|source| IngestError::Http {
                url: MS_DATASET_LINKS_URL.to_owned(),
                source,
            })?;
        if !resp.status().is_success() {
            return Err(IngestError::HttpStatus {
                url: MS_DATASET_LINKS_URL.to_owned(),
                status: resp.status().as_u16(),
            });
        }
        let txt = resp.text().await.map_err(|source| IngestError::Http {
            url: MS_DATASET_LINKS_URL.to_owned(),
            source,
        })?;
        std::fs::write(&links_path, &txt).map_err(|source| IngestError::Io {
            path: links_path.clone(),
            source,
        })?;
        txt
    };

    let mut matched_urls: Vec<(String, String, String)> = Vec::new();
    for line in csv_text.lines().skip(1) {
        let parts: Vec<&str> = line.split(',').collect();
        if parts.len() >= 3 && quadkeys.iter().any(|q| q == parts[1]) {
            matched_urls.push((
                parts[0].to_owned(),
                parts[1].to_owned(),
                parts[2].to_owned(),
            ));
        }
    }

    let mut records = Vec::new();
    for (location, qk, url) in matched_urls {
        let file_name = format!("ms_{}_{}.csv.gz", location.replace(' ', "_"), qk);
        let gz_path = cache_dir.join(&file_name);
        if !gz_path.is_file() {
            info!(location = %location, quadkey = %qk, "downloading Microsoft ML Buildings quadkey");
            let resp = client
                .get(&url)
                .send()
                .await
                .map_err(|source| IngestError::Http {
                    url: url.clone(),
                    source,
                })?;
            if !resp.status().is_success() {
                return Err(IngestError::HttpStatus {
                    url: url.clone(),
                    status: resp.status().as_u16(),
                });
            }
            let bytes = resp.bytes().await.map_err(|source| IngestError::Http {
                url: url.clone(),
                source,
            })?;
            std::fs::write(&gz_path, &bytes).map_err(|source| IngestError::Io {
                path: gz_path.clone(),
                source,
            })?;
        }

        let file = std::fs::File::open(&gz_path).map_err(|source| IngestError::Io {
            path: gz_path.clone(),
            source,
        })?;
        let decoder = GzDecoder::new(file);
        let reader = BufReader::new(decoder);

        for line_res in reader.lines() {
            let line = line_res.map_err(|source| IngestError::Io {
                path: gz_path.clone(),
                source,
            })?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            let Some(ring_wgs) = val
                .get("geometry")
                .and_then(|g| g.get("coordinates"))
                .and_then(Value::as_array)
                .and_then(|rings| rings.first())
                .and_then(Value::as_array)
            else {
                continue;
            };

            let mut local_ring = Vec::with_capacity(ring_wgs.len());
            let mut min_x = f64::INFINITY;
            let mut min_y = f64::INFINITY;
            let mut max_x = f64::NEG_INFINITY;
            let mut max_y = f64::NEG_INFINITY;

            for pt in ring_wgs {
                let Some(arr) = pt.as_array() else {
                    continue;
                };
                if arr.len() < 2 {
                    continue;
                }
                let (Some(lon), Some(lat)) = (arr[0].as_f64(), arr[1].as_f64()) else {
                    continue;
                };
                let (e, n) = geodetic_to_utm30n(lat, lon);
                let lx = e - frame.origin_easting_m;
                let ly = n - frame.origin_northing_m;
                min_x = min_x.min(lx);
                min_y = min_y.min(ly);
                max_x = max_x.max(lx);
                max_y = max_y.max(ly);
                local_ring.push([lx, ly]);
            }

            if local_ring.len() < 3
                || min_x > target_bounds.max_x
                || max_x < target_bounds.min_x
                || min_y > target_bounds.max_y
                || max_y < target_bounds.min_y
            {
                continue;
            }

            let props = val.get("properties");
            let height_m = props
                .and_then(|p| p.get("height"))
                .and_then(Value::as_f64)
                .filter(|&h| h > 0.0);
            let confidence = props
                .and_then(|p| p.get("confidence"))
                .and_then(Value::as_f64)
                .filter(|&c| c > 0.0);

            records.push(MsBuildingRecord {
                quadkey: qk.clone(),
                height_m,
                confidence,
                outer_ring: local_ring,
            });
        }
    }

    info!(
        ms_buildings = records.len(),
        "ingested Microsoft Global ML Building Footprints"
    );
    Ok(records)
}

#[cfg(test)]
mod tests;
