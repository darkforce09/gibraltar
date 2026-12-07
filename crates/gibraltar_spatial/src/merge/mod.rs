//! Single-atlas spatial chunk merger for crisp, low-RAM Blender import of aligned 3D tiles.

mod extract;

#[cfg(test)]
mod tests;

use std::io::Cursor;
use std::path::{Path, PathBuf};

use gibraltar_core::coords::LocalBounds;
use glam::{DMat4, DVec3};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{FilterType, overlay, resize};
use image::{Rgb, RgbImage};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::{SpatialError, SpatialResult};
use crate::glb::encode_glb_chunks;
use extract::{
    bv_slice, extract_indices_u32, extract_positions_chunk_yup, extract_uvs, first_node_matrix,
    split_glb,
};

/// Native Google Photorealistic 3D Tiles slot grid for a 4096x4096 atlas:
/// 16 columns x 8 rows of 256x512 px = 128 lossless native slots per atlas.
pub const DEFAULT_MAX_TILES_PER_ATLAS: usize = 128;
pub const DEFAULT_ATLAS_MAX_PX: u32 = 4096;

/// Metadata for a merged, single-atlas spatial chunk `.glb` optimized for crisp low-RAM Blender import.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MergedChunkEntry {
    pub chunk_id: String,
    pub sub_tile_bucket: String,
    pub chunk_glb_path: String,
    pub tile_count: usize,
    pub vertex_count: u64,
    pub byte_len: u64,
    #[serde(default)]
    pub atlas_px: u32,
    #[serde(default)]
    pub atlas_width: u32,
    #[serde(default)]
    pub atlas_height: u32,
    pub local_bounds: LocalBounds,
}

struct ExtractedPrimitive {
    positions_yup: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
    image: Option<RgbImage>,
}

/// Computes rectangular `(cols, rows, slot_w, slot_h, atlas_w, atlas_h)` for `n_prims` primitives
/// inside an `atlas_max_px x atlas_max_px` budget, preserving Google's native `1:2` (`256x512`)
/// aspect ratio while shrinking tightly for sparse coastal chunks to avoid wasting VRAM.
pub fn compute_atlas_layout(n_prims: usize, atlas_max_px: u32) -> (u32, u32, u32, u32, u32, u32) {
    let n = n_prims.max(1) as u32;
    let base_slot_w = (atlas_max_px / 16).max(32);
    let base_slot_h = (atlas_max_px / 8).max(64);

    if n <= 128 {
        let cols = ((n as f64) * (base_slot_h as f64 / base_slot_w as f64))
            .sqrt()
            .ceil()
            .clamp(1.0, 16.0) as u32;
        let rows = n.div_ceil(cols).min(8);
        let cols = n.div_ceil(rows).max(cols).min(16);
        let atlas_w = cols * base_slot_w;
        let atlas_h = rows * base_slot_h;
        return (cols, rows, base_slot_w, base_slot_h, atlas_w, atlas_h);
    }

    let cols = ((n as f64) * 2.0).sqrt().ceil().max(1.0) as u32;
    let rows = n.div_ceil(cols).max(1);
    let slot_w = (atlas_max_px / cols).max(16);
    let slot_h = (atlas_max_px / rows).max(32);
    (cols, rows, slot_w, slot_h, cols * slot_w, rows * slot_h)
}

/// Merges a batch of already-aligned local-UTM `.glb` tiles into one single-mesh, single-primitive,
/// single-material `.glb` with tile textures packed into a rectangular-slot JPEG atlas.
pub fn merge_aligned_glbs_to_chunk(
    chunk_id: &str,
    sub_tile_bucket: &str,
    aligned_paths: &[PathBuf],
    out_path: &Path,
    atlas_max_px: u32,
) -> SpatialResult<Option<MergedChunkEntry>> {
    if aligned_paths.is_empty() {
        return Ok(None);
    }

    struct LoadedTile {
        json: Value,
        bin: Vec<u8>,
        node_mat: DMat4,
    }

    let mut loaded = Vec::with_capacity(aligned_paths.len());
    let mut yup_min = DVec3::splat(f64::INFINITY);
    let mut yup_max = DVec3::splat(f64::NEG_INFINITY);

    for path in aligned_paths {
        let bytes = std::fs::read(path).map_err(|source| SpatialError::Io {
            path: path.clone(),
            source,
        })?;
        let (json, bin) = split_glb(&bytes)?;
        let node_mat = first_node_matrix(&json);
        let origin = node_mat.transform_point3(DVec3::ZERO);
        yup_min = yup_min.min(origin);
        yup_max = yup_max.max(origin);
        loaded.push(LoadedTile {
            json,
            bin,
            node_mat,
        });
    }

    let chunk_center_yup = 0.5 * (yup_min + yup_max);

    let mut local_min = DVec3::splat(f64::INFINITY);
    let mut local_max = DVec3::splat(f64::NEG_INFINITY);
    let mut extracted: Vec<ExtractedPrimitive> = Vec::with_capacity(loaded.len());

    for tile in &loaded {
        let accessors = tile
            .json
            .get("accessors")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let buffer_views = tile
            .json
            .get("bufferViews")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let meshes = tile
            .json
            .get("meshes")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let materials = tile
            .json
            .get("materials")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let textures = tile
            .json
            .get("textures")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let images = tile
            .json
            .get("images")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);

        for mesh in meshes {
            let Some(prims) = mesh.get("primitives").and_then(Value::as_array) else {
                continue;
            };
            for prim in prims {
                let Some(attrs) = prim.get("attributes").and_then(Value::as_object) else {
                    continue;
                };
                let Some(pos_acc_i) = attrs.get("POSITION").and_then(Value::as_u64) else {
                    continue;
                };
                let Some(pos_acc) = accessors.get(pos_acc_i as usize) else {
                    continue;
                };
                let Some((positions_yup, lmin, lmax)) = extract_positions_chunk_yup(
                    &tile.bin,
                    buffer_views,
                    pos_acc,
                    tile.node_mat,
                    chunk_center_yup,
                ) else {
                    continue;
                };

                local_min = local_min.min(lmin);
                local_max = local_max.max(lmax);

                let uvs = attrs
                    .get("TEXCOORD_0")
                    .and_then(Value::as_u64)
                    .and_then(|i| accessors.get(i as usize))
                    .and_then(|acc| extract_uvs(&tile.bin, buffer_views, acc))
                    .unwrap_or_else(|| vec![[0.5, 0.5]; positions_yup.len()]);

                let indices = prim
                    .get("indices")
                    .and_then(Value::as_u64)
                    .and_then(|i| accessors.get(i as usize))
                    .and_then(|acc| extract_indices_u32(&tile.bin, buffer_views, acc))
                    .unwrap_or_else(|| (0..positions_yup.len() as u32).collect());

                let decoded_img = prim
                    .get("material")
                    .and_then(Value::as_u64)
                    .and_then(|mi| materials.get(mi as usize))
                    .and_then(|mat| {
                        let ti = mat
                            .get("pbrMetallicRoughness")?
                            .get("baseColorTexture")?
                            .get("index")?
                            .as_u64()? as usize;
                        let si = textures.get(ti)?.get("source")?.as_u64()? as usize;
                        let bv_i = images.get(si)?.get("bufferView")?.as_u64()? as usize;
                        let slice = bv_slice(&tile.bin, buffer_views.get(bv_i)?)?;
                        image::load_from_memory(slice).ok().map(|im| im.to_rgb8())
                    });

                extracted.push(ExtractedPrimitive {
                    positions_yup,
                    uvs,
                    indices,
                    image: decoded_img,
                });
            }
        }
    }

    if extracted.is_empty() {
        return Ok(None);
    }

    let (grid_cols, _grid_rows, slot_w, slot_h, atlas_w, atlas_h) =
        compute_atlas_layout(extracted.len(), atlas_max_px);
    let mut atlas = RgbImage::from_pixel(atlas_w, atlas_h, Rgb([128, 128, 128]));

    let total_verts: usize = extracted.iter().map(|p| p.positions_yup.len()).sum();
    let total_indices: usize = extracted.iter().map(|p| p.indices.len()).sum();

    let mut pos_bytes: Vec<u8> = Vec::with_capacity(total_verts * 12);
    let mut uv_bytes: Vec<u8> = Vec::with_capacity(total_verts * 8);
    let mut idx_bytes: Vec<u8> = Vec::with_capacity(total_indices * 4);

    let mut pmin = DVec3::splat(f64::INFINITY);
    let mut pmax = DVec3::splat(f64::NEG_INFINITY);
    let mut vertex_base = 0u32;

    let atlas_wf = atlas_w as f64;
    let atlas_hf = atlas_h as f64;
    let inset = 0.5_f64;

    for (slot_idx, prim) in extracted.into_iter().enumerate() {
        let col = (slot_idx as u32) % grid_cols;
        let row = (slot_idx as u32) / grid_cols;
        let px_x = col * slot_w;
        let px_y = row * slot_h;

        let (placed_w, placed_h) = if let Some(img) = prim.image {
            let (iw, ih) = (img.width(), img.height());
            if iw <= slot_w && ih <= slot_h {
                overlay(&mut atlas, &img, i64::from(px_x), i64::from(px_y));
                (iw, ih)
            } else {
                let target_w = iw.min(slot_w);
                let target_h = ih.min(slot_h);
                let resized = resize(&img, target_w, target_h, FilterType::Triangle);
                overlay(&mut atlas, &resized, i64::from(px_x), i64::from(px_y));
                (target_w, target_h)
            }
        } else {
            (slot_w, slot_h)
        };

        let usable_w = (placed_w as f64 - 2.0 * inset).max(1.0);
        let usable_h = (placed_h as f64 - 2.0 * inset).max(1.0);
        let u0 = (px_x as f64 + inset) / atlas_wf;
        let v0 = (px_y as f64 + inset) / atlas_hf;
        let u_scale = usable_w / atlas_wf;
        let v_scale = usable_h / atlas_hf;

        for pos in &prim.positions_yup {
            let v = DVec3::new(pos[0] as f64, pos[1] as f64, pos[2] as f64);
            pmin = pmin.min(v);
            pmax = pmax.max(v);
            pos_bytes.extend_from_slice(&pos[0].to_le_bytes());
            pos_bytes.extend_from_slice(&pos[1].to_le_bytes());
            pos_bytes.extend_from_slice(&pos[2].to_le_bytes());
        }

        for uv in &prim.uvs {
            let u = (u0 + (uv[0] as f64).clamp(0.0, 1.0) * u_scale) as f32;
            let v = (v0 + (uv[1] as f64).clamp(0.0, 1.0) * v_scale) as f32;
            uv_bytes.extend_from_slice(&u.to_le_bytes());
            uv_bytes.extend_from_slice(&v.to_le_bytes());
        }

        for idx in &prim.indices {
            let shifted = vertex_base + *idx;
            idx_bytes.extend_from_slice(&shifted.to_le_bytes());
        }

        vertex_base += prim.positions_yup.len() as u32;
    }

    let mut jpeg_buf = Vec::with_capacity(1024 * 1024);
    {
        let mut enc = JpegEncoder::new_with_quality(Cursor::new(&mut jpeg_buf), 90);
        enc.encode_image(&atlas)
            .map_err(|e| SpatialError::InvalidBinary {
                reason: format!("JPEG atlas encoding failed for {chunk_id}: {e}"),
            })?;
    }

    let mut out_bin: Vec<u8> = Vec::with_capacity(
        idx_bytes.len() + pos_bytes.len() + uv_bytes.len() + jpeg_buf.len() + 32,
    );
    let mut out_buffer_views: Vec<Value> = Vec::with_capacity(4);

    let bv_idx = push_buffer_view(&mut out_bin, &mut out_buffer_views, &idx_bytes, Some(34963));
    let bv_pos = push_buffer_view(&mut out_bin, &mut out_buffer_views, &pos_bytes, Some(34962));
    let bv_uv = push_buffer_view(&mut out_bin, &mut out_buffer_views, &uv_bytes, Some(34962));
    let bv_img = push_buffer_view(&mut out_bin, &mut out_buffer_views, &jpeg_buf, None);

    let root = json!({
        "asset": {
            "version": "2.0",
            "generator": "gibraltar_spatial::merge_native_atlas",
            "copyright": "Google"
        },
        "extensionsUsed": ["KHR_materials_unlit"],
        "extensionsRequired": ["KHR_materials_unlit"],
        "scene": 0,
        "scenes": [{ "name": chunk_id, "nodes": [0] }],
        "nodes": [{
            "name": chunk_id,
            "mesh": 0,
            "translation": [chunk_center_yup.x, chunk_center_yup.y, chunk_center_yup.z]
        }],
        "meshes": [{
            "name": chunk_id,
            "primitives": [{
                "attributes": {
                    "POSITION": 1,
                    "TEXCOORD_0": 2
                },
                "indices": 0,
                "material": 0,
                "mode": 4
            }]
        }],
        "buffers": [{ "byteLength": out_bin.len() }],
        "bufferViews": out_buffer_views,
        "accessors": [
            {
                "bufferView": bv_idx,
                "componentType": 5125,
                "count": total_indices,
                "type": "SCALAR"
            },
            {
                "bufferView": bv_pos,
                "componentType": 5126,
                "count": total_verts,
                "type": "VEC3",
                "min": [pmin.x as f32, pmin.y as f32, pmin.z as f32],
                "max": [pmax.x as f32, pmax.y as f32, pmax.z as f32]
            },
            {
                "bufferView": bv_uv,
                "componentType": 5126,
                "count": total_verts,
                "type": "VEC2"
            }
        ],
        "samplers": [{ "wrapS": 33071, "wrapT": 33071 }],
        "images": [{ "mimeType": "image/jpeg", "bufferView": bv_img }],
        "textures": [{ "sampler": 0, "source": 0 }],
        "materials": [{
            "name": format!("Mat_{chunk_id}"),
            "pbrMetallicRoughness": {
                "baseColorTexture": { "index": 0 },
                "metallicFactor": 0.0,
                "roughnessFactor": 1.0
            },
            "extensions": { "KHR_materials_unlit": {} }
        }]
    });

    let glb_bytes = encode_glb_chunks(&root, Some(&out_bin))?;
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| SpatialError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    std::fs::write(out_path, &glb_bytes).map_err(|source| SpatialError::Io {
        path: out_path.to_path_buf(),
        source,
    })?;

    Ok(Some(MergedChunkEntry {
        chunk_id: chunk_id.to_owned(),
        sub_tile_bucket: sub_tile_bucket.to_owned(),
        chunk_glb_path: out_path.to_string_lossy().into_owned(),
        tile_count: aligned_paths.len(),
        vertex_count: total_verts as u64,
        byte_len: glb_bytes.len() as u64,
        atlas_px: atlas_w.max(atlas_h),
        atlas_width: atlas_w,
        atlas_height: atlas_h,
        local_bounds: LocalBounds {
            min_x: local_min.x,
            min_y: local_min.y,
            min_z: local_min.z,
            max_x: local_max.x,
            max_y: local_max.y,
            max_z: local_max.z,
        },
    }))
}

fn push_buffer_view(
    out_bin: &mut Vec<u8>,
    buffer_views: &mut Vec<Value>,
    data: &[u8],
    target: Option<u32>,
) -> usize {
    while !out_bin.len().is_multiple_of(4) {
        out_bin.push(0);
    }
    let byte_offset = out_bin.len();
    out_bin.extend_from_slice(data);
    let idx = buffer_views.len();
    let mut bv = serde_json::Map::new();
    bv.insert("buffer".to_owned(), json!(0));
    bv.insert("byteOffset".to_owned(), json!(byte_offset));
    bv.insert("byteLength".to_owned(), json!(data.len()));
    if let Some(t) = target {
        bv.insert("target".to_owned(), json!(t));
    }
    buffer_views.push(Value::Object(bv));
    idx
}
