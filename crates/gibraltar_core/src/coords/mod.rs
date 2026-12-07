//! Geodetic, ECEF, UTM Zone 30N (`EPSG:25830`), Web Mercator (`EPSG:3857`), and EGM2008 geoid transforms.

pub mod frames;
pub mod geoid;
pub mod projections;

#[cfg(test)]
mod tests;

pub use frames::{CoordinateFrame, Ecef, Geodetic, LocalBounds, LocalPoint, SubTileKey, Utm30N};
pub use geoid::egm2008_undulation_m;
pub use projections::{
    HALF_WORLD_3857, deg_to_slippy_tile, ecef_to_geodetic, geodetic_to_ecef, geodetic_to_utm30n,
    geodetic_to_web_mercator, utm30n_to_geodetic, web_mercator_to_geodetic,
};
