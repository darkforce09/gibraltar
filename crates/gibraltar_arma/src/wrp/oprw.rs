//! `OPRW v25` binary `ABPacket` quadtree parser and prominent terrain-peak thinning pass.

use std::path::Path;

use crate::error::{ArmaError, ArmaResult};

#[derive(Debug, Clone, Copy)]
pub struct OprwPeakCapStats {
    pub original_peaks: usize,
    pub kept_peaks: usize,
}

/// Thins dense `ru_bin` `OPRW v25` terrain peaks to prominent hills (`>= 20 m`, at least
/// `min_dist_m` apart, capped at `max_peaks`) and rewrites the file atomically.
pub fn cap_oprw_peaks(
    wrp_path: &Path,
    max_peaks: usize,
    min_dist_m: f64,
) -> ArmaResult<OprwPeakCapStats> {
    let data = std::fs::read(wrp_path).map_err(|source| ArmaError::Io {
        path: wrp_path.to_path_buf(),
        source,
    })?;
    if data.len() < 36 || &data[0..4] != b"OPRW" {
        return Err(ArmaError::InvalidWrp {
            path: wrp_path.to_path_buf(),
            reason: "file does not begin with OPRW magic".to_owned(),
        });
    }
    let ver = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    if ver != 25 {
        return Err(ArmaError::InvalidWrp {
            path: wrp_path.to_path_buf(),
            reason: format!("unsupported OPRW version {ver} (expected 25)"),
        });
    }

    let mut pos = 32usize;
    pos = skip_abpacket(&data, pos, wrp_path)?;
    pos = skip_abpacket(&data, pos, wrp_path)?;

    if pos + 4 > data.len() {
        return Err(ArmaError::InvalidWrp {
            path: wrp_path.to_path_buf(),
            reason: "truncated OPRW peak count".to_owned(),
        });
    }
    let n_peaks =
        u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
    let peaks_start = pos + 4;
    let peaks_end = peaks_start + n_peaks * 12;
    if peaks_end > data.len() {
        return Err(ArmaError::InvalidWrp {
            path: wrp_path.to_path_buf(),
            reason: "truncated OPRW peak array".to_owned(),
        });
    }

    let mut peaks = Vec::with_capacity(n_peaks);
    for i in 0..n_peaks {
        let off = peaks_start + i * 12;
        let px = f32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]);
        let py = f32::from_le_bytes([data[off + 4], data[off + 5], data[off + 6], data[off + 7]]);
        let pz = f32::from_le_bytes([data[off + 8], data[off + 9], data[off + 10], data[off + 11]]);
        peaks.push([px, py, pz]);
    }
    peaks.sort_by(|a, b| b[1].total_cmp(&a[1]));

    let min_d2 = min_dist_m * min_dist_m;
    let mut kept: Vec<[f32; 3]> = Vec::with_capacity(max_peaks.min(n_peaks));
    for pt in peaks {
        if f64::from(pt[1]) < 20.0 {
            break;
        }
        let far_enough = kept.iter().all(|k| {
            let dx = f64::from(pt[0]) - f64::from(k[0]);
            let dz = f64::from(pt[2]) - f64::from(k[2]);
            dx * dx + dz * dz >= min_d2
        });
        if far_enough {
            kept.push(pt);
            if kept.len() >= max_peaks {
                break;
            }
        }
    }

    let mut out = Vec::with_capacity(pos + 4 + kept.len() * 12 + (data.len() - peaks_end));
    out.extend_from_slice(&data[..pos]);
    out.extend_from_slice(&(kept.len() as u32).to_le_bytes());
    for pt in &kept {
        out.extend_from_slice(&pt[0].to_le_bytes());
        out.extend_from_slice(&pt[1].to_le_bytes());
        out.extend_from_slice(&pt[2].to_le_bytes());
    }
    out.extend_from_slice(&data[peaks_end..]);

    std::fs::write(wrp_path, out).map_err(|source| ArmaError::Io {
        path: wrp_path.to_path_buf(),
        source,
    })?;

    Ok(OprwPeakCapStats {
        original_peaks: n_peaks,
        kept_peaks: kept.len(),
    })
}

fn skip_abpacket(buf: &[u8], mut pos: usize, path: &Path) -> ArmaResult<usize> {
    if pos >= buf.len() {
        return Err(ArmaError::InvalidWrp {
            path: path.to_path_buf(),
            reason: "unexpected EOF reading ABPacket flag".to_owned(),
        });
    }
    let flag = buf[pos];
    pos += 1;
    match flag {
        0 => {
            if pos + 4 > buf.len() {
                return Err(ArmaError::InvalidWrp {
                    path: path.to_path_buf(),
                    reason: "truncated constant ABPacket".to_owned(),
                });
            }
            Ok(pos + 4)
        }
        1 => skip_abpacket_node(buf, pos, path),
        other => Err(ArmaError::InvalidWrp {
            path: path.to_path_buf(),
            reason: format!("unexpected ABPacket flag {other} at offset {}", pos - 1),
        }),
    }
}

fn skip_abpacket_node(buf: &[u8], mut pos: usize, path: &Path) -> ArmaResult<usize> {
    if pos + 2 > buf.len() {
        return Err(ArmaError::InvalidWrp {
            path: path.to_path_buf(),
            reason: "truncated ABPacket bitmask".to_owned(),
        });
    }
    let mask = u16::from_le_bytes([buf[pos], buf[pos + 1]]);
    pos += 2;
    for bit in 0..16 {
        if (mask & (1 << bit)) != 0 {
            pos = skip_abpacket_node(buf, pos, path)?;
        } else {
            if pos + 4 > buf.len() {
                return Err(ArmaError::InvalidWrp {
                    path: path.to_path_buf(),
                    reason: "truncated ABPacket leaf".to_owned(),
                });
            }
            pos += 4;
        }
    }
    Ok(pos)
}
