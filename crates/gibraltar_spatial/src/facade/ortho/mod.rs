//! Metric 2D orthographic photogrammetry texture and depth rasterizer onto CGAL KSR wall planes.

use std::path::Path;

use glam::DVec3;
use image::{Rgb, RgbImage};

use crate::clip::BuildingSidecarMeta;
use crate::error::{SpatialError, SpatialResult};
use crate::reconstruct::ReconstructedFaceMeta;
use crate::tile_mesh::DecodedTileMesh;

use super::{DetectedOpening, OpeningKind};

/// Metric 2D orthographic projection of raw photogrammetry triangles onto one CGAL KSR wall face.
///
/// Pixel `(ix, iy)` has `iy = 0` at the bottom (`v = 0`) and `iy = height_px - 1` at the top
/// (`v = height_m`), matching the wall's exact right-handed `(u_axis, v_axis)` architectural frame.
#[derive(Debug, Clone)]
pub struct OrthoFacade {
    pub face_id: usize,
    pub width_m: f64,
    pub height_m: f64,
    pub width_px: usize,
    pub height_px: usize,
    pub scale_u: f64,
    pub scale_v: f64,
    /// Per-pixel sRGB color `[r, g, b]`.
    pub rgb: Vec<[u8; 3]>,
    /// Per-pixel signed perpendicular distance from wall plane (negative = recessed inward).
    pub depth_m: Vec<f32>,
    /// True if a raw photogrammetry triangle projected onto this pixel.
    pub valid: Vec<bool>,
    /// True if this pixel lies strictly inside `wall.polygon_2d`.
    pub in_poly: Vec<bool>,
    /// True if this pixel lies above local terrain ground (`v >= v_ground_m[ix] - 0.12`).
    pub above_ground: Vec<bool>,
    /// Per-column ground elevation in local wall `v` coordinates (metres).
    pub v_ground_m: Vec<f64>,
    /// Fraction of in-polygon above-ground pixels covered by valid photogrammetry.
    pub valid_coverage: f64,
}

impl OrthoFacade {
    #[inline]
    pub fn idx(&self, ix: usize, iy: usize) -> usize {
        iy * self.width_px + ix
    }

    #[inline]
    pub fn is_active(&self, ix: usize, iy: usize) -> bool {
        let i = self.idx(ix, iy);
        self.in_poly[i] && self.above_ground[i] && self.valid[i]
    }

    #[inline]
    pub fn px_to_u(&self, ix: usize) -> f64 {
        (ix as f64 + 0.5) / self.scale_u
    }

    #[inline]
    pub fn px_to_v(&self, iy: usize) -> f64 {
        (iy as f64 + 0.5) / self.scale_v
    }

    #[inline]
    pub fn u_to_px(&self, u: f64) -> isize {
        (u * self.scale_u).floor() as isize
    }

    #[inline]
    pub fn v_to_px(&self, v: f64) -> isize {
        (v * self.scale_v).floor() as isize
    }

    /// Ground `v` coordinate at horizontal wall coordinate `u` (metres).
    pub fn ground_v_at_u(&self, u: f64) -> f64 {
        if self.v_ground_m.is_empty() {
            return 0.0;
        }
        let ix = self
            .u_to_px(u)
            .clamp(0, (self.width_px.saturating_sub(1)) as isize) as usize;
        self.v_ground_m[ix]
    }

    /// Exports a visual QA PNG (top-up) with detected opening overlays and floor/ground guides.
    pub fn save_debug_png(
        &self,
        path: &Path,
        openings: &[DetectedOpening],
        floor_vs: &[f64],
    ) -> SpatialResult<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| SpatialError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let w = self.width_px as u32;
        let h = self.height_px as u32;
        let mut img = RgbImage::from_pixel(w, h, Rgb([28, 32, 38]));

        for iy in 0..self.height_px {
            let py = (self.height_px - 1 - iy) as u32;
            for ix in 0..self.width_px {
                let i = self.idx(ix, iy);
                let px_rgb = if !self.in_poly[i] {
                    [26, 30, 36]
                } else if !self.above_ground[i] {
                    if self.valid[i] {
                        [
                            self.rgb[i][0] / 3 + 25,
                            self.rgb[i][1] / 3 + 20,
                            self.rgb[i][2] / 3 + 15,
                        ]
                    } else {
                        [52, 44, 38]
                    }
                } else if self.valid[i] {
                    self.rgb[i]
                } else {
                    [72, 76, 84]
                };
                img.put_pixel(ix as u32, py, Rgb(px_rgb));
            }
        }

        // Draw dashed floor Z guides in pale blue.
        for &fv in floor_vs {
            let iy = self.v_to_px(fv);
            if iy >= 0 && (iy as usize) < self.height_px {
                let py = (self.height_px - 1 - iy as usize) as u32;
                for ix in (0..self.width_px).step_by(4) {
                    img.put_pixel(ix as u32, py, Rgb([90, 175, 255]));
                }
            }
        }

        // Draw ground DEM profile in bright yellow.
        for ix in 0..self.width_px {
            let iy = self.v_to_px(self.v_ground_m[ix]);
            if iy >= 0 && (iy as usize) < self.height_px {
                let py = (self.height_px - 1 - iy as usize) as u32;
                img.put_pixel(ix as u32, py, Rgb([255, 220, 60]));
            }
        }

        // Draw color-coded opening bounding boxes (2 px border).
        for op in openings {
            let color = match op.kind {
                OpeningKind::Window => Rgb([0, 235, 255]),
                OpeningKind::ShutteredWindow => Rgb([55, 240, 110]),
                OpeningKind::ArchedWindow => Rgb([255, 200, 40]),
                OpeningKind::BalconyDoor => Rgb([255, 130, 40]),
                OpeningKind::EntranceDoor => Rgb([255, 65, 215]),
                OpeningKind::Shopfront => Rgb([255, 95, 120]),
            };
            let x0 = self
                .u_to_px(op.u_min)
                .clamp(0, (self.width_px - 1) as isize) as usize;
            let x1 = self
                .u_to_px(op.u_max)
                .clamp(0, (self.width_px - 1) as isize) as usize;
            let y0 = self
                .v_to_px(op.v_min)
                .clamp(0, (self.height_px - 1) as isize) as usize;
            let y1 = self
                .v_to_px(op.v_max)
                .clamp(0, (self.height_px - 1) as isize) as usize;
            for thick in 0..=1usize {
                for ix in x0..=x1 {
                    for iy in [y0.saturating_add(thick), y1.saturating_sub(thick)] {
                        if iy < self.height_px {
                            let py = (self.height_px - 1 - iy) as u32;
                            img.put_pixel(ix as u32, py, color);
                        }
                    }
                }
                for iy in y0..=y1 {
                    let py = (self.height_px - 1 - iy) as u32;
                    for ix in [x0.saturating_add(thick), x1.saturating_sub(thick)] {
                        if ix < self.width_px {
                            img.put_pixel(ix as u32, py, color);
                        }
                    }
                }
            }
        }

        img.save(path).map_err(|err| SpatialError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::other(err.to_string()),
        })
    }
}

/// Projects raw photogrammetry triangles from `raw_mesh` orthographically onto one CGAL wall face.
pub fn project_facade_ortho(
    face: &ReconstructedFaceMeta,
    raw_mesh: &DecodedTileMesh,
    sidecar: &BuildingSidecarMeta,
    px_per_m: f64,
) -> Option<OrthoFacade> {
    if face.width_m < 1.2 || face.height_m < 1.2 || face.polygon_2d.len() < 3 {
        return None;
    }

    let eff_px_per_m = px_per_m.clamp(8.0, 48.0);
    let max_scale_u = 1536.0 / face.width_m;
    let max_scale_v = 768.0 / face.height_m;
    let chosen_ppm = eff_px_per_m.min(max_scale_u).min(max_scale_v).max(4.0);

    let width_px = (face.width_m * chosen_ppm).ceil().clamp(8.0, 1536.0) as usize;
    let height_px = (face.height_m * chosen_ppm).ceil().clamp(8.0, 768.0) as usize;
    let scale_u = width_px as f64 / face.width_m;
    let scale_v = height_px as f64 / face.height_m;
    let total_px = width_px * height_px;

    let origin = DVec3::from_array(face.origin);
    let u_axis = DVec3::from_array(face.u_axis).normalize_or_zero();
    let v_axis = DVec3::from_array(face.v_axis).normalize_or_zero();
    let wall_n = DVec3::from_array(face.normal).normalize_or_zero();
    if u_axis.length_squared() < 0.5
        || v_axis.length_squared() < 0.5
        || wall_n.length_squared() < 0.5
    {
        return None;
    }

    // Per-column local DEM ground elevation in facade `v` coordinates.
    let vz = v_axis.z.abs().max(0.5);
    let mut v_ground_m = vec![0.0_f64; width_px];
    for (ix, slot) in v_ground_m.iter_mut().enumerate() {
        let u = (ix as f64 + 0.5) / scale_u;
        let wp = origin + u_axis * u;
        let dem_z = interp_local_dem_z(&sidecar.dem_perimeter_local_z, wp.x, wp.y);
        *slot = (dem_z - origin.z) / vz;
    }

    // Precompute in-polygon & above-ground masks.
    let mut in_poly = vec![false; total_px];
    let mut above_ground = vec![false; total_px];
    let mut active_mask_count = 0usize;

    for iy in 0..height_px {
        let v = (iy as f64 + 0.5) / scale_v;
        for (ix, &vg) in v_ground_m.iter().enumerate() {
            let u = (ix as f64 + 0.5) / scale_u;
            let i = iy * width_px + ix;
            let inside = point_in_poly_2d([u, v], &face.polygon_2d);
            in_poly[i] = inside;
            let ag = v >= vg - 0.12;
            above_ground[i] = ag;
            if inside && ag {
                active_mask_count += 1;
            }
        }
    }

    let mut rgb = vec![face.median_rgb_srgb; total_px];
    let mut depth_m = vec![0.0_f32; total_px];
    let mut best_score = vec![f32::INFINITY; total_px];
    let mut valid = vec![false; total_px];

    // Rasterize all outward-facing raw photogrammetry triangles within [-1.8 m, +1.8 m] of wall plane.
    for prim in &raw_mesh.primitives {
        if prim.positions_zup.is_empty() || prim.triangles.is_empty() {
            continue;
        }
        // Trigger lazy texture decode once per primitive.
        let _ = prim.decoded_image();

        for &[i0, i1, i2] in &prim.triangles {
            let (Some(&a0), Some(&a1), Some(&a2)) = (
                prim.positions_zup.get(i0 as usize),
                prim.positions_zup.get(i1 as usize),
                prim.positions_zup.get(i2 as usize),
            ) else {
                continue;
            };
            let p0 = DVec3::from_array(a0);
            let p1 = DVec3::from_array(a1);
            let p2 = DVec3::from_array(a2);

            let tri_n = (p1 - p0).cross(p2 - p0).normalize_or_zero();
            if tri_n.dot(wall_n) < 0.28 {
                continue;
            }

            let r0 = p0 - origin;
            let r1 = p1 - origin;
            let r2 = p2 - origin;

            let d0 = r0.dot(wall_n);
            let d1 = r1.dot(wall_n);
            let d2 = r2.dot(wall_n);
            let d_min = d0.min(d1).min(d2);
            let d_max = d0.max(d1).max(d2);
            if d_max < -1.8 || d_min > 1.8 {
                continue;
            }

            let sx0 = r0.dot(u_axis) * scale_u;
            let sy0 = r0.dot(v_axis) * scale_v;
            let sx1 = r1.dot(u_axis) * scale_u;
            let sy1 = r1.dot(v_axis) * scale_v;
            let sx2 = r2.dot(u_axis) * scale_u;
            let sy2 = r2.dot(v_axis) * scale_v;

            let min_x = sx0.min(sx1).min(sx2).floor().max(0.0) as isize;
            let max_x = sx0.max(sx1).max(sx2).ceil().min((width_px - 1) as f64) as isize;
            let min_y = sy0.min(sy1).min(sy2).floor().max(0.0) as isize;
            let max_y = sy0.max(sy1).max(sy2).ceil().min((height_px - 1) as f64) as isize;
            if min_x > max_x || min_y > max_y {
                continue;
            }

            let denom = (sy1 - sy2) * (sx0 - sx2) + (sx2 - sx1) * (sy0 - sy2);
            if denom.abs() < 1e-8 {
                continue;
            }
            let inv_denom = 1.0 / denom;

            let uv0 = if prim.has_uvs {
                prim.uvs.get(i0 as usize).copied().unwrap_or([0.5, 0.5])
            } else {
                [0.5, 0.5]
            };
            let uv1 = if prim.has_uvs {
                prim.uvs.get(i1 as usize).copied().unwrap_or([0.5, 0.5])
            } else {
                [0.5, 0.5]
            };
            let uv2 = if prim.has_uvs {
                prim.uvs.get(i2 as usize).copied().unwrap_or([0.5, 0.5])
            } else {
                [0.5, 0.5]
            };

            for iy in min_y as usize..=max_y as usize {
                let py = iy as f64 + 0.5;
                for ix in min_x as usize..=max_x as usize {
                    let i = iy * width_px + ix;
                    if !in_poly[i] {
                        continue;
                    }
                    let px = ix as f64 + 0.5;
                    let w0 = ((sy1 - sy2) * (px - sx2) + (sx2 - sx1) * (py - sy2)) * inv_denom;
                    if w0 < -1e-4 {
                        continue;
                    }
                    let w1 = ((sy2 - sy0) * (px - sx2) + (sx0 - sx2) * (py - sy2)) * inv_denom;
                    if w1 < -1e-4 {
                        continue;
                    }
                    let w2 = 1.0 - w0 - w1;
                    if w2 < -1e-4 {
                        continue;
                    }

                    let d = (w0 * d0 + w1 * d1 + w2 * d2) as f32;
                    if d < -1.8 || d > 1.8 {
                        continue;
                    }
                    // Prefer samples closest to the actual wall/recess band [-1.1, +0.75].
                    let score = if (-1.1..=0.75).contains(&d) {
                        d.abs()
                    } else {
                        d.abs() + 0.65
                    };
                    if score < best_score[i] {
                        let tu = (w0 as f32) * uv0[0] + (w1 as f32) * uv1[0] + (w2 as f32) * uv2[0];
                        let tv = (w0 as f32) * uv0[1] + (w1 as f32) * uv1[1] + (w2 as f32) * uv2[1];
                        let px_rgb = prim
                            .sample_rgb(tu, tv)
                            .map(|c| c.0)
                            .unwrap_or(face.median_rgb_srgb);
                        best_score[i] = score;
                        depth_m[i] = d;
                        rgb[i] = px_rgb;
                        valid[i] = true;
                    }
                }
            }
        }
    }

    let valid_active = (0..total_px)
        .filter(|&i| in_poly[i] && above_ground[i] && valid[i])
        .count();
    let valid_coverage = if active_mask_count > 0 {
        valid_active as f64 / active_mask_count as f64
    } else {
        0.0
    };

    Some(OrthoFacade {
        face_id: face.face_id,
        width_m: face.width_m,
        height_m: face.height_m,
        width_px,
        height_px,
        scale_u,
        scale_v,
        rgb,
        depth_m,
        valid,
        in_poly,
        above_ground,
        v_ground_m,
        valid_coverage,
    })
}

/// Ray-casting 2D point-in-polygon check (inclusive of boundary within small epsilon).
pub(crate) fn point_in_poly_2d(p: [f64; 2], ring: &[[f64; 2]]) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let mut inside = false;
    let n = ring.len();
    let mut j = n - 1;
    for i in 0..n {
        let a = ring[j];
        let b = ring[i];
        if ((a[1] > p[1]) != (b[1] > p[1]))
            && (p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1] + 1e-15) + a[0])
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Minimum Euclidean distance from 2D point `p` to any boundary edge of `ring`.
pub(crate) fn dist_to_poly_boundary_2d(p: [f64; 2], ring: &[[f64; 2]]) -> f64 {
    if ring.len() < 2 {
        return 0.0;
    }
    let mut best_sq = f64::INFINITY;
    let n = ring.len();
    for i in 0..n {
        let a = ring[i];
        let b = ring[(i + 1) % n];
        let vx = b[0] - a[0];
        let vy = b[1] - a[1];
        let len_sq = vx * vx + vy * vy;
        let t = if len_sq > 1e-14 {
            (((p[0] - a[0]) * vx + (p[1] - a[1]) * vy) / len_sq).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let dx = p[0] - (a[0] + t * vx);
        let dy = p[1] - (a[1] + t * vy);
        best_sq = best_sq.min(dx * dx + dy * dy);
    }
    best_sq.sqrt()
}

/// Smooth inverse-distance-weighted interpolation of local DEM perimeter Z values.
fn interp_local_dem_z(perimeter_local_z: &[[f64; 3]], x: f64, y: f64) -> f64 {
    if perimeter_local_z.is_empty() {
        return 0.0;
    }
    let mut w_sum = 0.0;
    let mut wz_sum = 0.0;
    for &[px, py, pz] in perimeter_local_z {
        let d2 = (px - x) * (px - x) + (py - y) * (py - y);
        if d2 < 1e-4 {
            return pz;
        }
        let w = 1.0 / (d2 + 0.5);
        w_sum += w;
        wz_sum += w * pz;
    }
    if w_sum > 0.0 { wz_sum / w_sum } else { 0.0 }
}
