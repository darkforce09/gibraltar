//! Pure-Rust Arma 3 HDR satellite darkening, ocean alpha feathering, Lanczos Web Mercator -> UTM
//! reprojection, and 4-material terrain mask classification.

use gibraltar_core::config::{HdrCalibrationConfig, UrbanZoneConfig};
use gibraltar_core::coords::{geodetic_to_web_mercator, utm30n_to_geodetic};
use image::{GrayImage, Rgb, RgbImage, Rgba, RgbaImage};
use rayon::prelude::*;

/// Applies Arma 3 HDR albedo darkening, gamma curve, and saturation calibration in place.
pub fn darken_for_arma3(img: &mut RgbImage, cfg: HdrCalibrationConfig) {
    for px in img.pixels_mut() {
        let r = f32::from(px[0]) / 255.0;
        let g = f32::from(px[1]) / 255.0;
        let b = f32::from(px[2]) / 255.0;
        let luma = 0.299 * r + 0.587 * g + 0.114 * b;
        let rs = (luma + (r - luma) * cfg.saturation).clamp(0.0, 1.0);
        let gs = (luma + (g - luma) * cfg.saturation).clamp(0.0, 1.0);
        let bs = (luma + (b - luma) * cfg.saturation).clamp(0.0, 1.0);
        px[0] = (rs.powf(cfg.gamma) * cfg.gain * 255.0).clamp(0.0, 255.0) as u8;
        px[1] = (gs.powf(cfg.gamma) * cfg.gain * 255.0).clamp(0.0, 255.0) as u8;
        px[2] = (bs.powf(cfg.gamma) * cfg.gain * 255.0).clamp(0.0, 255.0) as u8;
    }
}

/// Blends an RGB tile towards `ocean_rgb` according to an equal-size 8-bit `ocean_alpha` mask
/// (`0` = land, `255` = full open ocean).
pub fn blend_ocean_alpha(img: &mut RgbImage, ocean_alpha: &GrayImage, ocean_rgb: [u8; 3]) {
    let or = f32::from(ocean_rgb[0]);
    let og = f32::from(ocean_rgb[1]);
    let ob = f32::from(ocean_rgb[2]);
    for (rgb, alpha) in img.pixels_mut().zip(ocean_alpha.pixels()) {
        let a = f32::from(alpha[0]) / 255.0;
        let inv = 1.0 - a;
        rgb[0] = (f32::from(rgb[0]) * inv + or * a).clamp(0.0, 255.0) as u8;
        rgb[1] = (f32::from(rgb[1]) * inv + og * a).clamp(0.0, 255.0) as u8;
        rgb[2] = (f32::from(rgb[2]) * inv + ob * a).clamp(0.0, 255.0) as u8;
    }
}

/// Reprojects a north-down Web Mercator (`EPSG:3857`) RGB mosaic into an `out_px x out_px`
/// north-down `EPSG:25830` UTM box `[e0..e1] x [n0..n1]` using 2D Lanczos-3 resampling.
#[allow(clippy::too_many_arguments)]
pub fn reproject_mercator_mosaic_to_utm(
    mosaic: &RgbImage,
    west_3857: f64,
    south_3857: f64,
    east_3857: f64,
    north_3857: f64,
    e0: f64,
    n0: f64,
    e1: f64,
    n1: f64,
    out_px: u32,
) -> RgbImage {
    let src_w = mosaic.width() as i32;
    let src_h = mosaic.height() as i32;
    let span_x_3857 = east_3857 - west_3857;
    let span_y_3857 = north_3857 - south_3857;
    let out_n = out_px as usize;
    let de = (e1 - e0) / out_px as f64;
    let dn = (n1 - n0) / out_px as f64;

    let rows: Vec<Vec<u8>> = (0..out_n)
        .into_par_iter()
        .map(|row| {
            let mut row_rgb = vec![0u8; out_n * 3];
            let northing = n1 - (row as f64 + 0.5) * dn;
            for col in 0..out_n {
                let easting = e0 + (col as f64 + 0.5) * de;
                let (lat, lon) = utm30n_to_geodetic(easting, northing);
                let (mx, my) = geodetic_to_web_mercator(lat, lon);
                let fx = ((mx - west_3857) / span_x_3857) * (src_w as f64) - 0.5;
                let fy = ((north_3857 - my) / span_y_3857) * (src_h as f64) - 0.5;
                let px = sample_lanczos3_rgb(mosaic, src_w, src_h, fx, fy);
                let off = col * 3;
                row_rgb[off] = px[0];
                row_rgb[off + 1] = px[1];
                row_rgb[off + 2] = px[2];
            }
            row_rgb
        })
        .collect();

    let flat: Vec<u8> = rows.into_iter().flatten().collect();
    RgbImage::from_raw(out_px, out_px, flat)
        .unwrap_or_else(|| RgbImage::from_pixel(out_px, out_px, Rgb([0, 0, 0])))
}

/// Classifies a north-down overview DEM (`size x size`) + slope grid into the 4-channel RGBA
/// surface mask expected by Arma 3 `TerrainX` shaders:
/// - `[0, 0, 0, 255]`: seabed
/// - `[255, 0, 0, 255]`: grass
/// - `[0, 255, 0, 255]`: rock (`slope > 19°` or `elev > 550 m`)
/// - `[0, 0, 255, 255]`: urban concrete (declarative `urban_zones`)
pub fn render_surface_mask_rgba(
    dem_nd: &[f32],
    slope_nd: &[f32],
    size: usize,
    extent_m: f64,
    urban_zones: &[UrbanZoneConfig],
) -> RgbaImage {
    let cell_m = extent_m / size as f64;
    let mut out = RgbaImage::new(size as u32, size as u32);
    for r in 0..size {
        let wy = extent_m - (r as f64) * cell_m;
        for c in 0..size {
            let idx = r * size + c;
            let z = dem_nd[idx];
            let s = slope_nd[idx];
            let rgba = if z <= 0.25 {
                Rgba([0, 0, 0, 255])
            } else {
                let wx = (c as f64) * cell_m;
                let is_urban = urban_zones.iter().any(|uz| {
                    wx >= uz.min_x_m
                        && wx <= uz.max_x_m
                        && wy >= uz.min_y_m
                        && wy <= uz.max_y_m
                        && f64::from(s) < uz.max_slope_deg
                        && uz.max_elevation_m.is_none_or(|max_z| f64::from(z) < max_z)
                });
                if is_urban {
                    Rgba([0, 0, 255, 255])
                } else if s > 19.0 || z > 550.0 {
                    Rgba([0, 255, 0, 255])
                } else {
                    Rgba([255, 0, 0, 255])
                }
            };
            out.put_pixel(c as u32, r as u32, rgba);
        }
    }
    out
}

fn lanczos3(x: f64) -> f64 {
    let ax = x.abs();
    if ax < 1e-8 {
        1.0
    } else if ax >= 3.0 {
        0.0
    } else {
        let pix = std::f64::consts::PI * ax;
        (pix.sin() / pix) * ((pix / 3.0).sin() / (pix / 3.0))
    }
}

fn sample_lanczos3_rgb(img: &RgbImage, w: i32, h: i32, fx: f64, fy: f64) -> [u8; 3] {
    let ix = fx.floor() as i32;
    let iy = fy.floor() as i32;
    let mut acc = [0.0f64; 3];
    let mut w_sum = 0.0f64;

    let mut wx = [0.0f64; 6];
    for (k, slot) in wx.iter_mut().enumerate() {
        let dx = fx - (ix + k as i32 - 2) as f64;
        *slot = lanczos3(dx);
    }

    for j in -2..=3 {
        let py = (iy + j).clamp(0, h - 1) as u32;
        let wy = lanczos3(fy - (iy + j) as f64);
        if wy == 0.0 {
            continue;
        }
        for i in -2..=3 {
            let weight = wy * wx[(i + 2) as usize];
            if weight == 0.0 {
                continue;
            }
            let px = (ix + i).clamp(0, w - 1) as u32;
            let p = img.get_pixel(px, py);
            acc[0] += f64::from(p[0]) * weight;
            acc[1] += f64::from(p[1]) * weight;
            acc[2] += f64::from(p[2]) * weight;
            w_sum += weight;
        }
    }

    if w_sum.abs() < 1e-9 {
        let px = img.get_pixel(ix.clamp(0, w - 1) as u32, iy.clamp(0, h - 1) as u32);
        return px.0;
    }
    [
        (acc[0] / w_sum).clamp(0.0, 255.0).round() as u8,
        (acc[1] / w_sum).clamp(0.0, 255.0).round() as u8,
        (acc[2] / w_sum).clamp(0.0, 255.0).round() as u8,
    ]
}
