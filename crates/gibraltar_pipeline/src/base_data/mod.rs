//! Base 24.58 km Gibraltar dataset builder (replaces legacy `fetch_gibraltar_24km.py`):
//! OSM v0.6 6×6 tiled fetch, slope-preserving DEM + 2026 reclamation lift + runway deck grade,
//! outer z16 & HD z19 Esri satellite tiles, and `manifest.json` emission.

mod dem_24km;
mod sat_export;

use std::path::PathBuf;

use gibraltar_core::config::{ProjectConfig, WorkspacePaths};
use gibraltar_core::coords::utm30n_to_geodetic;
use gibraltar_ingest::Wgs84Bbox;
use gibraltar_ingest::osm::{OsmExportStats, build_osm_24km_export, fetch_osm_v06_tiled_grid};
use serde_json::json;
use tracing::info;

use crate::base_data::dem_24km::{Dem24KmExportStats, fetch_and_export_dem_24km};
use crate::base_data::sat_export::{SatTileMeta, fetch_and_export_sat_tiles_24km};
use crate::error::{PipelineError, PipelineResult};

/// Runtime options for [`run_fetch_24km`].
#[derive(Debug, Clone, Default)]
pub struct Fetch24KmConfig {
    pub export_asc: bool,
    pub force: bool,
    pub skip_sat: bool,
}

/// Summary returned by [`run_fetch_24km`].
#[derive(Debug, Clone)]
pub struct Fetch24KmSummary {
    pub manifest_path: PathBuf,
    pub dem_npy_path: PathBuf,
    pub osm_json_path: PathBuf,
    pub osm_stats: OsmExportStats,
    pub dem_stats: Dem24KmExportStats,
    pub outer_sat_tiles: usize,
    pub hd_sat_tiles: usize,
}

/// Runs the full 24.58 km base data ingestion pipeline driven strictly by `gibraltar.toml`.
pub fn run_fetch_24km(
    paths: &WorkspacePaths,
    project_cfg: &ProjectConfig,
    config: &Fetch24KmConfig,
) -> PipelineResult<Fetch24KmSummary> {
    std::fs::create_dir_all(&paths.source_dir).map_err(|source| PipelineError::Io {
        path: paths.source_dir.clone(),
        source,
    })?;
    std::fs::create_dir_all(&paths.export_24km_dir).map_err(|source| PipelineError::Io {
        path: paths.export_24km_dir.clone(),
        source,
    })?;

    let frame = project_cfg.core_coordinate_frame();
    let cf = &project_cfg.coordinate_frame;
    let dem_cfg = &project_cfg.sources.dem_24km;
    let wgs_box = utm_box_to_wgs84(
        frame.origin_easting_m,
        frame.origin_northing_m,
        frame.origin_easting_m + frame.extent_m,
        frame.origin_northing_m + frame.extent_m,
    );

    info!(
        grid = frame.grid_size,
        cell_m = frame.cell_size_m,
        crs = %frame.crs,
        "starting 24.58 km base data fetch"
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|source| PipelineError::RuntimeBuild { source })?;

    // 1. Fetch & classify full 24.58 km OSM v0.6 grid (guides DEM reclamation mask).
    let osm_tiles_dir = paths.source_dir.join("osm_24km_tiles");
    let tile_files = rt.block_on(fetch_osm_v06_tiled_grid(
        &osm_tiles_dir,
        &project_cfg.sources,
        wgs_box.bbox,
        dem_cfg.osm_tile_grid_n,
        config.force,
    ))?;

    let (osm_export, osm_stats, land_polys) = build_osm_24km_export(
        &tile_files,
        &frame,
        frame.extent_m,
        cf.gibraltar_north_border_northing_m,
        cf.gibraltar_west_border_easting_m,
    )?;

    let osm_bytes = serde_json::to_vec(&osm_export).map_err(|e| PipelineError::Io {
        path: paths.osm_24km_json.clone(),
        source: std::io::Error::other(e.to_string()),
    })?;
    std::fs::write(&paths.osm_24km_json, osm_bytes).map_err(|source| PipelineError::Io {
        path: paths.osm_24km_json.clone(),
        source,
    })?;
    info!(
        path = %paths.osm_24km_json.display(),
        gibraltar_buildings = osm_stats.buildings_gibraltar,
        spain_buildings = osm_stats.buildings_spain_total,
        roads = osm_stats.surface_roads,
        tunnels = osm_stats.tunnels,
        "wrote 24.58 km OSM export"
    );

    // 2. Build slope-preserving DEM + 2026 OSM reclamation lift + runway deck grade.
    let dem_stats = fetch_and_export_dem_24km(
        &rt,
        paths,
        project_cfg,
        &frame,
        &osm_export,
        &land_polys,
        config.export_asc,
        config.force,
    )?;

    // 3. Satellite tiles (outer 4x4 z16 + 8 HD z19 Gibraltar sub-tiles).
    let (outer_meta, hd_meta): (Vec<SatTileMeta>, Vec<SatTileMeta>) = if config.skip_sat {
        (Vec::new(), Vec::new())
    } else {
        fetch_and_export_sat_tiles_24km(&rt, paths, project_cfg, &frame, config.force)?
    };

    // 4. Write canonical `data/export_24km/manifest.json`.
    let tile_m = frame.extent_m / f64::from(cf.tiles_n);
    let manifest = json!({
        "project": project_cfg.project.name,
        "coordinate_frame": {
            "crs": frame.crs,
            "utm_zone": cf.utm_zone_label,
            "grid_size": frame.grid_size,
            "cell_size_m": frame.cell_size_m,
            "extent_m": frame.extent_m,
            "tiles_n": cf.tiles_n,
            "tile_m": tile_m,
            "sub_n": frame.sub_n,
            "sub_m": frame.sub_m,
            "hd_sub_tiles": cf.hd_sub_tiles,
            "layer_grid_target": dem_cfg.layer_grid_target,
            "runway_deck_elevation_m": dem_cfg.runway_deck_elevation_m,
            "kingsway_tunnel_floor_m": dem_cfg.kingsway_tunnel_floor_m,
            "sw_utm_m": {
                "easting": frame.origin_easting_m,
                "northing": frame.origin_northing_m,
            },
            "ne_utm_m": {
                "easting": frame.origin_easting_m + frame.extent_m,
                "northing": frame.origin_northing_m + frame.extent_m,
            },
            "wgs84_bounds": {
                "south": wgs_box.bbox.south,
                "west": wgs_box.bbox.west,
                "north": wgs_box.bbox.north,
                "east": wgs_box.bbox.east,
                "sw": { "lat": wgs_box.sw_lat, "lon": wgs_box.sw_lon },
                "ne": { "lat": wgs_box.ne_lat, "lon": wgs_box.ne_lon },
            }
        },
        "dem": dem_stats,
        "osm": osm_stats,
        "satellite_outer_tiles": outer_meta,
        "satellite_hd_sub_tiles": hd_meta,
    });

    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| PipelineError::Io {
        path: paths.manifest_json.clone(),
        source: std::io::Error::other(e.to_string()),
    })?;
    std::fs::write(&paths.manifest_json, manifest_bytes).map_err(|source| PipelineError::Io {
        path: paths.manifest_json.clone(),
        source,
    })?;

    Ok(Fetch24KmSummary {
        manifest_path: paths.manifest_json.clone(),
        dem_npy_path: paths.dem_npy.clone(),
        osm_json_path: paths.osm_24km_json.clone(),
        osm_stats,
        dem_stats,
        outer_sat_tiles: outer_meta.len(),
        hd_sat_tiles: hd_meta.len(),
    })
}

pub(super) struct UtmWgsBox {
    pub bbox: Wgs84Bbox,
    pub sw_lat: f64,
    pub sw_lon: f64,
    pub ne_lat: f64,
    pub ne_lon: f64,
}

pub(super) fn utm_box_to_wgs84(e0: f64, n0: f64, e1: f64, n1: f64) -> UtmWgsBox {
    let corners = [
        utm30n_to_geodetic(e0, n0),
        utm30n_to_geodetic(e1, n0),
        utm30n_to_geodetic(e0, n1),
        utm30n_to_geodetic(e1, n1),
    ];
    let south = corners.iter().map(|c| c.0).fold(f64::INFINITY, f64::min);
    let north = corners
        .iter()
        .map(|c| c.0)
        .fold(f64::NEG_INFINITY, f64::max);
    let west = corners.iter().map(|c| c.1).fold(f64::INFINITY, f64::min);
    let east = corners
        .iter()
        .map(|c| c.1)
        .fold(f64::NEG_INFINITY, f64::max);
    let round7 = |v: f64| (v * 1e7).round() / 1e7;
    UtmWgsBox {
        bbox: Wgs84Bbox {
            west,
            south,
            east,
            north,
        },
        sw_lat: round7(corners[0].0),
        sw_lon: round7(corners[0].1),
        ne_lat: round7(corners[3].0),
        ne_lon: round7(corners[3].1),
    }
}
