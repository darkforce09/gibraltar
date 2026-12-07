//! Unit tests for synthetic ECEF-to-local-UTM GLB transformation roundtrips.

use gibraltar_core::LocalPoint;
use gibraltar_core::coords::CoordinateFrame;
use gibraltar_core::ecs::GltfUpAxis;
use glam::{DMat4, DVec3};
use serde_json::json;

use super::container::{encode_glb, parse_glb};
use super::{gltf_up_to_zup_matrix, transform_tile_glb_to_local_utm};

#[test]
fn synthetic_glb_transforms_ecef_to_exact_gibraltar_local_utm() {
    let frame = CoordinateFrame::default();
    let target_local = LocalPoint::new(18_700.0, 8_400.0, 250.0);
    let ecef = frame.local_to_ecef(target_local);

    let gltf_json = json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{
            "name": "rock_patch",
            "mesh": 0,
            "translation": [ecef.x, ecef.z, -ecef.y]
        }],
        "meshes": [{
            "primitives": [{
                "attributes": { "POSITION": 0 }
            }]
        }],
        "accessors": [{
            "componentType": 5126,
            "count": 8,
            "type": "VEC3",
            "min": [-5.0, -5.0, -5.0],
            "max": [5.0, 5.0, 5.0]
        }]
    });

    let raw_glb = encode_glb(&gltf_json, Some(&[0u8; 16])).expect("encode raw glb");
    let outcome = transform_tile_glb_to_local_utm(&raw_glb, &frame, DMat4::IDENTITY, GltfUpAxis::Y)
        .expect("transform glb");

    let center = outcome.local_bounds.center();
    assert!((center.x - target_local.x).abs() < 0.01, "x={}", center.x);
    assert!((center.y - target_local.y).abs() < 0.01, "y={}", center.y);
    assert!((center.z - target_local.z).abs() < 0.01, "z={}", center.z);

    let reparsed = parse_glb(&outcome.glb_bytes).expect("reparse output glb");
    let mat_arr = reparsed.json["nodes"][0]["matrix"]
        .as_array()
        .expect("node matrix");
    let mut cols = [0.0f64; 16];
    for (i, v) in mat_arr.iter().enumerate() {
        cols[i] = v.as_f64().expect("f64 matrix entry");
    }
    let m_out_yup = DMat4::from_cols_array(&cols);
    let blender_pos = gltf_up_to_zup_matrix(GltfUpAxis::Y)
        .transform_point3(m_out_yup.transform_point3(DVec3::ZERO));
    assert!((blender_pos.x - target_local.x).abs() < 0.01);
    assert!((blender_pos.y - target_local.y).abs() < 0.01);
    assert!((blender_pos.z - target_local.z).abs() < 0.01);
}
