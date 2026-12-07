//! Binary GLB and B3DM container parsing and glTF v2 GLB chunk encoding.

use glam::DVec3;
use serde_json::Value;

use crate::error::{SpatialError, SpatialResult};

const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
const GLB_VERSION: u32 = 2;
const CHUNK_JSON: u32 = 0x4E4F_534A; // "JSON"
const CHUNK_BIN: u32 = 0x004E_4942; // "BIN\0"
const B3DM_MAGIC: &[u8; 4] = b"b3dm";

pub(crate) struct ParsedGlb<'a> {
    pub(crate) json: Value,
    pub(crate) bin_chunk: Option<&'a [u8]>,
    pub(crate) b3dm_rtc_center: Option<DVec3>,
}

pub(crate) fn parse_glb_or_b3dm(bytes: &[u8]) -> SpatialResult<ParsedGlb<'_>> {
    if bytes.len() < 12 {
        return Err(SpatialError::InvalidBinary {
            reason: format!("payload too short ({} bytes)", bytes.len()),
        });
    }

    if &bytes[0..4] == B3DM_MAGIC {
        if bytes.len() < 28 {
            return Err(SpatialError::InvalidBinary {
                reason: "truncated b3dm header".to_owned(),
            });
        }
        let ft_json_len = read_u32_le(bytes, 12) as usize;
        let ft_bin_len = read_u32_le(bytes, 16) as usize;
        let bt_json_len = read_u32_le(bytes, 20) as usize;
        let bt_bin_len = read_u32_le(bytes, 24) as usize;

        let ft_json_end = 28 + ft_json_len;
        let glb_offset = ft_json_end + ft_bin_len + bt_json_len + bt_bin_len;
        if glb_offset >= bytes.len() {
            return Err(SpatialError::InvalidBinary {
                reason: "b3dm embedded glb offset out of bounds".to_owned(),
            });
        }

        let b3dm_rtc_center = if ft_json_len > 0 {
            serde_json::from_slice::<Value>(&bytes[28..ft_json_end])
                .ok()
                .and_then(|v| {
                    let arr = v.get("RTC_CENTER")?.as_array()?;
                    if arr.len() == 3 {
                        Some(DVec3::new(
                            arr[0].as_f64()?,
                            arr[1].as_f64()?,
                            arr[2].as_f64()?,
                        ))
                    } else {
                        None
                    }
                })
        } else {
            None
        };

        let mut inner = parse_glb(&bytes[glb_offset..])?;
        inner.b3dm_rtc_center = b3dm_rtc_center;
        return Ok(inner);
    }

    parse_glb(bytes)
}

pub(crate) fn parse_glb(bytes: &[u8]) -> SpatialResult<ParsedGlb<'_>> {
    if bytes.len() < 20 {
        return Err(SpatialError::InvalidBinary {
            reason: "truncated GLB header".to_owned(),
        });
    }
    let magic = read_u32_le(bytes, 0);
    let version = read_u32_le(bytes, 4);
    if magic != GLB_MAGIC || version != GLB_VERSION {
        return Err(SpatialError::InvalidBinary {
            reason: format!("expected glTF v2 GLB, got magic=0x{magic:08x} version={version}"),
        });
    }

    let mut offset = 12usize;
    let mut json_val: Option<Value> = None;
    let mut bin_slice: Option<&[u8]> = None;

    while offset + 8 <= bytes.len() {
        let chunk_len = read_u32_le(bytes, offset) as usize;
        let chunk_type = read_u32_le(bytes, offset + 4);
        offset += 8;
        if offset + chunk_len > bytes.len() {
            return Err(SpatialError::InvalidBinary {
                reason: "GLB chunk extends past end of buffer".to_owned(),
            });
        }
        let chunk_data = &bytes[offset..offset + chunk_len];
        match chunk_type {
            CHUNK_JSON => {
                let parsed: Value = serde_json::from_slice(chunk_data)
                    .map_err(|source| SpatialError::InvalidGltfJson { source })?;
                json_val = Some(parsed);
            }
            CHUNK_BIN => {
                bin_slice = Some(chunk_data);
            }
            _ => {}
        }
        offset += chunk_len;
    }

    let json = json_val.ok_or_else(|| SpatialError::InvalidBinary {
        reason: "GLB missing JSON chunk".to_owned(),
    })?;

    Ok(ParsedGlb {
        json,
        bin_chunk: bin_slice,
        b3dm_rtc_center: None,
    })
}

pub(crate) fn encode_glb(json_val: &Value, bin_chunk: Option<&[u8]>) -> SpatialResult<Vec<u8>> {
    let mut json_bytes =
        serde_json::to_vec(json_val).map_err(|source| SpatialError::InvalidGltfJson { source })?;
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }

    let bin_padded_len = bin_chunk.map(|b| (b.len() + 3) & !3).unwrap_or(0);
    let total_len = 12
        + 8
        + json_bytes.len()
        + if bin_chunk.is_some() {
            8 + bin_padded_len
        } else {
            0
        };

    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&GLB_MAGIC.to_le_bytes());
    out.extend_from_slice(&GLB_VERSION.to_le_bytes());
    out.extend_from_slice(&(total_len as u32).to_le_bytes());

    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&CHUNK_JSON.to_le_bytes());
    out.extend_from_slice(&json_bytes);

    if let Some(bin) = bin_chunk {
        out.extend_from_slice(&(bin_padded_len as u32).to_le_bytes());
        out.extend_from_slice(&CHUNK_BIN.to_le_bytes());
        out.extend_from_slice(bin);
        let pad = bin_padded_len - bin.len();
        out.extend(std::iter::repeat_n(0u8, pad));
    }

    Ok(out)
}

fn read_u32_le(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}
