//! ECEF-to-local-UTM glTF/GLB and B3DM alignment preserving embedded textures and Draco geometry.

mod container;
mod scene_graph;

#[cfg(test)]
mod tests;

use std::path::Path;

use gibraltar_core::coords::{CoordinateFrame, Ecef, LocalBounds};
use gibraltar_core::ecs::GltfUpAxis;
use glam::{DMat4, DVec3};
use serde_json::{Map, Value, json};

use crate::error::{SpatialError, SpatialResult};
use container::{encode_glb, parse_glb_or_b3dm};
use scene_graph::{
    aabb_corners, collect_mesh_instances, compute_transformed_vertex_bounds, extract_cesium_rtc,
    extract_mesh_local_bounds, has_extension, strip_cesium_rtc,
};

/// Outcome metadata produced by transforming a raw Google 3D Tile `.glb` (or `.b3dm`) into
/// our exact local `EPSG:25830` metre coordinate frame.
#[derive(Debug, Clone)]
pub struct TransformGlbOutcome {
    pub glb_bytes: Vec<u8>,
    pub local_bounds: LocalBounds,
    pub uses_draco: bool,
    pub had_cesium_rtc: bool,
    pub vertex_count: u64,
    pub primitive_count: u32,
}

/// Transforms a raw 3D Tiles `.glb` (or `.b3dm`) byte buffer from WGS84 ECEF into our exact
/// local `EPSG:25830` metre frame, baked as standard glTF 2.0 Y-up so Blender imports every
/// vertex directly at `(x_local, y_local, z_local)` with sub-millimeter precision.
pub fn transform_tile_glb_to_local_utm(
    raw_bytes: &[u8],
    frame: &CoordinateFrame,
    tile_ecef_transform: DMat4,
    gltf_up_axis: GltfUpAxis,
) -> SpatialResult<TransformGlbOutcome> {
    let mut parsed = parse_glb_or_b3dm(raw_bytes)?;

    let uses_draco = has_extension(&parsed.json, "KHR_draco_mesh_compression");
    let cesium_rtc = extract_cesium_rtc(&parsed.json);
    let had_cesium_rtc = cesium_rtc.is_some() || parsed.b3dm_rtc_center.is_some();

    let up_to_zup = gltf_up_to_zup_matrix(gltf_up_axis);
    let zup_to_yup = up_to_zup_inv_y();

    let b3dm_rtc_mat = parsed
        .b3dm_rtc_center
        .map(DMat4::from_translation)
        .unwrap_or(DMat4::IDENTITY);
    let cesium_rtc_mat = cesium_rtc
        .map(DMat4::from_translation)
        .unwrap_or(DMat4::IDENTITY);

    let gltf_to_ecef_prefix = tile_ecef_transform * b3dm_rtc_mat * up_to_zup * cesium_rtc_mat;
    let mesh_instances = collect_mesh_instances(&parsed.json)?;
    let mesh_bounds_map = extract_mesh_local_bounds(&parsed.json);

    let mut total_vertices = 0u64;
    let mut total_primitives = 0u32;
    let mut ecef_min = DVec3::splat(f64::INFINITY);
    let mut ecef_max = DVec3::splat(f64::NEG_INFINITY);
    let mut any_mesh_bounds = false;

    for inst in &mesh_instances {
        let m_ecef = gltf_to_ecef_prefix * inst.world_matrix;
        if let Some(info) = mesh_bounds_map.get(inst.mesh_index) {
            total_vertices += info.vertex_count;
            total_primitives += info.primitive_count;
            if let Some((bmin, bmax)) = info.position_bounds {
                any_mesh_bounds = true;
                for corner in aabb_corners(bmin, bmax) {
                    let p = m_ecef.transform_point3(corner);
                    ecef_min = ecef_min.min(p);
                    ecef_max = ecef_max.max(p);
                }
            }
        }
    }

    let ecef_center = if any_mesh_bounds {
        Ecef::from_dvec3(0.5 * (ecef_min + ecef_max))
    } else {
        Ecef::from_dvec3(gltf_to_ecef_prefix.transform_point3(DVec3::ZERO))
    };

    let local_from_ecef = frame.local_affine_from_ecef(ecef_center);
    let mut local_min = DVec3::splat(f64::INFINITY);
    let mut local_max = DVec3::splat(f64::NEG_INFINITY);
    let mut new_nodes = Vec::with_capacity(mesh_instances.len());
    let mut root_indices = Vec::with_capacity(mesh_instances.len());

    for (out_idx, inst) in mesh_instances.iter().enumerate() {
        let m_ecef = gltf_to_ecef_prefix * inst.world_matrix;
        let m_local_zup = local_from_ecef * m_ecef;
        let m_gltf_yup_out = zup_to_yup * m_local_zup;

        let mut tight_vertex_bounds = false;
        if let Some(bin) = parsed.bin_chunk
            && !uses_draco
            && let Some((vmin, vmax)) =
                compute_transformed_vertex_bounds(&parsed.json, bin, inst.mesh_index, m_local_zup)
        {
            local_min = local_min.min(vmin);
            local_max = local_max.max(vmax);
            tight_vertex_bounds = true;
        }
        if !tight_vertex_bounds
            && let Some(info) = mesh_bounds_map.get(inst.mesh_index)
            && let Some((bmin, bmax)) = info.position_bounds
        {
            for corner in aabb_corners(bmin, bmax) {
                let p = m_local_zup.transform_point3(corner);
                local_min = local_min.min(p);
                local_max = local_max.max(p);
            }
        }

        let mut node_obj = Map::new();
        if let Some(name) = &inst.name {
            node_obj.insert("name".to_owned(), Value::String(name.clone()));
        }
        node_obj.insert("mesh".to_owned(), json!(inst.mesh_index));
        let cols: Vec<Value> = m_gltf_yup_out
            .to_cols_array()
            .into_iter()
            .map(|v| json!(v))
            .collect();
        node_obj.insert("matrix".to_owned(), Value::Array(cols));
        new_nodes.push(Value::Object(node_obj));
        root_indices.push(json!(out_idx));
    }

    if !any_mesh_bounds {
        let p = frame.ecef_to_local(ecef_center).as_dvec3();
        local_min = p;
        local_max = p;
    }

    if let Some(root_map) = parsed.json.as_object_mut() {
        root_map.insert("nodes".to_owned(), Value::Array(new_nodes));
        root_map.insert("scene".to_owned(), json!(0));
        root_map.insert(
            "scenes".to_owned(),
            json!([{ "name": "GibraltarLocalUTM", "nodes": root_indices }]),
        );
        strip_cesium_rtc(root_map);
    }

    let glb_bytes = encode_glb(&parsed.json, parsed.bin_chunk)?;
    let local_bounds = LocalBounds {
        min_x: local_min.x,
        min_y: local_min.y,
        min_z: local_min.z,
        max_x: local_max.x,
        max_y: local_max.y,
        max_z: local_max.z,
    };

    Ok(TransformGlbOutcome {
        glb_bytes,
        local_bounds,
        uses_draco,
        had_cesium_rtc,
        vertex_count: total_vertices,
        primitive_count: total_primitives,
    })
}

pub fn write_glb_file(path: &Path, bytes: &[u8]) -> SpatialResult<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| SpatialError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    std::fs::write(path, bytes).map_err(|source| SpatialError::Io {
        path: path.to_path_buf(),
        source,
    })
}

pub(crate) fn encode_glb_chunks(
    json_val: &Value,
    bin_chunk: Option<&[u8]>,
) -> SpatialResult<Vec<u8>> {
    encode_glb(json_val, bin_chunk)
}

pub(crate) fn gltf_up_to_zup_matrix(axis: GltfUpAxis) -> DMat4 {
    match axis {
        GltfUpAxis::Y => DMat4::from_cols_array(&[
            1.0, 0.0, 0.0, 0.0, //
            0.0, 0.0, 1.0, 0.0, //
            0.0, -1.0, 0.0, 0.0, //
            0.0, 0.0, 0.0, 1.0,
        ]),
        GltfUpAxis::Z => DMat4::IDENTITY,
        GltfUpAxis::X => DMat4::from_cols_array(&[
            0.0, 0.0, 1.0, 0.0, //
            0.0, 1.0, 0.0, 0.0, //
            -1.0, 0.0, 0.0, 0.0, //
            0.0, 0.0, 0.0, 1.0,
        ]),
    }
}

fn up_to_zup_inv_y() -> DMat4 {
    DMat4::from_cols_array(&[
        1.0, 0.0, 0.0, 0.0, //
        0.0, 0.0, -1.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 0.0, 1.0,
    ])
}
