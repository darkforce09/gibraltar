//! Declarative `gibraltar.toml` project, coordinate frame, source, world, and Blender config.

use std::collections::BTreeMap;
use std::path::Path;

use bevy_ecs::prelude::Resource;
use serde::{Deserialize, Serialize};

use crate::coords::{CoordinateFrame, LocalBounds, SubTileKey};
use crate::error::{CoreError, CoreResult};

/// Root configuration loaded from `gibraltar.toml`.
#[derive(Debug, Clone, Resource, Serialize, Deserialize)]
pub struct ProjectConfig {
    pub project: ProjectMetaConfig,
    pub coordinate_frame: CoordinateFrameConfig,
    pub sources: SourcesConfig,
    pub world_49km: World49KmConfig,
    pub benchmark_wrp: BenchmarkWrpConfig,
    pub blender: BlenderConfig,
    #[serde(default)]
    pub workshop: WorkshopConfig,
}

impl ProjectConfig {
    pub fn load_from_path(path: &Path) -> CoreResult<Self> {
        let text = std::fs::read_to_string(path).map_err(|source| CoreError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let parsed: Self = toml::from_str(&text).map_err(|source| CoreError::Toml {
            path: path.to_path_buf(),
            source,
        })?;
        parsed.validate()?;
        Ok(parsed)
    }

    pub fn validate(&self) -> CoreResult<()> {
        if self.coordinate_frame.core_grid_size < 2 || self.coordinate_frame.core_cell_size_m <= 0.0
        {
            return Err(CoreError::ConfigValidation {
                reason: "coordinate_frame core_grid_size and core_cell_size_m must be positive"
                    .to_owned(),
            });
        }
        if self.world_49km.grid_size < 2
            || self.world_49km.cell_size_m <= 0.0
            || self.world_49km.land_range == 0
        {
            return Err(CoreError::ConfigValidation {
                reason: "world_49km grid_size, cell_size_m, and land_range must be positive"
                    .to_owned(),
            });
        }
        if self.world_49km.road_types.is_empty() {
            return Err(CoreError::ConfigValidation {
                reason: "world_49km.road_types must define at least one road class".to_owned(),
            });
        }
        if !matches!(
            self.workshop.visibility.as_str(),
            "public" | "friends_only" | "private" | "unlisted"
        ) {
            return Err(CoreError::ConfigValidation {
                reason: format!(
                    "workshop.visibility `{}` must be one of public, friends_only, private, unlisted",
                    self.workshop.visibility
                ),
            });
        }
        Ok(())
    }

    /// Builds the canonical 24.58 km core [`CoordinateFrame`] from this project configuration.
    pub fn core_coordinate_frame(&self) -> CoordinateFrame {
        let cf = &self.coordinate_frame;
        let extent_m = cf.core_extent_m();
        let sub_n = cf.tiles_n * cf.sub_per_tile;
        let sub_m = extent_m / f64::from(sub_n);
        let hd_sub_tiles = cf
            .hd_sub_tiles
            .iter()
            .map(|&[sr, sc]| SubTileKey { sr, sc })
            .collect();
        CoordinateFrame {
            crs: cf.crs.clone(),
            grid_size: cf.core_grid_size,
            cell_size_m: cf.core_cell_size_m,
            extent_m,
            sub_n,
            sub_m,
            origin_easting_m: cf.core_origin_easting_m,
            origin_northing_m: cf.core_origin_northing_m,
            hd_sub_tiles,
            z_calibration_m: 0.0,
            x_calibration_m: 0.0,
            y_calibration_m: 0.0,
        }
    }

    /// Returns the default Gibraltar peninsula local bounds configured in `gibraltar.toml`.
    pub fn peninsula_bounds(&self, frame: &CoordinateFrame) -> LocalBounds {
        let cf = &self.coordinate_frame;
        LocalBounds {
            min_x: cf.peninsula_min_easting_m - frame.origin_easting_m,
            min_y: cf.peninsula_min_northing_m - frame.origin_northing_m,
            min_z: cf.peninsula_min_z_m,
            max_x: cf.peninsula_max_easting_m - frame.origin_easting_m,
            max_y: cf.peninsula_max_northing_m - frame.origin_northing_m,
            max_z: cf.peninsula_max_z_m,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectMetaConfig {
    pub name: String,
    pub short_description: String,
    pub author: String,
    pub world_name: String,
    pub world_patch_class: String,
    pub assets_addon_name: String,
    pub assets_addon_title: String,
    pub mod_dir_name: String,
    pub overview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoordinateFrameConfig {
    pub crs: String,
    pub utm_zone: u8,
    pub utm_zone_label: String,
    pub central_meridian_deg: f64,
    pub core_origin_easting_m: f64,
    pub core_origin_northing_m: f64,
    pub core_grid_size: u32,
    pub core_cell_size_m: f64,
    pub tiles_n: u32,
    pub sub_per_tile: u32,
    pub hd_sub_tiles: Vec<[u8; 2]>,
    pub peninsula_min_easting_m: f64,
    pub peninsula_max_easting_m: f64,
    pub peninsula_min_northing_m: f64,
    pub peninsula_max_northing_m: f64,
    pub peninsula_min_z_m: f64,
    pub peninsula_max_z_m: f64,
    pub gibraltar_north_border_northing_m: f64,
    pub gibraltar_west_border_easting_m: f64,
}

impl CoordinateFrameConfig {
    pub fn core_extent_m(&self) -> f64 {
        f64::from(self.core_grid_size) * self.core_cell_size_m
    }

    pub fn core_max_easting_m(&self) -> f64 {
        self.core_origin_easting_m + self.core_extent_m()
    }

    pub fn core_max_northing_m(&self) -> f64 {
        self.core_origin_northing_m + self.core_extent_m()
    }

    pub fn gibraltar_north_border_local_y(&self) -> f64 {
        self.gibraltar_north_border_northing_m - self.core_origin_northing_m
    }

    pub fn gibraltar_west_border_local_x(&self) -> f64 {
        self.gibraltar_west_border_easting_m - self.core_origin_easting_m
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourcesConfig {
    pub cesium_google_3d_tiles_asset_id: u64,
    pub overture_release: String,
    pub ign_wcs_url: String,
    pub ign_coverage_id: String,
    pub pnoa_wms_url: String,
    pub esri_tile_url: String,
    pub esri_export_url: String,
    pub osm_api_url: String,
    pub overpass_endpoints: Vec<String>,
    pub copernicus_base_url: String,
    pub dem_24km: Dem24KmConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Dem24KmConfig {
    pub osm_tile_grid_n: usize,
    pub wcs_buffer_m: f64,
    pub gentle_sigma: f64,
    pub slope_blend_min_deg: f64,
    pub slope_blend_max_deg: f64,
    pub reclamation_elevation_m: f64,
    pub reclamation_feather_px: f64,
    pub reclamation_dilation_iters: usize,
    pub runway_deck_elevation_m: f64,
    pub kingsway_tunnel_floor_m: f64,
    pub runway_x_min_m: f64,
    pub runway_x_max_m: f64,
    pub runway_y_min_m: f64,
    pub runway_y_max_m: f64,
    pub runway_core_x_min_m: f64,
    pub runway_core_x_max_m: f64,
    pub runway_feather_x_m: f64,
    pub runway_core_y_min_m: f64,
    pub runway_core_y_max_m: f64,
    pub runway_feather_y_south_m: f64,
    pub runway_feather_y_north_m: f64,
    pub sea_seeds_local_m: Vec<[f64; 2]>,
    pub outer_sat_zoom: u8,
    pub outer_sat_px: u32,
    pub hd_sat_zoom: u8,
    pub hd_sat_px: u32,
    pub layer_grid_target: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct World49KmConfig {
    pub shift_easting_m: f64,
    pub shift_northing_m: f64,
    pub grid_size: usize,
    pub cell_size_m: f64,
    pub land_range: usize,
    pub sat_res_m: f64,
    pub tile_size_px: usize,
    pub landgrid_cells_per_tile: usize,
    pub arma3_false_easting_m: f64,
    pub ocean_rgb: [u8; 3],
    pub copernicus_tiles: Vec<[i32; 2]>,
    pub feather_ramp_px: usize,
    pub max_oprw_peaks: usize,
    pub min_peak_dist_m: f64,
    pub center_local_core: [f64; 3],
    pub ils_local_core: [f64; 2],
    pub ils_direction: [f64; 3],
    pub latitude: f64,
    pub longitude: f64,
    pub overpass_bbox_wgs84: [f64; 4],
    pub outer_trees_target: usize,
    pub rng_seed_core: u64,
    pub rng_seed_outer: u64,
    pub hdr_calibration: HdrCalibrationConfig,
    pub urban_zones: Vec<UrbanZoneConfig>,
    pub hd_sat_regions: Vec<ZoneBoxConfig>,
    pub keyplaces: Vec<KeyplaceConfig>,
    pub road_types: Vec<RoadTypeConfig>,
    pub biomes: BTreeMap<String, Vec<BiomeVariantConfig>>,
}

impl World49KmConfig {
    pub fn extent_m(&self) -> f64 {
        self.grid_size as f64 * self.cell_size_m
    }

    pub fn origin_easting_m(&self, core: &CoordinateFrameConfig) -> f64 {
        core.core_origin_easting_m - self.shift_easting_m
    }

    pub fn origin_northing_m(&self, core: &CoordinateFrameConfig) -> f64 {
        core.core_origin_northing_m - self.shift_northing_m
    }

    pub fn layer_cell_m(&self) -> f64 {
        self.extent_m() / self.land_range as f64
    }

    pub fn full_img_px(&self) -> usize {
        (self.extent_m() / self.sat_res_m).round() as usize
    }

    pub fn step_px(&self) -> usize {
        ((self.landgrid_cells_per_tile as f64 * self.layer_cell_m()) / self.sat_res_m).round()
            as usize
    }

    pub fn overlap_px(&self) -> usize {
        self.tile_size_px.saturating_sub(self.step_px())
    }

    pub fn half_overlap_px(&self) -> usize {
        self.overlap_px() / 2
    }

    pub fn num_tiles(&self) -> usize {
        self.full_img_px().div_ceil(self.step_px())
    }

    pub fn top_px(&self) -> usize {
        self.full_img_px() + self.tile_size_px - self.half_overlap_px() - self.step_px()
    }

    pub fn uv_scale(&self) -> f64 {
        (1.0 / self.sat_res_m) / self.tile_size_px as f64
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct HdrCalibrationConfig {
    pub gain: f32,
    pub gamma: f32,
    pub saturation: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UrbanZoneConfig {
    pub name: String,
    pub min_x_m: f64,
    pub max_x_m: f64,
    pub min_y_m: f64,
    pub max_y_m: f64,
    pub max_slope_deg: f64,
    pub max_elevation_m: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ZoneBoxConfig {
    pub name: String,
    pub min_x_m: f64,
    pub max_x_m: f64,
    pub min_y_m: f64,
    pub max_y_m: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyplaceCoordKind {
    CoreLocal,
    WorldLocal,
    LatLon,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyplaceConfig {
    pub name: String,
    pub coord_kind: KeyplaceCoordKind,
    pub x: f64,
    pub y: f64,
    pub place_type: String,
    pub radius_m: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoadTypeConfig {
    pub id: i32,
    pub class_name: String,
    pub width_m: f64,
    pub main_str_tex: String,
    pub main_ter_tex: String,
    pub main_mat: String,
    pub map_type: String,
    pub ai_path_offset: f64,
    pub osm_highways: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BiomeVariantConfig {
    pub model: String,
    pub bounding_center_y_m: f64,
    pub scale_min: f64,
    pub scale_max: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchmarkWrpConfig {
    pub map_size: usize,
    pub layer_size: usize,
    pub cell_size_m: f64,
    pub rubin_timeout_s: u64,
    pub binarize_timeout_s: u64,
    pub tiers: Vec<BenchmarkTierConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchmarkTierConfig {
    pub label: String,
    pub object_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlenderConfig {
    pub a3ob_module: String,
    pub p3d_hdr_gain: f64,
    pub p3d_hdr_gamma: f64,
    pub p3d_hdr_max_v: u8,
    pub cliff_lod_targets: Vec<u32>,
    pub skyline_cell_m: f64,
    pub skyline_max_per_cell: usize,
    #[serde(default = "default_mockup_cell_m")]
    pub mockup_cell_m: f64,
    #[serde(default = "default_mockup_max_per_cell")]
    pub mockup_max_per_cell: usize,
    #[serde(default = "default_mockup_max_span_m")]
    pub mockup_max_span_m: f64,
    #[serde(default = "default_mockup_short_bins_m")]
    pub mockup_short_bins_m: Vec<f64>,
    #[serde(default = "default_mockup_long_bins_m")]
    pub mockup_long_bins_m: Vec<f64>,
    #[serde(default = "default_mockup_height_tiers_m")]
    pub mockup_height_tiers_m: Vec<f64>,
    #[serde(default = "default_mockup_color_variant_top_n")]
    pub mockup_color_variant_top_n: usize,
}

fn default_mockup_cell_m() -> f64 {
    250.0
}

fn default_mockup_max_per_cell() -> usize {
    40
}

fn default_mockup_max_span_m() -> f64 {
    38.0
}

fn default_mockup_short_bins_m() -> Vec<f64> {
    vec![3.5, 5.5, 8.0, 11.5, 16.5, 24.0, 34.0]
}

fn default_mockup_long_bins_m() -> Vec<f64> {
    vec![4.0, 6.5, 9.5, 13.5, 19.0, 27.0, 38.0]
}

fn default_mockup_height_tiers_m() -> Vec<f64> {
    vec![14.0, 24.0, 42.0, 72.0]
}

fn default_mockup_color_variant_top_n() -> usize {
    24
}

/// Declarative Steam Workshop / HEMTT publishing configuration (`[workshop]` in `gibraltar.toml`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkshopConfig {
    pub version: String,
    pub prefix: String,
    pub title: String,
    pub language: String,
    pub visibility: String,
    pub tags: Vec<String>,
}

impl Default for WorkshopConfig {
    fn default() -> Self {
        Self {
            version: "0.1.0".to_owned(),
            prefix: "gibraltar".to_owned(),
            title: "Strait of Gibraltar 49.15km (WIP)".to_owned(),
            language: "english".to_owned(),
            visibility: "unlisted".to_owned(),
            tags: vec!["Mod".to_owned(), "Terrain".to_owned()],
        }
    }
}
