//! Normalized geospatial record types for Overture Maps, OSM, and Microsoft ML Buildings.

use gibraltar_core::coords::{CoordinateFrame, LocalBounds, utm30n_to_geodetic};
use serde::{Deserialize, Serialize};

/// WGS84 geographic bounding box `[west_lon, south_lat, east_lon, north_lat]`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Wgs84Bbox {
    pub west: f64,
    pub south: f64,
    pub east: f64,
    pub north: f64,
}

impl Wgs84Bbox {
    pub fn from_local_bounds(frame: &CoordinateFrame, bounds: LocalBounds) -> Self {
        let mut west = f64::INFINITY;
        let mut east = f64::NEG_INFINITY;
        let mut south = f64::INFINITY;
        let mut north = f64::NEG_INFINITY;

        for (lx, ly) in [
            (bounds.min_x, bounds.min_y),
            (bounds.max_x, bounds.min_y),
            (bounds.min_x, bounds.max_y),
            (bounds.max_x, bounds.max_y),
        ] {
            let e = lx + frame.origin_easting_m;
            let n = ly + frame.origin_northing_m;
            let (lat, lon) = utm30n_to_geodetic(e, n);
            west = west.min(lon);
            east = east.max(lon);
            south = south.min(lat);
            north = north.max(lat);
        }
        Self {
            west,
            south,
            east,
            north,
        }
    }

    pub fn intersects_array(self, other: [f64; 4]) -> bool {
        self.west <= other[2]
            && self.east >= other[0]
            && self.south <= other[3]
            && self.north >= other[1]
    }
}

/// Polygon outer shell + optional interior hole rings in local `EPSG:25830` metres.
pub type PolygonRings = (Vec<[f64; 2]>, Vec<Vec<[f64; 2]>>);

/// Decoded 2D geometry in local `EPSG:25830` metres (`-270000, -3993500`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum LocalGeom2D {
    Polygon {
        outer: Vec<[f64; 2]>,
        holes: Vec<Vec<[f64; 2]>>,
    },
    MultiPolygon(Vec<PolygonRings>),
    LineString(Vec<[f64; 2]>),
    Point([f64; 2]),
}

impl LocalGeom2D {
    pub fn bbox(&self) -> Option<(f64, f64, f64, f64)> {
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        let mut any = false;

        let mut visit = |pt: [f64; 2]| {
            min_x = min_x.min(pt[0]);
            min_y = min_y.min(pt[1]);
            max_x = max_x.max(pt[0]);
            max_y = max_y.max(pt[1]);
            any = true;
        };

        match self {
            Self::Polygon { outer, .. } => {
                for &p in outer {
                    visit(p);
                }
            }
            Self::MultiPolygon(polys) => {
                for (outer, _) in polys {
                    for &p in outer {
                        visit(p);
                    }
                }
            }
            Self::LineString(pts) => {
                for &p in pts {
                    visit(p);
                }
            }
            Self::Point(p) => visit(*p),
        }

        any.then_some((min_x, min_y, max_x, max_y))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OvertureSourceRef {
    pub dataset: String,
    pub record_id: Option<String>,
    pub confidence: Option<f64>,
}

/// Normalized feature extracted from Overture Maps GeoParquet.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OvertureFeatureRecord {
    pub id: String,
    pub theme: String,
    pub feature_type: String,
    pub building_id: Option<String>,
    pub name: Option<String>,
    pub class: Option<String>,
    pub subtype: Option<String>,
    pub height_m: Option<f64>,
    pub min_height_m: Option<f64>,
    pub num_floors: Option<i32>,
    pub roof_shape: Option<String>,
    pub roof_color: Option<String>,
    pub facade_color: Option<String>,
    pub sources: Vec<OvertureSourceRef>,
    pub geometry: LocalGeom2D,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsmBuildingRecord {
    pub osm_id: i64,
    pub is_part: bool,
    pub building_type: String,
    pub name: Option<String>,
    pub district: String,
    pub min_height_m: f64,
    pub height_m: f64,
    pub roof_shape: String,
    pub roof_height_m: f64,
    pub footprint: Vec<[f64; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsmRoadRecord {
    pub osm_id: i64,
    pub name: Option<String>,
    pub highway: String,
    pub width_m: f64,
    pub points: Vec<[f64; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsmTunnelRecord {
    pub osm_id: i64,
    pub name: Option<String>,
    pub highway: String,
    pub layer: String,
    pub width_m: f64,
    pub points: Vec<[f64; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MsBuildingRecord {
    pub quadkey: String,
    pub height_m: Option<f64>,
    pub confidence: Option<f64>,
    pub outer_ring: Vec<[f64; 2]>,
}

/// Extracts the numeric OSM element ID from Overture `sources[].record_id` formats like:
/// `"w72487670@3"`, `"r123456@1"`, `"way/72487670"`, or `"72487670"`.
pub fn parse_osm_numeric_id(record_id: &str) -> Option<i64> {
    let trimmed = record_id.trim();
    let without_version = trimmed.split('@').next().unwrap_or(trimmed);
    let digits = without_version
        .trim_start_matches("way/")
        .trim_start_matches("relation/")
        .trim_start_matches("node/")
        .trim_start_matches(['w', 'r', 'n', 'W', 'R', 'N']);
    digits.parse::<i64>().ok()
}

#[cfg(test)]
mod tests;
