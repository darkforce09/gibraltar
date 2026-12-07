//! Phase 3 `bevy_ecs` schedules: per-building photogrammetry clipping, CGAL 6.2 KSR
//! reconstruction, Stage 3 facade stamping, and cell-streamed scene decomposition.

pub mod clip;
pub mod decompose;
pub mod facade;
pub mod reconstruct;

use std::path::PathBuf;

use gibraltar_core::ecs::CellKey;
use gibraltar_spatial::AlignedTileEntry;
use rstar::{AABB, RTree, RTreeObject};

pub use clip::{BuildingClipConfig, BuildingClipSummary, run_phase3_clip_buildings};
pub use decompose::{SceneDecomposeConfig, SceneDecomposeSummary, run_phase3_decompose_scene};
pub use facade::{
    FacadeBuildingMetric, FacadeRunConfig, FacadeRunSummary, run_phase3_building_facades,
};
pub use reconstruct::{
    BENCHMARK_5_BUILDING_IDS, KsrMode, ReconstructBuildingMetric, ReconstructConfig,
    ReconstructSummary, run_phase3_reconstruct_buildings,
};

/// Indexed aligned Google 3D Tile entry stored in an `RTree` for `O(log N)` spatial queries.
#[derive(Debug, Clone)]
pub(crate) struct IndexedAlignedTile {
    pub tile_id: String,
    pub path: PathBuf,
    pub envelope: AABB<[f64; 2]>,
}

impl RTreeObject for IndexedAlignedTile {
    type Envelope = AABB<[f64; 2]>;

    fn envelope(&self) -> Self::Envelope {
        self.envelope
    }
}

pub(crate) fn build_tile_rtree(tiles: &[AlignedTileEntry]) -> RTree<IndexedAlignedTile> {
    let items: Vec<IndexedAlignedTile> = tiles
        .iter()
        .filter(|t| !t.uses_draco)
        .map(|t| IndexedAlignedTile {
            tile_id: t.tile_id.clone(),
            path: PathBuf::from(&t.aligned_glb_path),
            envelope: AABB::from_corners(
                [t.local_bounds.min_x, t.local_bounds.min_y],
                [t.local_bounds.max_x, t.local_bounds.max_y],
            ),
        })
        .collect();
    RTree::bulk_load(items)
}

/// Shared helper to parse `--cell cx,cy` into a [`CellKey`].
pub fn parse_cell_filter(spec: &str) -> Option<CellKey> {
    let mut parts = spec.split(',');
    let cx = parts.next()?.trim().parse::<u16>().ok()?;
    let cy = parts.next()?.trim().parse::<u16>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(CellKey::from_coords(cx, cy))
}
