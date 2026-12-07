//! Shared `bevy_ecs` components, resources, canonical GERS/UUIDv5 entity IDs, and 512 m cell keys.

use std::path::PathBuf;

use bevy_ecs::prelude::{Component, Resource};
use glam::DMat4;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::coords::{LocalBounds, SubTileKey};

/// Deterministic UUIDv5 namespaces for non-GERS fallback and procedural entities.
/// Overture Maps GERS IDs are NEVER altered — they parse directly as native 128-bit UUIDs.
pub const NS_GIBRALTAR_OSM: Uuid = Uuid::from_u128(0x6b1a_47f1_9c02_4e10_a981_0000_0000_0001);
pub const NS_GIBRALTAR_MS: Uuid = Uuid::from_u128(0x6b1a_47f1_9c02_4e10_a981_0000_0000_0002);
pub const NS_GIBRALTAR_PROC: Uuid = Uuid::from_u128(0x6b1a_47f1_9c02_4e10_a981_0000_0000_0003);
pub const NS_GIBRALTAR_CUSTOM: Uuid = Uuid::from_u128(0x6b1a_47f1_9c02_4e10_a981_0000_0000_0004);

/// Spatial partition cell size (512 m x 512 m -> 48 x 48 = 2,304 cells across 24.58 km).
pub const WORLD_CELL_SIZE_M: f64 = 512.0;

// ---------------------------------------------------------------------------
// Phase 1: Cesium 3D Tiles ECS Components
// ---------------------------------------------------------------------------

/// Stable content-derived identifier for a 3D Tile entity.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Component, Serialize, Deserialize)]
pub struct TileId(pub String);

/// Resolved download URI (and relative source URI) for a 3D Tile `.glb` payload.
#[derive(Debug, Clone, Component)]
pub struct TileContentUri {
    pub raw_uri: String,
    pub resolved_url: String,
}

/// Accumulated ECEF transform from ancestor `tileset.json` nodes + glTF up-axis metadata.
#[derive(Debug, Clone, Copy, Component)]
pub struct TileEcefTransform {
    pub matrix: DMat4,
    pub gltf_up_axis: GltfUpAxis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GltfUpAxis {
    X,
    #[default]
    Y,
    Z,
}

/// Geometric error (in meters) reported by the 3D Tileset for this leaf tile.
#[derive(Debug, Clone, Copy, Component, Serialize, Deserialize)]
pub struct TileGeometricError(pub f64);

/// Estimated local `EPSG:25830` bounding box derived from the tile's 3D Tiles bounding volume.
#[derive(Debug, Clone, Copy, Component, Serialize, Deserialize)]
pub struct TileEstimatedBounds(pub LocalBounds);

/// Local cache file path for the immutable raw Google `.glb` tile.
#[derive(Debug, Clone, Component)]
pub struct TileRawCache {
    pub path: PathBuf,
    pub byte_len: u64,
    pub was_cached: bool,
}

/// Transformed local-UTM `.glb` output ready for Blender and Phase 3 spatial clipping.
#[derive(Debug, Clone, Component)]
pub struct TileAlignedOutput {
    pub path: PathBuf,
    pub byte_len: u64,
    pub local_bounds: LocalBounds,
    pub uses_draco: bool,
    pub had_cesium_rtc: bool,
    pub vertex_count: u64,
    pub primitive_count: u32,
}

/// Spatial HD sub-tile bucket (`hd_r3_c11`..`hd_r6_c12`) used for Blender sub-collections
/// and Phase 3 R-tree spatial filtering.
#[derive(Debug, Clone, Copy, Component)]
pub struct TileSubGridBucket(pub Option<SubTileKey>);

/// Runtime target region and LOD configuration injected as a `bevy_ecs` Resource.
#[derive(Debug, Clone, Resource)]
pub struct TileFetchConfig {
    pub asset_id: u64,
    pub target_bounds: LocalBounds,
    pub max_geometric_error: f64,
    pub concurrency: usize,
    pub force_transform: bool,
    /// When `Some(m)`, culls branches whose bounding box stays over open ocean (`DEM <= 0.05 m`)
    /// beyond `m` metres from any land/pier/mole cell in `gibraltar_24km_dem.npy`.
    pub land_buffer_m: Option<f64>,
}

// ---------------------------------------------------------------------------
// Phase 2+: Canonical 1.2M-2.0M Scale Spatial Entity Registry Components
// ---------------------------------------------------------------------------

/// Compact 16-byte canonical identifier for every map entity (buildings, parts, roads, tunnels,
/// walls, piers, vegetation, and procedural Arma 3 props).
///
/// When `IdAuthority == OvertureGers`, this holds the exact upstream 128-bit Overture GERS UUID.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Component, Serialize, Deserialize,
)]
pub struct CanonicalEntityId(pub Uuid);

impl CanonicalEntityId {
    pub fn from_overture_gers(gers_str: &str) -> Option<Self> {
        Uuid::parse_str(gers_str.trim()).ok().map(Self)
    }

    pub fn mint_osm_fallback(osm_kind: &str, osm_id: i64) -> Self {
        let key = format!("{osm_kind}/{osm_id}");
        Self(Uuid::new_v5(&NS_GIBRALTAR_OSM, key.as_bytes()))
    }

    pub fn mint_ms_fallback(centroid_x: f64, centroid_y: f64, area_m2: f64) -> Self {
        // Quantize to 10 cm centroid + 0.1 m^2 area for deterministic cross-run UUIDv5
        let key = format!(
            "ms:{}:{}:{}",
            (centroid_x * 10.0).round() as i64,
            (centroid_y * 10.0).round() as i64,
            (area_m2 * 10.0).round() as i64
        );
        Self(Uuid::new_v5(&NS_GIBRALTAR_MS, key.as_bytes()))
    }

    pub fn mint_procedural(tag: &str, x_cm: i64, y_cm: i64) -> Self {
        let key = format!("{tag}:{x_cm}:{y_cm}");
        Self(Uuid::new_v5(&NS_GIBRALTAR_PROC, key.as_bytes()))
    }

    pub fn as_bytes(&self) -> &[u8; 16] {
        self.0.as_bytes()
    }

    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(Uuid::from_bytes(bytes))
    }
}

/// Authority that issued a `CanonicalEntityId`. Guarantees Overture GERS IDs are never forged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Component, Serialize, Deserialize)]
#[repr(u8)]
pub enum IdAuthority {
    OvertureGers = 0,
    OsmFallback = 1,
    MicrosoftFallback = 2,
    ProceduralVegetation = 3,
    ProceduralProp = 4,
    ManualCustom = 5,
}

impl IdAuthority {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::OvertureGers),
            1 => Some(Self::OsmFallback),
            2 => Some(Self::MicrosoftFallback),
            3 => Some(Self::ProceduralVegetation),
            4 => Some(Self::ProceduralProp),
            5 => Some(Self::ManualCustom),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::OvertureGers => "OvertureGers",
            Self::OsmFallback => "OsmFallback",
            Self::MicrosoftFallback => "MicrosoftFallback",
            Self::ProceduralVegetation => "ProceduralVegetation",
            Self::ProceduralProp => "ProceduralProp",
            Self::ManualCustom => "ManualCustom",
        }
    }
}

/// Domain kind of a canonical map entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Component, Serialize, Deserialize)]
#[repr(u8)]
pub enum EntityKind {
    Building = 0,
    BuildingPart = 1,
    RoadSegment = 2,
    Tunnel = 3,
    LandCover = 4,
    LandUse = 5,
    Infrastructure = 6,
    Water = 7,
    Tree = 8,
    CliffMesh = 9,
    Prop = 10,
}

impl EntityKind {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Building),
            1 => Some(Self::BuildingPart),
            2 => Some(Self::RoadSegment),
            3 => Some(Self::Tunnel),
            4 => Some(Self::LandCover),
            5 => Some(Self::LandUse),
            6 => Some(Self::Infrastructure),
            7 => Some(Self::Water),
            8 => Some(Self::Tree),
            9 => Some(Self::CliffMesh),
            10 => Some(Self::Prop),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Building => "Building",
            Self::BuildingPart => "BuildingPart",
            Self::RoadSegment => "RoadSegment",
            Self::Tunnel => "Tunnel",
            Self::LandCover => "LandCover",
            Self::LandUse => "LandUse",
            Self::Infrastructure => "Infrastructure",
            Self::Water => "Water",
            Self::Tree => "Tree",
            Self::CliffMesh => "CliffMesh",
            Self::Prop => "Prop",
        }
    }
}

/// Compact 32-bit packed `512 m x 512 m` spatial cell key for streaming 1.2M-2.0M entities.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Component, Serialize, Deserialize,
)]
pub struct CellKey(pub u32);

impl CellKey {
    pub fn from_local_xy(x: f64, y: f64) -> Self {
        let cx = (x / WORLD_CELL_SIZE_M).floor().clamp(0.0, 65535.0) as u32;
        let cy = (y / WORLD_CELL_SIZE_M).floor().clamp(0.0, 65535.0) as u32;
        Self((cx << 16) | cy)
    }

    pub const fn cell_x(self) -> u16 {
        (self.0 >> 16) as u16
    }

    pub const fn cell_y(self) -> u16 {
        (self.0 & 0xFFFF) as u16
    }

    pub const fn from_coords(cx: u16, cy: u16) -> Self {
        Self(((cx as u32) << 16) | (cy as u32))
    }

    pub fn folder_name(self) -> String {
        format!("c{}_{}", self.cell_x(), self.cell_y())
    }

    pub fn bounds_local(self, padding_m: f64) -> LocalBounds {
        let min_x = f64::from(self.cell_x()) * WORLD_CELL_SIZE_M - padding_m;
        let min_y = f64::from(self.cell_y()) * WORLD_CELL_SIZE_M - padding_m;
        let max_x = f64::from(self.cell_x() + 1) * WORLD_CELL_SIZE_M + padding_m;
        let max_y = f64::from(self.cell_y() + 1) * WORLD_CELL_SIZE_M + padding_m;
        LocalBounds {
            min_x,
            min_y,
            min_z: -100.0,
            max_x,
            max_y,
            max_z: 1_000.0,
        }
    }
}

/// How an upstream source record was linked to a canonical entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum MatchTier {
    Primary = 0,
    ExactOsmRecordId = 1,
    SpatialIoU = 2,
    SpatialContainment = 3,
    FallbackMinted = 4,
}

impl MatchTier {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }
}

/// Compact 2D footprint ring in local `EPSG:25830` metres.
#[derive(Debug, Clone, Component, Serialize, Deserialize)]
pub struct Footprint2D {
    pub outer_ring: Vec<[f64; 2]>,
    pub holes: Vec<Vec<[f64; 2]>>,
}

/// Oriented bounding box (principal facade axis) computed in local `EPSG:25830` metres.
/// Used in Phase 3 to rebase each extracted `bldg_<gers_id>.glb` square to Blender's X/Y grid.
#[derive(Debug, Clone, Copy, Component, Serialize, Deserialize)]
pub struct OrientedBox2D {
    pub yaw_deg: f64,
    pub width_m: f64,
    pub length_m: f64,
}

/// Geographic scope selector for Phase 2 ingestion and conflation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntityScope {
    Gibraltar,
    Full24Km,
}

impl EntityScope {
    pub fn local_bounds(self, frame: &crate::coords::CoordinateFrame) -> LocalBounds {
        match self {
            Self::Gibraltar => LocalBounds::from_utm_peninsula_default(frame),
            Self::Full24Km => LocalBounds {
                min_x: 0.0,
                min_y: 0.0,
                min_z: -50.0,
                max_x: frame.extent_m,
                max_y: frame.extent_m,
                max_z: 1_000.0,
            },
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Gibraltar => "gibraltar",
            Self::Full24Km => "full24km",
        }
    }
}

// ---------------------------------------------------------------------------
// Phase 3: Building Clipping, Height Measurement & Authoring Components
// ---------------------------------------------------------------------------

/// World-to-local OBB rebase transform for an extracted `bldg_<gers_id>.glb`.
///
/// Forward (world -> local OBB):
/// `lx =  (x - obb_cx) * cos(yaw) + (y - obb_cy) * sin(yaw)`
/// `ly = -(x - obb_cx) * sin(yaw) + (y - obb_cy) * cos(yaw)`
/// `lz = z - ground_z_m`
#[derive(Debug, Clone, Copy, Component, Serialize, Deserialize)]
pub struct BuildingRebaseTransform {
    pub obb_cx: f64,
    pub obb_cy: f64,
    pub ground_z_m: f64,
    pub yaw_deg: f64,
    pub width_m: f64,
    pub length_m: f64,
}

impl BuildingRebaseTransform {
    pub fn world_to_local(&self, x: f64, y: f64, z: f64) -> [f64; 3] {
        let dx = x - self.obb_cx;
        let dy = y - self.obb_cy;
        let (sin_y, cos_y) = self.yaw_deg.to_radians().sin_cos();
        let lx = dx * cos_y + dy * sin_y;
        let ly = -dx * sin_y + dy * cos_y;
        let lz = z - self.ground_z_m;
        [lx, ly, lz]
    }

    pub fn local_to_world(&self, lx: f64, ly: f64, lz: f64) -> [f64; 3] {
        let (sin_y, cos_y) = self.yaw_deg.to_radians().sin_cos();
        let x = self.obb_cx + lx * cos_y - ly * sin_y;
        let y = self.obb_cy + lx * sin_y + ly * cos_y;
        let z = self.ground_z_m + lz;
        [x, y, z]
    }
}

/// True photogrammetry elevations and DEM footprint bounds measured in Phase 3.
#[derive(Debug, Clone, Copy, Component, Serialize, Deserialize)]
pub struct MeasuredBuildingHeights {
    pub dem_min_z_m: f64,
    pub dem_max_z_m: f64,
    pub dem_median_z_m: f64,
    pub photo_base_z_m: Option<f64>,
    pub photo_eave_z_m: Option<f64>,
    pub photo_roof_z_m: Option<f64>,
    pub photo_max_z_m: Option<f64>,
    pub photo_roof_height_m: Option<f64>,
    pub photo_eave_height_m: Option<f64>,
}

/// Lifecycle state for per-object Blender / Arma 3 P3D authoring.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Component, Serialize, Deserialize)]
pub enum AuthoringStatus {
    Extracted,
    InProgress,
    AuthoredP3d,
    ArchetypeAssigned,
    Verified,
}

impl AuthoringStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Extracted => "extracted",
            Self::InProgress => "in_progress",
            Self::AuthoredP3d => "authored_p3d",
            Self::ArchetypeAssigned => "archetype_assigned",
            Self::Verified => "verified",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "extracted" => Some(Self::Extracted),
            "in_progress" => Some(Self::InProgress),
            "authored_p3d" => Some(Self::AuthoredP3d),
            "archetype_assigned" => Some(Self::ArchetypeAssigned),
            "verified" => Some(Self::Verified),
            _ => None,
        }
    }
}
