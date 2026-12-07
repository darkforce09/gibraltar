//! Image I/O, slippy-tile mosaic assembly, HD Gibraltar canvas stitching, and layer tile
//! saving helpers for Arma 3 satellite/mask generation.

use std::path::Path;

use gibraltar_core::config::World49KmConfig;
use gibraltar_core::coords::HALF_WORLD_3857;
use image::imageops::{FilterType, crop_imm, overlay, resize};
use image::{GrayImage, Luma, Rgb, RgbImage, Rgba, RgbaImage};

use crate::error::{ArmaError, ArmaResult};
use crate::imagery::hdr::{blend_ocean_alpha, darken_for_arma3, reproject_mercator_mosaic_to_utm};
use crate::imagery::layers::{
    LayerTileSpec, composite_hd_patch_onto_tile, composite_pnoa_over_esri,
};

/// Stitched 2.0 m/px Gibraltar HD satellite canvas in 49 km local world coordinates.
#[derive(Debug, Clone)]
pub struct HdGibraltarCanvas {
    pub image: RgbImage,
    pub e0: f64,
    pub e1: f64,
    pub n0: f64,
    pub n1: f64,
}

/// Assembles downloaded 256×256 Web Mercator slippy tiles into a single mosaic, reprojects to
/// EPSG:25830 `[e0..e1] x [n0..n1]` with Lanczos-3 resampling, and writes an RGB PNG.
#[allow(clippy::too_many_arguments)]
pub fn assemble_slippy_mosaic_to_utm_png(
    tiles: &[(u32, u32, Vec<u8>)],
    x_min: u32,
    y_min: u32,
    nx: u32,
    ny: u32,
    zoom: u8,
    e0: f64,
    n0: f64,
    e1: f64,
    n1: f64,
    out_px: u32,
    out_path: &Path,
) -> ArmaResult<()> {
    let mut mosaic = RgbImage::new(nx * 256, ny * 256);
    for (tx, ty, bytes) in tiles {
        let tile_img = image::load_from_memory(bytes)
            .map_err(|e| ArmaError::Image {
                context: format!("decode slippy tile ({tx},{ty})"),
                reason: e.to_string(),
            })?
            .to_rgb8();
        let ix = tx.saturating_sub(x_min);
        let iy = ty.saturating_sub(y_min);
        overlay(
            &mut mosaic,
            &tile_img,
            i64::from(ix * 256),
            i64::from(iy * 256),
        );
    }

    let tile_m_3857 = (2.0 * HALF_WORLD_3857) / 2.0f64.powi(i32::from(zoom));
    let west_3857 = -HALF_WORLD_3857 + f64::from(x_min) * tile_m_3857;
    let east_3857 = -HALF_WORLD_3857 + f64::from(x_min + nx) * tile_m_3857;
    let north_3857 = HALF_WORLD_3857 - f64::from(y_min) * tile_m_3857;
    let south_3857 = HALF_WORLD_3857 - f64::from(y_min + ny) * tile_m_3857;

    let projected = reproject_mercator_mosaic_to_utm(
        &mosaic, west_3857, south_3857, east_3857, north_3857, e0, n0, e1, n1, out_px,
    );
    save_rgb_png(&projected, out_path)
}

/// Loads and downsamples the configured HD Gibraltar sub-tiles (`sat_hd_r{sr}_c{sc}.png`) into
/// a single 2.0 m/px canvas positioned in 49 km local meters.
pub fn load_hd_gibraltar_canvas(
    sat_hd_dir: &Path,
    hd_sub_tiles: &[[u8; 2]],
    sub_m: f64,
    world_cfg: &World49KmConfig,
) -> ArmaResult<Option<HdGibraltarCanvas>> {
    if hd_sub_tiles.is_empty() {
        return Ok(None);
    }
    let min_sr = hd_sub_tiles
        .iter()
        .map(|t| usize::from(t[0]))
        .min()
        .unwrap_or(0);
    let max_sr = hd_sub_tiles
        .iter()
        .map(|t| usize::from(t[0]))
        .max()
        .unwrap_or(0);
    let min_sc = hd_sub_tiles
        .iter()
        .map(|t| usize::from(t[1]))
        .min()
        .unwrap_or(0);
    let max_sc = hd_sub_tiles
        .iter()
        .map(|t| usize::from(t[1]))
        .max()
        .unwrap_or(0);

    let tile_px = (sub_m / world_cfg.sat_res_m).round() as u32;
    let cols = (max_sc - min_sc + 1) as u32;
    let rows = (max_sr - min_sr + 1) as u32;
    let mut canvas = RgbImage::from_pixel(cols * tile_px, rows * tile_px, Rgb(world_cfg.ocean_rgb));

    let mut found_any = false;
    for &[sr_u8, sc_u8] in hd_sub_tiles {
        let sr = usize::from(sr_u8);
        let sc = usize::from(sc_u8);
        let path = sat_hd_dir.join(format!("sat_hd_r{sr}_c{sc}.png"));
        if !path.is_file() {
            continue;
        }
        let img = image::open(&path)
            .map_err(|e| ArmaError::Image {
                context: path.display().to_string(),
                reason: e.to_string(),
            })?
            .to_rgb8();
        let down = resize(&img, tile_px, tile_px, FilterType::Lanczos3);
        let dx = ((sc - min_sc) as u32 * tile_px) as i64;
        let dy = ((max_sr - sr) as u32 * tile_px) as i64;
        overlay(&mut canvas, &down, dx, dy);
        found_any = true;
    }
    if !found_any {
        return Ok(None);
    }

    let e0 = world_cfg.shift_easting_m + min_sc as f64 * sub_m;
    let e1 = world_cfg.shift_easting_m + (max_sc + 1) as f64 * sub_m;
    let n0 = world_cfg.shift_northing_m + min_sr as f64 * sub_m;
    let n1 = world_cfg.shift_northing_m + (max_sr + 1) as f64 * sub_m;

    Ok(Some(HdGibraltarCanvas {
        image: canvas,
        e0,
        e1,
        n0,
        n1,
    }))
}

/// Composes one land layer satellite tile from Esri + PNOA + optional HD Gibraltar patch, applies
/// Arma 3 HDR darkening and smooth ocean feathering, saves `out_png`, and returns a 96×96 thumbnail.
#[allow(clippy::too_many_arguments)]
pub fn compose_and_save_land_tile(
    spec: LayerTileSpec,
    world_cfg: &World49KmConfig,
    esri_path: &Path,
    pnoa_path: Option<&Path>,
    hd_canvas: Option<&HdGibraltarCanvas>,
    dist_small_nd: &[f32],
    small_n: usize,
    out_png: &Path,
) -> ArmaResult<RgbImage> {
    let mut base = if esri_path.is_file() {
        let im = image::open(esri_path)
            .map_err(|e| ArmaError::Image {
                context: esri_path.display().to_string(),
                reason: e.to_string(),
            })?
            .to_rgb8();
        if im.dimensions() == (spec.out_px, spec.out_px) {
            im
        } else {
            resize(&im, spec.out_px, spec.out_px, FilterType::Triangle)
        }
    } else {
        RgbImage::from_pixel(spec.out_px, spec.out_px, Rgb(world_cfg.ocean_rgb))
    };

    if let Some(pnoa_p) = pnoa_path.filter(|p| p.is_file())
        && let Ok(im) = image::open(pnoa_p)
    {
        composite_pnoa_over_esri(&mut base, &im.to_rgb8());
    }

    if let Some(hd) = hd_canvas {
        composite_hd_patch_onto_tile(
            &mut base,
            spec,
            &hd.image,
            hd.e0,
            hd.e1,
            hd.n0,
            hd.n1,
            world_cfg.sat_res_m,
            world_cfg.tile_size_px,
        );
    }

    darken_for_arma3(&mut base, world_cfg.hdr_calibration);

    let alpha = sample_ocean_alpha_tile(spec, world_cfg.extent_m(), dist_small_nd, small_n);
    blend_ocean_alpha(&mut base, &alpha, world_cfg.ocean_rgb);
    save_rgb_png(&base, out_png)?;
    Ok(resize(&base, 96, 96, FilterType::Triangle))
}

/// Saves a solid ocean 128×128 satellite PNG tile.
pub fn save_ocean_tile_png(ocean_rgb: [u8; 3], out_png: &Path) -> ArmaResult<()> {
    let img = RgbImage::from_pixel(128, 128, Rgb(ocean_rgb));
    save_rgb_png(&img, out_png)
}

/// Crops, pads, and writes one RGBA surface mask tile (`256×256` for land, `64×64` for ocean).
pub fn save_mask_tile_png(
    spec: LayerTileSpec,
    extent_m: f64,
    full_mask_rgba: &RgbaImage,
    out_png: &Path,
) -> ArmaResult<()> {
    let mask_tile = if spec.has_land {
        let small_n = full_mask_rgba.width() as f64;
        let cell = extent_m / small_n;
        let mx0 = (spec.wx0 / cell).round() as i32;
        let my0 = ((extent_m - spec.wy_north) / cell).round() as i32;
        let mx1 = (spec.wx1 / cell).round() as i32;
        let my1 = ((extent_m - spec.wy_south) / cell).round() as i32;
        let mw = (mx1 - mx0).max(1) as u32;
        let mh = (my1 - my0).max(1) as u32;
        let mut pad = RgbaImage::from_pixel(mw, mh, Rgba([0, 0, 0, 255]));
        let cx0 = mx0.max(0);
        let cy0 = my0.max(0);
        let cx1 = mx1.min(full_mask_rgba.width() as i32);
        let cy1 = my1.min(full_mask_rgba.height() as i32);
        if cx1 > cx0 && cy1 > cy0 {
            let sub = crop_imm(
                full_mask_rgba,
                cx0 as u32,
                cy0 as u32,
                (cx1 - cx0) as u32,
                (cy1 - cy0) as u32,
            )
            .to_image();
            overlay(&mut pad, &sub, i64::from(cx0 - mx0), i64::from(cy0 - my0));
        }
        resize(&pad, 256, 256, FilterType::Nearest)
    } else {
        RgbaImage::from_pixel(64, 64, Rgba([0, 0, 0, 255]))
    };

    if let Some(parent) = out_png.parent() {
        std::fs::create_dir_all(parent).map_err(|source| ArmaError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    mask_tile.save(out_png).map_err(|e| ArmaError::Image {
        context: out_png.display().to_string(),
        reason: e.to_string(),
    })
}

/// Stitches land tile thumbnails into `picturemap_ca.png` (`1024×1024`) and writes `satout_ca.png` (`256×256`).
pub fn save_world_overview_pngs(
    world_cfg: &World49KmConfig,
    thumbs: &[((usize, usize), RgbImage)],
    picturemap_png: &Path,
    satout_png: &Path,
) -> ArmaResult<()> {
    let mut canvas = RgbImage::from_pixel(1024, 1024, Rgb(world_cfg.ocean_rgb));
    let full_px = world_cfg.full_img_px() as f64;
    let step_px = world_cfg.step_px() as f64;
    let tile_px = world_cfg.tile_size_px as f64;
    let pw = ((tile_px / full_px) * 1024.0).round().max(1.0) as u32;
    for ((tx, ty), th) in thumbs {
        let px0 = ((*tx as f64 * step_px) / full_px * 1024.0).round() as i64;
        let py0 = ((*ty as f64 * step_px) / full_px * 1024.0).round() as i64;
        let scaled = resize(th, pw, pw, FilterType::Triangle);
        overlay(&mut canvas, &scaled, px0, py0);
    }
    save_rgb_png(&canvas, picturemap_png)?;
    let satout = RgbImage::from_pixel(256, 256, Rgb(world_cfg.ocean_rgb));
    save_rgb_png(&satout, satout_png)
}

fn sample_ocean_alpha_tile(
    spec: LayerTileSpec,
    extent_m: f64,
    dist_small_nd: &[f32],
    small_n: usize,
) -> GrayImage {
    let w = spec.out_px;
    let h = spec.out_px;
    let mut out = GrayImage::new(w, h);
    let cell = extent_m / small_n as f64;
    let max_idx = (small_n - 1) as f64;
    for py in 0..h {
        let wy =
            spec.wy_north - (f64::from(py) + 0.5) / f64::from(h) * (spec.wy_north - spec.wy_south);
        let gy = ((extent_m - wy) / cell) - 0.5;
        for px in 0..w {
            let wx = spec.wx0 + (f64::from(px) + 0.5) / f64::from(w) * (spec.wx1 - spec.wx0);
            let gx = (wx / cell) - 0.5;
            let dist_m = if gx < 0.0 || gy < 0.0 || gx > max_idx || gy > max_idx {
                1000.0f32
            } else {
                let x0 = (gx.floor() as usize).min(small_n - 2);
                let y0 = (gy.floor() as usize).min(small_n - 2);
                let fx = (gx - x0 as f64).clamp(0.0, 1.0) as f32;
                let fy = (gy - y0 as f64).clamp(0.0, 1.0) as f32;
                let d00 = dist_small_nd[y0 * small_n + x0];
                let d10 = dist_small_nd[y0 * small_n + x0 + 1];
                let d01 = dist_small_nd[(y0 + 1) * small_n + x0];
                let d11 = dist_small_nd[(y0 + 1) * small_n + x0 + 1];
                d00 * (1.0 - fx) * (1.0 - fy)
                    + d10 * fx * (1.0 - fy)
                    + d01 * (1.0 - fx) * fy
                    + d11 * fx * fy
            };
            let a = (((dist_m - 18.0) / 48.0).clamp(0.0, 1.0) * 255.0).round() as u8;
            out.put_pixel(px, py, Luma([a]));
        }
    }
    out
}

fn save_rgb_png(img: &RgbImage, out_path: &Path) -> ArmaResult<()> {
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| ArmaError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    img.save(out_path).map_err(|e| ArmaError::Image {
        context: out_path.display().to_string(),
        reason: e.to_string(),
    })
}
