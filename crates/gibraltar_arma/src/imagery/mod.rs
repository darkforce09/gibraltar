//! Satellite imagery HDR calibration, Web Mercator-to-UTM reprojection, surface masks, and
//! Bohemia `ImageryTiler` layer `.rvmat` generation.

pub mod hdr;
pub mod io;
pub mod layers;

#[cfg(test)]
mod tests;

pub use hdr::{
    blend_ocean_alpha, darken_for_arma3, render_surface_mask_rgba, reproject_mercator_mosaic_to_utm,
};
pub use io::{
    HdGibraltarCanvas, assemble_slippy_mosaic_to_utm_png, compose_and_save_land_tile,
    load_hd_gibraltar_canvas, save_mask_tile_png, save_ocean_tile_png, save_world_overview_pngs,
};
pub use layers::{
    LayerTileSpec, composite_hd_patch_onto_tile, composite_pnoa_over_esri,
    compute_layer_tile_specs, render_layer_rvmat,
};
