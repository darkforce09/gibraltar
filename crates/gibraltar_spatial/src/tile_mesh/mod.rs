//! Uncompressed aligned local-UTM GLB mesh loader with lazy embedded texture decoding.

use std::path::Path;
use std::sync::OnceLock;

use gibraltar_core::coords::LocalBounds;
use glam::{DMat4, DVec3};
use image::{Rgb, RgbImage};
use serde_json::Value;

use crate::error::{SpatialError, SpatialResult};

const GLB_MAGIC: u32 = 0x4654_6C67;
const GLB_VERSION: u32 = 2;
const CHUNK_JSON: u32 = 0x4E4F_534A;
const CHUNK_BIN: u32 = 0x004E_4942;

/// One decoded mesh primitive from an aligned local-UTM `.glb` tile.
///
/// Vertices are already transformed into exact local `EPSG:25830` Z-up metres (`f64`),
/// while embedded JPEG/PNG texture bytes stay compressed until lazily decoded on first access.
#[derive(Debug)]
pub struct DecodedPrimitive {
    pub positions_zup: Vec<[f64; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub has_uvs: bool,
    pub triangles: Vec<[u32; 3]>,
    pub raw_image_bytes: Option<Vec<u8>>,
    pub raw_image_mime: Option<String>,
    decoded_rgb: OnceLock<Option<RgbImage>>,
}

impl DecodedPrimitive {
    /// Creates an in-memory primitive (primarily for deterministic unit tests).
    pub fn from_raw(
        positions_zup: Vec<[f64; 3]>,
        uvs: Vec<[f32; 2]>,
        triangles: Vec<[u32; 3]>,
        rgb_image: Option<RgbImage>,
    ) -> Self {
        let has_uvs = !uvs.is_empty();
        let lock = OnceLock::new();
        if rgb_image.is_some() {
            let _ = lock.set(rgb_image);
        }
        Self {
            positions_zup,
            uvs,
            has_uvs,
            triangles,
            raw_image_bytes: None,
            raw_image_mime: None,
            decoded_rgb: lock,
        }
    }

    /// Lazily decodes the embedded JPEG/PNG texture into an `RgbImage` once per primitive.
    pub fn decoded_image(&self) -> Option<&RgbImage> {
        self.decoded_rgb
            .get_or_init(|| {
                let raw = self.raw_image_bytes.as_deref()?;
                image::load_from_memory(raw).ok().map(|im| im.to_rgb8())
            })
            .as_ref()
    }

    /// Samples the primitive's texture at normalized UV `(u, v)` (`[0, 1]^2`).
    pub fn sample_rgb(&self, u: f32, v: f32) -> Option<Rgb<u8>> {
        let img = self.decoded_image()?;
        let w = img.width();
        let h = img.height();
        if w == 0 || h == 0 {
            return None;
        }
        let px = ((u.clamp(0.0, 1.0) as f64) * (w - 1) as f64).round() as u32;
        let py = ((v.clamp(0.0, 1.0) as f64) * (h - 1) as f64).round() as u32;
        Some(*img.get_pixel(px.min(w - 1), py.min(h - 1)))
    }
}

/// Decoded uncompressed aligned Google 3D Tile `.glb` held once per `512 m` cell.
#[derive(Debug)]
pub struct DecodedTileMesh {
    pub tile_id: String,
    pub local_bounds: LocalBounds,
    pub primitives: Vec<DecodedPrimitive>,
}

impl DecodedTileMesh {
    pub fn load_aligned_glb(tile_id: &str, path: &Path) -> SpatialResult<Self> {
        let bytes = std::fs::read(path).map_err(|source| SpatialError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_aligned_glb_bytes(tile_id, &bytes)
    }

    pub fn from_aligned_glb_bytes(tile_id: &str, bytes: &[u8]) -> SpatialResult<Self> {
        let (json, bin) = split_glb_slices(bytes)?;

        let accessors = json
            .get("accessors")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let buffer_views = json
            .get("bufferViews")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let meshes = json
            .get("meshes")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let materials = json
            .get("materials")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let textures = json
            .get("textures")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let images = json
            .get("images")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);

        // Collect (mesh_idx, world_mat_yup) from flattened root nodes.
        let nodes = json
            .get("nodes")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let mut instances: Vec<(usize, DMat4)> = Vec::new();
        for node in nodes {
            if let Some(m_idx) = node.get("mesh").and_then(Value::as_u64) {
                instances.push((m_idx as usize, parse_node_matrix(node)));
            }
        }
        if instances.is_empty() {
            for m_idx in 0..meshes.len() {
                instances.push((m_idx, DMat4::IDENTITY));
            }
        }

        let mut primitives = Vec::new();
        let mut lmin = DVec3::splat(f64::INFINITY);
        let mut lmax = DVec3::splat(f64::NEG_INFINITY);

        for (mesh_idx, node_mat_yup) in instances {
            let Some(mesh) = meshes.get(mesh_idx) else {
                continue;
            };
            let Some(prims) = mesh.get("primitives").and_then(Value::as_array) else {
                continue;
            };
            for prim in prims {
                // Mode 4 == TRIANGLES (default per glTF 2.0 spec when omitted)
                let mode = prim.get("mode").and_then(Value::as_u64).unwrap_or(4);
                if mode != 4 {
                    continue;
                }
                let Some(attrs) = prim.get("attributes").and_then(Value::as_object) else {
                    continue;
                };
                let Some(pos_acc_i) = attrs.get("POSITION").and_then(Value::as_u64) else {
                    continue;
                };
                let Some(pos_acc) = accessors.get(pos_acc_i as usize) else {
                    continue;
                };
                let Some((positions_zup, pmin, pmax)) =
                    extract_positions_local_zup(bin, buffer_views, pos_acc, node_mat_yup)
                else {
                    continue;
                };
                if positions_zup.is_empty() {
                    continue;
                }
                lmin = lmin.min(pmin);
                lmax = lmax.max(pmax);

                let (uvs, has_uvs) = attrs
                    .get("TEXCOORD_0")
                    .and_then(Value::as_u64)
                    .and_then(|i| accessors.get(i as usize))
                    .and_then(|acc| extract_uvs(bin, buffer_views, acc))
                    .filter(|u| u.len() == positions_zup.len())
                    .map(|u| (u, true))
                    .unwrap_or_else(|| (vec![[0.5, 0.5]; positions_zup.len()], false));

                let raw_indices = prim
                    .get("indices")
                    .and_then(Value::as_u64)
                    .and_then(|i| accessors.get(i as usize))
                    .and_then(|acc| extract_indices_u32(bin, buffer_views, acc))
                    .unwrap_or_else(|| (0..positions_zup.len() as u32).collect());

                let vcount = positions_zup.len() as u32;
                let mut triangles = Vec::with_capacity(raw_indices.len() / 3);
                for &tri in raw_indices.as_chunks::<3>().0 {
                    if tri[0] < vcount && tri[1] < vcount && tri[2] < vcount {
                        triangles.push([tri[0], tri[1], tri[2]]);
                    }
                }
                if triangles.is_empty() {
                    continue;
                }

                let (raw_image_bytes, raw_image_mime) = prim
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
                        let img_obj = images.get(si)?;
                        let bv_i = img_obj.get("bufferView")?.as_u64()? as usize;
                        let slice = bv_slice(bin, buffer_views.get(bv_i)?)?;
                        let mime = img_obj
                            .get("mimeType")
                            .and_then(Value::as_str)
                            .map(str::to_owned);
                        Some((Some(slice.to_vec()), mime))
                    })
                    .unwrap_or((None, None));

                primitives.push(DecodedPrimitive {
                    positions_zup,
                    uvs,
                    has_uvs,
                    triangles,
                    raw_image_bytes,
                    raw_image_mime,
                    decoded_rgb: OnceLock::new(),
                });
            }
        }

        let local_bounds = if lmin.x.is_finite() {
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

        Ok(Self {
            tile_id: tile_id.to_owned(),
            local_bounds,
            primitives,
        })
    }
}

fn split_glb_slices(bytes: &[u8]) -> SpatialResult<(Value, &[u8])> {
    if bytes.len() < 20 {
        return Err(SpatialError::InvalidBinary {
            reason: "truncated GLB".to_owned(),
        });
    }
    let magic = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let ver = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if magic != GLB_MAGIC || ver != GLB_VERSION {
        return Err(SpatialError::InvalidBinary {
            reason: "unexpected GLB header".to_owned(),
        });
    }
    let mut off = 12usize;
    let mut json_val = None;
    let mut bin_slice: &[u8] = &[];
    while off + 8 <= bytes.len() {
        let len = u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
            as usize;
        let kind = u32::from_le_bytes([
            bytes[off + 4],
            bytes[off + 5],
            bytes[off + 6],
            bytes[off + 7],
        ]);
        off += 8;
        if off + len > bytes.len() {
            break;
        }
        match kind {
            CHUNK_JSON => {
                let parsed: Value = serde_json::from_slice(&bytes[off..off + len])
                    .map_err(|source| SpatialError::InvalidGltfJson { source })?;
                json_val = Some(parsed);
            }
            CHUNK_BIN => {
                bin_slice = &bytes[off..off + len];
            }
            _ => {}
        }
        off += len;
    }
    let json = json_val.ok_or_else(|| SpatialError::InvalidBinary {
        reason: "missing JSON chunk".to_owned(),
    })?;
    Ok((json, bin_slice))
}

fn parse_node_matrix(node: &Value) -> DMat4 {
    if let Some(arr) = node.get("matrix").and_then(Value::as_array)
        && arr.len() == 16
    {
        let mut cols = [0.0f64; 16];
        for (i, v) in arr.iter().enumerate() {
            cols[i] = v.as_f64().unwrap_or(0.0);
        }
        return DMat4::from_cols_array(&cols);
    }
    if let Some(t) = node.get("translation").and_then(Value::as_array)
        && t.len() == 3
    {
        return DMat4::from_translation(DVec3::new(
            t[0].as_f64().unwrap_or(0.0),
            t[1].as_f64().unwrap_or(0.0),
            t[2].as_f64().unwrap_or(0.0),
        ));
    }
    DMat4::IDENTITY
}

fn bv_slice<'a>(bin: &'a [u8], bv: &Value) -> Option<&'a [u8]> {
    let off = bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let len = bv.get("byteLength")?.as_u64()? as usize;
    bin.get(off..off + len)
}

fn extract_positions_local_zup(
    bin: &[u8],
    buffer_views: &[Value],
    acc: &Value,
    node_mat_yup: DMat4,
) -> Option<(Vec<[f64; 3]>, DVec3, DVec3)> {
    if acc.get("componentType").and_then(Value::as_u64) != Some(5126)
        || acc.get("type").and_then(Value::as_str) != Some("VEC3")
    {
        return None;
    }
    let bv_idx = acc.get("bufferView")?.as_u64()? as usize;
    let bv = buffer_views.get(bv_idx)?;
    let count = acc.get("count")?.as_u64()? as usize;
    let bv_off = bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let acc_off = acc.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let stride = bv
        .get("byteStride")
        .and_then(Value::as_u64)
        .map(|s| s as usize)
        .unwrap_or(12);
    if stride < 12 {
        return None;
    }
    let base = bv_off + acc_off;
    let mut out = Vec::with_capacity(count);
    let mut pmin = DVec3::splat(f64::INFINITY);
    let mut pmax = DVec3::splat(f64::NEG_INFINITY);

    for i in 0..count {
        let off = base + i * stride;
        if off + 12 > bin.len() {
            return None;
        }
        let vx = f32::from_le_bytes([bin[off], bin[off + 1], bin[off + 2], bin[off + 3]]) as f64;
        let vy =
            f32::from_le_bytes([bin[off + 4], bin[off + 5], bin[off + 6], bin[off + 7]]) as f64;
        let vz =
            f32::from_le_bytes([bin[off + 8], bin[off + 9], bin[off + 10], bin[off + 11]]) as f64;

        let world_yup = node_mat_yup.transform_point3(DVec3::new(vx, vy, vz));
        // glTF Y-up (x, y, z) -> local EPSG:25830 Z-up (x, -z, y)
        let local_zup = DVec3::new(world_yup.x, -world_yup.z, world_yup.y);
        pmin = pmin.min(local_zup);
        pmax = pmax.max(local_zup);
        out.push([local_zup.x, local_zup.y, local_zup.z]);
    }
    Some((out, pmin, pmax))
}

fn extract_uvs(bin: &[u8], buffer_views: &[Value], acc: &Value) -> Option<Vec<[f32; 2]>> {
    if acc.get("componentType").and_then(Value::as_u64) != Some(5126)
        || acc.get("type").and_then(Value::as_str) != Some("VEC2")
    {
        return None;
    }
    let bv_idx = acc.get("bufferView")?.as_u64()? as usize;
    let bv = buffer_views.get(bv_idx)?;
    let count = acc.get("count")?.as_u64()? as usize;
    let bv_off = bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let acc_off = acc.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let stride = bv
        .get("byteStride")
        .and_then(Value::as_u64)
        .map(|s| s as usize)
        .unwrap_or(8);
    if stride < 8 {
        return None;
    }
    let base = bv_off + acc_off;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = base + i * stride;
        if off + 8 > bin.len() {
            return None;
        }
        let u = f32::from_le_bytes([bin[off], bin[off + 1], bin[off + 2], bin[off + 3]]);
        let v = f32::from_le_bytes([bin[off + 4], bin[off + 5], bin[off + 6], bin[off + 7]]);
        out.push([u, v]);
    }
    Some(out)
}

fn extract_indices_u32(bin: &[u8], buffer_views: &[Value], acc: &Value) -> Option<Vec<u32>> {
    let comp_type = acc.get("componentType")?.as_u64()?;
    let bv_idx = acc.get("bufferView")?.as_u64()? as usize;
    let bv = buffer_views.get(bv_idx)?;
    let count = acc.get("count")?.as_u64()? as usize;
    let bv_off = bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let acc_off = acc.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let base = bv_off + acc_off;

    let mut out = Vec::with_capacity(count);
    match comp_type {
        5121 => {
            if base + count > bin.len() {
                return None;
            }
            for &b in &bin[base..base + count] {
                out.push(u32::from(b));
            }
        }
        5123 => {
            if base + count * 2 > bin.len() {
                return None;
            }
            for &chunk in bin[base..base + count * 2].as_chunks::<2>().0 {
                out.push(u32::from(u16::from_le_bytes(chunk)));
            }
        }
        5125 => {
            if base + count * 4 > bin.len() {
                return None;
            }
            for &chunk in bin[base..base + count * 4].as_chunks::<4>().0 {
                out.push(u32::from_le_bytes(chunk));
            }
        }
        _ => return None,
    }
    Some(out)
}
