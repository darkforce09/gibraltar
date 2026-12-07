//! OSM tag parsers (building heights, road widths), Spain/Gibraltar district classification,
//! tunnel separation, and 24 km `gibraltar_24km_osm.json` builder.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use gibraltar_core::coords::{CoordinateFrame, geodetic_to_utm30n};
use serde::{Deserialize, Serialize};

use crate::error::{IngestError, IngestResult};
use crate::osm::api::RawOsmElement;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsmExportBuilding {
    pub id: i64,
    pub is_part: bool,
    #[serde(rename = "type")]
    pub building_type: String,
    pub name: Option<String>,
    pub min_height: f64,
    pub height: f64,
    pub roof_shape: String,
    pub roof_height: f64,
    pub footprint: Vec<[f64; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsmExportRoad {
    pub id: i64,
    pub highway: String,
    pub width: f64,
    pub name: Option<String>,
    pub points: Vec<[f64; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsmExportTunnel {
    pub id: i64,
    pub name: String,
    pub highway: String,
    pub tunnel: String,
    pub layer: Option<String>,
    pub width: f64,
    pub points: Vec<[f64; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsmExportRunway {
    pub id: i64,
    pub aeroway: String,
    pub width: f64,
    pub points: Vec<[f64; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsmExportPier {
    pub id: i64,
    pub man_made: String,
    pub width: f64,
    pub points: Vec<[f64; 2]>,
}

/// Canonical 24 km OSM JSON export written to `data/export_24km/gibraltar_24km_osm.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsmExport24Km {
    pub crs_utm: String,
    pub origin_utm: [f64; 2],
    pub extent_m: f64,
    pub buildings_gibraltar: Vec<OsmExportBuilding>,
    pub buildings_spain_districts: BTreeMap<String, Vec<OsmExportBuilding>>,
    pub roads: Vec<OsmExportRoad>,
    pub tunnels: Vec<OsmExportTunnel>,
    pub runways: Vec<OsmExportRunway>,
    pub piers: Vec<OsmExportPier>,
    pub coastline: Vec<Vec<[f64; 2]>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsmExportStats {
    pub buildings_gibraltar: usize,
    pub buildings_gibraltar_parts: usize,
    pub buildings_spain_total: usize,
    pub buildings_spain_by_district: BTreeMap<String, usize>,
    pub surface_roads: usize,
    pub tunnels: usize,
    pub runways: usize,
    pub piers: usize,
    pub coastline_ways: usize,
}

/// Parses the first decimal number in an OSM tag value, converting feet (`ft`) to metres.
pub fn parse_numeric_tag(raw: Option<&str>) -> Option<f64> {
    let text = raw?.trim();
    let bytes = text.as_bytes();
    let start = bytes.iter().position(|b| b.is_ascii_digit())?;
    let mut end = start;
    let mut seen_dot = false;
    while end < bytes.len() {
        let b = bytes[end];
        if b.is_ascii_digit() {
            end += 1;
        } else if b == b'.' && !seen_dot && end + 1 < bytes.len() && bytes[end + 1].is_ascii_digit()
        {
            seen_dot = true;
            end += 1;
        } else {
            break;
        }
    }
    let mut val = text[start..end].parse::<f64>().ok()?;
    if text.to_ascii_lowercase().contains("ft") {
        val *= 0.3048;
    }
    Some(val)
}

/// Infers `(min_height_m, height_m)` from OSM building tags, falling back to `building:levels`
/// and building-class defaults.
pub fn parse_building_heights(tags: &HashMap<String, String>) -> (f64, f64) {
    let mut min_h = parse_numeric_tag(tags.get("min_height").map(String::as_str)).unwrap_or(0.0);
    if min_h == 0.0
        && let Some(ml) = parse_numeric_tag(tags.get("building:min_level").map(String::as_str))
        && ml > 0.0
    {
        min_h = ml * 3.2;
    }

    let h_opt = parse_numeric_tag(
        tags.get("height")
            .or_else(|| tags.get("building:height"))
            .map(String::as_str),
    );
    let h = match h_opt {
        Some(v) => v,
        None => {
            if let Some(lvls) = parse_numeric_tag(tags.get("building:levels").map(String::as_str))
                && (0.5..=60.0).contains(&lvls)
            {
                lvls * 3.2
            } else {
                let btype = tags
                    .get("building")
                    .or_else(|| tags.get("building:part"))
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_else(|| "yes".to_owned());
                match btype.as_str() {
                    "apartments" | "hotel" | "office" | "commercial" | "hospital" => 14.0,
                    "industrial" | "warehouse" | "hangar" => 9.0,
                    "house" | "detached" | "terrace" | "residential" => 7.5,
                    "garage" | "garages" | "shed" | "hut" | "kiosk" | "roof" => 3.5,
                    _ => 8.5,
                }
            }
        }
    };

    let clamped = h.clamp(min_h + 2.5, 200.0);
    (
        (min_h * 100.0).round() / 100.0,
        (clamped * 100.0).round() / 100.0,
    )
}

/// Estimates road width in metres from `width`, `lanes`, or `highway` classification.
pub fn parse_road_width(tags: &HashMap<String, String>) -> f64 {
    if let Some(w) = parse_numeric_tag(tags.get("width").map(String::as_str))
        && (1.5..=40.0).contains(&w)
    {
        return (w * 100.0).round() / 100.0;
    }
    if let Some(lanes) = parse_numeric_tag(tags.get("lanes").map(String::as_str))
        && (1.0..=8.0).contains(&lanes)
    {
        return (lanes * 3.4 * 100.0).round() / 100.0;
    }
    let hw = tags
        .get("highway")
        .map(String::as_str)
        .unwrap_or("residential");
    let defaults = [
        ("motorway", 14.0),
        ("trunk", 11.0),
        ("primary", 9.0),
        ("secondary", 7.5),
        ("tertiary", 6.5),
        ("unclassified", 5.5),
        ("residential", 5.0),
        ("service", 3.8),
        ("living_street", 4.0),
        ("pedestrian", 3.2),
        ("track", 3.0),
        ("cycleway", 3.0),
        ("footway", 2.4),
        ("path", 2.2),
    ];
    for (prefix, w) in defaults {
        if hw.starts_with(prefix) {
            return w;
        }
    }
    4.5
}

/// Assigns a local 24 km `[x, y]` building centroid outside Gibraltar to its Spanish district.
pub fn classify_spain_district(cx: f64, cy: f64) -> &'static str {
    if cx >= 17_000.0 && cy < 15_000.0 {
        "LaLinea"
    } else if cx >= 17_500.0 && cy >= 15_000.0 {
        "LaAlcaidesa_North"
    } else if cy < 5_500.0 && cx < 11_000.0 {
        "ElPelayo_West"
    } else if cx < 12_500.0 && cy < 12_000.0 {
        "Algeciras"
    } else if cx < 11_000.0 && cy >= 12_000.0 {
        "LosBarrios"
    } else {
        "SanRoque"
    }
}

/// Return tuple of [`build_osm_24km_export`]: export JSON struct, summary stats, and dry-land polygons.
pub type Osm24KmBuildTuple = (OsmExport24Km, OsmExportStats, Vec<Vec<[f64; 2]>>);

/// Merges raw cached OSM v0.6 tile JSON files into `OsmExport24Km`, its summary stats, and
/// explicit reclaimed/port/airport land polygons for DEM dry-land repair.
pub fn build_osm_24km_export(
    tile_files: &[impl AsRef<Path>],
    frame: &CoordinateFrame,
    extent_m: f64,
    gib_north_border_utm_n: f64,
    gib_west_border_utm_e: f64,
) -> IngestResult<Osm24KmBuildTuple> {
    let mut nodes_by_id: HashMap<i64, [f64; 2]> = HashMap::new();
    let mut ways_by_id: HashMap<i64, RawOsmElement> = HashMap::new();

    for path in tile_files {
        let p = path.as_ref();
        let bytes = std::fs::read(p).map_err(|source| IngestError::Io {
            path: p.to_path_buf(),
            source,
        })?;
        let els: Vec<RawOsmElement> =
            serde_json::from_slice(&bytes).map_err(|source| IngestError::Json {
                context: p.display().to_string(),
                source,
            })?;
        for el in els {
            if el.kind == "node" {
                if let (Some(lat), Some(lon)) = (el.lat, el.lon) {
                    nodes_by_id.entry(el.id).or_insert_with(|| {
                        let (e, n) = geodetic_to_utm30n(lat, lon);
                        [
                            ((e - frame.origin_easting_m) * 100.0).round() / 100.0,
                            ((n - frame.origin_northing_m) * 100.0).round() / 100.0,
                        ]
                    });
                }
            } else if el.kind == "way" {
                ways_by_id.insert(el.id, el);
            }
        }
    }

    let gib_north_y = gib_north_border_utm_n - frame.origin_northing_m;
    let gib_west_x = gib_west_border_utm_e - frame.origin_easting_m;

    let mut buildings_gib = Vec::new();
    let mut buildings_spain: BTreeMap<String, Vec<OsmExportBuilding>> = BTreeMap::new();
    for key in [
        "LaLinea",
        "Algeciras",
        "SanRoque",
        "LosBarrios",
        "LaAlcaidesa_North",
        "ElPelayo_West",
    ] {
        buildings_spain.insert(key.to_owned(), Vec::new());
    }
    let mut roads = Vec::new();
    let mut tunnels = Vec::new();
    let mut runways = Vec::new();
    let mut piers = Vec::new();
    let mut coastline = Vec::new();
    let mut land_polys = Vec::new();

    for el in ways_by_id.values() {
        let pts: Vec<[f64; 2]> = el
            .nodes
            .iter()
            .filter_map(|nid| nodes_by_id.get(nid).copied())
            .collect();
        if pts.len() < 2
            || !pts.iter().any(|&[x, y]| {
                (-100.0..=(extent_m + 100.0)).contains(&x)
                    && (-100.0..=(extent_m + 100.0)).contains(&y)
            })
        {
            continue;
        }
        let tags = &el.tags;

        if tags.get("natural").map(String::as_str) == Some("coastline") {
            coastline.push(pts.clone());
        }

        if pts.len() >= 4 && pts.first() == pts.last() {
            let is_land_poly = matches!(
                tags.get("landuse").map(String::as_str),
                Some(
                    "construction"
                        | "industrial"
                        | "commercial"
                        | "residential"
                        | "harbour"
                        | "port"
                        | "recreation_ground"
                        | "brownfield"
                )
            ) || matches!(
                tags.get("aeroway").map(String::as_str),
                Some("apron" | "runway" | "aerodrome")
            ) || matches!(
                tags.get("man_made").map(String::as_str),
                Some("pier" | "breakwater" | "quay" | "mole")
            ) || tags.get("place").map(String::as_str) == Some("islet");
            if is_land_poly {
                land_polys.push(pts.clone());
            }
        }

        let is_bldg = tags.contains_key("building") || tags.contains_key("building:part");
        if is_bldg && pts.len() >= 4 {
            let fp = if pts.first() == pts.last() {
                pts[..pts.len() - 1].to_vec()
            } else {
                pts
            };
            if fp.len() < 3 {
                continue;
            }
            let (min_h, h) = parse_building_heights(tags);
            let cx = fp.iter().map(|p| p[0]).sum::<f64>() / fp.len() as f64;
            let cy = fp.iter().map(|p| p[1]).sum::<f64>() / fp.len() as f64;
            let entry = OsmExportBuilding {
                id: el.id,
                is_part: tags.contains_key("building:part") && !tags.contains_key("building"),
                building_type: tags
                    .get("building")
                    .or_else(|| tags.get("building:part"))
                    .cloned()
                    .unwrap_or_else(|| "yes".to_owned()),
                name: tags.get("name").or_else(|| tags.get("historic")).cloned(),
                min_height: min_h,
                height: h,
                roof_shape: tags
                    .get("roof:shape")
                    .cloned()
                    .unwrap_or_else(|| "flat".to_owned()),
                roof_height: parse_numeric_tag(tags.get("roof:height").map(String::as_str))
                    .unwrap_or(0.0),
                footprint: fp,
            };
            if cy <= gib_north_y && cx >= gib_west_x {
                buildings_gib.push(entry);
            } else {
                let dist = classify_spain_district(cx, cy);
                buildings_spain
                    .entry(dist.to_owned())
                    .or_default()
                    .push(entry);
            }
            continue;
        }

        let t_tag = tags
            .get("tunnel")
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_else(|| "no".to_owned());
        let layer_val = tags.get("layer").cloned();
        let is_tunnel = (!matches!(t_tag.as_str(), "no" | "false" | ""))
            || (tags.get("covered").map(String::as_str) == Some("yes")
                && layer_val.as_deref() == Some("-1"));

        if is_tunnel
            && (tags.contains_key("highway")
                || tags.get("man_made").map(String::as_str) == Some("tunnel"))
        {
            tunnels.push(OsmExportTunnel {
                id: el.id,
                name: tags.get("name").cloned().unwrap_or_default(),
                highway: tags
                    .get("highway")
                    .cloned()
                    .unwrap_or_else(|| "service".to_owned()),
                tunnel: t_tag,
                layer: layer_val,
                width: parse_road_width(tags),
                points: pts,
            });
            continue;
        }

        if let Some(hw) = tags.get("highway") {
            if matches!(
                hw.as_str(),
                "motorway"
                    | "trunk"
                    | "primary"
                    | "secondary"
                    | "tertiary"
                    | "unclassified"
                    | "residential"
                    | "service"
                    | "living_street"
                    | "motorway_link"
                    | "trunk_link"
                    | "primary_link"
                    | "secondary_link"
                    | "tertiary_link"
                    | "pedestrian"
                    | "track"
            ) {
                roads.push(OsmExportRoad {
                    id: el.id,
                    highway: hw.clone(),
                    width: parse_road_width(tags),
                    name: tags.get("name").cloned(),
                    points: pts,
                });
            }
        } else if let Some(aero) = tags.get("aeroway")
            && matches!(aero.as_str(), "runway" | "taxiway" | "apron")
        {
            let w_m = parse_numeric_tag(tags.get("width").map(String::as_str))
                .unwrap_or(if aero == "runway" { 45.0 } else { 18.0 });
            runways.push(OsmExportRunway {
                id: el.id,
                aeroway: aero.clone(),
                width: w_m,
                points: pts,
            });
        } else if let Some(mm) = tags.get("man_made")
            && matches!(mm.as_str(), "pier" | "breakwater" | "quay" | "mole")
        {
            piers.push(OsmExportPier {
                id: el.id,
                man_made: mm.clone(),
                width: parse_numeric_tag(tags.get("width").map(String::as_str)).unwrap_or(8.0),
                points: pts,
            });
        }
    }

    let spain_counts: BTreeMap<String, usize> = buildings_spain
        .iter()
        .map(|(k, v)| (k.clone(), v.len()))
        .collect();
    let stats = OsmExportStats {
        buildings_gibraltar: buildings_gib.len(),
        buildings_gibraltar_parts: buildings_gib.iter().filter(|b| b.is_part).count(),
        buildings_spain_total: spain_counts.values().sum(),
        buildings_spain_by_district: spain_counts,
        surface_roads: roads.len(),
        tunnels: tunnels.len(),
        runways: runways.len(),
        piers: piers.len(),
        coastline_ways: coastline.len(),
    };

    let export = OsmExport24Km {
        crs_utm: frame.crs.clone(),
        origin_utm: [frame.origin_easting_m, frame.origin_northing_m],
        extent_m,
        buildings_gibraltar: buildings_gib,
        buildings_spain_districts: buildings_spain,
        roads,
        tunnels,
        runways,
        piers,
        coastline,
    };

    Ok((export, stats, land_polys))
}
