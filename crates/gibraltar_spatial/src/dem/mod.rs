//! Digital Terrain Model (`.npy`, `.asc`, GeoTIFF) I/O and pure-Rust raster/EDT processing.

pub mod geotiff;
pub mod grid;
pub mod processing;
pub mod rasterize;

#[cfg(test)]
mod tests;

pub use geotiff::{GeoTiffRaster, resample_geotiff_mosaic_cubic};
pub use grid::{DemFootprintStats, DemGrid};
pub use processing::{
    apply_reclamation_lift, apply_runway_deck_grade, chamfer_distance_2d, compute_slope_deg_grid,
    euclidean_distance_transform_2d, slope_preserving_smooth,
};
pub use rasterize::{LandMaskInputs, build_modern_land_mask};
