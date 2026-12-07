//! Coordinate data types and the canonical local `EPSG:25830` [`CoordinateFrame`].

use std::path::Path;

use bevy_ecs::prelude::Resource;
use glam::{DMat4, DVec3};
use serde::{Deserialize, Serialize};

use crate::coords::geoid::egm2008_undulation_m;
use crate::coords::projections::{
    ecef_to_geodetic, geodetic_to_ecef, geodetic_to_utm30n, utm30n_to_geodetic,
};
use crate::error::{CoreError, CoreResult};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Ecef {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Ecef {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub const fn as_dvec3(self) -> DVec3 {
        DVec3::new(self.x, self.y, self.z)
    }

    pub const fn from_dvec3(v: DVec3) -> Self {
        Self {
            x: v.x,
            y: v.y,
            z: v.z,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Geodetic {
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub height_ellip_m: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Utm30N {
    pub easting_m: f64,
    pub northing_m: f64,
    pub height_ortho_m: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LocalPoint {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl LocalPoint {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub const fn as_dvec3(self) -> DVec3 {
        DVec3::new(self.x, self.y, self.z)
    }
}

/// Axis-aligned bounding box in local Gibraltar `EPSG:25830` metre coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LocalBounds {
    pub min_x: f64,
    pub min_y: f64,
    pub min_z: f64,
    pub max_x: f64,
    pub max_y: f64,
    pub max_z: f64,
}

impl LocalBounds {
    pub fn new(min: LocalPoint, max: LocalPoint) -> CoreResult<Self> {
        if min.x >= max.x || min.y >= max.y || min.z >= max.z {
            return Err(CoreError::InvalidBounds {
                reason: format!("min ({min:?}) must be strictly less than max ({max:?})"),
            });
        }
        Ok(Self {
            min_x: min.x,
            min_y: min.y,
            min_z: min.z,
            max_x: max.x,
            max_y: max.y,
            max_z: max.z,
        })
    }

    pub fn from_utm_peninsula_default(frame: &CoordinateFrame) -> Self {
        Self {
            min_x: 286_896.0 - frame.origin_easting_m,
            min_y: 3_998_100.0 - frame.origin_northing_m,
            min_z: -50.0,
            max_x: 290_000.0 - frame.origin_easting_m,
            max_y: 4_004_200.0 - frame.origin_northing_m,
            max_z: 600.0,
        }
    }

    pub fn from_utm_2d(
        frame: &CoordinateFrame,
        min_e: f64,
        min_n: f64,
        max_e: f64,
        max_n: f64,
        min_z: f64,
        max_z: f64,
    ) -> CoreResult<Self> {
        Self::new(
            LocalPoint::new(
                min_e - frame.origin_easting_m,
                min_n - frame.origin_northing_m,
                min_z,
            ),
            LocalPoint::new(
                max_e - frame.origin_easting_m,
                max_n - frame.origin_northing_m,
                max_z,
            ),
        )
    }

    pub const fn center(&self) -> LocalPoint {
        LocalPoint {
            x: 0.5 * (self.min_x + self.max_x),
            y: 0.5 * (self.min_y + self.max_y),
            z: 0.5 * (self.min_z + self.max_z),
        }
    }

    pub fn corners(&self) -> [LocalPoint; 8] {
        [
            LocalPoint::new(self.min_x, self.min_y, self.min_z),
            LocalPoint::new(self.max_x, self.min_y, self.min_z),
            LocalPoint::new(self.min_x, self.max_y, self.min_z),
            LocalPoint::new(self.max_x, self.max_y, self.min_z),
            LocalPoint::new(self.min_x, self.min_y, self.max_z),
            LocalPoint::new(self.max_x, self.min_y, self.max_z),
            LocalPoint::new(self.min_x, self.max_y, self.max_z),
            LocalPoint::new(self.max_x, self.max_y, self.max_z),
        ]
    }

    pub fn intersects_2d(&self, other: &Self) -> bool {
        self.min_x <= other.max_x
            && self.max_x >= other.min_x
            && self.min_y <= other.max_y
            && self.max_y >= other.min_y
    }

    pub fn intersects_3d(&self, other: &Self) -> bool {
        self.intersects_2d(other) && self.min_z <= other.max_z && self.max_z >= other.min_z
    }
}

/// Identifies one of the 16x16 map sub-tiles (`sr` South..North, `sc` West..East).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SubTileKey {
    pub sr: u8,
    pub sc: u8,
}

impl SubTileKey {
    pub fn label(self) -> String {
        format!("hd_r{}_c{}", self.sr, self.sc)
    }
}

/// Canonical coordinate frame for the 24.58 km Gibraltar Arma 3 map (`EPSG:25830`).
#[derive(Debug, Clone, Resource, Serialize, Deserialize)]
pub struct CoordinateFrame {
    pub crs: String,
    pub grid_size: u32,
    pub cell_size_m: f64,
    pub extent_m: f64,
    pub sub_n: u32,
    pub sub_m: f64,
    pub origin_easting_m: f64,
    pub origin_northing_m: f64,
    pub hd_sub_tiles: Vec<SubTileKey>,
    pub z_calibration_m: f64,
    pub x_calibration_m: f64,
    pub y_calibration_m: f64,
}

impl Default for CoordinateFrame {
    fn default() -> Self {
        let mut hd_sub_tiles = Vec::with_capacity(8);
        for sr in [3u8, 4, 5, 6] {
            for sc in [11u8, 12] {
                hd_sub_tiles.push(SubTileKey { sr, sc });
            }
        }
        Self {
            crs: "EPSG:25830".to_owned(),
            grid_size: 8192,
            cell_size_m: 3.0,
            extent_m: 24_576.0,
            sub_n: 16,
            sub_m: 1_536.0,
            origin_easting_m: 270_000.0,
            origin_northing_m: 3_993_500.0,
            hd_sub_tiles,
            z_calibration_m: 0.0,
            x_calibration_m: 0.0,
            y_calibration_m: 0.0,
        }
    }
}

#[derive(Deserialize)]
struct ManifestRoot {
    coordinate_frame: ManifestCoordinateFrame,
}

#[derive(Deserialize)]
struct ManifestCoordinateFrame {
    crs: String,
    grid_size: u32,
    cell_size_m: f64,
    extent_m: f64,
    sub_n: u32,
    sub_m: f64,
    sw_utm_m: ManifestUtm,
    hd_sub_tiles: Vec<[u8; 2]>,
}

#[derive(Deserialize)]
struct ManifestUtm {
    easting: f64,
    northing: f64,
}

impl CoordinateFrame {
    pub fn load_from_manifest(path: &Path) -> CoreResult<Self> {
        let bytes = std::fs::read(path).map_err(|source| CoreError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let parsed: ManifestRoot =
            serde_json::from_slice(&bytes).map_err(|source| CoreError::Json {
                path: path.to_path_buf(),
                source,
            })?;
        let cf = parsed.coordinate_frame;
        let hd_sub_tiles = cf
            .hd_sub_tiles
            .into_iter()
            .map(|[sr, sc]| SubTileKey { sr, sc })
            .collect();

        Ok(Self {
            crs: cf.crs,
            grid_size: cf.grid_size,
            cell_size_m: cf.cell_size_m,
            extent_m: cf.extent_m,
            sub_n: cf.sub_n,
            sub_m: cf.sub_m,
            origin_easting_m: cf.sw_utm_m.easting,
            origin_northing_m: cf.sw_utm_m.northing,
            hd_sub_tiles,
            z_calibration_m: 0.0,
            x_calibration_m: 0.0,
            y_calibration_m: 0.0,
        })
    }

    pub fn ecef_to_local(&self, ecef: Ecef) -> LocalPoint {
        let geo = ecef_to_geodetic(ecef);
        let (easting, northing) = geodetic_to_utm30n(geo.lat_deg, geo.lon_deg);
        let geoid_n = egm2008_undulation_m(geo.lat_deg, geo.lon_deg);
        LocalPoint {
            x: (easting - self.origin_easting_m) + self.x_calibration_m,
            y: (northing - self.origin_northing_m) + self.y_calibration_m,
            z: (geo.height_ellip_m - geoid_n) + self.z_calibration_m,
        }
    }

    pub fn local_to_ecef(&self, local: LocalPoint) -> Ecef {
        let easting = (local.x - self.x_calibration_m) + self.origin_easting_m;
        let northing = (local.y - self.y_calibration_m) + self.origin_northing_m;
        let (lat_deg, lon_deg) = utm30n_to_geodetic(easting, northing);
        let geoid_n = egm2008_undulation_m(lat_deg, lon_deg);
        let height_ellip_m = (local.z - self.z_calibration_m) + geoid_n;
        geodetic_to_ecef(Geodetic {
            lat_deg,
            lon_deg,
            height_ellip_m,
        })
    }

    /// Computes the exact local affine Jacobian `M_local_from_ecef` around `ecef_center`.
    pub fn local_affine_from_ecef(&self, ecef_center: Ecef) -> DMat4 {
        const EPS_M: f64 = 1.0;

        let p0 = self.ecef_to_local(ecef_center).as_dvec3();
        let dx_p = self
            .ecef_to_local(Ecef::new(
                ecef_center.x + EPS_M,
                ecef_center.y,
                ecef_center.z,
            ))
            .as_dvec3();
        let dx_m = self
            .ecef_to_local(Ecef::new(
                ecef_center.x - EPS_M,
                ecef_center.y,
                ecef_center.z,
            ))
            .as_dvec3();
        let dy_p = self
            .ecef_to_local(Ecef::new(
                ecef_center.x,
                ecef_center.y + EPS_M,
                ecef_center.z,
            ))
            .as_dvec3();
        let dy_m = self
            .ecef_to_local(Ecef::new(
                ecef_center.x,
                ecef_center.y - EPS_M,
                ecef_center.z,
            ))
            .as_dvec3();
        let dz_p = self
            .ecef_to_local(Ecef::new(
                ecef_center.x,
                ecef_center.y,
                ecef_center.z + EPS_M,
            ))
            .as_dvec3();
        let dz_m = self
            .ecef_to_local(Ecef::new(
                ecef_center.x,
                ecef_center.y,
                ecef_center.z - EPS_M,
            ))
            .as_dvec3();

        let col_x = (dx_p - dx_m) / (2.0 * EPS_M);
        let col_y = (dy_p - dy_m) / (2.0 * EPS_M);
        let col_z = (dz_p - dz_m) / (2.0 * EPS_M);

        let c = ecef_center.as_dvec3();
        let j_c = col_x * c.x + col_y * c.y + col_z * c.z;
        let translation = p0 - j_c;

        DMat4::from_cols(
            col_x.extend(0.0),
            col_y.extend(0.0),
            col_z.extend(0.0),
            translation.extend(1.0),
        )
    }

    /// Maps a local `(x, y)` point to its HD Gibraltar sub-tile key if it falls inside one of the
    /// configured HD sub-tiles, or `None` otherwise.
    pub fn hd_sub_tile_for_local(&self, x: f64, y: f64) -> Option<SubTileKey> {
        if x < 0.0 || y < 0.0 || x >= self.extent_m || y >= self.extent_m {
            return None;
        }
        let sc = (x / self.sub_m).floor() as u8;
        let sr = (y / self.sub_m).floor() as u8;
        let key = SubTileKey { sr, sc };
        self.hd_sub_tiles.contains(&key).then_some(key)
    }
}
