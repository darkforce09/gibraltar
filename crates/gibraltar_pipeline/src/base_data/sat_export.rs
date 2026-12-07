//! Outer 4×4 (z16) and HD Gibraltar 8 sub-tile (z19, 0.25 m/px) Esri World Imagery
//! fetcher and Web Mercator-to-UTM30N Lanczos-3 reprojection stage.

use std::path::Path;

use gibraltar_arma::imagery::assemble_slippy_mosaic_to_utm_png;
use gibraltar_core::config::{ProjectConfig, WorkspacePaths};
use gibraltar_core::coords::{CoordinateFrame, deg_to_slippy_tile};
use gibraltar_ingest::rasters::download_esri_slippy_tiles;
use serde::Serialize;
use tokio::runtime::Runtime;
use tracing::info;

use crate::base_data::utm_box_to_wgs84;
use crate::error::{PipelineError, PipelineResult};

/// Metadata recorded in `manifest.json` for one exported satellite PNG tile.
#[derive(Debug, Clone, Serialize)]
pub(super) struct SatTileMeta {
    pub label: String,
    pub file: String,
    pub zoom: u8,
    pub size_px: u32,
    pub meters_per_pixel: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sr: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sc: Option<u8>,
}

pub(super) fn fetch_and_export_sat_tiles_24km(
    rt: &Runtime,
    paths: &WorkspacePaths,
    project_cfg: &ProjectConfig,
    frame: &CoordinateFrame,
    force: bool,
) -> PipelineResult<(Vec<SatTileMeta>, Vec<SatTileMeta>)> {
    std::fs::create_dir_all(&paths.sat_outer_dir).map_err(|source| PipelineError::Io {
        path: paths.sat_outer_dir.clone(),
        source,
    })?;
    std::fs::create_dir_all(&paths.sat_hd_dir).map_err(|source| PipelineError::Io {
        path: paths.sat_hd_dir.clone(),
        source,
    })?;

    let cf = &project_cfg.coordinate_frame;
    let dem_cfg = &project_cfg.sources.dem_24km;
    let tile_m = frame.extent_m / f64::from(cf.tiles_n);

    let mut outer_meta = Vec::new();
    for r in 0..cf.tiles_n {
        for c in 0..cf.tiles_n {
            let e0 = frame.origin_easting_m + f64::from(c) * tile_m;
            let e1 = e0 + tile_m;
            let n0 = frame.origin_northing_m + f64::from(r) * tile_m;
            let n1 = n0 + tile_m;
            let png = paths.sat_outer_dir.join(format!("sat_r{r}_c{c}.png"));
            let info = fetch_esri_box_png(
                rt,
                project_cfg,
                e0,
                n0,
                e1,
                n1,
                &png,
                &paths.export_24km_dir,
                dem_cfg.outer_sat_zoom,
                dem_cfg.outer_sat_px,
                &format!("r{r}_c{c}"),
                false,
            )?;
            outer_meta.push(info);
        }
    }

    let mut hd_meta = Vec::new();
    for &[sr, sc] in &cf.hd_sub_tiles {
        let e0 = frame.origin_easting_m + f64::from(sc) * frame.sub_m;
        let e1 = e0 + frame.sub_m;
        let n0 = frame.origin_northing_m + f64::from(sr) * frame.sub_m;
        let n1 = n0 + frame.sub_m;
        let png = paths.sat_hd_dir.join(format!("sat_hd_r{sr}_c{sc}.png"));
        let mut info = fetch_esri_box_png(
            rt,
            project_cfg,
            e0,
            n0,
            e1,
            n1,
            &png,
            &paths.export_24km_dir,
            dem_cfg.hd_sat_zoom,
            dem_cfg.hd_sat_px,
            &format!("hd_r{sr}_c{sc}"),
            force,
        )?;
        info.sr = Some(sr);
        info.sc = Some(sc);
        hd_meta.push(info);
    }

    Ok((outer_meta, hd_meta))
}

#[allow(clippy::too_many_arguments)]
fn fetch_esri_box_png(
    rt: &Runtime,
    project_cfg: &ProjectConfig,
    e0: f64,
    n0: f64,
    e1: f64,
    n1: f64,
    png_path: &Path,
    export_root: &Path,
    zoom: u8,
    out_px: u32,
    label: &str,
    force: bool,
) -> PipelineResult<SatTileMeta> {
    let rel_file = png_path
        .strip_prefix(export_root)
        .unwrap_or(png_path)
        .to_string_lossy()
        .into_owned();
    let mpp = (((e1 - e0) / f64::from(out_px)) * 1000.0).round() / 1000.0;

    if !force && png_path.is_file() {
        info!(label, file = %rel_file, "reusing cached satellite tile");
        return Ok(SatTileMeta {
            label: label.to_owned(),
            file: rel_file,
            zoom,
            size_px: out_px,
            meters_per_pixel: mpp,
            sr: None,
            sc: None,
        });
    }

    let wgs = utm_box_to_wgs84(e0, n0, e1, n1);
    let (x0_raw, y0_raw) = deg_to_slippy_tile(wgs.bbox.north, wgs.bbox.west, zoom);
    let (x1_raw, y1_raw) = deg_to_slippy_tile(wgs.bbox.south, wgs.bbox.east, zoom);
    let x_min = (x0_raw - 1).max(0) as u32;
    let y_min = (y0_raw - 1).max(0) as u32;
    let x_max = (x1_raw + 1).max(x0_raw) as u32;
    let y_max = (y1_raw + 1).max(y0_raw) as u32;
    let nx = x_max - x_min + 1;
    let ny = y_max - y_min + 1;

    info!(
        label,
        zoom,
        tiles = nx * ny,
        out_px,
        "fetching Esri slippy tiles and reprojecting to EPSG:25830"
    );
    let fetched = rt.block_on(download_esri_slippy_tiles(
        &project_cfg.sources,
        u32::from(zoom),
        x_min,
        x_max,
        y_min,
        y_max,
        24,
    ))?;

    let raw_tiles: Vec<(u32, u32, Vec<u8>)> =
        fetched.into_iter().map(|t| (t.tx, t.ty, t.bytes)).collect();

    assemble_slippy_mosaic_to_utm_png(
        &raw_tiles, x_min, y_min, nx, ny, zoom, e0, n0, e1, n1, out_px, png_path,
    )?;

    Ok(SatTileMeta {
        label: label.to_owned(),
        file: rel_file,
        zoom,
        size_px: out_px,
        meters_per_pixel: mpp,
        sr: None,
        sc: None,
    })
}
