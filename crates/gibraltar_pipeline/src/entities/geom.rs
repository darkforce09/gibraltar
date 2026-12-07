//! Polygon area, overlap (IoU/containment), and rotating-calipers minimum-area OBB analysis.

use geo::{Area, BooleanOps, Centroid, ConvexHull, Coord, LineString, Polygon};
use gibraltar_core::ecs::OrientedBox2D;
use gibraltar_db::{GeometryBlob, GeometryType};
use gibraltar_ingest::LocalGeom2D;

/// Computed spatial metrics for a polygon or linear feature in local `EPSG:25830` metres.
#[derive(Debug, Clone)]
pub(crate) struct GeomMetrics {
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
    pub centroid_x: f64,
    pub centroid_y: f64,
    pub area_m2: f64,
    pub obb: Option<OrientedBox2D>,
    pub geo_polygon: Option<Polygon<f64>>,
    pub db_blob: GeometryBlob,
}

pub(crate) fn ring_to_geo_polygon(
    outer: &[[f64; 2]],
    holes: &[Vec<[f64; 2]>],
) -> Option<Polygon<f64>> {
    if outer.len() < 3 {
        return None;
    }
    let ext = to_closed_linestring(outer)?;
    let ints: Vec<LineString<f64>> = holes
        .iter()
        .filter_map(|h| to_closed_linestring(h))
        .collect();
    Some(Polygon::new(ext, ints))
}

fn to_closed_linestring(pts: &[[f64; 2]]) -> Option<LineString<f64>> {
    if pts.len() < 3 {
        return None;
    }
    let mut coords: Vec<Coord<f64>> = pts.iter().map(|&[x, y]| Coord { x, y }).collect();
    if let (Some(first), Some(last)) = (coords.first().copied(), coords.last().copied())
        && ((first.x - last.x).abs() > 1e-9 || (first.y - last.y).abs() > 1e-9)
    {
        coords.push(first);
    }
    (coords.len() >= 4).then(|| LineString::new(coords))
}

pub(crate) fn analyze_local_geom(geom: &LocalGeom2D) -> Option<GeomMetrics> {
    let (min_x, min_y, max_x, max_y) = geom.bbox()?;
    match geom {
        LocalGeom2D::Polygon { outer, holes } => {
            let poly = ring_to_geo_polygon(outer, holes)?;
            let area_m2 = poly.unsigned_area();
            let (cx, cy) = poly
                .centroid()
                .map(|c| (c.x(), c.y()))
                .unwrap_or((0.5 * (min_x + max_x), 0.5 * (min_y + max_y)));
            let obb = compute_min_area_obb(&poly);
            Some(GeomMetrics {
                min_x,
                min_y,
                max_x,
                max_y,
                centroid_x: cx,
                centroid_y: cy,
                area_m2,
                obb,
                geo_polygon: Some(poly),
                db_blob: GeometryBlob::polygon(outer.clone(), holes.clone()),
            })
        }
        LocalGeom2D::MultiPolygon(polys) => {
            let mut best_poly: Option<Polygon<f64>> = None;
            let mut best_area = -1.0f64;
            let mut total_area = 0.0f64;
            let mut all_rings = Vec::new();
            for (outer, holes) in polys {
                all_rings.push(outer.clone());
                if let Some(p) = ring_to_geo_polygon(outer, holes) {
                    let a = p.unsigned_area();
                    total_area += a;
                    if a > best_area {
                        best_area = a;
                        best_poly = Some(p);
                    }
                }
            }
            let primary = best_poly?;
            let (cx, cy) = primary
                .centroid()
                .map(|c| (c.x(), c.y()))
                .unwrap_or((0.5 * (min_x + max_x), 0.5 * (min_y + max_y)));
            let obb = compute_min_area_obb(&primary);
            Some(GeomMetrics {
                min_x,
                min_y,
                max_x,
                max_y,
                centroid_x: cx,
                centroid_y: cy,
                area_m2: total_area,
                obb,
                geo_polygon: Some(primary),
                db_blob: GeometryBlob {
                    geom_type: GeometryType::MultiPolygon2D,
                    rings: all_rings,
                },
            })
        }
        LocalGeom2D::LineString(pts) => {
            let cx = 0.5 * (min_x + max_x);
            let cy = 0.5 * (min_y + max_y);
            Some(GeomMetrics {
                min_x,
                min_y,
                max_x,
                max_y,
                centroid_x: cx,
                centroid_y: cy,
                area_m2: 0.0,
                obb: None,
                geo_polygon: None,
                db_blob: GeometryBlob::linestring(pts.clone()),
            })
        }
        LocalGeom2D::Point([x, y]) => Some(GeomMetrics {
            min_x: *x,
            min_y: *y,
            max_x: *x,
            max_y: *y,
            centroid_x: *x,
            centroid_y: *y,
            area_m2: 0.0,
            obb: None,
            geo_polygon: None,
            db_blob: GeometryBlob::point(*x, *y),
        }),
    }
}

/// Computes exact polygon overlap `(iou, containment_min, covered_a_ratio)` between two polygons.
pub(crate) fn polygon_overlap_metrics(
    a: &Polygon<f64>,
    area_a: f64,
    b: &Polygon<f64>,
    area_b: f64,
) -> (f64, f64, f64) {
    if area_a <= 1e-6 || area_b <= 1e-6 {
        return (0.0, 0.0, 0.0);
    }
    let inter = a.intersection(b);
    let inter_area = inter.unsigned_area();
    if inter_area <= 1e-6 {
        return (0.0, 0.0, 0.0);
    }
    let union_area = (area_a + area_b - inter_area).max(1e-6);
    let iou = (inter_area / union_area).clamp(0.0, 1.0);
    let containment_min = (inter_area / area_a.min(area_b)).clamp(0.0, 1.0);
    let covered_a = (inter_area / area_a).clamp(0.0, 1.0);
    (iou, containment_min, covered_a)
}

/// Computes minimum-area Oriented Bounding Box (rotating calipers over the convex hull).
pub(crate) fn compute_min_area_obb(poly: &Polygon<f64>) -> Option<OrientedBox2D> {
    let hull = poly.convex_hull();
    let pts: Vec<Coord<f64>> = hull.exterior().coords().copied().collect();
    if pts.len() < 4 {
        return None;
    }

    let n = pts.len() - 1;
    let mut best_area = f64::INFINITY;
    let mut best_obb = None;

    for i in 0..n {
        let p0 = pts[i];
        let p1 = pts[i + 1];
        let dx = p1.x - p0.x;
        let dy = p1.y - p0.y;
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-9 {
            continue;
        }
        let ux = dx / len;
        let uy = dy / len;
        let vx = -uy;
        let vy = ux;

        let mut min_u = f64::INFINITY;
        let mut max_u = f64::NEG_INFINITY;
        let mut min_v = f64::INFINITY;
        let mut max_v = f64::NEG_INFINITY;

        for p in &pts[..n] {
            let pu = p.x * ux + p.y * uy;
            let pv = p.x * vx + p.y * vy;
            min_u = min_u.min(pu);
            max_u = max_u.max(pu);
            min_v = min_v.min(pv);
            max_v = max_v.max(pv);
        }

        let w = max_u - min_u;
        let l = max_v - min_v;
        let area = w * l;
        if area < best_area {
            best_area = area;
            let mut yaw = dy.atan2(dx).to_degrees();
            let (width_m, length_m) = if w >= l {
                (l, w)
            } else {
                yaw += 90.0;
                (w, l)
            };
            while yaw >= 90.0 {
                yaw -= 180.0;
            }
            while yaw < -90.0 {
                yaw += 180.0;
            }
            best_obb = Some(OrientedBox2D {
                yaw_deg: yaw,
                width_m,
                length_m,
            });
        }
    }

    best_obb
}
