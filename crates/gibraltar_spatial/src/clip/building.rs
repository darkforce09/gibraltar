//! Per-building tile clipping, OBB rebasing to `(0, 0, 0)`, and photogrammetry height sampling.

use std::collections::HashSet;

use geo::algorithm::buffer::{Buffer, BufferStyle, LineCap, LineJoin};
use geo::{Area, BooleanOps, MultiPolygon};
use gibraltar_core::coords::LocalBounds;
use gibraltar_core::ecs::{BuildingRebaseTransform, MeasuredBuildingHeights};
use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::clip::glb_pack::{TexturedTriBucket, encode_textured_mesh_glb};
use crate::clip::polygon::{ClipPolygon2D, ClipVertex, rings_to_geo_polygon};
use crate::dem::{DemFootprintStats, DemGrid};
use crate::error::SpatialResult;
use crate::tile_mesh::DecodedTileMesh;

/// Outer ring plus optional interior holes representing one polygon part.
pub type PolygonPartRings = (Vec<[f64; 2]>, Vec<Vec<[f64; 2]>>);

/// Input specification for clipping a single canonical building out of overlapping aligned tiles.
#[derive(Debug, Clone)]
pub struct BuildingClipInput<'a> {
    pub gers_id: &'a str,
    pub name: Option<&'a str>,
    pub class: Option<&'a str>,
    pub subtype: Option<&'a str>,
    pub outer_ring: &'a [[f64; 2]],
    pub holes: &'a [Vec<[f64; 2]>],
    pub extra_parts: &'a [PolygonPartRings],
    pub obb_yaw_deg: f64,
    pub obb_width_m: f64,
    pub obb_length_m: f64,
    pub buffer_m: f64,
    pub atlas_max_px: u32,
}

/// JSON sidecar written alongside every `bldg_<gers_id>.glb` (`bldg_<gers_id>.meta.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildingSidecarMeta {
    pub gers_id: String,
    pub name: Option<String>,
    pub class: Option<String>,
    pub subtype: Option<String>,
    pub world_transform: BuildingRebaseTransform,
    pub heights: MeasuredBuildingHeights,
    pub dem_perimeter_local_z: Vec<[f64; 3]>,
    pub local_footprint_outer: Vec<[f64; 2]>,
    pub local_footprint_holes: Vec<Vec<[f64; 2]>>,
    pub buffer_m: f64,
    pub triangle_count: u64,
    pub vertex_count: u64,
    pub source_tile_count: u32,
    pub atlas_width: u32,
    pub atlas_height: u32,
    pub local_mesh_bounds: LocalBounds,
}

/// Complete pure-Rust output from clipping one building against aligned Google 3D Tiles.
#[derive(Debug, Clone)]
pub struct ClippedBuildingOutput {
    pub glb_bytes: Vec<u8>,
    pub sidecar: BuildingSidecarMeta,
}

/// Clips all overlapping aligned tiles against a building's buffered `Footprint2D`, rebases the
/// mesh square to Blender's `(0, 0, 0)` OBB grid at exact ground datum, preserves native `256x512`
/// textures, and measures true photogrammetry roof & eave elevations.
pub fn clip_building_from_tiles(
    input: &BuildingClipInput<'_>,
    tiles: &[&DecodedTileMesh],
    dem: &DemGrid,
    map_extent_m: f64,
) -> SpatialResult<Option<ClippedBuildingOutput>> {
    let Some(base_poly) = rings_to_geo_polygon(input.outer_ring, input.holes) else {
        return Ok(None);
    };

    let mut union_mp = MultiPolygon::new(vec![base_poly.clone()]);
    for (p_outer, p_holes) in input.extra_parts {
        if let Some(part_poly) = rings_to_geo_polygon(p_outer, p_holes) {
            union_mp = union_mp.union(&part_poly);
        }
    }

    let buffered_mp = if input.buffer_m > 1e-4 {
        let style = BufferStyle::new(input.buffer_m)
            .line_cap(LineCap::Square)
            .line_join(LineJoin::Miter(2.0));
        union_mp.buffer_with_style(style)
    } else {
        union_mp.clone()
    };

    let Some(clip_poly) = ClipPolygon2D::from_multi_polygon(buffered_mp) else {
        return Ok(None);
    };

    let union_area = union_mp.unsigned_area();
    let core_mp = if union_area > 25.0 {
        let inset = union_mp.buffer(-0.25);
        if inset.0.is_empty() || inset.unsigned_area() < 4.0 {
            union_mp.clone()
        } else {
            inset
        }
    } else {
        union_mp.clone()
    };
    let core_poly = ClipPolygon2D::from_multi_polygon(core_mp)
        .or_else(|| ClipPolygon2D::from_multi_polygon(union_mp.clone()));

    let (obb_cx, obb_cy, obb_w, obb_l) = compute_obb_center_and_extents(
        &union_mp,
        input.obb_yaw_deg,
        input.obb_width_m,
        input.obb_length_m,
    );
    let dem_stats: DemFootprintStats = dem.sample_footprint_stats(
        map_extent_m,
        input.outer_ring,
        obb_cx,
        obb_cy,
        input.obb_yaw_deg,
    );

    let transform = BuildingRebaseTransform {
        obb_cx,
        obb_cy,
        ground_z_m: dem_stats.center_z_m,
        yaw_deg: input.obb_yaw_deg,
        width_m: obb_w,
        length_m: obb_l,
    };

    let skirt_floor_z = dem_stats.min_z_m - 3.0;

    let mut buckets: Vec<TexturedTriBucket<'_>> = Vec::new();
    let mut contributing_tiles: HashSet<&str> = HashSet::new();
    let mut all_world_clipped: Vec<[ClipVertex; 3]> = Vec::new();
    let mut vertical_dedup: HashSet<[i64; 4]> = HashSet::new();

    for tile in tiles {
        let tb = tile.local_bounds;
        if tb.max_x < clip_poly.bbox[0]
            || tb.min_x > clip_poly.bbox[2]
            || tb.max_y < clip_poly.bbox[1]
            || tb.min_y > clip_poly.bbox[3]
        {
            continue;
        }

        for prim in &tile.primitives {
            let mut prim_tris: Vec<[ClipVertex; 3]> = Vec::new();
            for &[i0, i1, i2] in &prim.triangles {
                let p0 = prim.positions_zup[i0 as usize];
                let p1 = prim.positions_zup[i1 as usize];
                let p2 = prim.positions_zup[i2 as usize];

                if p0[2] < skirt_floor_z && p1[2] < skirt_floor_z && p2[2] < skirt_floor_z {
                    continue;
                }

                let uv0 = prim.uvs[i0 as usize];
                let uv1 = prim.uvs[i1 as usize];
                let uv2 = prim.uvs[i2 as usize];

                let tri = [
                    ClipVertex {
                        x: p0[0],
                        y: p0[1],
                        z: p0[2],
                        u: uv0[0],
                        v: uv0[1],
                    },
                    ClipVertex {
                        x: p1[0],
                        y: p1[1],
                        z: p1[2],
                        u: uv1[0],
                        v: uv1[1],
                    },
                    ClipVertex {
                        x: p2[0],
                        y: p2[1],
                        z: p2[2],
                        u: uv2[0],
                        v: uv2[1],
                    },
                ];
                clip_poly.clip_triangle_3d(tri, &mut prim_tris, &mut vertical_dedup);
            }

            if !prim_tris.is_empty() {
                contributing_tiles.insert(tile.tile_id.as_str());
                all_world_clipped.extend_from_slice(&prim_tris);

                for tri in &mut prim_tris {
                    for v in tri.iter_mut() {
                        let [lx, ly, lz] = transform.world_to_local(v.x, v.y, v.z);
                        v.x = lx;
                        v.y = ly;
                        v.z = lz;
                    }
                }

                buckets.push(TexturedTriBucket {
                    triangles: prim_tris,
                    source_prim: prim,
                });
            }
        }
    }

    if buckets.is_empty() {
        return Ok(None);
    }

    let heights = measure_building_heights(
        &all_world_clipped,
        core_poly.as_ref().unwrap_or(&clip_poly),
        &dem_stats,
    );

    let mesh_name = format!("bldg_{}", input.gers_id);
    let packed = encode_textured_mesh_glb(
        &mesh_name,
        &buckets,
        [0.0, 0.0, 0.0],
        input.atlas_max_px.max(256),
    )?;

    let local_footprint_outer = input
        .outer_ring
        .iter()
        .map(|&[x, y]| {
            let [lx, ly, _] = transform.world_to_local(x, y, transform.ground_z_m);
            [lx, ly]
        })
        .collect();
    let local_footprint_holes = input
        .holes
        .iter()
        .map(|h| {
            h.iter()
                .map(|&[x, y]| {
                    let [lx, ly, _] = transform.world_to_local(x, y, transform.ground_z_m);
                    [lx, ly]
                })
                .collect()
        })
        .collect();

    let sidecar = BuildingSidecarMeta {
        gers_id: input.gers_id.to_owned(),
        name: input.name.map(str::to_owned),
        class: input.class.map(str::to_owned),
        subtype: input.subtype.map(str::to_owned),
        world_transform: transform,
        heights,
        dem_perimeter_local_z: dem_stats.perimeter_local_z,
        local_footprint_outer,
        local_footprint_holes,
        buffer_m: input.buffer_m,
        triangle_count: packed.triangle_count,
        vertex_count: packed.vertex_count,
        source_tile_count: contributing_tiles.len() as u32,
        atlas_width: packed.atlas_width,
        atlas_height: packed.atlas_height,
        local_mesh_bounds: packed.local_bounds,
    };

    Ok(Some(ClippedBuildingOutput {
        glb_bytes: packed.glb_bytes,
        sidecar,
    }))
}

fn measure_building_heights(
    world_tris: &[[ClipVertex; 3]],
    core_poly: &ClipPolygon2D,
    dem_stats: &DemFootprintStats,
) -> MeasuredBuildingHeights {
    let mut all_core_zs: Vec<f64> = Vec::new();
    let mut roof_samples: Vec<(f64, f64)> = Vec::new();
    let mut perim_roof_samples: Vec<(f64, f64)> = Vec::new();
    let mut max_z = f64::NEG_INFINITY;

    for tri in world_tris {
        let cx = (tri[0].x + tri[1].x + tri[2].x) / 3.0;
        let cy = (tri[0].y + tri[1].y + tri[2].y) / 3.0;
        let cz = (tri[0].z + tri[1].z + tri[2].z) / 3.0;
        if !core_poly.contains_xy(cx, cy) {
            continue;
        }
        all_core_zs.push(cz);
        max_z = max_z.max(tri[0].z.max(tri[1].z).max(tri[2].z));

        let e1 = DVec3::new(
            tri[1].x - tri[0].x,
            tri[1].y - tri[0].y,
            tri[1].z - tri[0].z,
        );
        let e2 = DVec3::new(
            tri[2].x - tri[0].x,
            tri[2].y - tri[0].y,
            tri[2].z - tri[0].z,
        );
        let cross = e1.cross(e2);
        let len = cross.length();
        if len < 1e-10 {
            continue;
        }
        let nz = (cross.z / len).abs();
        let horiz_area = 0.5 * cross.z.abs();
        if nz >= 0.5 && horiz_area > 1e-6 {
            roof_samples.push((cz, horiz_area));
            if cz > dem_stats.min_z_m + 1.8 && core_poly.distance_to_boundary(cx, cy) <= 1.5 {
                perim_roof_samples.push((cz, horiz_area));
            }
        }
    }

    if all_core_zs.is_empty() {
        for tri in world_tris {
            let cz = (tri[0].z + tri[1].z + tri[2].z) / 3.0;
            all_core_zs.push(cz);
            max_z = max_z.max(tri[0].z.max(tri[1].z).max(tri[2].z));
        }
    }

    all_core_zs.sort_by(f64::total_cmp);
    let photo_base_z_m = (!all_core_zs.is_empty())
        .then(|| all_core_zs[(all_core_zs.len() / 20).min(all_core_zs.len() - 1)]);
    let photo_max_z_m = max_z.is_finite().then_some(max_z);

    let photo_roof_z_m = weighted_quantile(&mut roof_samples, 0.95).or_else(|| {
        (!all_core_zs.is_empty())
            .then(|| all_core_zs[((all_core_zs.len() * 95) / 100).min(all_core_zs.len() - 1)])
    });

    let mut elevated_roof: Vec<(f64, f64)> = roof_samples
        .iter()
        .copied()
        .filter(|&(z, _)| z > dem_stats.min_z_m + 1.8)
        .collect();
    let photo_eave_z_m = weighted_quantile(&mut perim_roof_samples, 0.35)
        .or_else(|| weighted_quantile(&mut elevated_roof, 0.30))
        .or_else(|| weighted_quantile(&mut roof_samples, 0.30))
        .or(photo_roof_z_m);

    let photo_roof_height_m = photo_roof_z_m.map(|rz| (rz - dem_stats.center_z_m).max(0.0));
    let photo_eave_height_m = match (photo_eave_z_m, photo_roof_height_m) {
        (Some(ez), Some(rh)) => Some((ez - dem_stats.center_z_m).clamp(0.0, rh)),
        (Some(ez), None) => Some((ez - dem_stats.center_z_m).max(0.0)),
        _ => None,
    };

    MeasuredBuildingHeights {
        dem_min_z_m: dem_stats.min_z_m,
        dem_max_z_m: dem_stats.max_z_m,
        dem_median_z_m: dem_stats.median_z_m,
        photo_base_z_m,
        photo_eave_z_m,
        photo_roof_z_m,
        photo_max_z_m,
        photo_roof_height_m,
        photo_eave_height_m,
    }
}

fn weighted_quantile(samples: &mut [(f64, f64)], q: f64) -> Option<f64> {
    if samples.is_empty() {
        return None;
    }
    samples.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total_w: f64 = samples.iter().map(|&(_, w)| w).sum();
    if total_w <= 1e-12 {
        return Some(samples[samples.len() / 2].0);
    }
    let target = q.clamp(0.0, 1.0) * total_w;
    let mut acc = 0.0;
    for &(z, w) in samples.iter() {
        acc += w;
        if acc >= target {
            return Some(z);
        }
    }
    samples.last().map(|&(z, _)| z)
}

fn compute_obb_center_and_extents(
    mp: &MultiPolygon<f64>,
    yaw_deg: f64,
    fallback_w: f64,
    fallback_l: f64,
) -> (f64, f64, f64, f64) {
    let (sin_y, cos_y) = yaw_deg.to_radians().sin_cos();
    let mut min_u = f64::INFINITY;
    let mut max_u = f64::NEG_INFINITY;
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;

    for poly in &mp.0 {
        for c in poly.exterior().coords() {
            let u = c.x * cos_y + c.y * sin_y;
            let v = -c.x * sin_y + c.y * cos_y;
            min_u = min_u.min(u);
            max_u = max_u.max(u);
            min_v = min_v.min(v);
            max_v = max_v.max(v);
        }
    }

    if !min_u.is_finite() {
        return (0.0, 0.0, fallback_w, fallback_l);
    }
    let u_mid = 0.5 * (min_u + max_u);
    let v_mid = 0.5 * (min_v + max_v);
    let cx = u_mid * cos_y - v_mid * sin_y;
    let cy = u_mid * sin_y + v_mid * cos_y;
    let length_m = (max_u - min_u).max(fallback_l);
    let width_m = (max_v - min_v).max(fallback_w);
    (cx, cy, width_m, length_m)
}
