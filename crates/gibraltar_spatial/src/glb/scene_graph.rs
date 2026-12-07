//! glTF scene-graph traversal, `CESIUM_RTC` extension extraction, and vertex AABB inspection.

use glam::{DMat4, DQuat, DVec3};
use serde_json::{Map, Value};

use crate::error::SpatialResult;

pub(crate) struct MeshInstance {
    pub(crate) mesh_index: usize,
    pub(crate) name: Option<String>,
    pub(crate) world_matrix: DMat4,
}

pub(crate) struct MeshAccessorInfo {
    pub(crate) position_bounds: Option<(DVec3, DVec3)>,
    pub(crate) vertex_count: u64,
    pub(crate) primitive_count: u32,
}

pub(crate) fn has_extension(json: &Value, ext_name: &str) -> bool {
    for key in ["extensionsUsed", "extensionsRequired"] {
        if let Some(arr) = json.get(key).and_then(Value::as_array)
            && arr.iter().any(|v| v.as_str() == Some(ext_name))
        {
            return true;
        }
    }
    false
}

pub(crate) fn extract_cesium_rtc(json: &Value) -> Option<DVec3> {
    let arr = json
        .get("extensions")?
        .get("CESIUM_RTC")?
        .get("center")?
        .as_array()?;
    if arr.len() == 3 {
        Some(DVec3::new(
            arr[0].as_f64()?,
            arr[1].as_f64()?,
            arr[2].as_f64()?,
        ))
    } else {
        None
    }
}

pub(crate) fn strip_cesium_rtc(root: &mut Map<String, Value>) {
    if let Some(Value::Object(exts)) = root.get_mut("extensions") {
        exts.remove("CESIUM_RTC");
        if exts.is_empty() {
            root.remove("extensions");
        }
    }
    for key in ["extensionsUsed", "extensionsRequired"] {
        if let Some(Value::Array(arr)) = root.get_mut(key) {
            arr.retain(|v| v.as_str() != Some("CESIUM_RTC"));
        }
    }
}

pub(crate) fn collect_mesh_instances(json: &Value) -> SpatialResult<Vec<MeshInstance>> {
    let nodes = json
        .get("nodes")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    if nodes.is_empty() {
        let mesh_count = json
            .get("meshes")
            .and_then(Value::as_array)
            .map(Vec::len)
            .unwrap_or(0);
        return Ok((0..mesh_count)
            .map(|idx| MeshInstance {
                mesh_index: idx,
                name: None,
                world_matrix: DMat4::IDENTITY,
            })
            .collect());
    }

    let scene_idx = json.get("scene").and_then(Value::as_u64).unwrap_or(0) as usize;
    let roots: Vec<usize> = json
        .get("scenes")
        .and_then(Value::as_array)
        .and_then(|scenes| scenes.get(scene_idx))
        .and_then(|s| s.get("nodes"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_u64().map(|u| u as usize))
                .collect()
        })
        .unwrap_or_else(|| (0..nodes.len()).collect());

    let mut out = Vec::new();
    for root_idx in roots {
        visit_node(nodes, root_idx, DMat4::IDENTITY, &mut out, 0);
    }
    Ok(out)
}

fn visit_node(
    nodes: &[Value],
    idx: usize,
    parent_mat: DMat4,
    out: &mut Vec<MeshInstance>,
    depth: usize,
) {
    if depth > 64 {
        return;
    }
    let Some(node) = nodes.get(idx) else {
        return;
    };
    let local_mat = parse_node_matrix(node);
    let world_mat = parent_mat * local_mat;

    if let Some(mesh_idx) = node.get("mesh").and_then(Value::as_u64) {
        out.push(MeshInstance {
            mesh_index: mesh_idx as usize,
            name: node.get("name").and_then(Value::as_str).map(str::to_owned),
            world_matrix: world_mat,
        });
    }

    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for child in children {
            if let Some(c_idx) = child.as_u64() {
                visit_node(nodes, c_idx as usize, world_mat, out, depth + 1);
            }
        }
    }
}

fn parse_node_matrix(node: &Value) -> DMat4 {
    if let Some(arr) = node.get("matrix").and_then(Value::as_array)
        && arr.len() == 16
    {
        let mut cols = [0.0f64; 16];
        let mut ok = true;
        for (i, v) in arr.iter().enumerate() {
            if let Some(f) = v.as_f64() {
                cols[i] = f;
            } else {
                ok = false;
                break;
            }
        }
        if ok {
            return DMat4::from_cols_array(&cols);
        }
    }

    let t = node
        .get("translation")
        .and_then(Value::as_array)
        .and_then(|a| {
            if a.len() == 3 {
                Some(DVec3::new(a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?))
            } else {
                None
            }
        })
        .unwrap_or(DVec3::ZERO);

    let r = node
        .get("rotation")
        .and_then(Value::as_array)
        .and_then(|a| {
            if a.len() == 4 {
                Some(
                    DQuat::from_xyzw(
                        a[0].as_f64()?,
                        a[1].as_f64()?,
                        a[2].as_f64()?,
                        a[3].as_f64()?,
                    )
                    .normalize(),
                )
            } else {
                None
            }
        })
        .unwrap_or(DQuat::IDENTITY);

    let s = node
        .get("scale")
        .and_then(Value::as_array)
        .and_then(|a| {
            if a.len() == 3 {
                Some(DVec3::new(a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?))
            } else {
                None
            }
        })
        .unwrap_or(DVec3::ONE);

    DMat4::from_scale_rotation_translation(s, r, t)
}

pub(crate) fn extract_mesh_local_bounds(json: &Value) -> Vec<MeshAccessorInfo> {
    let accessors = json
        .get("accessors")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let meshes = json
        .get("meshes")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    meshes
        .iter()
        .map(|mesh| {
            let mut bmin = DVec3::splat(f64::INFINITY);
            let mut bmax = DVec3::splat(f64::NEG_INFINITY);
            let mut has_bounds = false;
            let mut vertex_count = 0u64;
            let mut primitive_count = 0u32;

            if let Some(prims) = mesh.get("primitives").and_then(Value::as_array) {
                for prim in prims {
                    primitive_count += 1;
                    if let Some(pos_idx) = prim
                        .get("attributes")
                        .and_then(|a| a.get("POSITION"))
                        .and_then(Value::as_u64)
                        && let Some(acc) = accessors.get(pos_idx as usize)
                    {
                        vertex_count += acc.get("count").and_then(Value::as_u64).unwrap_or(0);
                        if let (Some(min_a), Some(max_a)) = (
                            acc.get("min").and_then(Value::as_array),
                            acc.get("max").and_then(Value::as_array),
                        ) && min_a.len() == 3
                            && max_a.len() == 3
                            && let (Some(x0), Some(y0), Some(z0), Some(x1), Some(y1), Some(z1)) = (
                                min_a[0].as_f64(),
                                min_a[1].as_f64(),
                                min_a[2].as_f64(),
                                max_a[0].as_f64(),
                                max_a[1].as_f64(),
                                max_a[2].as_f64(),
                            )
                        {
                            has_bounds = true;
                            bmin = bmin.min(DVec3::new(x0, y0, z0));
                            bmax = bmax.max(DVec3::new(x1, y1, z1));
                        }
                    }
                }
            }

            MeshAccessorInfo {
                position_bounds: has_bounds.then_some((bmin, bmax)),
                vertex_count,
                primitive_count,
            }
        })
        .collect()
}

pub(crate) fn aabb_corners(min: DVec3, max: DVec3) -> [DVec3; 8] {
    [
        DVec3::new(min.x, min.y, min.z),
        DVec3::new(max.x, min.y, min.z),
        DVec3::new(min.x, max.y, min.z),
        DVec3::new(max.x, max.y, min.z),
        DVec3::new(min.x, min.y, max.z),
        DVec3::new(max.x, min.y, max.z),
        DVec3::new(min.x, max.y, max.z),
        DVec3::new(max.x, max.y, max.z),
    ]
}

/// Computes exact transformed local AABB directly from uncompressed `f32` `VEC3` `POSITION`
/// buffers so tilted ECEF bounding boxes do not inflate `min_z`/`max_z`.
pub(crate) fn compute_transformed_vertex_bounds(
    json: &Value,
    bin: &[u8],
    mesh_index: usize,
    m_local_zup: DMat4,
) -> Option<(DVec3, DVec3)> {
    let mesh = json.get("meshes")?.as_array()?.get(mesh_index)?;
    let prims = mesh.get("primitives")?.as_array()?;
    let accessors = json.get("accessors")?.as_array()?;
    let buffer_views = json.get("bufferViews")?.as_array()?;

    let mut vmin = DVec3::splat(f64::INFINITY);
    let mut vmax = DVec3::splat(f64::NEG_INFINITY);
    let mut found = false;

    for prim in prims {
        let Some(pos_idx) = prim
            .get("attributes")
            .and_then(|a| a.get("POSITION"))
            .and_then(Value::as_u64)
        else {
            continue;
        };
        let Some(acc) = accessors.get(pos_idx as usize) else {
            continue;
        };
        if acc.get("componentType").and_then(Value::as_u64) != Some(5126)
            || acc.get("type").and_then(Value::as_str) != Some("VEC3")
        {
            continue;
        }
        let Some(bv_idx) = acc.get("bufferView").and_then(Value::as_u64) else {
            continue;
        };
        let Some(bv) = buffer_views.get(bv_idx as usize) else {
            continue;
        };
        let count = acc.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
        let bv_offset = bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let acc_offset = acc.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let stride = bv
            .get("byteStride")
            .and_then(Value::as_u64)
            .map(|s| s as usize)
            .unwrap_or(12);
        if stride < 12 {
            continue;
        }
        let base = bv_offset + acc_offset;
        for i in 0..count {
            let off = base + i * stride;
            if off + 12 > bin.len() {
                break;
            }
            let x = f32::from_le_bytes([bin[off], bin[off + 1], bin[off + 2], bin[off + 3]]) as f64;
            let y =
                f32::from_le_bytes([bin[off + 4], bin[off + 5], bin[off + 6], bin[off + 7]]) as f64;
            let z = f32::from_le_bytes([bin[off + 8], bin[off + 9], bin[off + 10], bin[off + 11]])
                as f64;
            let p = m_local_zup.transform_point3(DVec3::new(x, y, z));
            vmin = vmin.min(p);
            vmax = vmax.max(p);
            found = true;
        }
    }

    found.then_some((vmin, vmax))
}
