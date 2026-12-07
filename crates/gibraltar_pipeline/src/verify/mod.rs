//! Offline verification of aligned Google 3D Tiles against the IGN 24.58 km DEM.

use std::collections::BTreeMap;

use gibraltar_core::config::WorkspacePaths;
use gibraltar_core::coords::{CoordinateFrame, LocalBounds};
use gibraltar_spatial::DemGrid;
use gibraltar_spatial::manifest::AlignedTilesManifest;

use crate::error::PipelineResult;

#[derive(Debug, Clone)]
pub struct SubTileSummary {
    pub bucket: String,
    pub tile_count: usize,
    pub total_vertices: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct DemVerificationReport {
    pub tile_count: usize,
    pub total_vertices: u64,
    pub total_bytes: u64,
    pub draco_tiles: usize,
    pub cesium_rtc_tiles: usize,
    pub overall_bounds: LocalBounds,
    pub sub_tiles: Vec<SubTileSummary>,
    pub mean_base_delta_vs_dem_m: f64,
    pub median_base_delta_vs_dem_m: f64,
    pub sea_tiles_min_z_p10_m: Option<f64>,
    pub highest_tile_max_z_m: f64,
    pub dem_rock_peak_in_bounds_m: f64,
}

pub fn verify_aligned_tiles(
    paths: &WorkspacePaths,
    frame: &CoordinateFrame,
) -> PipelineResult<DemVerificationReport> {
    let manifest = AlignedTilesManifest::read_from_path(&paths.aligned_manifest_json)?;
    let dem = DemGrid::load_npy(&paths.dem_npy)?;

    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut min_z = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut max_z = f64::NEG_INFINITY;

    let mut draco_tiles = 0usize;
    let mut cesium_rtc_tiles = 0usize;
    let mut buckets: BTreeMap<String, SubTileSummary> = BTreeMap::new();
    let mut deltas = Vec::with_capacity(manifest.tiles.len());
    let mut sea_min_zs = Vec::new();
    let mut dem_peak = 0.0f64;

    for t in &manifest.tiles {
        let b = t.local_bounds;
        min_x = min_x.min(b.min_x);
        min_y = min_y.min(b.min_y);
        min_z = min_z.min(b.min_z);
        max_x = max_x.max(b.max_x);
        max_y = max_y.max(b.max_y);
        max_z = max_z.max(b.max_z);

        if t.uses_draco {
            draco_tiles += 1;
        }
        if t.had_cesium_rtc {
            cesium_rtc_tiles += 1;
        }

        let entry = buckets
            .entry(t.sub_tile_bucket.clone())
            .or_insert_with(|| SubTileSummary {
                bucket: t.sub_tile_bucket.clone(),
                tile_count: 0,
                total_vertices: 0,
                total_bytes: 0,
            });
        entry.tile_count += 1;
        entry.total_vertices += t.vertex_count;
        entry.total_bytes += t.aligned_bytes;

        let c = b.center();
        let dem_z = dem.sample_bilinear(frame.extent_m, c.x, c.y);
        dem_peak = dem_peak.max(dem_z);

        deltas.push(b.min_z - dem_z);

        if dem_z <= 0.1 && (b.max_z - b.min_z) < 8.0 {
            sea_min_zs.push(0.5 * (b.min_z + b.max_z));
        }
    }

    deltas.sort_by(f64::total_cmp);
    let mean_delta = if deltas.is_empty() {
        0.0
    } else {
        deltas.iter().sum::<f64>() / deltas.len() as f64
    };
    let median_delta = if deltas.is_empty() {
        0.0
    } else {
        deltas[deltas.len() / 2]
    };

    sea_min_zs.sort_by(f64::total_cmp);
    let sea_tiles_min_z_p10_m = if sea_min_zs.is_empty() {
        None
    } else {
        Some(sea_min_zs[sea_min_zs.len() / 2])
    };

    Ok(DemVerificationReport {
        tile_count: manifest.tile_count,
        total_vertices: manifest.total_vertices,
        total_bytes: manifest.total_aligned_bytes,
        draco_tiles,
        cesium_rtc_tiles,
        overall_bounds: LocalBounds {
            min_x,
            min_y,
            min_z,
            max_x,
            max_y,
            max_z,
        },
        sub_tiles: buckets.into_values().collect(),
        mean_base_delta_vs_dem_m: mean_delta,
        median_base_delta_vs_dem_m: median_delta,
        sea_tiles_min_z_p10_m,
        highest_tile_max_z_m: max_z,
        dem_rock_peak_in_bounds_m: dem_peak,
    })
}
