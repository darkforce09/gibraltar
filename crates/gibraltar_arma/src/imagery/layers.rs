//! Bohemia `ImageryTiler` layer grid specification, PNOA/HD compositing, and `.rvmat` writer.

use gibraltar_core::config::World49KmConfig;
use image::RgbImage;
use image::imageops::{FilterType, overlay, resize};

/// Spatial bounds and resolution tier for one Bohemia `ImageryTiler` `(tx, ty)` layer tile.
#[derive(Debug, Clone, Copy)]
pub struct LayerTileSpec {
    pub tx: usize,
    pub ty: usize,
    pub wx0: f64,
    pub wx1: f64,
    pub wy_south: f64,
    pub wy_north: f64,
    pub has_land: bool,
    pub is_hd: bool,
    pub out_px: u32,
}

/// Computes the exact `num_tiles x num_tiles` (e.g. `13 x 13 = 169`) layer grid specifications
/// from the 2048×2048 overview DEM and configured HD satellite regions.
pub fn compute_layer_tile_specs(
    world_cfg: &World49KmConfig,
    dem_small_nd: &[f32],
    small_n: usize,
) -> Vec<LayerTileSpec> {
    let num_tiles = world_cfg.num_tiles();
    let step_px = world_cfg.step_px() as isize;
    let half_ov = world_cfg.half_overlap_px() as isize;
    let tile_sz = world_cfg.tile_size_px as f64;
    let sat_res = world_cfg.sat_res_m;
    let extent = world_cfg.extent_m();
    let small_cell = extent / small_n as f64;

    let mut specs = Vec::with_capacity(num_tiles * num_tiles);
    for tx in 0..num_tiles {
        for ty in 0..num_tiles {
            let img_x0 = tx as isize * step_px - half_ov;
            let img_y0 = ty as isize * step_px - half_ov;
            let wx0 = img_x0 as f64 * sat_res;
            let wx1 = (img_x0 as f64 + tile_sz) * sat_res;
            let wy_north = extent - img_y0 as f64 * sat_res;
            let wy_south = extent - (img_y0 as f64 + tile_sz) * sat_res;

            let r0 = (((extent - wy_north) / small_cell).floor() as isize)
                .clamp(0, small_n as isize - 1) as usize;
            let r1 = ((((extent - wy_south) / small_cell).floor() as isize) + 1)
                .clamp(r0 as isize + 1, small_n as isize) as usize;
            let c0 = ((wx0 / small_cell).floor() as isize).clamp(0, small_n as isize - 1) as usize;
            let c1 = (((wx1 / small_cell).floor() as isize) + 1)
                .clamp(c0 as isize + 1, small_n as isize) as usize;

            let mut max_z = f32::NEG_INFINITY;
            for r in r0..r1 {
                for c in c0..c1 {
                    max_z = max_z.max(dem_small_nd[r * small_n + c]);
                }
            }
            let has_land = max_z > 0.05;
            let is_hd = has_land
                && world_cfg.hd_sat_regions.iter().any(|reg| {
                    wx1 > reg.min_x_m
                        && wx0 < reg.max_x_m
                        && wy_north > reg.min_y_m
                        && wy_south < reg.max_y_m
                });
            let out_px = if !has_land {
                128
            } else if is_hd {
                world_cfg.tile_size_px as u32
            } else {
                (world_cfg.tile_size_px / 2) as u32
            };

            specs.push(LayerTileSpec {
                tx,
                ty,
                wx0,
                wx1,
                wy_south,
                wy_north,
                has_land,
                is_hd,
                out_px,
            });
        }
    }
    specs
}

/// Replaces valid non-blank PNOA pixels (`24 < R+G+B < 750`) over an Esri base image.
pub fn composite_pnoa_over_esri(base: &mut RgbImage, pnoa: &RgbImage) {
    let resized;
    let src = if pnoa.dimensions() == base.dimensions() {
        pnoa
    } else {
        resized = resize(pnoa, base.width(), base.height(), FilterType::Lanczos3);
        &resized
    };
    for (dst_px, src_px) in base.pixels_mut().zip(src.pixels()) {
        let sum = u16::from(src_px[0]) + u16::from(src_px[1]) + u16::from(src_px[2]);
        if sum > 24 && sum < 750 {
            *dst_px = *src_px;
        }
    }
}

/// Composites the overlapping portion of an HD Gibraltar satellite canvas (`[hd_e0..hd_e1] x [hd_n0..hd_n1]`)
/// onto a layer tile image.
#[allow(clippy::too_many_arguments)]
pub fn composite_hd_patch_onto_tile(
    base: &mut RgbImage,
    tile: LayerTileSpec,
    hd_canvas: &RgbImage,
    hd_e0: f64,
    hd_e1: f64,
    hd_n0: f64,
    hd_n1: f64,
    sat_res_m: f64,
    tile_size_px: usize,
) {
    let ox0 = tile.wx0.max(hd_e0);
    let ox1 = tile.wx1.min(hd_e1);
    let oy_n = tile.wy_north.min(hd_n1);
    let oy_s = tile.wy_south.max(hd_n0);
    if ox1 <= ox0 || oy_n <= oy_s {
        return;
    }

    let scale_tile = f64::from(tile.out_px) / tile_size_px as f64;
    let sx0 = ((ox0 - hd_e0) / sat_res_m).round().max(0.0) as u32;
    let sy0 = ((hd_n1 - oy_n) / sat_res_m).round().max(0.0) as u32;
    let sx1 = ((ox1 - hd_e0) / sat_res_m)
        .round()
        .min(f64::from(hd_canvas.width())) as u32;
    let sy1 = ((hd_n1 - oy_s) / sat_res_m)
        .round()
        .min(f64::from(hd_canvas.height())) as u32;
    if sx1 <= sx0 || sy1 <= sy0 {
        return;
    }

    let dx0 = ((ox0 - tile.wx0) / sat_res_m * scale_tile).round() as i64;
    let dy0 = ((tile.wy_north - oy_n) / sat_res_m * scale_tile).round() as i64;
    let dw = (((ox1 - ox0) / sat_res_m * scale_tile).round() as u32).max(1);
    let dh = (((oy_n - oy_s) / sat_res_m * scale_tile).round() as u32).max(1);

    let sub = image::imageops::crop_imm(hd_canvas, sx0, sy0, sx1 - sx0, sy1 - sy0).to_image();
    let patch = resize(&sub, dw, dh, FilterType::Lanczos3);
    overlay(base, &patch, dx0, dy0);
}

/// Renders one Bohemia `TerrainX` layer `.rvmat` for layer tile `(tx, ty)`.
pub fn render_layer_rvmat(
    world_name: &str,
    world_cfg: &World49KmConfig,
    tx: usize,
    ty: usize,
) -> String {
    let ua = world_cfg.uv_scale();
    let step_px = world_cfg.step_px() as f64;
    let tile_px = world_cfg.tile_size_px as f64;
    let ub = (world_cfg.half_overlap_px() as f64 - (tx as f64) * step_px) / tile_px;
    let vb = (world_cfg.top_px() as f64 - (ty as f64) * step_px) / tile_px;

    format!(
        "ambient[]={{0.75,0.75,0.75,1}};\n\
diffuse[]={{0.75,0.75,0.75,1}};\n\
forcedDiffuse[]={{0.0,0.0,0.0,1}};\n\
emmisive[]={{0,0,0,0}};\n\
specular[]={{0,0,0,0}};\n\
specularPower=1;\n\
PixelShaderID=\"TerrainX\";\n\
VertexShaderID=\"Terrain\";\n\
class Stage0 {{\n\
\ttexture=\"{world_name}\\data\\layers\\s_{tx:03}_{ty:03}_lco.paa\";\n\
\ttexGen=3;\n\
}};\n\
class Stage1 {{\n\
\ttexture=\"{world_name}\\data\\layers\\m_{tx:03}_{ty:03}_lca.paa\";\n\
\ttexGen=4;\n\
}};\n\
class TexGen3 {{\n\
\tuvSource=\"worldPos\";\n\
\tclass uvTransform {{\n\
\t\taside[]={{{ua:.10},0,0}};\n\
\t\tup[]={{0,0,{ua:.10}}};\n\
\t\tdir[]={{0,-{ua:.10},0}};\n\
\t\tpos[]={{{ub:.10},{vb:.10},0}};\n\
\t}};\n\
}};\n\
class TexGen4 {{\n\
\tuvSource=\"worldPos\";\n\
\tclass uvTransform {{\n\
\t\taside[]={{{ua:.10},0,0}};\n\
\t\tup[]={{0,0,{ua:.10}}};\n\
\t\tdir[]={{0,-{ua:.10},0}};\n\
\t\tpos[]={{{ub:.10},{vb:.10},0}};\n\
\t}};\n\
}};\n\
class TexGen0 {{\n\
\tuvSource=\"tex\";\n\
\tclass uvTransform {{\n\
\t\taside[]={{1,0,0}};\n\
\t\tup[]={{0,1,0}};\n\
\t\tdir[]={{0,0,1}};\n\
\t\tpos[]={{0,0,0}};\n\
\t}};\n\
}};\n\
class TexGen1 {{\n\
\tuvSource=\"tex\";\n\
\tclass uvTransform {{\n\
\t\taside[]={{5,0,0}};\n\
\t\tup[]={{0,5,0}};\n\
\t\tdir[]={{0,0,0}};\n\
\t\tpos[]={{0,0,0}};\n\
\t}};\n\
}};\n\
class TexGen2 {{\n\
\tuvSource=\"tex\";\n\
\tclass uvTransform {{\n\
\t\taside[]={{5,0,0}};\n\
\t\tup[]={{0,5,0}};\n\
\t\tdir[]={{0,0,0}};\n\
\t\tpos[]={{0,0,0}};\n\
\t}};\n\
}};\n\
class Stage2 {{\n\
\ttexture=\"#(argb,8,8,3)color(0.5,0.5,0.5,1,cdt)\";\n\
\ttexGen=0;\n\
}};\n\
class Stage3 {{\n\
\ttexture=\"a3\\map_data\\gdt_seabed_nopx.paa\";\n\
\ttexGen=1;\n\
}};\n\
class Stage4 {{\n\
\ttexture=\"a3\\map_data\\gdt_seabed_co.paa\";\n\
\ttexGen=2;\n\
}};\n\
class Stage5 {{\n\
\ttexture=\"a3\\map_data\\gdt_grass_green_nopx.paa\";\n\
\ttexGen=1;\n\
}};\n\
class Stage6 {{\n\
\ttexture=\"a3\\map_data\\gdt_grass_green_co.paa\";\n\
\ttexGen=2;\n\
}};\n\
class Stage7 {{\n\
\ttexture=\"a3\\map_data\\gdt_rock_nopx.paa\";\n\
\ttexGen=1;\n\
}};\n\
class Stage8 {{\n\
\ttexture=\"a3\\map_data\\gdt_rock_co.paa\";\n\
\ttexGen=2;\n\
}};\n\
class Stage9 {{\n\
\ttexture=\"a3\\map_data\\gdt_concrete_nopx.paa\";\n\
\ttexGen=1;\n\
}};\n\
class Stage10 {{\n\
\ttexture=\"a3\\map_data\\gdt_concrete_co.paa\";\n\
\ttexGen=2;\n\
}};\n"
    )
}
