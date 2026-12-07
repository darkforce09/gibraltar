//! Textured mesh welding and rectangular-slot JPEG atlas `.glb` encoder for clipped geometry.

use std::collections::HashMap;
use std::io::Cursor;

use gibraltar_core::coords::LocalBounds;
use glam::DVec3;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{FilterType, overlay, resize};
use image::{Rgb, RgbImage};
use serde_json::{Value, json};

use crate::clip::polygon::ClipVertex;
use crate::error::{SpatialError, SpatialResult};
use crate::glb::encode_glb_chunks;
use crate::merge::{DEFAULT_ATLAS_MAX_PX, compute_atlas_layout};
use crate::tile_mesh::DecodedPrimitive;

type AtlasSlotTransform = (f64, f64, f64, f64);

/// Reusable primitive bucket passed into `encode_textured_mesh_glb`.
pub struct TexturedTriBucket<'a> {
    pub triangles: Vec<[ClipVertex; 3]>,
    pub source_prim: &'a DecodedPrimitive,
}

/// Output stats of a packed textured `.glb` mesh.
#[derive(Debug, Clone)]
pub struct PackedMeshGlb {
    pub glb_bytes: Vec<u8>,
    pub vertex_count: u64,
    pub triangle_count: u64,
    pub atlas_width: u32,
    pub atlas_height: u32,
    pub local_bounds: LocalBounds,
}

/// Packs one or more clipped triangle buckets into a single-material, welded glTF 2.0 `.glb`
/// preserving native Google `256x512` texture fidelity.
pub fn encode_textured_mesh_glb(
    name: &str,
    buckets: &[TexturedTriBucket<'_>],
    node_translation_zup: [f64; 3],
    atlas_max_px: u32,
) -> SpatialResult<PackedMeshGlb> {
    let single_raw_jpeg = if buckets.len() == 1 {
        buckets[0]
            .source_prim
            .raw_image_bytes
            .as_ref()
            .filter(|b| !b.is_empty())
            .map(|b| {
                let dims = buckets[0]
                    .source_prim
                    .decoded_image()
                    .map(|im| (im.width(), im.height()))
                    .unwrap_or((256, 512));
                (b.clone(), dims.0, dims.1)
            })
    } else {
        None
    };

    let (atlas_w, atlas_h, jpeg_buf, slot_transforms): (
        u32,
        u32,
        Vec<u8>,
        Vec<AtlasSlotTransform>,
    ) = if let Some((raw_bytes, w, h)) = single_raw_jpeg {
        (w, h, raw_bytes, vec![(0.0, 0.0, 1.0, 1.0)])
    } else {
        let (grid_cols, _grid_rows, slot_w, slot_h, aw, ah) = compute_atlas_layout(
            buckets.len(),
            atlas_max_px.max(DEFAULT_ATLAS_MAX_PX.min(atlas_max_px)),
        );
        let mut atlas = RgbImage::from_pixel(aw, ah, Rgb([136, 136, 136]));
        let awf = aw as f64;
        let ahf = ah as f64;
        let inset = 0.5_f64;
        let mut xforms = Vec::with_capacity(buckets.len());

        for (slot_idx, bucket) in buckets.iter().enumerate() {
            let col = (slot_idx as u32) % grid_cols;
            let row = (slot_idx as u32) / grid_cols;
            let px_x = col * slot_w;
            let px_y = row * slot_h;

            let (placed_w, placed_h) = if let Some(img) = bucket.source_prim.decoded_image() {
                let (iw, ih) = (img.width(), img.height());
                if iw <= slot_w && ih <= slot_h {
                    overlay(&mut atlas, img, i64::from(px_x), i64::from(px_y));
                    (iw, ih)
                } else {
                    let tw = iw.min(slot_w);
                    let th = ih.min(slot_h);
                    let resized = resize(img, tw, th, FilterType::Triangle);
                    overlay(&mut atlas, &resized, i64::from(px_x), i64::from(px_y));
                    (tw, th)
                }
            } else {
                (slot_w, slot_h)
            };

            let usable_w = (placed_w as f64 - 2.0 * inset).max(1.0);
            let usable_h = (placed_h as f64 - 2.0 * inset).max(1.0);
            let u0 = (px_x as f64 + inset) / awf;
            let v0 = (px_y as f64 + inset) / ahf;
            let us = usable_w / awf;
            let vs = usable_h / ahf;
            xforms.push((u0, v0, us, vs));
        }

        let mut encoded = Vec::with_capacity(128 * 1024);
        {
            let mut enc = JpegEncoder::new_with_quality(Cursor::new(&mut encoded), 92);
            enc.encode_image(&atlas)
                .map_err(|e| SpatialError::InvalidBinary {
                    reason: format!("JPEG atlas encoding failed for `{name}`: {e}"),
                })?;
        }
        (aw, ah, encoded, xforms)
    };

    let mut positions_yup: Vec<[f32; 3]> = Vec::new();
    let mut uvs_out: Vec<[f32; 2]> = Vec::new();
    let mut indices_out: Vec<u32> = Vec::new();
    let mut local_min = DVec3::splat(f64::INFINITY);
    let mut local_max = DVec3::splat(f64::NEG_INFINITY);
    let mut yup_min = DVec3::splat(f64::INFINITY);
    let mut yup_max = DVec3::splat(f64::NEG_INFINITY);

    for (slot_idx, bucket) in buckets.iter().enumerate() {
        let (u0, v0, us, vs) = slot_transforms[slot_idx];
        let mut weld_map: HashMap<[i64; 5], u32> =
            HashMap::with_capacity(bucket.triangles.len() * 2);

        for tri in &bucket.triangles {
            let mut tri_idx = [0u32; 3];
            for (k, v) in tri.iter().enumerate() {
                let u_atlas = (u0 + (v.u as f64).clamp(0.0, 1.0) * us) as f32;
                let v_atlas = (v0 + (v.v as f64).clamp(0.0, 1.0) * vs) as f32;
                let key = [
                    (v.x * 2000.0).round() as i64,
                    (v.y * 2000.0).round() as i64,
                    (v.z * 2000.0).round() as i64,
                    (u_atlas as f64 * 100_000.0).round() as i64,
                    (v_atlas as f64 * 100_000.0).round() as i64,
                ];
                let vid = *weld_map.entry(key).or_insert_with(|| {
                    let next_id = positions_yup.len() as u32;
                    let lz_pt = DVec3::new(v.x, v.y, v.z);
                    local_min = local_min.min(lz_pt);
                    local_max = local_max.max(lz_pt);

                    let y_pt = DVec3::new(v.x, v.z, -v.y);
                    yup_min = yup_min.min(y_pt);
                    yup_max = yup_max.max(y_pt);

                    positions_yup.push([y_pt.x as f32, y_pt.y as f32, y_pt.z as f32]);
                    uvs_out.push([u_atlas, v_atlas]);
                    next_id
                });
                tri_idx[k] = vid;
            }
            if tri_idx[0] != tri_idx[1] && tri_idx[1] != tri_idx[2] && tri_idx[0] != tri_idx[2] {
                indices_out.extend_from_slice(&tri_idx);
            }
        }
    }

    let triangle_count = (indices_out.len() / 3) as u64;
    let vertex_count = positions_yup.len() as u64;

    let mut pos_bytes = Vec::with_capacity(positions_yup.len() * 12);
    for p in &positions_yup {
        pos_bytes.extend_from_slice(&p[0].to_le_bytes());
        pos_bytes.extend_from_slice(&p[1].to_le_bytes());
        pos_bytes.extend_from_slice(&p[2].to_le_bytes());
    }
    let mut uv_bytes = Vec::with_capacity(uvs_out.len() * 8);
    for uv in &uvs_out {
        uv_bytes.extend_from_slice(&uv[0].to_le_bytes());
        uv_bytes.extend_from_slice(&uv[1].to_le_bytes());
    }
    let mut idx_bytes = Vec::with_capacity(indices_out.len() * 4);
    for &idx in &indices_out {
        idx_bytes.extend_from_slice(&idx.to_le_bytes());
    }

    let mut out_bin = Vec::with_capacity(
        idx_bytes.len() + pos_bytes.len() + uv_bytes.len() + jpeg_buf.len() + 32,
    );
    let mut out_bvs: Vec<Value> = Vec::with_capacity(4);
    let bv_idx = push_bv(&mut out_bin, &mut out_bvs, &idx_bytes, Some(34963));
    let bv_pos = push_bv(&mut out_bin, &mut out_bvs, &pos_bytes, Some(34962));
    let bv_uv = push_bv(&mut out_bin, &mut out_bvs, &uv_bytes, Some(34962));
    let bv_img = push_bv(&mut out_bin, &mut out_bvs, &jpeg_buf, None);

    let tx_yup = [
        node_translation_zup[0],
        node_translation_zup[2],
        -node_translation_zup[1],
    ];

    let mut node_obj = serde_json::Map::new();
    node_obj.insert("name".to_owned(), json!(name));
    node_obj.insert("mesh".to_owned(), json!(0));
    if tx_yup[0].abs() > 1e-9 || tx_yup[1].abs() > 1e-9 || tx_yup[2].abs() > 1e-9 {
        node_obj.insert("translation".to_owned(), json!(tx_yup));
    }

    let pmin_out = if yup_min.x.is_finite() {
        [yup_min.x as f32, yup_min.y as f32, yup_min.z as f32]
    } else {
        [0.0, 0.0, 0.0]
    };
    let pmax_out = if yup_max.x.is_finite() {
        [yup_max.x as f32, yup_max.y as f32, yup_max.z as f32]
    } else {
        [0.0, 0.0, 0.0]
    };

    let root = json!({
        "asset": {
            "version": "2.0",
            "generator": "gibraltar_spatial::phase3_clip",
            "copyright": "Google"
        },
        "extensionsUsed": ["KHR_materials_unlit"],
        "extensionsRequired": ["KHR_materials_unlit"],
        "scene": 0,
        "scenes": [{ "name": name, "nodes": [0] }],
        "nodes": [Value::Object(node_obj)],
        "meshes": [{
            "name": name,
            "primitives": [{
                "attributes": { "POSITION": 1, "TEXCOORD_0": 2 },
                "indices": 0,
                "material": 0,
                "mode": 4
            }]
        }],
        "buffers": [{ "byteLength": out_bin.len() }],
        "bufferViews": out_bvs,
        "accessors": [
            {
                "bufferView": bv_idx,
                "componentType": 5125,
                "count": indices_out.len(),
                "type": "SCALAR"
            },
            {
                "bufferView": bv_pos,
                "componentType": 5126,
                "count": positions_yup.len(),
                "type": "VEC3",
                "min": pmin_out,
                "max": pmax_out
            },
            {
                "bufferView": bv_uv,
                "componentType": 5126,
                "count": uvs_out.len(),
                "type": "VEC2"
            }
        ],
        "samplers": [{ "wrapS": 33071, "wrapT": 33071 }],
        "images": [{ "mimeType": "image/jpeg", "bufferView": bv_img }],
        "textures": [{ "sampler": 0, "source": 0 }],
        "materials": [{
            "name": format!("Mat_{name}"),
            "pbrMetallicRoughness": {
                "baseColorTexture": { "index": 0 },
                "metallicFactor": 0.0,
                "roughnessFactor": 1.0
            },
            "extensions": { "KHR_materials_unlit": {} }
        }]
    });

    let glb_bytes = encode_glb_chunks(&root, Some(&out_bin))?;
    let local_bounds = if local_min.x.is_finite() {
        LocalBounds {
            min_x: local_min.x,
            min_y: local_min.y,
            min_z: local_min.z,
            max_x: local_max.x,
            max_y: local_max.y,
            max_z: local_max.z,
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

    Ok(PackedMeshGlb {
        glb_bytes,
        vertex_count,
        triangle_count,
        atlas_width: atlas_w,
        atlas_height: atlas_h,
        local_bounds,
    })
}

fn push_bv(out_bin: &mut Vec<u8>, bvs: &mut Vec<Value>, data: &[u8], target: Option<u32>) -> usize {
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
