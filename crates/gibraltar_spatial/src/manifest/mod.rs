//! JSON manifest describing aligned Google 3D Tiles and merged Blender spatial chunks.

use std::path::Path;

use gibraltar_core::coords::{CoordinateFrame, LocalBounds};
use serde::{Deserialize, Serialize};

use crate::error::{SpatialError, SpatialResult};
use crate::merge::MergedChunkEntry;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlignedTilesManifest {
    pub asset_id: u64,
    pub crs: String,
    pub origin_easting_m: f64,
    pub origin_northing_m: f64,
    pub z_calibration_m: f64,
    pub target_bounds: LocalBounds,
    pub max_geometric_error: f64,
    pub tile_count: usize,
    pub total_vertices: u64,
    pub total_aligned_bytes: u64,
    #[serde(default)]
    pub blender_chunks: Vec<MergedChunkEntry>,
    pub tiles: Vec<AlignedTileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlignedTileEntry {
    pub tile_id: String,
    pub aligned_glb_path: String,
    pub raw_glb_path: String,
    pub sub_tile_bucket: String,
    pub geometric_error: f64,
    pub local_bounds: LocalBounds,
    pub vertex_count: u64,
    pub primitive_count: u32,
    pub uses_draco: bool,
    pub had_cesium_rtc: bool,
    pub aligned_bytes: u64,
}

impl AlignedTilesManifest {
    pub fn new(
        asset_id: u64,
        frame: &CoordinateFrame,
        target_bounds: LocalBounds,
        max_geometric_error: f64,
        tiles: Vec<AlignedTileEntry>,
        blender_chunks: Vec<MergedChunkEntry>,
    ) -> Self {
        let total_vertices = tiles.iter().map(|t| t.vertex_count).sum();
        let total_aligned_bytes = tiles.iter().map(|t| t.aligned_bytes).sum();
        Self {
            asset_id,
            crs: frame.crs.clone(),
            origin_easting_m: frame.origin_easting_m,
            origin_northing_m: frame.origin_northing_m,
            z_calibration_m: frame.z_calibration_m,
            target_bounds,
            max_geometric_error,
            tile_count: tiles.len(),
            total_vertices,
            total_aligned_bytes,
            blender_chunks,
            tiles,
        }
    }

    pub fn write_to_path(&self, path: &Path) -> SpatialResult<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| SpatialError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let json =
            serde_json::to_vec_pretty(self).map_err(|source| SpatialError::ManifestJson {
                path: path.to_path_buf(),
                source,
            })?;
        std::fs::write(path, json).map_err(|source| SpatialError::Io {
            path: path.to_path_buf(),
            source,
        })
    }

    pub fn read_from_path(path: &Path) -> SpatialResult<Self> {
        let bytes = std::fs::read(path).map_err(|source| SpatialError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        serde_json::from_slice(&bytes).map_err(|source| SpatialError::ManifestJson {
            path: path.to_path_buf(),
            source,
        })
    }
}
