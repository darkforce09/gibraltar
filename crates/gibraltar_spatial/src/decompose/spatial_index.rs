//! Spatial R*-tree indices, disjoint-set union-find, and classified triangle GLB chunk packing.

use std::collections::BTreeMap;

use geo::{Contains, Point, Polygon};
use gibraltar_core::coords::LocalBounds;
use glam::DVec3;
use rstar::{AABB, RTree, RTreeObject};

use crate::clip::{ClipVertex, TexturedTriBucket, encode_textured_mesh_glb};
use crate::decompose::{
    CellTriRecord, ExtractedMeshChunk, LinearInfraInput, RoadLineInput, VegPriorKind,
};
use crate::error::SpatialResult;
use crate::merge::DEFAULT_MAX_TILES_PER_ATLAS;
use crate::tile_mesh::{DecodedPrimitive, DecodedTileMesh};

pub(crate) struct IndexedPoly {
    envelope: AABB<[f64; 2]>,
    poly: Polygon<f64>,
    prior: Option<VegPriorKind>,
}

impl RTreeObject for IndexedPoly {
    type Envelope = AABB<[f64; 2]>;
    fn envelope(&self) -> Self::Envelope {
        self.envelope
    }
}

pub(crate) struct IndexedSeg {
    envelope: AABB<[f64; 2]>,
    a: [f64; 2],
    b: [f64; 2],
    half_width_sq: f64,
}

impl RTreeObject for IndexedSeg {
    type Envelope = AABB<[f64; 2]>;
    fn envelope(&self) -> Self::Envelope {
        self.envelope
    }
}

pub(crate) fn build_poly_rtree(
    iter: impl Iterator<Item = (Polygon<f64>, Option<VegPriorKind>)>,
) -> RTree<IndexedPoly> {
    let mut items = Vec::new();
    for (poly, prior) in iter {
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for c in poly.exterior().coords() {
            min_x = min_x.min(c.x);
            min_y = min_y.min(c.y);
            max_x = max_x.max(c.x);
            max_y = max_y.max(c.y);
        }
        if min_x.is_finite() {
            items.push(IndexedPoly {
                envelope: AABB::from_corners([min_x, min_y], [max_x, max_y]),
                poly,
                prior,
            });
        }
    }
    RTree::bulk_load(items)
}

pub(crate) fn point_in_poly_rtree(
    tree: &RTree<IndexedPoly>,
    x: f64,
    y: f64,
) -> Option<VegPriorKind> {
    let pt = Point::new(x, y);
    let query = AABB::from_point([x, y]);
    let mut best: Option<VegPriorKind> = None;
    for item in tree.locate_in_envelope_intersecting(query) {
        if item.poly.contains(&pt) {
            match item.prior {
                Some(VegPriorKind::Forest) => return Some(VegPriorKind::Forest),
                Some(VegPriorKind::Shrub) => best = Some(VegPriorKind::Shrub),
                Some(other) => {
                    if best.is_none() {
                        best = Some(other);
                    }
                }
                None => return Some(VegPriorKind::GrassOrMeadow),
            }
        }
    }
    best
}

pub(crate) fn build_road_rtree(roads: &[RoadLineInput], extra_buf: f64) -> RTree<IndexedSeg> {
    let mut items = Vec::new();
    for r in roads {
        let hw = (r.half_width_m + extra_buf).max(0.5);
        let hw_sq = hw * hw;
        for win in r.points.windows(2) {
            let a = win[0];
            let b = win[1];
            items.push(IndexedSeg {
                envelope: AABB::from_corners(
                    [a[0].min(b[0]) - hw, a[1].min(b[1]) - hw],
                    [a[0].max(b[0]) + hw, a[1].max(b[1]) + hw],
                ),
                a,
                b,
                half_width_sq: hw_sq,
            });
        }
    }
    RTree::bulk_load(items)
}

pub(crate) fn build_wall_exclusion_rtree(
    lines: &[LinearInfraInput],
    half_width: f64,
) -> RTree<IndexedSeg> {
    let hw_sq = half_width * half_width;
    let mut items = Vec::new();
    for l in lines {
        if !matches!(l.class.as_str(), "wall" | "retaining_wall" | "city_wall") {
            continue;
        }
        for win in l.points.windows(2) {
            let a = win[0];
            let b = win[1];
            items.push(IndexedSeg {
                envelope: AABB::from_corners(
                    [a[0].min(b[0]) - half_width, a[1].min(b[1]) - half_width],
                    [a[0].max(b[0]) + half_width, a[1].max(b[1]) + half_width],
                ),
                a,
                b,
                half_width_sq: hw_sq,
            });
        }
    }
    RTree::bulk_load(items)
}

pub(crate) fn point_in_seg_rtree(tree: &RTree<IndexedSeg>, x: f64, y: f64) -> bool {
    let query = AABB::from_point([x, y]);
    for seg in tree.locate_in_envelope_intersecting(query) {
        if dist_sq_pt_seg([x, y], seg.a, seg.b) <= seg.half_width_sq {
            return true;
        }
    }
    false
}

#[inline]
fn dist_sq_pt_seg(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let vx = b[0] - a[0];
    let vy = b[1] - a[1];
    let len_sq = vx * vx + vy * vy;
    if len_sq < 1e-14 {
        let dx = p[0] - a[0];
        let dy = p[1] - a[1];
        return dx * dx + dy * dy;
    }
    let t = (((p[0] - a[0]) * vx + (p[1] - a[1]) * vy) / len_sq).clamp(0.0, 1.0);
    let dx = p[0] - (a[0] + t * vx);
    let dy = p[1] - (a[1] + t * vy);
    dx * dx + dy * dy
}

pub(crate) struct UnionFind {
    parent: Vec<usize>,
}

impl UnionFind {
    pub(crate) fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
        }
    }

    pub(crate) fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    pub(crate) fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra != rb {
            self.parent[ra] = rb;
        }
    }
}

pub(crate) fn pack_classified_records_to_glbs(
    name_prefix: &str,
    rec_indices: &[usize],
    records: &[CellTriRecord],
    tiles: &[&DecodedTileMesh],
    atlas_max_px: u32,
) -> SpatialResult<Vec<ExtractedMeshChunk>> {
    let mut by_prim: BTreeMap<(u32, u16), Vec<usize>> = BTreeMap::new();
    for &r_idx in rec_indices {
        let rec = &records[r_idx];
        by_prim
            .entry((rec.tile_idx, rec.prim_idx))
            .or_default()
            .push(r_idx);
    }

    let groups: Vec<((u32, u16), Vec<usize>)> = by_prim.into_iter().collect();
    let mut chunks = Vec::new();

    for (part_idx, chunk_groups) in groups.chunks(DEFAULT_MAX_TILES_PER_ATLAS).enumerate() {
        let mut wmin = DVec3::splat(f64::INFINITY);
        let mut wmax = DVec3::splat(f64::NEG_INFINITY);
        let mut area_sum = 0.0f64;
        let mut max_slope = 0.0f64;

        for (_, r_list) in chunk_groups {
            for &r_idx in r_list {
                let rec = &records[r_idx];
                area_sum += rec.area_3d;
                max_slope = max_slope.max(rec.slope_deg);
                let prim = &tiles[rec.tile_idx as usize].primitives[rec.prim_idx as usize];
                for &vi in &prim.triangles[rec.tri_idx as usize] {
                    let p = prim.positions_zup[vi as usize];
                    let v = DVec3::new(p[0], p[1], p[2]);
                    wmin = wmin.min(v);
                    wmax = wmax.max(v);
                }
            }
        }
        if !wmin.x.is_finite() {
            continue;
        }

        let origin = [0.5 * (wmin.x + wmax.x), 0.5 * (wmin.y + wmax.y), wmin.z];

        let mut buckets: Vec<TexturedTriBucket<'_>> = Vec::with_capacity(chunk_groups.len());
        for &((tile_idx, prim_idx), ref r_list) in chunk_groups {
            let prim: &DecodedPrimitive = &tiles[tile_idx as usize].primitives[prim_idx as usize];
            let mut tris = Vec::with_capacity(r_list.len());
            for &r_idx in r_list {
                let rec = &records[r_idx];
                let idx_tri = prim.triangles[rec.tri_idx as usize];
                let mut cv = [ClipVertex {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    u: 0.0,
                    v: 0.0,
                }; 3];
                for k in 0..3 {
                    let p = prim.positions_zup[idx_tri[k] as usize];
                    let uv = prim.uvs[idx_tri[k] as usize];
                    cv[k] = ClipVertex {
                        x: p[0] - origin[0],
                        y: p[1] - origin[1],
                        z: p[2] - origin[2],
                        u: uv[0],
                        v: uv[1],
                    };
                }
                tris.push(cv);
            }
            buckets.push(TexturedTriBucket {
                triangles: tris,
                source_prim: prim,
            });
        }

        let chunk_name = if groups.len() > DEFAULT_MAX_TILES_PER_ATLAS {
            format!("{name_prefix}_p{part_idx}")
        } else {
            name_prefix.to_owned()
        };
        let packed = encode_textured_mesh_glb(&chunk_name, &buckets, origin, atlas_max_px)?;
        chunks.push(ExtractedMeshChunk {
            part_index: part_idx as u32,
            world_origin_zup: origin,
            world_bounds: LocalBounds {
                min_x: wmin.x,
                min_y: wmin.y,
                min_z: wmin.z,
                max_x: wmax.x,
                max_y: wmax.y,
                max_z: wmax.z,
            },
            surface_area_m2: area_sum,
            max_slope_deg: max_slope,
            packed,
        });
    }

    Ok(chunks)
}
