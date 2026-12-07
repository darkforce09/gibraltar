//! Binary glTF accessor extraction helpers used when merging aligned tile GLBs into atlased chunks.

use glam::{DMat4, DVec3};
use serde_json::Value;

use crate::error::{SpatialError, SpatialResult};

const GLB_MAGIC: u32 = 0x4654_6C67;
const GLB_VERSION: u32 = 2;
const CHUNK_JSON: u32 = 0x4E4F_534A;
const CHUNK_BIN: u32 = 0x004E_4942;

pub(crate) fn bv_slice<'a>(bin: &'a [u8], bv: &Value) -> Option<&'a [u8]> {
    let off = bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let len = bv.get("byteLength")?.as_u64()? as usize;
    bin.get(off..off + len)
}

pub(crate) fn extract_positions_chunk_yup(
    bin: &[u8],
    buffer_views: &[Value],
    acc: &Value,
    node_mat: DMat4,
    chunk_center_yup: DVec3,
) -> Option<(Vec<[f32; 3]>, DVec3, DVec3)> {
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
    let mut lmin = DVec3::splat(f64::INFINITY);
    let mut lmax = DVec3::splat(f64::NEG_INFINITY);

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

        let world_yup = node_mat.transform_point3(DVec3::new(vx, vy, vz));
        let world_local_zup = DVec3::new(world_yup.x, -world_yup.z, world_yup.y);
        lmin = lmin.min(world_local_zup);
        lmax = lmax.max(world_local_zup);

        let rel = world_yup - chunk_center_yup;
        out.push([rel.x as f32, rel.y as f32, rel.z as f32]);
    }
    Some((out, lmin, lmax))
}

pub(crate) fn extract_uvs(
    bin: &[u8],
    buffer_views: &[Value],
    acc: &Value,
) -> Option<Vec<[f32; 2]>> {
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

pub(crate) fn extract_indices_u32(
    bin: &[u8],
    buffer_views: &[Value],
    acc: &Value,
) -> Option<Vec<u32>> {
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

pub(crate) fn split_glb(bytes: &[u8]) -> SpatialResult<(Value, Vec<u8>)> {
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
    let mut bin_vec = Vec::new();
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
                bin_vec.extend_from_slice(&bytes[off..off + len]);
            }
            _ => {}
        }
        off += len;
    }
    let json = json_val.ok_or_else(|| SpatialError::InvalidBinary {
        reason: "missing JSON chunk".to_owned(),
    })?;
    Ok((json, bin_vec))
}

pub(crate) fn first_node_matrix(json: &Value) -> DMat4 {
    let Some(arr) = json
        .get("nodes")
        .and_then(Value::as_array)
        .and_then(|n| n.first())
        .and_then(|n| n.get("matrix"))
        .and_then(Value::as_array)
    else {
        return DMat4::IDENTITY;
    };
    if arr.len() != 16 {
        return DMat4::IDENTITY;
    }
    let mut cols = [0.0f64; 16];
    for (i, v) in arr.iter().enumerate() {
        cols[i] = v.as_f64().unwrap_or(0.0);
    }
    DMat4::from_cols_array(&cols)
}
