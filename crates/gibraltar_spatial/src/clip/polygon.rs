//! Exact 3D Sutherland-Hodgman triangle clipping against concave 2D polygons with interior holes.

use std::collections::HashSet;

use geo::{Contains, Coord, LineString, MultiPolygon, Point, Polygon, TriangulateEarcut};

/// One 3D triangle vertex with interpolated UV coordinates in local `EPSG:25830` Z-up metres.
#[derive(Debug, Clone, Copy)]
pub struct ClipVertex {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub u: f32,
    pub v: f32,
}

impl ClipVertex {
    #[inline]
    fn lerp(a: Self, b: Self, t: f64) -> Self {
        let tf = t as f32;
        Self {
            x: a.x + (b.x - a.x) * t,
            y: a.y + (b.y - a.y) * t,
            z: a.z + (b.z - a.z) * t,
            u: a.u + (b.u - a.u) * tf,
            v: a.v + (b.v - a.v) * tf,
        }
    }
}

/// Pre-decomposed 2D polygon (arbitrary concave + interior holes) prepared for fast exact 3D
/// triangle clipping.
#[derive(Debug, Clone)]
pub struct ClipPolygon2D {
    pub multi_poly: MultiPolygon<f64>,
    pub bbox: [f64; 4],
    boundary_edges: Vec<([f64; 2], [f64; 2])>,
    convex_tris: Vec<ConvexClipTri>,
}

#[derive(Debug, Clone, Copy)]
struct ConvexClipTri {
    bbox: [f64; 4],
    /// Three inward unit half-planes `(nx, ny, d)` where inside satisfies `nx*x + ny*y + d >= 0`.
    planes: [(f64, f64, f64); 3],
}

impl ClipPolygon2D {
    pub fn from_multi_polygon(multi_poly: MultiPolygon<f64>) -> Option<Self> {
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        let mut boundary_edges = Vec::new();
        let mut convex_tris = Vec::new();

        for poly in &multi_poly.0 {
            for c in poly.exterior().coords() {
                min_x = min_x.min(c.x);
                min_y = min_y.min(c.y);
                max_x = max_x.max(c.x);
                max_y = max_y.max(c.y);
            }
            push_ring_edges(poly.exterior(), &mut boundary_edges);
            for hole in poly.interiors() {
                push_ring_edges(hole, &mut boundary_edges);
            }

            for tri in poly.earcut_triangles() {
                let v1 = tri.v1();
                let v2 = tri.v2();
                let v3 = tri.v3();
                let mut pts = [[v1.x, v1.y], [v2.x, v2.y], [v3.x, v3.y]];
                let cross = (pts[1][0] - pts[0][0]) * (pts[2][1] - pts[0][1])
                    - (pts[1][1] - pts[0][1]) * (pts[2][0] - pts[0][0]);
                if cross.abs() < 1e-10 {
                    continue;
                }
                if cross < 0.0 {
                    pts.swap(1, 2);
                }
                let mut planes = [(0.0, 0.0, 0.0); 3];
                let mut valid = true;
                for i in 0..3 {
                    let a = pts[i];
                    let b = pts[(i + 1) % 3];
                    let ex = b[0] - a[0];
                    let ey = b[1] - a[1];
                    let len = (ex * ex + ey * ey).sqrt();
                    if len < 1e-12 {
                        valid = false;
                        break;
                    }
                    let nx = -ey / len;
                    let ny = ex / len;
                    let d = -(nx * a[0] + ny * a[1]);
                    planes[i] = (nx, ny, d);
                }
                if !valid {
                    continue;
                }
                let t_min_x = pts[0][0].min(pts[1][0]).min(pts[2][0]);
                let t_min_y = pts[0][1].min(pts[1][1]).min(pts[2][1]);
                let t_max_x = pts[0][0].max(pts[1][0]).max(pts[2][0]);
                let t_max_y = pts[0][1].max(pts[1][1]).max(pts[2][1]);
                convex_tris.push(ConvexClipTri {
                    bbox: [t_min_x, t_min_y, t_max_x, t_max_y],
                    planes,
                });
            }
        }

        if convex_tris.is_empty() || !min_x.is_finite() {
            return None;
        }

        Some(Self {
            multi_poly,
            bbox: [min_x, min_y, max_x, max_y],
            boundary_edges,
            convex_tris,
        })
    }

    #[inline]
    pub fn contains_xy(&self, x: f64, y: f64) -> bool {
        if x < self.bbox[0] || x > self.bbox[2] || y < self.bbox[1] || y > self.bbox[3] {
            return false;
        }
        self.multi_poly.contains(&Point::new(x, y))
    }

    /// Distance from `(x, y)` to the nearest boundary edge of the polygon.
    pub fn distance_to_boundary(&self, x: f64, y: f64) -> f64 {
        let mut best_sq = f64::INFINITY;
        for &(a, b) in &self.boundary_edges {
            let d2 = point_to_segment_dist_sq([x, y], a, b);
            if d2 < best_sq {
                best_sq = d2;
            }
        }
        best_sq.sqrt()
    }

    /// Exact 3D triangle clipping against this concave-with-holes 2D prism.
    pub fn clip_triangle_3d(
        &self,
        tri: [ClipVertex; 3],
        out: &mut Vec<[ClipVertex; 3]>,
        vertical_dedup: &mut HashSet<[i64; 4]>,
    ) {
        let t_min_x = tri[0].x.min(tri[1].x).min(tri[2].x);
        let t_max_x = tri[0].x.max(tri[1].x).max(tri[2].x);
        let t_min_y = tri[0].y.min(tri[1].y).min(tri[2].y);
        let t_max_y = tri[0].y.max(tri[1].y).max(tri[2].y);

        if t_max_x < self.bbox[0]
            || t_min_x > self.bbox[2]
            || t_max_y < self.bbox[1]
            || t_min_y > self.bbox[3]
        {
            return;
        }

        if self.contains_xy(tri[0].x, tri[0].y)
            && self.contains_xy(tri[1].x, tri[1].y)
            && self.contains_xy(tri[2].x, tri[2].y)
            && !self.tri_edges_cross_boundary(tri)
        {
            out.push(tri);
            return;
        }

        let mut poly_a: Vec<ClipVertex> = Vec::with_capacity(8);
        let mut poly_b: Vec<ClipVertex> = Vec::with_capacity(8);
        let area_2d = ((tri[1].x - tri[0].x) * (tri[2].y - tri[0].y)
            - (tri[1].y - tri[0].y) * (tri[2].x - tri[0].x))
            .abs();
        let is_near_vertical = area_2d < 1e-5;

        for ctri in &self.convex_tris {
            if t_max_x < ctri.bbox[0]
                || t_min_x > ctri.bbox[2]
                || t_max_y < ctri.bbox[1]
                || t_min_y > ctri.bbox[3]
            {
                continue;
            }
            poly_a.clear();
            poly_a.extend_from_slice(&tri);

            for &(nx, ny, d) in &ctri.planes {
                poly_b.clear();
                clip_polygon_against_plane(&poly_a, nx, ny, d, &mut poly_b);
                std::mem::swap(&mut poly_a, &mut poly_b);
                if poly_a.len() < 3 {
                    break;
                }
            }

            if poly_a.len() < 3 {
                continue;
            }

            let v0 = poly_a[0];
            for i in 1..(poly_a.len() - 1) {
                let piece = [v0, poly_a[i], poly_a[i + 1]];
                if tri_area_3d_sq(piece) < 1e-12 {
                    continue;
                }
                if is_near_vertical {
                    let cx =
                        ((piece[0].x + piece[1].x + piece[2].x) * (1000.0 / 3.0)).round() as i64;
                    let cy =
                        ((piece[0].y + piece[1].y + piece[2].y) * (1000.0 / 3.0)).round() as i64;
                    let cz =
                        ((piece[0].z + piece[1].z + piece[2].z) * (1000.0 / 3.0)).round() as i64;
                    let area_q = (tri_area_3d_sq(piece).sqrt() * 1000.0).round() as i64;
                    if !vertical_dedup.insert([cx, cy, cz, area_q]) {
                        continue;
                    }
                }
                out.push(piece);
            }
        }
    }

    fn tri_edges_cross_boundary(&self, tri: [ClipVertex; 3]) -> bool {
        let t_edges = [
            ([tri[0].x, tri[0].y], [tri[1].x, tri[1].y]),
            ([tri[1].x, tri[1].y], [tri[2].x, tri[2].y]),
            ([tri[2].x, tri[2].y], [tri[0].x, tri[0].y]),
        ];
        for (a0, a1) in t_edges {
            let ax0 = a0[0].min(a1[0]);
            let ax1 = a0[0].max(a1[0]);
            let ay0 = a0[1].min(a1[1]);
            let ay1 = a0[1].max(a1[1]);
            for &(b0, b1) in &self.boundary_edges {
                if ax1 < b0[0].min(b1[0])
                    || ax0 > b0[0].max(b1[0])
                    || ay1 < b0[1].min(b1[1])
                    || ay0 > b0[1].max(b1[1])
                {
                    continue;
                }
                if segments_intersect_2d(a0, a1, b0, b1) {
                    return true;
                }
            }
        }
        false
    }
}

pub fn rings_to_geo_polygon(outer: &[[f64; 2]], holes: &[Vec<[f64; 2]>]) -> Option<Polygon<f64>> {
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

fn push_ring_edges(ring: &LineString<f64>, out: &mut Vec<([f64; 2], [f64; 2])>) {
    for win in ring.0.windows(2) {
        out.push(([win[0].x, win[0].y], [win[1].x, win[1].y]));
    }
}

fn clip_polygon_against_plane(
    input: &[ClipVertex],
    nx: f64,
    ny: f64,
    d: f64,
    output: &mut Vec<ClipVertex>,
) {
    const EPS: f64 = -1e-9;
    if input.is_empty() {
        return;
    }
    let mut prev = input[input.len() - 1];
    let mut prev_s = nx * prev.x + ny * prev.y + d;
    let mut prev_in = prev_s >= EPS;

    for &curr in input {
        let curr_s = nx * curr.x + ny * curr.y + d;
        let curr_in = curr_s >= EPS;
        if curr_in {
            if !prev_in {
                let denom = prev_s - curr_s;
                if denom.abs() > 1e-14 {
                    let t = (prev_s / denom).clamp(0.0, 1.0);
                    output.push(ClipVertex::lerp(prev, curr, t));
                }
            }
            output.push(curr);
        } else if prev_in {
            let denom = prev_s - curr_s;
            if denom.abs() > 1e-14 {
                let t = (prev_s / denom).clamp(0.0, 1.0);
                output.push(ClipVertex::lerp(prev, curr, t));
            }
        }
        prev = curr;
        prev_s = curr_s;
        prev_in = curr_in;
    }
}

#[inline]
pub(crate) fn tri_area_3d_sq(tri: [ClipVertex; 3]) -> f64 {
    let ax = tri[1].x - tri[0].x;
    let ay = tri[1].y - tri[0].y;
    let az = tri[1].z - tri[0].z;
    let bx = tri[2].x - tri[0].x;
    let by = tri[2].y - tri[0].y;
    let bz = tri[2].z - tri[0].z;
    let cx = ay * bz - az * by;
    let cy = az * bx - ax * bz;
    let cz = ax * by - ay * bx;
    0.25 * (cx * cx + cy * cy + cz * cz)
}

#[inline]
fn orient_2d(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

#[inline]
fn segments_intersect_2d(a0: [f64; 2], a1: [f64; 2], b0: [f64; 2], b1: [f64; 2]) -> bool {
    let o1 = orient_2d(a0, a1, b0);
    let o2 = orient_2d(a0, a1, b1);
    let o3 = orient_2d(b0, b1, a0);
    let o4 = orient_2d(b0, b1, a1);
    if (o1 > 0.0 && o2 < 0.0 || o1 < 0.0 && o2 > 0.0)
        && (o3 > 0.0 && o4 < 0.0 || o3 < 0.0 && o4 > 0.0)
    {
        return true;
    }
    const EPS: f64 = 1e-10;
    (o1.abs() <= EPS && on_segment_2d(a0, a1, b0))
        || (o2.abs() <= EPS && on_segment_2d(a0, a1, b1))
        || (o3.abs() <= EPS && on_segment_2d(b0, b1, a0))
        || (o4.abs() <= EPS && on_segment_2d(b0, b1, a1))
}

#[inline]
fn on_segment_2d(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> bool {
    p[0] >= a[0].min(b[0]) - 1e-10
        && p[0] <= a[0].max(b[0]) + 1e-10
        && p[1] >= a[1].min(b[1]) - 1e-10
        && p[1] <= a[1].max(b[1]) + 1e-10
}

#[inline]
fn point_to_segment_dist_sq(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let vx = b[0] - a[0];
    let vy = b[1] - a[1];
    let len_sq = vx * vx + vy * vy;
    if len_sq < 1e-14 {
        let dx = p[0] - a[0];
        let dy = p[1] - a[1];
        return dx * dx + dy * dy;
    }
    let t = (((p[0] - a[0]) * vx + (p[1] - a[1]) * vy) / len_sq).clamp(0.0, 1.0);
    let proj_x = a[0] + t * vx;
    let proj_y = a[1] + t * vy;
    let dx = p[0] - proj_x;
    let dy = p[1] - proj_y;
    dx * dx + dy * dy
}
