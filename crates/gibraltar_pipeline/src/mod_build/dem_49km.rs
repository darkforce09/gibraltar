//! Streaming 16384×16384 @ 3.0 m (49.15 km) Strait of Gibraltar DEM builder (zero `memmap2`):
//! downloads Copernicus GLO-30 COGs, splices the 8192×8192 HD Gibraltar core with a 150 m feather
//! ramp, computes a 2048×2048 Chamfer coastal distance transform, and synthesizes smooth bathymetry.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::PathBuf;

use gibraltar_core::config::{ProjectConfig, WorkspacePaths};
use gibraltar_core::coords::utm30n_to_geodetic;
use gibraltar_ingest::rasters::download_copernicus_glo30_tiles;
use gibraltar_spatial::dem::{DemGrid, GeoTiffRaster, chamfer_distance_2d};
use rayon::prelude::*;
use tracing::info;

use crate::error::{PipelineError, PipelineResult};

const OVERVIEW_N: usize = 2048;

/// Outputs of Stage 1 (49.15 km DEM + 2048×2048 north-down overview & coastal distance field).
#[derive(Debug, Clone)]
pub struct Dem49KmOutput {
    pub raw_su_path: PathBuf,
    pub dem_small_nd: Vec<f32>,
    pub dist_small_nd: Vec<f32>,
    pub small_n: usize,
}

/// Builds or loads the cached 16384×16384 south-up `.f32` DEM and 2048×2048 overview `.npy` caches.
pub fn build_dem_49km_stage(
    paths: &WorkspacePaths,
    project_cfg: &ProjectConfig,
    force: bool,
) -> PipelineResult<Dem49KmOutput> {
    std::fs::create_dir_all(&paths.export_49km_dir).map_err(|source| PipelineError::Io {
        path: paths.export_49km_dir.clone(),
        source,
    })?;
    std::fs::create_dir_all(&paths.copernicus_dir).map_err(|source| PipelineError::Io {
        path: paths.copernicus_dir.clone(),
        source,
    })?;

    let w = &project_cfg.world_49km;
    let cf = &project_cfg.coordinate_frame;
    let grid_n = w.grid_size;
    let expected_raw_bytes = (grid_n as u64) * (grid_n as u64) * 4;

    let raw_su_path = paths.export_49km_dir.join("gibraltar_49km_su.f32");
    let dem_small_path = paths.export_49km_dir.join("gibraltar_49km_2048_nd.npy");
    let dist_small_path = paths
        .export_49km_dir
        .join("gibraltar_49km_dist_2048_nd.npy");

    if !force
        && raw_su_path.is_file()
        && dem_small_path.is_file()
        && dist_small_path.is_file()
        && std::fs::metadata(&raw_su_path).is_ok_and(|m| m.len() == expected_raw_bytes)
    {
        info!(path = %raw_su_path.display(), "reusing cached 49.15 km DEM & bathymetry");
        let dem_small = DemGrid::load_npy(&dem_small_path)?;
        let dist_small = DemGrid::load_npy(&dist_small_path)?;
        return Ok(Dem49KmOutput {
            raw_su_path,
            dem_small_nd: dem_small.data().to_vec(),
            dist_small_nd: dist_small.data().to_vec(),
            small_n: OVERVIEW_N,
        });
    }

    let tile_specs: Vec<(i32, i32)> = w
        .copernicus_tiles
        .iter()
        .map(|&[la, lo]| (la, lo))
        .collect();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|source| PipelineError::RuntimeBuild { source })?;
    let cop_files = rt.block_on(download_copernicus_glo30_tiles(
        &paths.copernicus_dir,
        &project_cfg.sources,
        &tile_specs,
        force,
    ))?;

    let cop_mosaic = CopernicusMosaic::load(&cop_files)?;
    let core_dem = DemGrid::load_npy(&paths.dem_npy)?;
    let core_n = cf.core_grid_size as usize;
    let shift_col = (w.shift_easting_m / w.cell_size_m).round() as usize;
    let shift_row_su = (w.shift_northing_m / w.cell_size_m).round() as usize;
    let origin_e = w.origin_easting_m(cf);
    let origin_n = w.origin_northing_m(cf);
    let extent_m = w.extent_m();
    let max_n = origin_n + extent_m;

    // 1. 2048x2048 north-down overview + coastal distance field.
    let small_cell = extent_m / OVERVIEW_N as f64;
    let mut dem_small_nd: Vec<f32> = (0..OVERVIEW_N)
        .into_par_iter()
        .flat_map(|r| {
            let n_m = max_n - (r as f64 + 0.5) * small_cell;
            (0..OVERVIEW_N)
                .map(|c| {
                    let e_m = origin_e + (c as f64 + 0.5) * small_cell;
                    let (lat, lon) = utm30n_to_geodetic(e_m, n_m);
                    cop_mosaic.sample_bilinear(lat, lon)
                })
                .collect::<Vec<f32>>()
        })
        .collect();

    let core_data = core_dem.data();
    let stride = (core_n / (OVERVIEW_N / 2)).max(1);
    let c_off_small = shift_col / stride;
    let r_span_small = core_n / stride;
    for r in 0..r_span_small {
        for c in 0..r_span_small {
            let dst_c = c_off_small + c;
            if dst_c < OVERVIEW_N {
                dem_small_nd[r * OVERVIEW_N + dst_c] =
                    core_data[(r * stride) * core_n + (c * stride)];
            }
        }
    }

    let ocean_small: Vec<bool> = dem_small_nd.iter().map(|&z| z <= 0.05).collect();
    let dist_small_nd =
        chamfer_distance_2d(&ocean_small, OVERVIEW_N, OVERVIEW_N, small_cell as f32);

    // Flip distance field south-up for streaming strip lookup.
    let mut dist_su_small = vec![0.0f32; OVERVIEW_N * OVERVIEW_N];
    for r in 0..OVERVIEW_N {
        let src_r = OVERVIEW_N - 1 - r;
        dist_su_small[r * OVERVIEW_N..(r + 1) * OVERVIEW_N]
            .copy_from_slice(&dist_small_nd[src_r * OVERVIEW_N..(src_r + 1) * OVERVIEW_N]);
    }

    // 2. Stream-write 16384x16384 south-up little-endian f32 in 256-row strips.
    let out_file = File::create(&raw_su_path).map_err(|source| PipelineError::Io {
        path: raw_su_path.clone(),
        source,
    })?;
    let mut writer = BufWriter::with_capacity(16 * 1024 * 1024, out_file);

    let ramp_px = w.feather_ramp_px.max(1);
    let mut wx_core = vec![1.0f32; core_n];
    for i in 0..ramp_px.min(core_n) {
        let val = i as f32 / (ramp_px.saturating_sub(1).max(1) as f32);
        wx_core[i] = val;
        wx_core[core_n - 1 - i] = val;
    }

    let strip_h = 256usize;
    let mut max_elev = f32::NEG_INFINITY;
    let mut min_elev = f32::INFINITY;

    for r0 in (0..grid_n).step_by(strip_h) {
        let r1 = (r0 + strip_h).min(grid_n);
        let rows_in_strip = r1 - r0;

        let mut strip: Vec<f32> = (r0..r1)
            .into_par_iter()
            .flat_map(|r| {
                let n_m = origin_n + (r as f64) * w.cell_size_m;
                (0..grid_n)
                    .map(|c| {
                        let e_m = origin_e + (c as f64) * w.cell_size_m;
                        let (lat, lon) = utm30n_to_geodetic(e_m, n_m);
                        cop_mosaic.sample_bilinear(lat, lon)
                    })
                    .collect::<Vec<f32>>()
            })
            .collect();

        // Gentle 3x3 cross smoothing on Copernicus outer land.
        if rows_in_strip >= 3 {
            let orig = strip.clone();
            for r in 1..(rows_in_strip - 1) {
                for c in 1..(grid_n - 1) {
                    let idx = r * grid_n + c;
                    if orig[idx] > 0.05 {
                        strip[idx] = 0.50 * orig[idx]
                            + 0.125
                                * (orig[idx - grid_n]
                                    + orig[idx + grid_n]
                                    + orig[idx - 1]
                                    + orig[idx + 1]);
                    }
                }
            }
        }

        // Feathered splice of 8192x8192 HD core (core_dem is north-down; south-up row `cr` maps
        // to north-down row `core_n - 1 - cr`).
        if r1 > shift_row_su {
            for r_abs in r0.max(shift_row_su)..r1 {
                let sr = r_abs - r0;
                let cr_su = r_abs - shift_row_su;
                if cr_su >= core_n {
                    continue;
                }
                let core_nd_r = core_n - 1 - cr_su;
                let wy = (((cr_su + 1) as f32) / (ramp_px as f32)).clamp(0.0, 1.0);
                for cc in 0..core_n {
                    let dst_c = shift_col + cc;
                    if dst_c >= grid_n {
                        break;
                    }
                    let w_blend = wy * wx_core[cc];
                    let base = strip[sr * grid_n + dst_c];
                    let core_z = core_data[core_nd_r * core_n + cc];
                    strip[sr * grid_n + dst_c] = base * (1.0 - w_blend) + core_z * w_blend;
                }
            }
        }

        // Smooth bathymetry on sea vertices (`<= 0.05 m`) + serialize strip bytes.
        let mut bytes = Vec::with_capacity(strip.len() * 4);
        for sr in 0..rows_in_strip {
            let r_abs = r0 + sr;
            let gy = ((r_abs as f64 / grid_n as f64) * OVERVIEW_N as f64 - 0.5)
                .clamp(0.0, (OVERVIEW_N - 2) as f64);
            let iy = gy.floor() as usize;
            let fy = (gy - iy as f64) as f32;

            for c in 0..grid_n {
                let idx = sr * grid_n + c;
                let mut z = strip[idx];
                if z <= 0.05 {
                    let gx = ((c as f64 / grid_n as f64) * OVERVIEW_N as f64 - 0.5)
                        .clamp(0.0, (OVERVIEW_N - 2) as f64);
                    let ix = gx.floor() as usize;
                    let fx = (gx - ix as f64) as f32;
                    let d_m = dist_su_small[iy * OVERVIEW_N + ix] * (1.0 - fx) * (1.0 - fy)
                        + dist_su_small[iy * OVERVIEW_N + ix + 1] * fx * (1.0 - fy)
                        + dist_su_small[(iy + 1) * OVERVIEW_N + ix] * (1.0 - fx) * fy
                        + dist_su_small[(iy + 1) * OVERVIEW_N + ix + 1] * fx * fy;
                    z = -bathymetry_depth_m(d_m);
                }
                min_elev = min_elev.min(z);
                max_elev = max_elev.max(z);
                bytes.extend_from_slice(&z.to_le_bytes());
            }
        }
        writer
            .write_all(&bytes)
            .map_err(|source| PipelineError::Io {
                path: raw_su_path.clone(),
                source,
            })?;
    }
    writer.flush().map_err(|source| PipelineError::Io {
        path: raw_su_path.clone(),
        source,
    })?;

    for i in 0..dem_small_nd.len() {
        if ocean_small[i] {
            dem_small_nd[i] = -bathymetry_depth_m(dist_small_nd[i]);
        }
    }
    DemGrid::from_raw(OVERVIEW_N, OVERVIEW_N, dem_small_nd.clone())?.save_npy(&dem_small_path)?;
    DemGrid::from_raw(OVERVIEW_N, OVERVIEW_N, dist_small_nd.clone())?.save_npy(&dist_small_path)?;

    info!(
        path = %raw_su_path.display(),
        min_elev,
        max_elev,
        "built 16384x16384 Strait of Gibraltar DEM + bathymetry"
    );
    Ok(Dem49KmOutput {
        raw_su_path,
        dem_small_nd,
        dist_small_nd,
        small_n: OVERVIEW_N,
    })
}

fn bathymetry_depth_m(dist_m: f32) -> f32 {
    if dist_m <= 30.0 {
        0.8 + (dist_m / 30.0) * 5.2
    } else {
        6.0 + ((dist_m - 30.0) / 370.0).min(1.0) * 39.0
    }
}

struct CopernicusMosaic {
    min_lon: i32,
    max_lat: i32,
    tile_px: usize,
    width: usize,
    height: usize,
    data: Vec<f32>,
}

impl CopernicusMosaic {
    fn load(files: &[gibraltar_ingest::rasters::CopernicusTileFile]) -> PipelineResult<Self> {
        let min_lat = files.iter().map(|f| f.lat_deg).min().unwrap_or(35);
        let max_lat = files.iter().map(|f| f.lat_deg).max().unwrap_or(36) + 1;
        let min_lon = files.iter().map(|f| f.lon_deg).min().unwrap_or(-6);
        let max_lon = files.iter().map(|f| f.lon_deg).max().unwrap_or(-5) + 1;
        let tile_px = 3600usize;
        let cols_deg = (max_lon - min_lon).max(1) as usize;
        let rows_deg = (max_lat - min_lat).max(1) as usize;
        let width = cols_deg * tile_px;
        let height = rows_deg * tile_px;
        let mut data = vec![0.0f32; width * height];

        for tile in files {
            let raster = GeoTiffRaster::load(&tile.path)?;
            let r0 = ((max_lat - 1 - tile.lat_deg) as usize) * tile_px;
            let c0 = ((tile.lon_deg - min_lon) as usize) * tile_px;
            for r in 0..tile_px {
                let sr = (r * raster.height) / tile_px;
                for c in 0..tile_px {
                    let sc = (c * raster.width) / tile_px;
                    let v = raster.data[sr * raster.width + sc];
                    data[(r0 + r) * width + (c0 + c)] = if v.is_finite() { v } else { 0.0 };
                }
            }
        }
        Ok(Self {
            min_lon,
            max_lat,
            tile_px,
            width,
            height,
            data,
        })
    }

    fn sample_bilinear(&self, lat_deg: f64, lon_deg: f64) -> f32 {
        let fx = (lon_deg - f64::from(self.min_lon)) * self.tile_px as f64;
        let fy = (f64::from(self.max_lat) - lat_deg) * self.tile_px as f64;
        if fx < 0.0 || fy < 0.0 || fx >= (self.width - 1) as f64 || fy >= (self.height - 1) as f64 {
            return 0.0;
        }
        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let dx = (fx - x0 as f64) as f32;
        let dy = (fy - y0 as f64) as f32;
        let w = self.width;
        self.data[y0 * w + x0] * (1.0 - dx) * (1.0 - dy)
            + self.data[y0 * w + x0 + 1] * dx * (1.0 - dy)
            + self.data[(y0 + 1) * w + x0] * (1.0 - dx) * dy
            + self.data[(y0 + 1) * w + x0 + 1] * dx * dy
    }
}
