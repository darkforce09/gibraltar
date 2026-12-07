//! Multi-material glTF 2.0 `.glb` serializer for stamped Stage 3 meshes and hinged door nodes.

use std::collections::BTreeMap;

use gibraltar_core::coords::LocalBounds;
use glam::DVec3;
use serde_json::{Value, json};

use crate::error::SpatialResult;
use crate::facade::stamp::primitives::{
    FacadeMat, HingedDoorNode, PrimBuf, push_bv, zup_to_yup_f32,
};
use crate::glb::encode_glb_chunks;

pub(crate) fn pack_facade_glb(
    gers_id: &str,
    main_prims: &BTreeMap<FacadeMat, PrimBuf>,
    door_nodes: &[HingedDoorNode],
) -> SpatialResult<(Vec<u8>, u64, u64, LocalBounds)> {
    let mut out_bin: Vec<u8> = Vec::with_capacity(256 * 1024);
    let mut buffer_views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let mut materials: Vec<Value> = Vec::new();
    let mut mat_index: BTreeMap<FacadeMat, usize> = BTreeMap::new();

    let mut get_or_add_mat = |m: FacadeMat| -> usize {
        if let Some(&idx) = mat_index.get(&m) {
            return idx;
        }
        let idx = materials.len();
        materials.push(json!({
            "name": m.name(),
            "doubleSided": false,
            "pbrMetallicRoughness": {
                "baseColorFactor": [1.0, 1.0, 1.0, 1.0],
                "metallicFactor": m.metallic(),
                "roughnessFactor": m.roughness(),
            }
        }));
        mat_index.insert(m, idx);
        idx
    };

    let mut total_tris = 0u64;
    let mut total_verts = 0u64;
    let mut lmin = DVec3::splat(f64::INFINITY);
    let mut lmax = DVec3::splat(f64::NEG_INFINITY);

    let mut append_prims = |map: &BTreeMap<FacadeMat, PrimBuf>, offset_zup: DVec3| -> Vec<Value> {
        let mut prim_vals = Vec::new();
        for (&mat, pg) in map {
            if pg.indices.is_empty() || pg.positions_yup.is_empty() {
                continue;
            }
            let mi = get_or_add_mat(mat);
            total_tris += (pg.indices.len() / 3) as u64;
            total_verts += pg.positions_yup.len() as u64;

            let mut pos_min = [f32::INFINITY; 3];
            let mut pos_max = [f32::NEG_INFINITY; 3];
            let mut pos_bytes = Vec::with_capacity(pg.positions_yup.len() * 12);
            for &p in &pg.positions_yup {
                let zup =
                    DVec3::new(f64::from(p[0]), -f64::from(p[2]), f64::from(p[1])) + offset_zup;
                lmin = lmin.min(zup);
                lmax = lmax.max(zup);
                for k in 0..3 {
                    pos_min[k] = pos_min[k].min(p[k]);
                    pos_max[k] = pos_max[k].max(p[k]);
                    pos_bytes.extend_from_slice(&p[k].to_le_bytes());
                }
            }
            let pos_bv = push_bv(&mut out_bin, &mut buffer_views, &pos_bytes, Some(34962));
            let pos_acc = accessors.len();
            accessors.push(json!({
                "bufferView": pos_bv,
                "componentType": 5126,
                "count": pg.positions_yup.len(),
                "type": "VEC3",
                "min": pos_min,
                "max": pos_max,
            }));

            let mut norm_bytes = Vec::with_capacity(pg.normals_yup.len() * 12);
            for &n in &pg.normals_yup {
                for v in n {
                    norm_bytes.extend_from_slice(&v.to_le_bytes());
                }
            }
            let norm_bv = push_bv(&mut out_bin, &mut buffer_views, &norm_bytes, Some(34962));
            let norm_acc = accessors.len();
            accessors.push(json!({
                "bufferView": norm_bv,
                "componentType": 5126,
                "count": pg.normals_yup.len(),
                "type": "VEC3",
            }));

            let mut uv_bytes = Vec::with_capacity(pg.uvs.len() * 8);
            for &uv in &pg.uvs {
                uv_bytes.extend_from_slice(&uv[0].to_le_bytes());
                uv_bytes.extend_from_slice(&uv[1].to_le_bytes());
            }
            let uv_bv = push_bv(&mut out_bin, &mut buffer_views, &uv_bytes, Some(34962));
            let uv_acc = accessors.len();
            accessors.push(json!({
                "bufferView": uv_bv,
                "componentType": 5126,
                "count": pg.uvs.len(),
                "type": "VEC2",
            }));

            let mut col_bytes = Vec::with_capacity(pg.colors_lin.len() * 16);
            for &c in &pg.colors_lin {
                for ch in c {
                    col_bytes.extend_from_slice(&ch.to_le_bytes());
                }
            }
            let col_bv = push_bv(&mut out_bin, &mut buffer_views, &col_bytes, Some(34962));
            let col_acc = accessors.len();
            accessors.push(json!({
                "bufferView": col_bv,
                "componentType": 5126,
                "count": pg.colors_lin.len(),
                "type": "VEC4",
            }));

            let mut idx_bytes = Vec::with_capacity(pg.indices.len() * 4);
            for &ix in &pg.indices {
                idx_bytes.extend_from_slice(&ix.to_le_bytes());
            }
            let idx_bv = push_bv(&mut out_bin, &mut buffer_views, &idx_bytes, Some(34963));
            let idx_acc = accessors.len();
            accessors.push(json!({
                "bufferView": idx_bv,
                "componentType": 5125,
                "count": pg.indices.len(),
                "type": "SCALAR",
            }));

            prim_vals.push(json!({
                "attributes": {
                    "POSITION": pos_acc,
                    "NORMAL": norm_acc,
                    "TEXCOORD_0": uv_acc,
                    "COLOR_0": col_acc,
                },
                "indices": idx_acc,
                "material": mi,
            }));
        }
        prim_vals
    };

    let main_prim_vals = append_prims(main_prims, DVec3::ZERO);
    let mut meshes = vec![json!({
        "name": format!("bldg_{gers_id}_facade"),
        "primitives": main_prim_vals,
    })];

    let mut nodes: Vec<Value> = Vec::new();
    let mut child_indices: Vec<usize> = Vec::new();

    for dn in door_nodes {
        let d_prims = append_prims(&dn.prims, dn.pivot_local_zup);
        if d_prims.is_empty() {
            continue;
        }
        let mesh_idx = meshes.len();
        meshes.push(json!({
            "name": dn.name,
            "primitives": d_prims,
        }));
        let node_idx = 1 + child_indices.len();
        child_indices.push(node_idx);
        let t_yup = zup_to_yup_f32(dn.pivot_local_zup);
        nodes.push(json!({
            "name": dn.name,
            "mesh": mesh_idx,
            "translation": t_yup,
        }));
    }

    let mut root_node = serde_json::Map::new();
    root_node.insert("name".to_owned(), json!(format!("bldg_{gers_id}_facade")));
    root_node.insert("mesh".to_owned(), json!(0));
    if !child_indices.is_empty() {
        root_node.insert("children".to_owned(), json!(child_indices));
    }
    let mut all_nodes = Vec::with_capacity(1 + nodes.len());
    all_nodes.push(Value::Object(root_node));
    all_nodes.extend(nodes);

    while !out_bin.len().is_multiple_of(4) {
        out_bin.push(0);
    }

    let gltf_json = json!({
        "asset": {
            "version": "2.0",
            "generator": "gibraltar-stage3-facade-stamper"
        },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": all_nodes,
        "meshes": meshes,
        "materials": materials,
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{ "byteLength": out_bin.len() }]
    });

    let glb_bytes = encode_glb_chunks(&gltf_json, Some(&out_bin))?;

    let bounds = if lmin.is_finite() && lmax.is_finite() {
        LocalBounds {
            min_x: lmin.x,
            min_y: lmin.y,
            min_z: lmin.z,
            max_x: lmax.x,
            max_y: lmax.y,
            max_z: lmax.z,
        }
    } else {
        LocalBounds {
            min_x: 0.0,
            min_y: 0.0,
            min_z: 0.0,
            max_x: 0.0,
            max_y: 0.0,
            max_z: 0.0,
        }
    };

    Ok((glb_bytes, total_tris, total_verts, bounds))
}
