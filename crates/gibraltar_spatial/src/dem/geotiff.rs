//! Pure-Rust GeoTIFF elevation decoder (I16/U16/F32/F64) and multi-tile bicubic/bilinear resampling.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use rayon::prelude::*;
use tiff::decoder::{Decoder, DecodingResult, Limits};
use tiff::tags::Tag;

use crate::dem::grid::DemGrid;
use crate::error::{SpatialError, SpatialResult};

const TAG_MODEL_PIXEL_SCALE: u16 = 33_550;
const TAG_MODEL_TIEPOINT: u16 = 33_922;
const TAG_GDAL_NODATA: u16 = 42_113;

/// Single-band north-up GeoTIFF elevation raster with affine world-to-pixel bounds.
#[derive(Debug, Clone)]
pub struct GeoTiffRaster {
    pub width: usize,
    pub height: usize,
    pub origin_x: f64,
    pub origin_y: f64,
    pub pixel_scale_x: f64,
    pub pixel_scale_y: f64,
    pub nodata: Option<f64>,
    pub data: Vec<f32>,
}

impl GeoTiffRaster {
    /// Decodes a single-band GeoTIFF (`I16`, `U16`, `F32`, or `F64`, tiled or stripped,
    /// uncompressed or Deflate/LZW) and parses standard GeoTIFF tiepoint & pixel-scale tags.
    pub fn load(path: &Path) -> SpatialResult<Self> {
        let file = File::open(path).map_err(|source| SpatialError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let mut decoder = Decoder::new(BufReader::new(file))
            .map_err(|e| SpatialError::InvalidGeoTiff {
                path: path.to_path_buf(),
                reason: e.to_string(),
            })?
            .with_limits(Limits::unlimited());

        let (w, h) = decoder
            .dimensions()
            .map_err(|e| SpatialError::InvalidGeoTiff {
                path: path.to_path_buf(),
                reason: e.to_string(),
            })?;
        let width = w as usize;
        let height = h as usize;

        let scale = decoder
            .get_tag_f64_vec(Tag::Unknown(TAG_MODEL_PIXEL_SCALE))
            .ok()
            .filter(|v| v.len() >= 2);
        let tie = decoder
            .get_tag_f64_vec(Tag::Unknown(TAG_MODEL_TIEPOINT))
            .ok()
            .filter(|v| v.len() >= 6);

        let (pixel_scale_x, pixel_scale_y) = scale
            .map(|v| (v[0], v[1]))
            .unwrap_or((1.0 / width as f64, 1.0 / height as f64));
        let (origin_x, origin_y) = tie
            .map(|v| (v[3] - v[0] * pixel_scale_x, v[4] + v[1] * pixel_scale_y))
            .unwrap_or((0.0, height as f64 * pixel_scale_y));

        let nodata = decoder
            .get_tag_ascii_string(Tag::Unknown(TAG_GDAL_NODATA))
            .ok()
            .and_then(|s| s.trim_matches('\0').trim().parse::<f64>().ok());

        let decoded = decoder
            .read_image()
            .map_err(|e| SpatialError::InvalidGeoTiff {
                path: path.to_path_buf(),
                reason: e.to_string(),
            })?;

        let mut data: Vec<f32> = match decoded {
            DecodingResult::F32(v) => v,
            DecodingResult::F64(v) => v.into_iter().map(|x| x as f32).collect(),
            DecodingResult::I16(v) => v.into_iter().map(f32::from).collect(),
            DecodingResult::U16(v) => v.into_iter().map(f32::from).collect(),
            DecodingResult::I32(v) => v.into_iter().map(|x| x as f32).collect(),
            DecodingResult::U32(v) => v.into_iter().map(|x| x as f32).collect(),
            DecodingResult::U8(v) => v.into_iter().map(f32::from).collect(),
            other => {
                return Err(SpatialError::InvalidGeoTiff {
                    path: path.to_path_buf(),
                    reason: format!("unsupported GeoTIFF sample format: {other:?}"),
                });
            }
        };

        let expected = width * height;
        if data.len() != expected {
            return Err(SpatialError::InvalidGeoTiff {
                path: path.to_path_buf(),
                reason: format!(
                    "expected {expected} single-band samples ({width}x{height}), got {}",
                    data.len()
                ),
            });
        }

        for v in &mut data {
            if !v.is_finite() || nodata.is_some_and(|nd| (f64::from(*v) - nd).abs() < 1e-4) {
                *v = 0.0;
            }
        }

        Ok(Self {
            width,
            height,
            origin_x,
            origin_y,
            pixel_scale_x,
            pixel_scale_y,
            nodata,
            data,
        })
    }

    pub fn min_x(&self) -> f64 {
        self.origin_x
    }

    pub fn max_x(&self) -> f64 {
        self.origin_x + self.width as f64 * self.pixel_scale_x
    }

    pub fn min_y(&self) -> f64 {
        self.origin_y - self.height as f64 * self.pixel_scale_y
    }

    pub fn max_y(&self) -> f64 {
        self.origin_y
    }

    /// Samples this raster at world `(wx, wy)` using Catmull-Rom bicubic interpolation if inside bounds.
    pub fn sample_cubic(&self, wx: f64, wy: f64) -> Option<f32> {
        let px = (wx - self.origin_x) / self.pixel_scale_x - 0.5;
        let py = (self.origin_y - wy) / self.pixel_scale_y - 0.5;
        if px < -0.5
            || py < -0.5
            || px > (self.width as f64 - 0.5)
            || py > (self.height as f64 - 0.5)
        {
            return None;
        }
        let ix = px.floor() as isize;
        let iy = py.floor() as isize;
        let fx = px - ix as f64;
        let fy = py - iy as f64;

        let mut row_vals = [0.0f64; 4];
        for (j, dy) in (-1isize..=2).enumerate() {
            let r = (iy + dy).clamp(0, self.height as isize - 1) as usize;
            let row_off = r * self.width;
            let mut s = [0.0f64; 4];
            for (i, dx) in (-1isize..=2).enumerate() {
                let c = (ix + dx).clamp(0, self.width as isize - 1) as usize;
                s[i] = f64::from(self.data[row_off + c].max(0.0));
            }
            row_vals[j] = cubic_interp(s, fx);
        }
        Some((cubic_interp(row_vals, fy).max(0.0)) as f32)
    }

    /// Samples this raster at fractional pixel coordinates `(fx, fy)` using bilinear interpolation.
    pub fn sample_bilinear_px(&self, fx: f64, fy: f64) -> f32 {
        let fx_c = fx.clamp(0.0, (self.width - 1) as f64);
        let fy_c = fy.clamp(0.0, (self.height - 1) as f64);
        let x0 = (fx_c.floor() as usize).min(self.width - 1);
        let y0 = (fy_c.floor() as usize).min(self.height - 1);
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let dx = (fx_c - x0 as f64) as f32;
        let dy = (fy_c - y0 as f64) as f32;

        let v00 = self.data[y0 * self.width + x0];
        let v10 = self.data[y0 * self.width + x1];
        let v01 = self.data[y1 * self.width + x0];
        let v11 = self.data[y1 * self.width + x1];
        v00 * (1.0 - dx) * (1.0 - dy)
            + v10 * dx * (1.0 - dy)
            + v01 * (1.0 - dx) * dy
            + v11 * dx * dy
    }
}

/// Resamples a set of GeoTIFF tiles (all in target CRS) onto a north-down `grid_size x grid_size`
/// [`DemGrid`] covering `[origin_e, origin_e + extent_m] x [origin_n, origin_n + extent_m]`.
pub fn resample_geotiff_mosaic_cubic(
    tiles: &[GeoTiffRaster],
    origin_e: f64,
    origin_n: f64,
    extent_m: f64,
    grid_size: usize,
) -> SpatialResult<DemGrid> {
    let step = extent_m / grid_size as f64;
    let max_n = origin_n + extent_m;

    let rows: Vec<Vec<f32>> = (0..grid_size)
        .into_par_iter()
        .map(|r| {
            let wy = max_n - (r as f64 + 0.5) * step;
            let mut row = vec![0.0f32; grid_size];
            for (c, slot) in row.iter_mut().enumerate() {
                let wx = origin_e + (c as f64 + 0.5) * step;
                for tile in tiles {
                    if let Some(v) = tile.sample_cubic(wx, wy) {
                        *slot = v.max(0.0);
                        break;
                    }
                }
            }
            row
        })
        .collect();

    let mut flat = Vec::with_capacity(grid_size * grid_size);
    for row in rows {
        flat.extend_from_slice(&row);
    }
    DemGrid::from_raw(grid_size, grid_size, flat)
}

fn cubic_interp(p: [f64; 4], t: f64) -> f64 {
    let a = -0.5 * p[0] + 1.5 * p[1] - 1.5 * p[2] + 0.5 * p[3];
    let b = p[0] - 2.5 * p[1] + 2.0 * p[2] - 0.5 * p[3];
    let c = -0.5 * p[0] + 0.5 * p[2];
    let d = p[1];
    ((a * t + b) * t + c) * t + d
}
