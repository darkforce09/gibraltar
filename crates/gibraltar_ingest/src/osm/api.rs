//! Disk-cached OpenStreetMap v0.6 tiled API fetcher (with quad-split on HTTP 400) and
//! Overpass API outer-Strait highway query client.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use gibraltar_core::config::SourcesConfig;
use gibraltar_core::coords::geodetic_to_utm30n;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tracing::{info, warn};

use crate::error::{IngestError, IngestResult};
use crate::model::Wgs84Bbox;

/// Compact node/way element cached from OSM v0.6 `/map.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawOsmElement {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: i64,
    #[serde(default)]
    pub lat: Option<f64>,
    #[serde(default)]
    pub lon: Option<f64>,
    #[serde(default)]
    pub nodes: Vec<i64>,
    #[serde(default)]
    pub tags: HashMap<String, String>,
}

/// One outer-Strait road way returned by Overpass (cached as local 49 km `[x, y]` metres).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OuterRoadWay {
    pub hw: String,
    pub pts: Vec<[f64; 2]>,
}

/// Fetches a `grid_n x grid_n` tiled grid from the official OSM v0.6 `/map.json` endpoint into
/// `tiles_dir/osm_r{iy}_c{ix}.json`, recursively quad-splitting any tile that returns HTTP 400.
pub async fn fetch_osm_v06_tiled_grid(
    tiles_dir: &Path,
    sources: &SourcesConfig,
    wgs_bbox: Wgs84Bbox,
    grid_n: usize,
    force: bool,
) -> IngestResult<Vec<PathBuf>> {
    std::fs::create_dir_all(tiles_dir).map_err(|source| IngestError::Io {
        path: tiles_dir.to_path_buf(),
        source,
    })?;

    let client = Client::builder()
        .user_agent("GibraltarArma3MapPipeline/2.5")
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|source| IngestError::ClientBuild { source })?;

    let sem = Arc::new(Semaphore::new(3));
    let mut join_set = JoinSet::new();
    let api_url = sources.osm_api_url.clone();

    for iy in 0..grid_n {
        let lat0 = wgs_bbox.south + (wgs_bbox.north - wgs_bbox.south) * (iy as f64 / grid_n as f64);
        let lat1 =
            wgs_bbox.south + (wgs_bbox.north - wgs_bbox.south) * ((iy + 1) as f64 / grid_n as f64);
        for ix in 0..grid_n {
            let lon0 =
                wgs_bbox.west + (wgs_bbox.east - wgs_bbox.west) * (ix as f64 / grid_n as f64);
            let lon1 =
                wgs_bbox.west + (wgs_bbox.east - wgs_bbox.west) * ((ix + 1) as f64 / grid_n as f64);
            let tile_file = tiles_dir.join(format!("osm_r{iy}_c{ix}.json"));
            if !force && tile_file.is_file() {
                continue;
            }
            let sem_c = Arc::clone(&sem);
            let client_c = client.clone();
            let url_c = api_url.clone();
            join_set.spawn(async move {
                let _permit = sem_c.acquire().await;
                let elements = fetch_sub_bbox(&client_c, &url_c, lat0, lon0, lat1, lon1, 0).await?;
                let compact: Vec<RawOsmElement> = elements
                    .into_iter()
                    .filter(|e| e.kind == "node" || e.kind == "way")
                    .collect();
                let bytes = serde_json::to_vec(&compact).map_err(|source| IngestError::Json {
                    context: tile_file.display().to_string(),
                    source,
                })?;
                std::fs::write(&tile_file, bytes).map_err(|source| IngestError::Io {
                    path: tile_file.clone(),
                    source,
                })?;
                Ok::<PathBuf, IngestError>(tile_file)
            });
        }
    }

    while let Some(joined) = join_set.join_next().await {
        match joined {
            Ok(Ok(_)) => {}
            Ok(Err(err)) => return Err(err),
            Err(join_err) => {
                return Err(IngestError::Schema {
                    reason: format!("OSM tile worker panicked: {join_err}"),
                });
            }
        }
    }

    let mut all_paths = Vec::with_capacity(grid_n * grid_n);
    for iy in 0..grid_n {
        for ix in 0..grid_n {
            all_paths.push(tiles_dir.join(format!("osm_r{iy}_c{ix}.json")));
        }
    }
    info!(tiles = all_paths.len(), "OSM v0.6 tiled grid ready");
    Ok(all_paths)
}

fn fetch_sub_bbox<'a>(
    client: &'a Client,
    api_url: &'a str,
    lat0: f64,
    lon0: f64,
    lat1: f64,
    lon1: f64,
    depth: u8,
) -> Pin<Box<dyn Future<Output = IngestResult<Vec<RawOsmElement>>> + Send + 'a>> {
    Box::pin(async move {
        let url = format!("{api_url}?bbox={lon0:.7},{lat0:.7},{lon1:.7},{lat1:.7}");
        let mut last_err: Option<IngestError> = None;
        for attempt in 0..4usize {
            match client.get(&url).send().await {
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    if status == 400 && depth < 3 {
                        let mlat = 0.5 * (lat0 + lat1);
                        let mlon = 0.5 * (lon0 + lon1);
                        let mut els = Vec::new();
                        els.extend(
                            fetch_sub_bbox(client, api_url, lat0, lon0, mlat, mlon, depth + 1)
                                .await?,
                        );
                        els.extend(
                            fetch_sub_bbox(client, api_url, lat0, mlon, mlat, lon1, depth + 1)
                                .await?,
                        );
                        els.extend(
                            fetch_sub_bbox(client, api_url, mlat, lon0, lat1, mlon, depth + 1)
                                .await?,
                        );
                        els.extend(
                            fetch_sub_bbox(client, api_url, mlat, mlon, lat1, lon1, depth + 1)
                                .await?,
                        );
                        return Ok(els);
                    }
                    if status == 200 {
                        let val: Value = resp.json().await.map_err(|source| IngestError::Http {
                            url: url.clone(),
                            source,
                        })?;
                        let elements: Vec<RawOsmElement> = val
                            .get("elements")
                            .cloned()
                            .map(serde_json::from_value)
                            .transpose()
                            .map_err(|source| IngestError::Json {
                                context: url.clone(),
                                source,
                            })?
                            .unwrap_or_default();
                        return Ok(elements);
                    }
                    if matches!(status, 429 | 502 | 503 | 504) {
                        last_err = Some(IngestError::HttpStatus {
                            url: url.clone(),
                            status,
                        });
                    } else {
                        return Err(IngestError::HttpStatus { url, status });
                    }
                }
                Err(source) => {
                    last_err = Some(IngestError::Http {
                        url: url.clone(),
                        source,
                    });
                }
            }
            tokio::time::sleep(Duration::from_secs(2 * (attempt as u64 + 1))).await;
        }
        Err(last_err.unwrap_or_else(|| IngestError::Schema {
            reason: format!("OSM fetch failed for `{url}`"),
        }))
    })
}

/// Fetches major outer-Strait highways outside the 24 km core via Overpass API, caching them on disk.
#[allow(clippy::too_many_arguments)]
pub async fn fetch_overpass_outer_roads(
    cache_path: &Path,
    sources: &SourcesConfig,
    world_origin_e: f64,
    world_origin_n: f64,
    world_extent_m: f64,
    core_shift_e: f64,
    core_shift_n: f64,
    core_extent_m: f64,
    wgs_bbox: Wgs84Bbox,
    force: bool,
) -> IngestResult<Vec<OuterRoadWay>> {
    if !force
        && cache_path.is_file()
        && let Ok(meta) = std::fs::metadata(cache_path)
        && meta.len() > 1_000
    {
        let bytes = std::fs::read(cache_path).map_err(|source| IngestError::Io {
            path: cache_path.to_path_buf(),
            source,
        })?;
        let cached: Vec<OuterRoadWay> =
            serde_json::from_slice(&bytes).map_err(|source| IngestError::Json {
                context: cache_path.display().to_string(),
                source,
            })?;
        info!(count = cached.len(), "loaded cached outer Strait highways");
        return Ok(cached);
    }

    let query = format!(
        "[out:json][timeout:45];way[\"highway\"~\"^(motorway|motorway_link|trunk|trunk_link|primary|primary_link|secondary|secondary_link|tertiary|tertiary_link)$\"]({:.4},{:.4},{:.4},{:.4});out geom;",
        wgs_bbox.south, wgs_bbox.west, wgs_bbox.north, wgs_bbox.east
    );

    let client = Client::builder()
        .user_agent("Gibraltar49kBuilder/1.0")
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(50))
        .build()
        .map_err(|source| IngestError::ClientBuild { source })?;

    let form_body = format!("data={}", percent_encode_form(&query));
    let mut payload: Option<Value> = None;
    for ep in &sources.overpass_endpoints {
        match client
            .post(ep)
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(form_body.clone())
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => match resp.json::<Value>().await {
                Ok(v) => {
                    payload = Some(v);
                    break;
                }
                Err(err) => warn!(endpoint = %ep, error = %err, "Overpass JSON decode failed"),
            },
            Ok(resp) => {
                warn!(endpoint = %ep, status = resp.status().as_u16(), "Overpass HTTP error")
            }
            Err(err) => warn!(endpoint = %ep, error = %err, "Overpass request failed"),
        }
    }

    let Some(val) = payload else {
        warn!("all Overpass endpoints failed; continuing with 24 km core roads only");
        return Ok(Vec::new());
    };

    let mut out = Vec::new();
    if let Some(elements) = val.get("elements").and_then(Value::as_array) {
        for el in elements {
            let Some(hw) = el
                .get("tags")
                .and_then(|t| t.get("highway"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            let Some(geom) = el.get("geometry").and_then(Value::as_array) else {
                continue;
            };
            if geom.len() < 2 {
                continue;
            }
            let mut pts = Vec::new();
            let mut outside_core = false;
            for g in geom {
                let (Some(lat), Some(lon)) = (
                    g.get("lat").and_then(Value::as_f64),
                    g.get("lon").and_then(Value::as_f64),
                ) else {
                    continue;
                };
                let (e, n) = geodetic_to_utm30n(lat, lon);
                let lx = e - world_origin_e;
                let ly = n - world_origin_n;
                if (20.0..=(world_extent_m - 20.0)).contains(&lx)
                    && (20.0..=(world_extent_m - 20.0)).contains(&ly)
                {
                    pts.push([(lx * 10.0).round() / 10.0, (ly * 10.0).round() / 10.0]);
                    let in_core = lx >= core_shift_e
                        && lx <= core_shift_e + core_extent_m
                        && ly >= core_shift_n
                        && ly <= core_shift_n + core_extent_m;
                    if !in_core {
                        outside_core = true;
                    }
                }
            }
            if outside_core && pts.len() >= 2 {
                out.push(OuterRoadWay {
                    hw: hw.to_owned(),
                    pts,
                });
            }
        }
    }

    if let Some(parent) = cache_path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| IngestError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let bytes = serde_json::to_vec(&out).map_err(|source| IngestError::Json {
        context: cache_path.display().to_string(),
        source,
    })?;
    std::fs::write(cache_path, bytes).map_err(|source| IngestError::Io {
        path: cache_path.to_path_buf(),
        source,
    })?;
    info!(
        count = out.len(),
        "fetched and cached outer Strait highways"
    );
    Ok(out)
}

fn percent_encode_form(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 32);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(b));
            }
            b' ' => out.push('+'),
            other => {
                out.push_str(&format!("%{other:02X}"));
            }
        }
    }
    out
}
