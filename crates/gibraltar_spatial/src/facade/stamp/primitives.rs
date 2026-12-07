//! Material buckets, primitive geometry buffers, earcut polygon-with-holes, and glTF helpers.

use std::collections::BTreeMap;

use geo::{Coord, LineString, Polygon, TriangulateEarcut};
use glam::DVec3;
use serde_json::{Value, json};

use crate::facade::{DetectedOpening, OpeningKind};
use crate::reconstruct::SemanticFaceClass;

/// Material buckets for Stage 3 facade-detailed buildings (kept minimal for low Arma 3 draw calls).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum FacadeMat {
    Wall,
    RoofPitched,
    RoofFlat,
    OverhangSoffit,
    GroundTerrace,
    StairRamp,
    FoundationBottom,
    Trim,
    Frame,
    Glass,
    Shutter,
    StairStep,
    InteriorWall,
    InteriorFloor,
}

impl FacadeMat {
    pub(crate) fn from_semantic(sem: SemanticFaceClass) -> Self {
        match sem {
            SemanticFaceClass::Wall => Self::Wall,
            SemanticFaceClass::RoofPitched => Self::RoofPitched,
            SemanticFaceClass::RoofFlat => Self::RoofFlat,
            SemanticFaceClass::OverhangSoffit => Self::OverhangSoffit,
            SemanticFaceClass::GroundTerrace => Self::GroundTerrace,
            SemanticFaceClass::StairRamp => Self::StairRamp,
            SemanticFaceClass::FoundationBottom => Self::FoundationBottom,
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Wall => "Mat_KSR_Wall",
            Self::RoofPitched => "Mat_KSR_RoofPitched",
            Self::RoofFlat => "Mat_KSR_RoofFlat",
            Self::OverhangSoffit => "Mat_KSR_OverhangSoffit",
            Self::GroundTerrace => "Mat_KSR_GroundTerrace",
            Self::StairRamp => "Mat_KSR_StairRamp",
            Self::FoundationBottom => "Mat_KSR_FoundationBottom",
            Self::Trim => "Mat_Facade_Trim",
            Self::Frame => "Mat_Facade_Frame",
            Self::Glass => "Mat_Facade_Glass",
            Self::Shutter => "Mat_Facade_Shutter",
            Self::StairStep => "Mat_Facade_StairStep",
            Self::InteriorWall => "Mat_Interior_Wall",
            Self::InteriorFloor => "Mat_Interior_Floor",
        }
    }

    pub(crate) const fn roughness(self) -> f32 {
        match self {
            Self::Wall => 0.86,
            Self::RoofPitched => 0.82,
            Self::RoofFlat => 0.90,
            Self::OverhangSoffit => 0.88,
            Self::GroundTerrace => 0.85,
            Self::StairRamp => 0.85,
            Self::FoundationBottom => 0.95,
            Self::Trim => 0.82,
            Self::Frame => 0.62,
            Self::Glass => 0.12,
            Self::Shutter => 0.72,
            Self::StairStep => 0.88,
            Self::InteriorWall => 0.88,
            Self::InteriorFloor => 0.78,
        }
    }

    pub(crate) const fn metallic(self) -> f32 {
        match self {
            Self::Glass => 0.18,
            Self::Frame => 0.08,
            _ => 0.0,
        }
    }
}

pub(crate) struct PrimBuf {
    pub(crate) positions_yup: Vec<[f32; 3]>,
    pub(crate) normals_yup: Vec<[f32; 3]>,
    pub(crate) uvs: Vec<[f32; 2]>,
    pub(crate) colors_lin: Vec<[f32; 4]>,
    pub(crate) indices: Vec<u32>,
}

impl PrimBuf {
    pub(crate) fn new() -> Self {
        Self {
            positions_yup: Vec::new(),
            normals_yup: Vec::new(),
            uvs: Vec::new(),
            colors_lin: Vec::new(),
            indices: Vec::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push_quad(
        &mut self,
        p0: DVec3,
        p1: DVec3,
        p2: DVec3,
        p3: DVec3,
        normal: DVec3,
        uv_w: f32,
        uv_h: f32,
        rgb_srgb: [u8; 3],
    ) {
        let base = self.positions_yup.len() as u32;
        let n_yup = zup_to_yup_f32(normal.normalize_or_zero());
        let col = srgb_to_linear4(rgb_srgb);
        for (p, uv) in [
            (p0, [0.0, 0.0]),
            (p1, [uv_w, 0.0]),
            (p2, [uv_w, uv_h]),
            (p3, [0.0, uv_h]),
        ] {
            self.positions_yup.push(zup_to_yup_f32(p));
            self.normals_yup.push(n_yup);
            self.uvs.push(uv);
            self.colors_lin.push(col);
        }
        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push_box_in_frame(
        &mut self,
        origin: DVec3,
        u_axis: DVec3,
        v_axis: DVec3,
        n_axis: DVec3,
        u0: f64,
        u1: f64,
        v0: f64,
        v1: f64,
        d0: f64,
        d1: f64,
        rgb_srgb: [u8; 3],
    ) {
        let pt = |u: f64, v: f64, d: f64| origin + u_axis * u + v_axis * v + n_axis * d;
        let bw = (u1 - u0).abs() as f32;
        let bh = (v1 - v0).abs() as f32;
        let bd = (d1 - d0).abs() as f32;

        self.push_quad(
            pt(u0, v0, d1),
            pt(u1, v0, d1),
            pt(u1, v1, d1),
            pt(u0, v1, d1),
            n_axis,
            bw,
            bh,
            rgb_srgb,
        );
        self.push_quad(
            pt(u0, v1, d1),
            pt(u1, v1, d1),
            pt(u1, v1, d0),
            pt(u0, v1, d0),
            v_axis,
            bw,
            bd,
            rgb_srgb,
        );
        self.push_quad(
            pt(u0, v0, d0),
            pt(u1, v0, d0),
            pt(u1, v0, d1),
            pt(u0, v0, d1),
            -v_axis,
            bw,
            bd,
            rgb_srgb,
        );
        self.push_quad(
            pt(u1, v0, d1),
            pt(u1, v0, d0),
            pt(u1, v1, d0),
            pt(u1, v1, d1),
            u_axis,
            bd,
            bh,
            rgb_srgb,
        );
        self.push_quad(
            pt(u0, v0, d0),
            pt(u0, v0, d1),
            pt(u0, v1, d1),
            pt(u0, v1, d0),
            -u_axis,
            bd,
            bh,
            rgb_srgb,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push_closed_box_in_frame(
        &mut self,
        origin: DVec3,
        u_axis: DVec3,
        v_axis: DVec3,
        n_axis: DVec3,
        u0: f64,
        u1: f64,
        v0: f64,
        v1: f64,
        d0: f64,
        d1: f64,
        rgb_srgb: [u8; 3],
    ) {
        self.push_box_in_frame(
            origin, u_axis, v_axis, n_axis, u0, u1, v0, v1, d0, d1, rgb_srgb,
        );
        let pt = |u: f64, v: f64, d: f64| origin + u_axis * u + v_axis * v + n_axis * d;
        let bw = (u1 - u0).abs() as f32;
        let bh = (v1 - v0).abs() as f32;
        self.push_quad(
            pt(u1, v0, d0),
            pt(u0, v0, d0),
            pt(u0, v1, d0),
            pt(u1, v1, d0),
            -n_axis,
            bw,
            bh,
            rgb_srgb,
        );
    }
}

/// Separate hinged door leaf child node emitted in `InteriorMode::Shell` for Arma 3 `model.cfg`.
pub(crate) struct HingedDoorNode {
    pub(crate) name: String,
    pub(crate) pivot_local_zup: DVec3,
    pub(crate) prims: BTreeMap<FacadeMat, PrimBuf>,
}

/// Returns the CCW 2D contour of an opening in wall `(u, v)` metres (4-pt rect or 10-pt arch).
pub(crate) fn opening_contour_2d(op: &DetectedOpening) -> Vec<[f64; 2]> {
    if op.kind == OpeningKind::ArchedWindow {
        let w = (op.u_max - op.u_min).max(0.2);
        let h = (op.v_max - op.v_min).max(0.3);
        let r = (0.5 * w).min(h * 0.42);
        let u_c = 0.5 * (op.u_min + op.u_max);
        let v_spring = op.v_max - r;
        let mut pts = vec![[op.u_min, op.v_min], [op.u_max, op.v_min]];
        let segs = 6usize;
        for s in 0..=segs {
            let theta = std::f64::consts::PI * (s as f64 / segs as f64);
            pts.push([u_c + r * theta.cos(), v_spring + r * theta.sin()]);
        }
        pts
    } else {
        vec![
            [op.u_min, op.v_min],
            [op.u_max, op.v_min],
            [op.u_max, op.v_max],
            [op.u_min, op.v_max],
        ]
    }
}

/// Triangulates a planar 2D polygon with optional CW holes via `earcut` and appends it to `buf`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_planar_polygon_with_holes(
    buf: &mut PrimBuf,
    outer_ring: &[[f64; 2]],
    holes_cw: &[Vec<[f64; 2]>],
    origin: DVec3,
    u_axis: DVec3,
    v_axis: DVec3,
    normal: DVec3,
    flip_winding: bool,
    rgb_srgb: [u8; 3],
) {
    if outer_ring.len() < 3 {
        return;
    }
    let mut ext_pts = outer_ring.to_vec();
    if signed_area_2d(&ext_pts) < 0.0 {
        ext_pts.reverse();
    }
    let ext_ls = to_closed_linestring(&ext_pts);
    let hole_lss: Vec<LineString<f64>> = holes_cw
        .iter()
        .filter(|h| h.len() >= 3)
        .map(|h| {
            let mut hp = h.clone();
            if signed_area_2d(&hp) > 0.0 {
                hp.reverse();
            }
            to_closed_linestring(&hp)
        })
        .collect();

    let poly = Polygon::new(ext_ls, hole_lss);
    let ear = poly.earcut_triangulation();
    if ear.triangle_indices.is_empty() || ear.vertices.is_empty() {
        return;
    }

    let base = buf.positions_yup.len() as u32;
    let n_yup = zup_to_yup_f32(normal.normalize_or_zero());
    let col = srgb_to_linear4(rgb_srgb);

    for c in &ear.vertices {
        let p = origin + u_axis * c[0] + v_axis * c[1];
        buf.positions_yup.push(zup_to_yup_f32(p));
        buf.normals_yup.push(n_yup);
        buf.uvs.push([c[0] as f32, c[1] as f32]);
        buf.colors_lin.push(col);
    }

    let n_verts = ear.vertices.len();
    for &t in ear.triangle_indices.as_chunks::<3>().0 {
        if t[0] < n_verts && t[1] < n_verts && t[2] < n_verts {
            if flip_winding {
                buf.indices.push(base + t[0] as u32);
                buf.indices.push(base + t[2] as u32);
                buf.indices.push(base + t[1] as u32);
            } else {
                buf.indices.push(base + t[0] as u32);
                buf.indices.push(base + t[1] as u32);
                buf.indices.push(base + t[2] as u32);
            }
        }
    }
}

#[inline]
pub(crate) fn zup_to_yup_f32(p: DVec3) -> [f32; 3] {
    [p.x as f32, p.z as f32, -p.y as f32]
}

#[inline]
fn srgb_u8_to_linear(v: u8) -> f32 {
    let s = f32::from(v) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn srgb_to_linear4(c: [u8; 3]) -> [f32; 4] {
    [
        srgb_u8_to_linear(c[0]),
        srgb_u8_to_linear(c[1]),
        srgb_u8_to_linear(c[2]),
        1.0,
    ]
}

pub(crate) fn signed_area_2d(pts: &[[f64; 2]]) -> f64 {
    if pts.len() < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        sum += a[0] * b[1] - b[0] * a[1];
    }
    0.5 * sum
}

pub(crate) fn to_closed_linestring(pts: &[[f64; 2]]) -> LineString<f64> {
    let mut coords: Vec<Coord<f64>> = pts.iter().map(|&[x, y]| Coord { x, y }).collect();
    if let (Some(f), Some(l)) = (coords.first().copied(), coords.last().copied())
        && ((f.x - l.x).abs() > 1e-9 || (f.y - l.y).abs() > 1e-9)
    {
        coords.push(f);
    }
    LineString::new(coords)
}

pub(crate) fn push_bv(
    out_bin: &mut Vec<u8>,
    bvs: &mut Vec<Value>,
    data: &[u8],
    target: Option<u32>,
) -> usize {
    while !out_bin.len().is_multiple_of(4) {
        out_bin.push(0);
    }
    let byte_offset = out_bin.len();
    out_bin.extend_from_slice(data);
    let idx = bvs.len();
    let mut bv = serde_json::Map::new();
    bv.insert("buffer".to_owned(), json!(0));
    bv.insert("byteOffset".to_owned(), json!(byte_offset));
    bv.insert("byteLength".to_owned(), json!(data.len()));
    if let Some(t) = target {
        bv.insert("target".to_owned(), json!(t));
    }
    bvs.push(Value::Object(bv));
    idx
}
