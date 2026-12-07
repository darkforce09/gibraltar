//! Outer 49.15 km Strait of Gibraltar building footprint fetcher backed by Overture Maps
//! GeoParquet (anonymous HTTPS Range reads, cached to `data/source/strait_outer_buildings.json`).

use std::path::Path;
use std::time::Duration;

use gibraltar_core::coords::CoordinateFrame;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tracing::info;

use crate::error::{IngestError, IngestResult};
use crate::model::{LocalGeom2D, Wgs84Bbox};
use crate::overture::fetch_overture_type;

/// Compact outer-Strait building footprint in 49.15 km world-local UTM30N metres.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OuterBuildingRecord {
    pub footprint: Vec<[f64; 2]>,
    pub height_m: f64,
}

/// Fetches and caches all Overture Maps buildings inside the 49.15 km Strait of Gibraltar extent
/// that lie outside the 24.58 km core (`gibraltar_24km_osm.json`).
#[allow(clippy::too_many_arguments)]
pub async fn fetch_outer_strait_buildings(
    cache_path: &Path,
    overture_cache_dir: &Path,
    release: &str,
    world_frame: &CoordinateFrame,
    world_extent_m: f64,
    core_shift_e: f64,
    core_shift_n: f64,
    core_extent_m: f64,
    wgs_bbox: Wgs84Bbox,
    force: bool,
) -> IngestResult<Vec<OuterBuildingRecord>> {
    if !force
        && cache_path.is_file()
        && let Ok(meta) = std::fs::metadata(cache_path)
        && meta.len() > 256
    {
        let bytes = std::fs::read(cache_path).map_err(|source| IngestError::Io {
            path: cache_path.to_path_buf(),
            source,
        })?;
        let cached: Vec<OuterBuildingRecord> =
            serde_json::from_slice(&bytes).map_err(|source| IngestError::Json {
                context: cache_path.display().to_string(),
                source,
            })?;
        info!(
            count = cached.len(),
            path = %cache_path.display(),
            "loaded cached outer Strait buildings"
        );
        return Ok(cached);
    }

    let release_dir = overture_cache_dir.join(release);
    std::fs::create_dir_all(&release_dir).map_err(|source| IngestError::Io {
        path: release_dir.clone(),
        source,
    })?;

    let client = Client::builder()
        .user_agent("gibraltar-arma3-pipeline/0.1")
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(120))
        .pool_max_idle_per_host(24)
        .build()
        .map_err(|source| IngestError::ClientBuild { source })?;

    let records = fetch_overture_type(
        &client,
        &release_dir,
        release,
        "buildings",
        "building",
        world_frame,
        wgs_bbox,
    )
    .await?;

    let margin_m = 40.0;
    let core_x_max = core_shift_e + core_extent_m;
    let core_y_max = core_shift_n + core_extent_m;

    let mut out = Vec::with_capacity(records.len());
    for rec in records {
        let height_m = rec
            .height_m
            .filter(|h| h.is_finite() && *h >= 2.0)
            .or_else(|| {
                rec.num_floors
                    .filter(|&f| f > 0)
                    .map(|f| f64::from(f) * 3.2)
            })
            .unwrap_or(8.0)
            .clamp(3.5, 65.0);

        let mut push_ring = |ring: Vec<[f64; 2]>| {
            if ring.len() < 3 {
                return;
            }
            let (mut sx, mut sy) = (0.0, 0.0);
            for &[x, y] in &ring {
                sx += x;
                sy += y;
            }
            let n = ring.len() as f64;
            let cx = sx / n;
            let cy = sy / n;

            if !(margin_m..=(world_extent_m - margin_m)).contains(&cx)
                || !(margin_m..=(world_extent_m - margin_m)).contains(&cy)
            {
                return;
            }
            let inside_core = (core_shift_e..=core_x_max).contains(&cx)
                && (core_shift_n..=core_y_max).contains(&cy);
            if inside_core {
                return;
            }

            let compact: Vec<[f64; 2]> = ring
                .into_iter()
                .map(|[x, y]| [(x * 10.0).round() / 10.0, (y * 10.0).round() / 10.0])
                .collect();
            out.push(OuterBuildingRecord {
                footprint: compact,
                height_m: (height_m * 10.0).round() / 10.0,
            });
        };

        match rec.geometry {
            LocalGeom2D::Polygon { outer, .. } => push_ring(outer),
            LocalGeom2D::MultiPolygon(polys) => {
                for (outer, _) in polys {
                    push_ring(outer);
                }
            }
            LocalGeom2D::LineString(_) | LocalGeom2D::Point(_) => {}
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
        path = %cache_path.display(),
        "fetched and cached outer Strait buildings from Overture Maps"
    );
    Ok(out)
}
