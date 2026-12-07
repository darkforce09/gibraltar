//! Elevation GeoTIFF downloaders for Spanish IGN MDT05 WCS 2.0.1 and Copernicus GLO-30 COG.

use std::path::{Path, PathBuf};

use gibraltar_core::config::SourcesConfig;
use gibraltar_core::coords::CoordinateFrame;
use tracing::info;

use crate::error::IngestResult;
use crate::rasters::{build_raster_http_client, download_cached_file};

/// One downloaded Copernicus GLO-30 1-degree DEM tile tagged with its SW integer degree corner.
#[derive(Debug, Clone)]
pub struct CopernicusTileFile {
    pub lat_deg: i32,
    pub lon_deg: i32,
    pub path: PathBuf,
}

/// Ensures the 2x2 Spanish IGN MDT05 (5 m DTM, EPSG:25830) WCS GeoTIFF quadrants covering
/// `[origin_e, origin_e + extent_m] x [origin_n, origin_n + extent_m]` exist under `wcs_dir`.
pub async fn download_ign_mdt05_quadrants(
    wcs_dir: &Path,
    sources: &SourcesConfig,
    frame: &CoordinateFrame,
    extent_m: f64,
    force: bool,
) -> IngestResult<Vec<PathBuf>> {
    let client = build_raster_http_client(90)?;
    let half = extent_m * 0.5;
    let buf = 120.0;
    let mut paths = Vec::with_capacity(4);

    for r in 0..2 {
        for c in 0..2 {
            let dst = wcs_dir.join(format!("mdt05_r{r}_c{c}.tif"));
            let e0 = frame.origin_easting_m + (c as f64) * half - buf;
            let e1 = frame.origin_easting_m + ((c + 1) as f64) * half + buf;
            let n0 = frame.origin_northing_m + (r as f64) * half - buf;
            let n1 = frame.origin_northing_m + ((r + 1) as f64) * half + buf;
            let url = format!(
                "{}?SERVICE=WCS&VERSION=2.0.1&REQUEST=GetCoverage&COVERAGEID={}&FORMAT=image/tiff&SUBSET=x({e0},{e1})&SUBSET=y({n0},{n1})",
                sources.ign_wcs_url, sources.ign_coverage_id
            );
            download_cached_file(&client, &url, &dst, 16_384, 4, force, false).await?;
            paths.push(dst);
        }
    }

    info!(tiles = paths.len(), "IGN MDT05 WCS GeoTIFF quadrants ready");
    Ok(paths)
}

/// Ensures all 1-degree Copernicus GLO-30 COG GeoTIFFs covering the requested `(lat, lon)`
/// integer-degree tiles exist in `copernicus_dir`.
pub async fn download_copernicus_glo30_tiles(
    copernicus_dir: &Path,
    sources: &SourcesConfig,
    tile_specs: &[(i32, i32)],
    force: bool,
) -> IngestResult<Vec<CopernicusTileFile>> {
    let client = build_raster_http_client(120)?;
    let mut out = Vec::with_capacity(tile_specs.len());

    for &(lat_deg, lon_deg) in tile_specs {
        let ns = if lat_deg >= 0 {
            format!("N{:02}", lat_deg.abs())
        } else {
            format!("S{:02}", lat_deg.abs())
        };
        let ew = if lon_deg >= 0 {
            format!("E{:03}", lon_deg.abs())
        } else {
            format!("W{:03}", lon_deg.abs())
        };
        let name = format!("Copernicus_DSM_COG_10_{ns}_00_{ew}_00_DEM");
        let url = format!(
            "{}/{name}/{name}.tif",
            sources.copernicus_base_url.trim_end_matches('/')
        );
        let path = copernicus_dir.join(format!("{name}.tif"));
        download_cached_file(&client, &url, &path, 50_000, 4, force, false).await?;
        out.push(CopernicusTileFile {
            lat_deg,
            lon_deg,
            path,
        });
    }

    info!(tiles = out.len(), "Copernicus GLO-30 DEM tiles ready");
    Ok(out)
}
