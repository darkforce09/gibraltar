//! OGC 3D Tiles `tileset.json` schema and exact ECEF OBB/sphere/region intersection predicates.

use gibraltar_core::coords::{CoordinateFrame, Ecef, LocalBounds, LocalPoint, ecef_to_geodetic};
use gibraltar_core::ecs::GltfUpAxis;
use glam::{DMat4, DVec3};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tileset {
    pub asset: TilesetAsset,
    #[serde(default)]
    pub geometric_error: f64,
    pub root: Tile,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TilesetAsset {
    pub version: String,
    #[serde(default)]
    pub gltf_up_axis: Option<String>,
}

impl TilesetAsset {
    pub fn parsed_up_axis(&self) -> GltfUpAxis {
        match self
            .gltf_up_axis
            .as_deref()
            .map(str::to_ascii_uppercase)
            .as_deref()
        {
            Some("Z") => GltfUpAxis::Z,
            Some("X") => GltfUpAxis::X,
            _ => GltfUpAxis::Y,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Refine {
    Add,
    #[default]
    Replace,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tile {
    pub bounding_volume: BoundingVolume,
    #[serde(default)]
    pub geometric_error: f64,
    #[serde(default)]
    pub refine: Option<Refine>,
    #[serde(default)]
    pub transform: Option<[f64; 16]>,
    #[serde(default)]
    pub content: Option<TileContent>,
    #[serde(default)]
    pub contents: Option<Vec<TileContent>>,
    #[serde(default)]
    pub children: Vec<Tile>,
}

impl Tile {
    pub fn content_uris(&self) -> Vec<&str> {
        let mut uris = Vec::new();
        if let Some(c) = &self.content
            && let Some(u) = c.uri_str()
        {
            uris.push(u);
        }
        if let Some(list) = &self.contents {
            for c in list {
                if let Some(u) = c.uri_str() {
                    uris.push(u);
                }
            }
        }
        uris
    }

    pub fn local_transform(&self) -> DMat4 {
        self.transform
            .map(|cols| DMat4::from_cols_array(&cols))
            .unwrap_or(DMat4::IDENTITY)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct TileContent {
    #[serde(default)]
    pub uri: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

impl TileContent {
    pub fn uri_str(&self) -> Option<&str> {
        self.uri.as_deref().or(self.url.as_deref())
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct BoundingVolume {
    #[serde(rename = "box")]
    pub obb: Option<[f64; 12]>,
    pub region: Option<[f64; 6]>,
    pub sphere: Option<[f64; 4]>,
}

/// Oriented Bounding Box in ECEF metres.
#[derive(Debug, Clone, Copy)]
struct EcefObb {
    center: DVec3,
    /// Unit orthonormal axes (for target) or scaled half-axes (for 3D Tiles `box`).
    axes: [DVec3; 3],
    half_extents: [f64; 3],
}

impl EcefObb {
    fn from_tileset_box(b: [f64; 12], tile_transform: DMat4) -> Self {
        let center = tile_transform.transform_point3(DVec3::new(b[0], b[1], b[2]));
        let hx = tile_transform.transform_vector3(DVec3::new(b[3], b[4], b[5]));
        let hy = tile_transform.transform_vector3(DVec3::new(b[6], b[7], b[8]));
        let hz = tile_transform.transform_vector3(DVec3::new(b[9], b[10], b[11]));

        let len_x = hx.length();
        let len_y = hy.length();
        let len_z = hz.length();

        let ax = if len_x > 1e-9 { hx / len_x } else { DVec3::X };
        let ay = if len_y > 1e-9 { hy / len_y } else { DVec3::Y };
        let az = if len_z > 1e-9 { hz / len_z } else { DVec3::Z };

        Self {
            center,
            axes: [ax, ay, az],
            half_extents: [len_x, len_y, len_z],
        }
    }

    fn corners(&self) -> [DVec3; 8] {
        let vx = self.axes[0] * self.half_extents[0];
        let vy = self.axes[1] * self.half_extents[1];
        let vz = self.axes[2] * self.half_extents[2];
        [
            self.center - vx - vy - vz,
            self.center + vx - vy - vz,
            self.center - vx + vy - vz,
            self.center + vx + vy - vz,
            self.center - vx - vy + vz,
            self.center + vx - vy + vz,
            self.center - vx + vy + vz,
            self.center + vx + vy + vz,
        ]
    }

    /// Exact 3D Separating Axis Theorem intersection test between two ECEF OBBs.
    fn intersects_obb(&self, other: &Self) -> bool {
        let d = other.center - self.center;

        let mut test_axes = Vec::with_capacity(15);
        test_axes.extend_from_slice(&self.axes);
        test_axes.extend_from_slice(&other.axes);
        for &a in &self.axes {
            for &b in &other.axes {
                let cross = a.cross(b);
                let len_sq = cross.length_squared();
                if len_sq > 1e-12 {
                    test_axes.push(cross / len_sq.sqrt());
                }
            }
        }

        for axis in test_axes {
            let proj_a = self.axes[0].dot(axis).abs() * self.half_extents[0]
                + self.axes[1].dot(axis).abs() * self.half_extents[1]
                + self.axes[2].dot(axis).abs() * self.half_extents[2];
            let proj_b = other.axes[0].dot(axis).abs() * other.half_extents[0]
                + other.axes[1].dot(axis).abs() * other.half_extents[1]
                + other.axes[2].dot(axis).abs() * other.half_extents[2];
            if d.dot(axis).abs() > proj_a + proj_b + 1e-6 {
                return false;
            }
        }
        true
    }

    /// Exact sphere-vs-OBB intersection test in ECEF space.
    fn intersects_sphere(&self, center: DVec3, radius: f64) -> bool {
        let rel = center - self.center;
        let mut closest = self.center;
        for i in 0..3 {
            let dist = rel
                .dot(self.axes[i])
                .clamp(-self.half_extents[i], self.half_extents[i]);
            closest += self.axes[i] * dist;
        }
        closest.distance_squared(center) <= radius * radius
    }
}

/// Precomputed ECEF OBB and geodetic region corresponding to the target Gibraltar `LocalBounds`.
#[derive(Debug, Clone)]
pub struct TargetRegionEcef {
    obb: EcefObb,
    west_rad: f64,
    east_rad: f64,
    south_rad: f64,
    north_rad: f64,
    min_h_ellip: f64,
    max_h_ellip: f64,
}

impl TargetRegionEcef {
    pub fn from_local_bounds(frame: &CoordinateFrame, bounds: LocalBounds) -> Self {
        let center_local = bounds.center();
        let center_ecef = frame.local_to_ecef(center_local).as_dvec3();

        // Build an orthonormal local ENU-like frame in ECEF at the target center.
        let east = (frame
            .local_to_ecef(LocalPoint::new(
                center_local.x + 10.0,
                center_local.y,
                center_local.z,
            ))
            .as_dvec3()
            - center_ecef)
            .normalize();
        let north_raw = (frame
            .local_to_ecef(LocalPoint::new(
                center_local.x,
                center_local.y + 10.0,
                center_local.z,
            ))
            .as_dvec3()
            - center_ecef)
            .normalize();
        let up = east.cross(north_raw).normalize();
        let north = up.cross(east).normalize();

        let corners_ecef: Vec<DVec3> = bounds
            .corners()
            .into_iter()
            .map(|c| frame.local_to_ecef(c).as_dvec3())
            .collect();

        let mut min_p = [f64::INFINITY; 3];
        let mut max_p = [f64::NEG_INFINITY; 3];
        let axes = [east, north, up];

        let mut west_rad = f64::INFINITY;
        let mut east_rad = f64::NEG_INFINITY;
        let mut south_rad = f64::INFINITY;
        let mut north_rad = f64::NEG_INFINITY;
        let mut min_h = f64::INFINITY;
        let mut max_h = f64::NEG_INFINITY;

        for &c in &corners_ecef {
            let rel = c - center_ecef;
            for i in 0..3 {
                let p = rel.dot(axes[i]);
                min_p[i] = min_p[i].min(p);
                max_p[i] = max_p[i].max(p);
            }
            let geo = ecef_to_geodetic(Ecef::from_dvec3(c));
            west_rad = west_rad.min(geo.lon_deg.to_radians());
            east_rad = east_rad.max(geo.lon_deg.to_radians());
            south_rad = south_rad.min(geo.lat_deg.to_radians());
            north_rad = north_rad.max(geo.lat_deg.to_radians());
            min_h = min_h.min(geo.height_ellip_m);
            max_h = max_h.max(geo.height_ellip_m);
        }

        let obb_center = center_ecef
            + axes[0] * (0.5 * (min_p[0] + max_p[0]))
            + axes[1] * (0.5 * (min_p[1] + max_p[1]))
            + axes[2] * (0.5 * (min_p[2] + max_p[2]));
        let half_extents = [
            0.5 * (max_p[0] - min_p[0]),
            0.5 * (max_p[1] - min_p[1]),
            0.5 * (max_p[2] - min_p[2]),
        ];

        Self {
            obb: EcefObb {
                center: obb_center,
                axes,
                half_extents,
            },
            west_rad,
            east_rad,
            south_rad,
            north_rad,
            min_h_ellip: min_h,
            max_h_ellip: max_h,
        }
    }

    pub fn intersects_bounding_volume(&self, bv: &BoundingVolume, tile_transform: DMat4) -> bool {
        if let Some(b) = bv.obb {
            let tile_obb = EcefObb::from_tileset_box(b, tile_transform);
            return self.obb.intersects_obb(&tile_obb);
        }
        if let Some(r) = bv.region {
            let [west, south, east, north, min_h, max_h] = r;
            let lat_ok = south <= self.north_rad && north >= self.south_rad;
            let h_ok = min_h <= self.max_h_ellip && max_h >= self.min_h_ellip;
            let lon_ok = if west <= east {
                west <= self.east_rad && east >= self.west_rad
            } else {
                // Antimeridian wrap
                self.east_rad >= west || self.west_rad <= east
            };
            return lat_ok && lon_ok && h_ok;
        }
        if let Some(s) = bv.sphere {
            let center = tile_transform.transform_point3(DVec3::new(s[0], s[1], s[2]));
            let sx = tile_transform.x_axis.truncate().length();
            let sy = tile_transform.y_axis.truncate().length();
            let sz = tile_transform.z_axis.truncate().length();
            let max_scale = sx.max(sy).max(sz);
            let radius = s[3] * max_scale;
            return self.obb.intersects_sphere(center, radius);
        }
        // Conservative fallback if bounding volume is empty/unknown.
        true
    }

    /// Estimates a local `EPSG:25830` bounding box for a tile's bounding volume.
    pub fn estimate_local_bounds(
        frame: &CoordinateFrame,
        bv: &BoundingVolume,
        tile_transform: DMat4,
    ) -> Option<LocalBounds> {
        if let Some(b) = bv.obb {
            let obb = EcefObb::from_tileset_box(b, tile_transform);
            let mut min_x = f64::INFINITY;
            let mut min_y = f64::INFINITY;
            let mut min_z = f64::INFINITY;
            let mut max_x = f64::NEG_INFINITY;
            let mut max_y = f64::NEG_INFINITY;
            let mut max_z = f64::NEG_INFINITY;
            for c in obb.corners() {
                let p = frame.ecef_to_local(Ecef::from_dvec3(c));
                min_x = min_x.min(p.x);
                min_y = min_y.min(p.y);
                min_z = min_z.min(p.z);
                max_x = max_x.max(p.x);
                max_y = max_y.max(p.y);
                max_z = max_z.max(p.z);
            }
            return Some(LocalBounds {
                min_x,
                min_y,
                min_z,
                max_x,
                max_y,
                max_z,
            });
        }
        if let Some(s) = bv.sphere {
            let center = tile_transform.transform_point3(DVec3::new(s[0], s[1], s[2]));
            let p = frame.ecef_to_local(Ecef::from_dvec3(center));
            let r = s[3];
            return Some(LocalBounds {
                min_x: p.x - r,
                min_y: p.y - r,
                min_z: p.z - r,
                max_x: p.x + r,
                max_y: p.y + r,
                max_z: p.z + r,
            });
        }
        None
    }
}

#[cfg(test)]
mod tests;
