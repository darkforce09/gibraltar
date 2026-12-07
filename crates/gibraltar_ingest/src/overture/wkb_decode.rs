//! OGC WKB (`EPSG:4326`) decoder projecting geometries directly into local `EPSG:25830` metres.

use geo_traits::{
    CoordTrait, GeometryTrait, GeometryType, LineStringTrait, MultiLineStringTrait,
    MultiPolygonTrait, PointTrait, PolygonTrait,
};
use gibraltar_core::coords::{CoordinateFrame, geodetic_to_utm30n};
use wkb::reader::read_wkb;

use crate::model::{LocalGeom2D, PolygonRings};

/// Decodes an OGC WKB geometry in WGS84 (`EPSG:4326`) directly into local `EPSG:25830` metres.
pub(crate) fn decode_wkb_to_local(
    wkb_bytes: &[u8],
    frame: &CoordinateFrame,
) -> Option<LocalGeom2D> {
    let geom = read_wkb(wkb_bytes).ok()?;
    let to_local = |lon: f64, lat: f64| -> [f64; 2] {
        let (e, n) = geodetic_to_utm30n(lat, lon);
        [e - frame.origin_easting_m, n - frame.origin_northing_m]
    };

    match geom.as_type() {
        GeometryType::Polygon(poly) => {
            let (outer, holes) = extract_polygon(&poly, &to_local)?;
            Some(LocalGeom2D::Polygon { outer, holes })
        }
        GeometryType::MultiPolygon(mp) => {
            let mut polys = Vec::new();
            for poly in mp.polygons() {
                if let Some(p) = extract_polygon(&poly, &to_local) {
                    polys.push(p);
                }
            }
            if polys.len() == 1 {
                let (outer, holes) = polys.remove(0);
                Some(LocalGeom2D::Polygon { outer, holes })
            } else if !polys.is_empty() {
                Some(LocalGeom2D::MultiPolygon(polys))
            } else {
                None
            }
        }
        GeometryType::LineString(ls) => {
            let pts: Vec<[f64; 2]> = ls.coords().map(|c| to_local(c.x(), c.y())).collect();
            (pts.len() >= 2).then_some(LocalGeom2D::LineString(pts))
        }
        GeometryType::MultiLineString(mls) => {
            // Keep longest line segment for linear infrastructure/roads
            let best = mls
                .line_strings()
                .map(|ls| {
                    ls.coords()
                        .map(|c| to_local(c.x(), c.y()))
                        .collect::<Vec<_>>()
                })
                .max_by_key(Vec::len)?;
            (best.len() >= 2).then_some(LocalGeom2D::LineString(best))
        }
        GeometryType::Point(pt) => {
            let coord = pt.coord()?;
            Some(LocalGeom2D::Point(to_local(coord.x(), coord.y())))
        }
        _ => None,
    }
}

fn extract_polygon<P: PolygonTrait<T = f64>>(
    poly: &P,
    to_local: &impl Fn(f64, f64) -> [f64; 2],
) -> Option<PolygonRings> {
    let ext = poly.exterior()?;
    let outer: Vec<[f64; 2]> = ext.coords().map(|c| to_local(c.x(), c.y())).collect();
    if outer.len() < 3 {
        return None;
    }
    let holes: Vec<Vec<[f64; 2]>> = poly
        .interiors()
        .map(|ring| {
            ring.coords()
                .map(|c| to_local(c.x(), c.y()))
                .collect::<Vec<_>>()
        })
        .filter(|r| r.len() >= 3)
        .collect();
    Some((outer, holes))
}
