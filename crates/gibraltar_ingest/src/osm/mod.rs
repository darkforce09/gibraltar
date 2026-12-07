//! OpenStreetMap local export loading, OSM v0.6 tiled API & Overpass fetching, and tag classification.

pub mod api;
pub mod classify;

#[cfg(test)]
mod tests;

use std::path::Path;

use gibraltar_core::coords::LocalBounds;
use gibraltar_core::ecs::EntityScope;
use serde::Deserialize;
use tracing::info;

use crate::error::{IngestError, IngestResult};
use crate::model::{OsmBuildingRecord, OsmRoadRecord, OsmTunnelRecord};

pub use api::{OuterRoadWay, fetch_osm_v06_tiled_grid, fetch_overpass_outer_roads};
pub use classify::{
    OsmExport24Km, OsmExportBuilding, OsmExportPier, OsmExportRoad, OsmExportRunway,
    OsmExportStats, OsmExportTunnel, build_osm_24km_export, classify_spain_district,
    parse_building_heights, parse_numeric_tag, parse_road_width,
};

#[derive(Debug, Clone)]
pub struct OsmDataset {
    pub buildings: Vec<OsmBuildingRecord>,
    pub building_parts: Vec<OsmBuildingRecord>,
    pub roads: Vec<OsmRoadRecord>,
    pub tunnels: Vec<OsmTunnelRecord>,
}

#[derive(Deserialize)]
struct RawOsmExport {
    #[serde(default)]
    buildings_gibraltar: Vec<RawOsmBuilding>,
    #[serde(default)]
    buildings_spain_districts: std::collections::HashMap<String, Vec<RawOsmBuilding>>,
    #[serde(default)]
    roads: Vec<RawOsmRoad>,
    #[serde(default)]
    tunnels: Vec<RawOsmTunnel>,
}

#[derive(Deserialize)]
struct RawOsmBuilding {
    id: i64,
    #[serde(default)]
    is_part: bool,
    #[serde(rename = "type", default)]
    building_type: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    min_height: f64,
    #[serde(default)]
    height: f64,
    #[serde(default)]
    roof_shape: Option<String>,
    #[serde(default)]
    roof_height: f64,
    #[serde(default)]
    footprint: Vec<[f64; 2]>,
}

#[derive(Deserialize)]
struct RawOsmRoad {
    id: i64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    highway: Option<String>,
    #[serde(default)]
    width: f64,
    #[serde(default)]
    points: Vec<[f64; 2]>,
}

#[derive(Deserialize)]
struct RawOsmTunnel {
    id: i64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    highway: Option<String>,
    #[serde(default)]
    layer: Option<String>,
    #[serde(default)]
    width: f64,
    #[serde(default)]
    points: Vec<[f64; 2]>,
}

pub fn load_local_osm(
    osm_json_path: &Path,
    scope: EntityScope,
    target_bounds: LocalBounds,
) -> IngestResult<OsmDataset> {
    let bytes = std::fs::read(osm_json_path).map_err(|source| IngestError::Io {
        path: osm_json_path.to_path_buf(),
        source,
    })?;
    let raw: RawOsmExport = serde_json::from_slice(&bytes).map_err(|source| IngestError::Json {
        context: osm_json_path.display().to_string(),
        source,
    })?;

    let mut buildings = Vec::new();
    let mut building_parts = Vec::new();

    let mut push_bldg = |b: RawOsmBuilding, district: &str| {
        if b.footprint.len() < 3 || !ring_intersects_bounds(&b.footprint, target_bounds) {
            return;
        }
        let rec = OsmBuildingRecord {
            osm_id: b.id,
            is_part: b.is_part,
            building_type: non_empty(b.building_type).unwrap_or_else(|| "yes".to_owned()),
            name: non_empty(b.name),
            district: district.to_owned(),
            min_height_m: b.min_height,
            height_m: b.height,
            roof_shape: non_empty(b.roof_shape).unwrap_or_else(|| "flat".to_owned()),
            roof_height_m: b.roof_height,
            footprint: b.footprint,
        };
        if rec.is_part {
            building_parts.push(rec);
        } else {
            buildings.push(rec);
        }
    };

    for b in raw.buildings_gibraltar {
        push_bldg(b, "Gibraltar");
    }

    if scope == EntityScope::Full24Km {
        for (district, list) in raw.buildings_spain_districts {
            for b in list {
                push_bldg(b, &district);
            }
        }
    } else if let Some(la_linea) = raw
        .buildings_spain_districts
        .into_iter()
        .find(|(k, _)| k == "LaLinea")
    {
        for b in la_linea.1 {
            push_bldg(b, "LaLinea");
        }
    }

    let roads: Vec<OsmRoadRecord> = raw
        .roads
        .into_iter()
        .filter(|r| r.points.len() >= 2 && ring_intersects_bounds(&r.points, target_bounds))
        .map(|r| OsmRoadRecord {
            osm_id: r.id,
            name: non_empty(r.name),
            highway: non_empty(r.highway).unwrap_or_default(),
            width_m: r.width,
            points: r.points,
        })
        .collect();

    let tunnels: Vec<OsmTunnelRecord> = raw
        .tunnels
        .into_iter()
        .filter(|t| t.points.len() >= 2 && ring_intersects_bounds(&t.points, target_bounds))
        .map(|t| OsmTunnelRecord {
            osm_id: t.id,
            name: non_empty(t.name),
            highway: non_empty(t.highway).unwrap_or_default(),
            layer: non_empty(t.layer).unwrap_or_default(),
            width_m: t.width,
            points: t.points,
        })
        .collect();

    info!(
        scope = scope.label(),
        buildings = buildings.len(),
        building_parts = building_parts.len(),
        roads = roads.len(),
        tunnels = tunnels.len(),
        "loaded local 2026 OSM dataset"
    );

    Ok(OsmDataset {
        buildings,
        building_parts,
        roads,
        tunnels,
    })
}

fn non_empty(s: Option<String>) -> Option<String> {
    let val = s?;
    let t = val.trim();
    (!t.is_empty()).then(|| t.to_owned())
}

fn ring_intersects_bounds(pts: &[[f64; 2]], bounds: LocalBounds) -> bool {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for &[x, y] in pts {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    min_x <= bounds.max_x && max_x >= bounds.min_x && min_y <= bounds.max_y && max_y >= bounds.min_y
}
