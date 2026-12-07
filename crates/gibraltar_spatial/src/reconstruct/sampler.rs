//! Stage 1A clutter-filtered oriented point cloud sampling, surgical party-wall closure, and PLY export.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;

use geo::MultiPolygon;
use glam::DVec3;

use crate::clip::{BuildingSidecarMeta, ClipPolygon2D, rings_to_geo_polygon};
use crate::error::{SpatialError, SpatialResult};
use crate::reconstruct::color_transfer::trimmed_median_rgb;
use crate::reconstruct::{
    ColoredOrientedSample, SampleConfig, SampledPointCloud, SemanticFaceClass,
};
use crate::tile_mesh::DecodedTileMesh;

/// Samples dense, area-uniform oriented points `(pos, normal, rgb)` across a cropped building `.glb`,
/// stripping adjacent foliage/low street clutter outside the core footprint and fixing inverted roof
/// normals while preserving genuine downward-facing roof overhang soffits.
pub fn sample_building_oriented_points(
    mesh: &DecodedTileMesh,
    sidecar: &BuildingSidecarMeta,
    config: &SampleConfig,
) -> SampledPointCloud {
    let core_poly = rings_to_geo_polygon(
        &sidecar.local_footprint_outer,
        &sidecar.local_footprint_holes,
    )
    .and_then(|p| ClipPolygon2D::from_multi_polygon(MultiPolygon::new(vec![p])));

    let ground_z = sidecar.world_transform.ground_z_m;
    let dem_min_local = sidecar.heights.dem_min_z_m - ground_z;
    let eave_h_local = sidecar
        .heights
        .photo_eave_height_m
        .or(sidecar.heights.photo_roof_height_m)
        .unwrap_or(6.0);

    let mut max_z_grid: HashMap<(i32, i32), f64> = HashMap::new();
    let mut input_triangle_count = 0u64;
    for prim in &mesh.primitives {
        for &[i0, i1, i2] in &prim.triangles {
            input_triangle_count += 1;
            let p0 = prim.positions_zup[i0 as usize];
            let p1 = prim.positions_zup[i1 as usize];
            let p2 = prim.positions_zup[i2 as usize];
            let cx = (p0[0] + p1[0] + p2[0]) / 3.0;
            let cy = (p0[1] + p1[1] + p2[1]) / 3.0;
            let cz = (p0[2] + p1[2] + p2[2]) / 3.0;
            let key = ((cx * 2.0).floor() as i32, (cy * 2.0).floor() as i32);
            max_z_grid
                .entry(key)
                .and_modify(|v| *v = v.max(cz))
                .or_insert(cz);
        }
    }

    struct KeptTri {
        prim_idx: usize,
        p0: DVec3,
        p1: DVec3,
        p2: DVec3,
        uv0: [f32; 2],
        uv1: [f32; 2],
        uv2: [f32; 2],
        normal: [f32; 3],
        area: f64,
    }

    let mut kept = Vec::new();
    let mut total_area = 0.0f64;
    let mut filtered_clutter_triangles = 0u64;

    for (prim_idx, prim) in mesh.primitives.iter().enumerate() {
        for &[i0, i1, i2] in &prim.triangles {
            let a = prim.positions_zup[i0 as usize];
            let b = prim.positions_zup[i1 as usize];
            let c = prim.positions_zup[i2 as usize];
            let p0 = DVec3::new(a[0], a[1], a[2]);
            let p1 = DVec3::new(b[0], b[1], b[2]);
            let p2 = DVec3::new(c[0], c[1], c[2]);

            let cross = (p1 - p0).cross(p2 - p0);
            let clen = cross.length();
            if clen < 1e-8 {
                continue;
            }
            let area = 0.5 * clen;
            let mut n = cross / clen;
            let centroid = (p0 + p1 + p2) / 3.0;

            let uv0 = prim.uvs[i0 as usize];
            let uv1 = prim.uvs[i1 as usize];
            let uv2 = prim.uvs[i2 as usize];

            if let Some(ref poly) = core_poly
                && !poly.contains_xy(centroid.x, centroid.y)
            {
                let local_dem =
                    estimate_local_dem_z(&sidecar.dem_perimeter_local_z, centroid.x, centroid.y);
                let dist_edge = poly.distance_to_boundary(centroid.x, centroid.y);

                if dist_edge > 0.75 && centroid.z < local_dem + 2.0 {
                    filtered_clutter_triangles += 1;
                    continue;
                }
                if config.filter_outside_foliage {
                    let cu = (uv0[0] + uv1[0] + uv2[0]) / 3.0;
                    let cv = (uv0[1] + uv1[1] + uv2[1]) / 3.0;
                    if let Some(rgb) = prim.sample_rgb(cu, cv)
                        && foliage_greenness(rgb.0) >= 0.26
                    {
                        filtered_clutter_triangles += 1;
                        continue;
                    }
                }
                if dist_edge > 1.25 && centroid.z < eave_h_local - 1.5 {
                    filtered_clutter_triangles += 1;
                    continue;
                }
            }

            if n.z < -0.78 {
                let key = (
                    (centroid.x * 2.0).floor() as i32,
                    (centroid.y * 2.0).floor() as i32,
                );
                let max_above = max_z_grid.get(&key).copied().unwrap_or(centroid.z);
                if max_above <= centroid.z + 0.45 {
                    n = -n;
                }
            }

            total_area += area;
            kept.push(KeptTri {
                prim_idx,
                p0,
                p1,
                p2,
                uv0,
                uv1,
                uv2,
                normal: [n.x as f32, n.y as f32, n.z as f32],
                area,
            });
        }
    }

    let kept_triangle_count = kept.len() as u64;
    let target_n = if total_area > 1e-4 {
        ((total_area * config.density_pts_per_m2).round() as usize)
            .clamp(config.min_points, config.max_points)
    } else {
        0
    };

    let mut samples = Vec::with_capacity(target_n + 1024);
    if target_n > 0 && !kept.is_empty() {
        let mut rng_state: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut residual = 0.0f64;

        for tri in &kept {
            let exact = (tri.area / total_area) * (target_n as f64) + residual;
            let count = exact.floor() as usize;
            residual = exact - count as f64;
            let prim = &mesh.primitives[tri.prim_idx];

            for _ in 0..count {
                let r1 = next_u01(&mut rng_state).sqrt();
                let r2 = next_u01(&mut rng_state);
                let w0 = 1.0 - r1;
                let w1 = r1 * (1.0 - r2);
                let w2 = r1 * r2;

                let p = tri.p0 * w0 + tri.p1 * w1 + tri.p2 * w2;
                let u = tri.uv0[0] * w0 as f32 + tri.uv1[0] * w1 as f32 + tri.uv2[0] * w2 as f32;
                let v = tri.uv0[1] * w0 as f32 + tri.uv1[1] * w1 as f32 + tri.uv2[1] * w2 as f32;
                let rgb = prim
                    .sample_rgb(u, v)
                    .map(|px| px.0)
                    .unwrap_or([180, 176, 170]);

                samples.push(ColoredOrientedSample {
                    pos: [p.x as f32, p.y as f32, p.z as f32],
                    normal: tri.normal,
                    rgb,
                });
            }
        }
    }

    let mut party_wall_points = 0usize;
    let z_floor = dem_min_local - 1.0;

    if config.close_party_walls && sidecar.local_footprint_outer.len() >= 3 {
        let raw_sample_count = samples.len();
        let ccw_ring = ensure_ccw_ring(&sidecar.local_footprint_outer);
        let wall_fallback_rgb = compute_dominant_wall_rgb(&samples[..raw_sample_count]);
        let grid_step = 0.32_f64;

        for win in ccw_ring.windows(2) {
            let a = win[0];
            let b = win[1];
            let ex = b[0] - a[0];
            let ey = b[1] - a[1];
            let edge_len = (ex * ex + ey * ey).sqrt();
            if edge_len < 1.5 {
                continue;
            }
            let nx = ey / edge_len;
            let ny = -ex / edge_len;
            let ux = ex / edge_len;
            let uy = ey / edge_len;

            let mid_x = 0.5 * (a[0] + b[0]);
            let mid_y = 0.5 * (a[1] + b[1]);
            let edge_dem_z = estimate_local_dem_z(&sidecar.dem_perimeter_local_z, mid_x, mid_y);
            let cols = (edge_len.ceil() as usize).max(1);
            let mut roof_cols_hit = vec![false; cols];
            let mut edge_roof_zs: Vec<f64> = Vec::new();

            for s in &samples[..raw_sample_count] {
                let sx = f64::from(s.pos[0]);
                let sy = f64::from(s.pos[1]);
                let sz = f64::from(s.pos[2]);
                let rx = sx - a[0];
                let ry = sy - a[1];
                let along = rx * ux + ry * uy;
                if along < -0.25 || along > edge_len + 0.25 {
                    continue;
                }
                let signed_perp = rx * nx + ry * ny;
                if (-2.2..=0.6).contains(&signed_perp) && sz > edge_dem_z + 2.2 {
                    edge_roof_zs.push(sz);
                    let ci = (along.clamp(0.0, edge_len - 1e-4).floor() as usize).min(cols - 1);
                    roof_cols_hit[ci] = true;
                }
            }
            let roof_col_coverage =
                roof_cols_hit.iter().filter(|&&h| h).count() as f64 / cols as f64;
            if edge_roof_zs.len() < 10 || roof_col_coverage < 0.35 {
                continue;
            }
            edge_roof_zs.sort_by(f64::total_cmp);
            let z_top = edge_roof_zs[((edge_roof_zs.len() * 88) / 100).min(edge_roof_zs.len() - 1)];
            let wall_h = z_top - edge_dem_z;
            if wall_h < 2.2 {
                continue;
            }

            let rows = (wall_h.ceil() as usize).max(1);
            let mut hit_cells = vec![false; cols * rows];

            for s in &samples[..raw_sample_count] {
                if s.normal[2].abs() >= 0.48 {
                    continue;
                }
                let ndot = f64::from(s.normal[0]) * nx + f64::from(s.normal[1]) * ny;
                if ndot < 0.30 {
                    continue;
                }
                let rx = f64::from(s.pos[0]) - a[0];
                let ry = f64::from(s.pos[1]) - a[1];
                let along = rx * ux + ry * uy;
                let perp = (rx * nx + ry * ny).abs();
                let sz = f64::from(s.pos[2]);
                if along >= -0.4
                    && along <= edge_len + 0.4
                    && perp <= 2.4
                    && sz >= edge_dem_z - 0.6
                    && sz <= z_top + 0.6
                {
                    let ci = (along.clamp(0.0, edge_len - 1e-4).floor() as usize).min(cols - 1);
                    let ri = ((sz - edge_dem_z).clamp(0.0, wall_h - 1e-4).floor() as usize)
                        .min(rows - 1);
                    hit_cells[ri * cols + ci] = true;
                }
            }

            let coverage = hit_cells.iter().filter(|&&h| h).count() as f64 / (cols * rows) as f64;
            if coverage >= 0.22 {
                continue;
            }

            let nu = (edge_len / grid_step).ceil().max(2.0) as usize;
            let nz = ((z_top - z_floor) / grid_step).ceil().max(2.0) as usize;
            for iz in 0..nz {
                let tz = (iz as f64 + 0.5) / nz as f64;
                let pz = z_floor + (z_top - z_floor) * tz;
                for iu in 0..nu {
                    let tu = (iu as f64 + 0.5) / nu as f64;
                    let px = a[0] + ex * tu;
                    let py = a[1] + ey * tu;
                    samples.push(ColoredOrientedSample {
                        pos: [px as f32, py as f32, pz as f32],
                        normal: [nx as f32, ny as f32, 0.0],
                        rgb: wall_fallback_rgb,
                    });
                    party_wall_points += 1;
                }
            }
        }
    }

    let mut bottom_cap_points = 0usize;
    if config.add_bottom_cap
        && let Some(ref poly) = core_poly
    {
        let z_floor_f32 = z_floor as f32;
        let [bx0, by0, bx1, by1] = poly.bbox;
        let area_est = ((bx1 - bx0) * (by1 - by0)).max(1.0);
        let step = (area_est / 1800.0).sqrt().clamp(0.25, 1.0);
        let mut y = by0 + 0.5 * step;
        while y <= by1 {
            let mut x = bx0 + 0.5 * step;
            while x <= bx1 {
                if poly.contains_xy(x, y) {
                    samples.push(ColoredOrientedSample {
                        pos: [x as f32, y as f32, z_floor_f32],
                        normal: [0.0, 0.0, -1.0],
                        rgb: SemanticFaceClass::FoundationBottom.fallback_rgb(),
                    });
                    bottom_cap_points += 1;
                }
                x += step;
            }
            y += step;
        }
    }

    SampledPointCloud {
        samples,
        input_triangle_count,
        kept_triangle_count,
        filtered_clutter_triangles,
        bottom_cap_points,
        party_wall_points,
    }
}

/// Writes an oriented point cloud as a compact binary little-endian `.ply` (`x y z nx ny nz`)
/// readable directly by `CGAL::IO::read_point_set`.
pub fn write_oriented_ply(samples: &[ColoredOrientedSample], path: &Path) -> SpatialResult<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| SpatialError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let file = std::fs::File::create(path).map_err(|source| SpatialError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut w = std::io::BufWriter::with_capacity(256 * 1024, file);
    let header = format!(
        "ply\n\
         format binary_little_endian 1.0\n\
         element vertex {}\n\
         property float x\n\
         property float y\n\
         property float z\n\
         property float nx\n\
         property float ny\n\
         property float nz\n\
         end_header\n",
        samples.len()
    );
    w.write_all(header.as_bytes())
        .map_err(|source| SpatialError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    for s in samples {
        let mut buf = [0u8; 24];
        buf[0..4].copy_from_slice(&s.pos[0].to_le_bytes());
        buf[4..8].copy_from_slice(&s.pos[1].to_le_bytes());
        buf[8..12].copy_from_slice(&s.pos[2].to_le_bytes());
        buf[12..16].copy_from_slice(&s.normal[0].to_le_bytes());
        buf[16..20].copy_from_slice(&s.normal[1].to_le_bytes());
        buf[20..24].copy_from_slice(&s.normal[2].to_le_bytes());
        w.write_all(&buf).map_err(|source| SpatialError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    }
    w.flush().map_err(|source| SpatialError::Io {
        path: path.to_path_buf(),
        source,
    })
}

pub(crate) fn estimate_local_dem_z(perimeter_local_z: &[[f64; 3]], x: f64, y: f64) -> f64 {
    if perimeter_local_z.is_empty() {
        return 0.0;
    }
    let mut best_d2 = f64::INFINITY;
    let mut best_z = 0.0;
    for &[px, py, pz] in perimeter_local_z {
        let d2 = (px - x) * (px - x) + (py - y) * (py - y);
        if d2 < best_d2 {
            best_d2 = d2;
            best_z = pz;
        }
    }
    best_z
}

fn ensure_ccw_ring(ring: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut pts: Vec<[f64; 2]> = ring.to_vec();
    if pts.len() >= 3
        && let (Some(first), Some(last)) = (pts.first().copied(), pts.last().copied())
        && ((first[0] - last[0]).abs() > 1e-9 || (first[1] - last[1]).abs() > 1e-9)
    {
        pts.push(first);
    }
    let mut area2 = 0.0;
    for win in pts.windows(2) {
        area2 += win[0][0] * win[1][1] - win[1][0] * win[0][1];
    }
    if area2 < 0.0 {
        pts.reverse();
    }
    pts
}

fn compute_dominant_wall_rgb(samples: &[ColoredOrientedSample]) -> [u8; 3] {
    let mut wall_rgbs: Vec<[u8; 3]> = samples
        .iter()
        .filter(|s| s.normal[2].abs() < 0.34)
        .map(|s| s.rgb)
        .collect();
    if wall_rgbs.len() < 10 {
        return SemanticFaceClass::Wall.fallback_rgb();
    }
    trimmed_median_rgb(&mut wall_rgbs)
}

fn foliage_greenness(rgb: [u8; 3]) -> f32 {
    let r = f32::from(rgb[0]) / 255.0;
    let g = f32::from(rgb[1]) / 255.0;
    let b = f32::from(rgb[2]) / 255.0;
    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    let delta = max_c - min_c;
    let sat = if max_c > 1e-5 { delta / max_c } else { 0.0 };
    let sum = r + g + b + 1e-5;
    let exg = (2.0 * g - r - b) / sum;
    if g >= b && g >= r * 0.90 && sat >= 0.14 && exg > 0.03 && max_c < 0.84 {
        (exg * 4.5 + (sat - 0.12) * 1.1).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[inline]
fn next_u01(state: &mut u64) -> f64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    ((z >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
}
