//! Pure-Rust 24.58 km DEM fetcher, GeoTIFF mosaic bicubic resampler, slope-preserving
//! smoothing, 2026 OSM coastline reclamation lift, and airport runway deck grading.

use std::path::PathBuf;

use gibraltar_core::config::{ProjectConfig, WorkspacePaths};
use gibraltar_core::coords::CoordinateFrame;
use gibraltar_ingest::osm::OsmExport24Km;
use gibraltar_ingest::rasters::download_ign_mdt05_quadrants;
use gibraltar_spatial::dem::{
    GeoTiffRaster, LandMaskInputs, apply_reclamation_lift, apply_runway_deck_grade,
    build_modern_land_mask, resample_geotiff_mosaic_cubic, slope_preserving_smooth,
};
use serde::Serialize;
use tokio::runtime::Runtime;
use tracing::info;

use crate::error::{PipelineError, PipelineResult};

/// Spot checks recorded into `manifest.json` after DEM processing.
#[derive(Debug, Clone, Serialize)]
pub struct DemSpotChecks {
    pub eastside_reclamation_m: f64,
    pub hassan_towers_m: f64,
    pub runway_27_deck_m: f64,
    pub rock_summit_max_m: f64,
}

/// Summary statistics recorded into `manifest.json` for the 24.58 km DEM.
#[derive(Debug, Clone, Serialize)]
pub struct Dem24KmExportStats {
    pub source: String,
    pub native_resolution_m: f64,
    pub exported_resolution_m: f64,
    pub grid_size: u32,
    pub min_elevation_m: f64,
    pub max_elevation_m: f64,
    pub reclaimed_cells: usize,
    pub spot_checks: DemSpotChecks,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn fetch_and_export_dem_24km(
    rt: &Runtime,
    paths: &WorkspacePaths,
    project_cfg: &ProjectConfig,
    frame: &CoordinateFrame,
    osm: &OsmExport24Km,
    land_polys: &[Vec<[f64; 2]>],
    export_asc: bool,
    force: bool,
) -> PipelineResult<Dem24KmExportStats> {
    let dem_cfg = &project_cfg.sources.dem_24km;
    let mdt02_dir = paths.source_dir.join("mdt02");
    let wcs_dir = paths.source_dir.join("ign_mdt05_24km");

    let mut mdt02_files: Vec<PathBuf> = if mdt02_dir.is_dir() {
        std::fs::read_dir(&mdt02_dir)
            .map_err(|source| PipelineError::Io {
                path: mdt02_dir.clone(),
                source,
            })?
            .filter_map(|e| e.ok().map(|de| de.path()))
            .filter(|p| {
                p.extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("tif"))
            })
            .collect()
    } else {
        Vec::new()
    };
    mdt02_files.sort();

    let (src_files, source_desc, native_res) = if !mdt02_files.is_empty() {
        let count = mdt02_files.len();
        info!(count, "using local Spanish CNIG MDT02 (2 m) GeoTIFFs");
        (
            mdt02_files,
            format!("Spanish CNIG MDT02 (2 m DTM, {count} local GeoTIFFs)"),
            2.0,
        )
    } else {
        let files = rt.block_on(download_ign_mdt05_quadrants(
            &wcs_dir,
            &project_cfg.sources,
            frame,
            frame.extent_m,
            force,
        ))?;
        (
            files,
            format!(
                "Spanish IGN / CNIG WCS ({}, 5 m DTM) + 2026 OSM Reclamation & +{:.1} m Runway Grade",
                project_cfg.sources.ign_coverage_id, dem_cfg.runway_deck_elevation_m
            ),
            5.0,
        )
    };

    let rasters: Vec<GeoTiffRaster> = src_files
        .iter()
        .map(|p| GeoTiffRaster::load(p))
        .collect::<Result<Vec<_>, _>>()?;

    let grid_n = frame.grid_size as usize;
    info!(
        grid_n,
        cell_m = frame.cell_size_m,
        tiles = rasters.len(),
        "resampling GeoTIFF DEM mosaic with bicubic interpolation"
    );

    let mut dem = resample_geotiff_mosaic_cubic(
        &rasters,
        frame.origin_easting_m,
        frame.origin_northing_m,
        frame.extent_m,
        grid_n,
    )?;

    slope_preserving_smooth(
        &mut dem,
        frame.cell_size_m as f32,
        dem_cfg.gentle_sigma,
        dem_cfg.slope_blend_min_deg as f32,
        dem_cfg.slope_blend_max_deg as f32,
    );

    let gib_fps: Vec<Vec<[f64; 2]>> = osm
        .buildings_gibraltar
        .iter()
        .map(|b| b.footprint.clone())
        .collect();
    let runways: Vec<(Vec<[f64; 2]>, f64)> = osm
        .runways
        .iter()
        .map(|r| (r.points.clone(), r.width))
        .collect();
    let piers: Vec<(Vec<[f64; 2]>, f64)> = osm
        .piers
        .iter()
        .map(|p| (p.points.clone(), p.width))
        .collect();

    let land_inputs = LandMaskInputs {
        coastline_lines: &osm.coastline,
        land_polygons: land_polys,
        gibraltar_buildings: &gib_fps,
        runways: &runways,
        piers: &piers,
    };
    let land_mask = build_modern_land_mask(
        grid_n,
        frame.extent_m,
        frame.cell_size_m,
        dem_cfg,
        &land_inputs,
    );
    let reclaimed_cells = apply_reclamation_lift(&mut dem, &land_mask, dem_cfg);
    apply_runway_deck_grade(&mut dem, &land_mask, frame.extent_m, dem_cfg);

    let spot = |x_m: f64, y_m: f64| -> f64 {
        let v = dem.sample_bilinear(frame.extent_m, x_m, y_m);
        (v * 100.0).round() / 100.0
    };
    let scale = (grid_n - 1) as f64 / frame.extent_m;
    let r0 = (((frame.extent_m - 9_500.0) * scale) as usize).min(grid_n - 1);
    let r1 = (((frame.extent_m - 5_000.0) * scale) as usize).min(grid_n);
    let c0 = ((18_000.0 * scale) as usize).min(grid_n - 1);
    let c1 = ((19_800.0 * scale) as usize).min(grid_n);
    let data = dem.data();
    let mut rock_peak = 0.0f32;
    for r in r0..r1 {
        for c in c0..c1 {
            rock_peak = rock_peak.max(data[r * grid_n + c]);
        }
    }

    let spot_checks = DemSpotChecks {
        eastside_reclamation_m: spot(19_550.0, 9_000.0),
        hassan_towers_m: spot(19_515.0, 9_085.0),
        runway_27_deck_m: spot(19_450.0, 9_788.0),
        rock_summit_max_m: (f64::from(rock_peak) * 100.0).round() / 100.0,
    };

    let min_elev = data.iter().copied().fold(f32::INFINITY, f32::min);
    let max_elev = data.iter().copied().fold(f32::NEG_INFINITY, f32::max);

    dem.save_npy(&paths.dem_npy)?;
    if export_asc {
        let asc_path = paths.export_24km_dir.join("gibraltar_24km_heightmap.asc");
        dem.save_asc(&asc_path, frame.cell_size_m)?;
    }

    info!(
        reclaimed_cells,
        min_elev,
        max_elev,
        runway_27_m = spot_checks.runway_27_deck_m,
        rock_peak_m = spot_checks.rock_summit_max_m,
        "exported 24.58 km DEM"
    );

    Ok(Dem24KmExportStats {
        source: source_desc,
        native_resolution_m: native_res,
        exported_resolution_m: frame.cell_size_m,
        grid_size: frame.grid_size,
        min_elevation_m: (f64::from(min_elev) * 100.0).round() / 100.0,
        max_elevation_m: (f64::from(max_elev) * 100.0).round() / 100.0,
        reclaimed_cells,
        spot_checks,
    })
}
