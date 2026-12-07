//! Streaming `8WVR` v8 binary writer and paged `f32` south-up heightfield reader (zero `memmap2`).

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use gibraltar_core::config::World49KmConfig;

use crate::error::{ArmaError, ArmaResult};

/// Header dimensions for an Arma 3 `8WVR` unbinarized world file.
#[derive(Debug, Clone, Copy)]
pub struct WrpHeaderSpec {
    pub layer_x: u32,
    pub layer_y: u32,
    pub map_x: u32,
    pub map_y: u32,
    pub layer_cell_size_m: f32,
}

/// One placed 3D object instance serialized into an `8WVR` world file.
#[derive(Debug, Clone)]
pub struct WrpObjectPlacement {
    pub model: String,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub yaw_deg: f32,
    pub scale: f32,
}

/// Pure-Rust random-access reader over a large south-up little-endian `f32` heightfield file
/// (e.g. `16384 x 16384 x 4 = 1 GiB`) without requiring `memmap2`.
pub struct RawF32Heightfield {
    path: PathBuf,
    file: File,
    grid_n: usize,
    cell_size_m: f64,
}

impl RawF32Heightfield {
    pub fn open(path: &Path, grid_n: usize, cell_size_m: f64) -> ArmaResult<Self> {
        let file = File::open(path).map_err(|source| ArmaError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let expected_bytes = (grid_n as u64) * (grid_n as u64) * 4;
        let actual_bytes = file
            .metadata()
            .map_err(|source| ArmaError::Io {
                path: path.to_path_buf(),
                source,
            })?
            .len();
        if actual_bytes != expected_bytes {
            return Err(ArmaError::InvalidWrp {
                path: path.to_path_buf(),
                reason: format!(
                    "expected {expected_bytes} bytes for {grid_n}x{grid_n} f32 DEM, found {actual_bytes}"
                ),
            });
        }
        Ok(Self {
            path: path.to_path_buf(),
            file,
            grid_n,
            cell_size_m,
        })
    }

    /// Bilinear elevation lookup in south-up world coordinates `(x_m, z_m)`.
    pub fn sample_bilinear(&mut self, x_m: f64, z_m: f64) -> ArmaResult<f64> {
        let gx = x_m / self.cell_size_m;
        let gz = z_m / self.cell_size_m;
        let max_idx = self.grid_n.saturating_sub(2);
        let c0 = (gx.floor() as isize).clamp(0, max_idx as isize) as usize;
        let r0 = (gz.floor() as isize).clamp(0, max_idx as isize) as usize;
        let fx = (gx - c0 as f64).clamp(0.0, 1.0);
        let fy = (gz - r0 as f64).clamp(0.0, 1.0);

        let (z00, z01) = self.read_pair(r0, c0)?;
        let (z10, z11) = self.read_pair(r0 + 1, c0)?;

        Ok(f64::from(z00) * (1.0 - fx) * (1.0 - fy)
            + f64::from(z01) * fx * (1.0 - fy)
            + f64::from(z10) * (1.0 - fx) * fy
            + f64::from(z11) * fx * fy)
    }

    fn read_pair(&mut self, row: usize, col: usize) -> ArmaResult<(f32, f32)> {
        let byte_offset = ((row as u64) * (self.grid_n as u64) + (col as u64)) * 4;
        self.file
            .seek(SeekFrom::Start(byte_offset))
            .map_err(|source| ArmaError::Io {
                path: self.path.clone(),
                source,
            })?;
        let mut buf = [0u8; 8];
        self.file
            .read_exact(&mut buf)
            .map_err(|source| ArmaError::Io {
                path: self.path.clone(),
                source,
            })?;
        let a = f32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
        let b = f32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
        Ok((a, b))
    }
}

/// Builds the 1-indexed `.rvmat` material table (`mat_names[0] == ""`).
pub fn build_layer_material_names(world_name: &str, num_tiles: usize) -> Vec<String> {
    let mut names = vec![String::new(); 1 + num_tiles * num_tiles];
    for tx in 0..num_tiles {
        for ty in 0..num_tiles {
            names[tx + ty * num_tiles + 1] =
                format!("{world_name}\\data\\layers\\p_{tx:03}-{ty:03}.rvmat");
        }
    }
    names
}

/// Builds the `land_range x land_range` (`u16`) layer material index grid matching Bohemia's
/// `ImageryTiler` layout.
pub fn build_layer_material_indices(world_cfg: &World49KmConfig) -> Vec<u16> {
    let land_range = world_cfg.land_range;
    let num_tiles = world_cfg.num_tiles();
    let step_px = world_cfg.step_px();
    let cell_px = (world_cfg.layer_cell_m() / world_cfg.sat_res_m).round() as usize;

    let mut mat_index = vec![0u16; land_range * land_range];
    for lx in 0..land_range {
        let px = (lx + 1) * cell_px - 1;
        let tx = (px / step_px).min(num_tiles - 1);
        for ly in 0..land_range {
            let py = (land_range - ly) * cell_px - 1;
            let ty = (py / step_px).min(num_tiles - 1);
            mat_index[ly * land_range + lx] = (tx + ty * num_tiles + 1) as u16;
        }
    }
    mat_index
}

/// Streams a byte-valid `8WVR` source world file by copying the raw little-endian `f32`
/// elevation grid directly from `dem_raw_path` without holding the full heightfield in RAM.
pub fn write_8wvr_from_raw_file(
    wrp_path: &Path,
    header: WrpHeaderSpec,
    dem_raw_path: &Path,
    mat_indices: &[u16],
    mat_names: &[String],
    objects: &[WrpObjectPlacement],
) -> ArmaResult<u64> {
    if let Some(parent) = wrp_path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| ArmaError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let out_file = File::create(wrp_path).map_err(|source| ArmaError::Io {
        path: wrp_path.to_path_buf(),
        source,
    })?;
    let mut w = BufWriter::with_capacity(8 * 1024 * 1024, out_file);
    write_header(&mut w, wrp_path, header)?;

    let mut dem_reader = BufReader::with_capacity(
        8 * 1024 * 1024,
        File::open(dem_raw_path).map_err(|source| ArmaError::Io {
            path: dem_raw_path.to_path_buf(),
            source,
        })?,
    );
    std::io::copy(&mut dem_reader, &mut w).map_err(|source| ArmaError::Io {
        path: wrp_path.to_path_buf(),
        source,
    })?;

    write_tail(&mut w, wrp_path, mat_indices, mat_names, objects)?;
    w.flush().map_err(|source| ArmaError::Io {
        path: wrp_path.to_path_buf(),
        source,
    })?;
    let len = std::fs::metadata(wrp_path)
        .map_err(|source| ArmaError::Io {
            path: wrp_path.to_path_buf(),
            source,
        })?
        .len();
    Ok(len)
}

/// Writes an `8WVR` world file from an in-memory `f32` height slice (used by unit tests and
/// synthetic WRP benchmarks).
pub fn write_8wvr_from_slice(
    wrp_path: &Path,
    header: WrpHeaderSpec,
    heights: &[f32],
    mat_indices: &[u16],
    mat_names: &[String],
    objects: &[WrpObjectPlacement],
) -> ArmaResult<u64> {
    if let Some(parent) = wrp_path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| ArmaError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let out_file = File::create(wrp_path).map_err(|source| ArmaError::Io {
        path: wrp_path.to_path_buf(),
        source,
    })?;
    let mut w = BufWriter::with_capacity(8 * 1024 * 1024, out_file);
    write_header(&mut w, wrp_path, header)?;

    let mut chunk = Vec::with_capacity(65_536 * 4);
    for &h in heights {
        chunk.extend_from_slice(&h.to_le_bytes());
        if chunk.len() >= 65_536 * 4 {
            w.write_all(&chunk).map_err(|source| ArmaError::Io {
                path: wrp_path.to_path_buf(),
                source,
            })?;
            chunk.clear();
        }
    }
    if !chunk.is_empty() {
        w.write_all(&chunk).map_err(|source| ArmaError::Io {
            path: wrp_path.to_path_buf(),
            source,
        })?;
    }

    write_tail(&mut w, wrp_path, mat_indices, mat_names, objects)?;
    w.flush().map_err(|source| ArmaError::Io {
        path: wrp_path.to_path_buf(),
        source,
    })?;
    let len = std::fs::metadata(wrp_path)
        .map_err(|source| ArmaError::Io {
            path: wrp_path.to_path_buf(),
            source,
        })?
        .len();
    Ok(len)
}

fn write_header<W: Write>(w: &mut W, path: &Path, header: WrpHeaderSpec) -> ArmaResult<()> {
    let mut buf = [0u8; 24];
    buf[0..4].copy_from_slice(b"8WVR");
    buf[4..8].copy_from_slice(&(header.layer_x as i32).to_le_bytes());
    buf[8..12].copy_from_slice(&(header.layer_y as i32).to_le_bytes());
    buf[12..16].copy_from_slice(&(header.map_x as i32).to_le_bytes());
    buf[16..20].copy_from_slice(&(header.map_y as i32).to_le_bytes());
    buf[20..24].copy_from_slice(&header.layer_cell_size_m.to_le_bytes());
    w.write_all(&buf).map_err(|source| ArmaError::Io {
        path: path.to_path_buf(),
        source,
    })
}

fn write_tail<W: Write>(
    w: &mut W,
    path: &Path,
    mat_indices: &[u16],
    mat_names: &[String],
    objects: &[WrpObjectPlacement],
) -> ArmaResult<()> {
    let mut idx_buf = Vec::with_capacity(mat_indices.len() * 2);
    for &idx in mat_indices {
        idx_buf.extend_from_slice(&idx.to_le_bytes());
    }
    w.write_all(&idx_buf).map_err(|source| ArmaError::Io {
        path: path.to_path_buf(),
        source,
    })?;

    w.write_all(&(mat_names.len() as i32).to_le_bytes())
        .map_err(|source| ArmaError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    for name in mat_names {
        if !name.is_empty() {
            let bytes = name.as_bytes();
            w.write_all(&(bytes.len() as i32).to_le_bytes())
                .map_err(|source| ArmaError::Io {
                    path: path.to_path_buf(),
                    source,
                })?;
            w.write_all(bytes).map_err(|source| ArmaError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        }
        w.write_all(&0i32.to_le_bytes())
            .map_err(|source| ArmaError::Io {
                path: path.to_path_buf(),
                source,
            })?;
    }

    let mut obj_buf = Vec::with_capacity(4 * 1024 * 1024);
    for (idx, obj) in objects.iter().enumerate() {
        let oid = (idx + 1) as i32;
        let yr = obj.yaw_deg.to_radians();
        let cy = yr.cos() * obj.scale;
        let sy = yr.sin() * obj.scale;
        let mat = [
            cy, 0.0, -sy, //
            0.0, obj.scale, 0.0, //
            sy, 0.0, cy, //
            obj.x, obj.y, obj.z,
        ];
        for v in mat {
            obj_buf.extend_from_slice(&v.to_le_bytes());
        }
        let mb = obj.model.as_bytes();
        obj_buf.extend_from_slice(&oid.to_le_bytes());
        obj_buf.extend_from_slice(&(mb.len() as i32).to_le_bytes());
        obj_buf.extend_from_slice(mb);
        if obj_buf.len() >= 4 * 1024 * 1024 {
            w.write_all(&obj_buf).map_err(|source| ArmaError::Io {
                path: path.to_path_buf(),
                source,
            })?;
            obj_buf.clear();
        }
    }
    if !obj_buf.is_empty() {
        w.write_all(&obj_buf).map_err(|source| ArmaError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    }

    let term_mat: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
    for v in term_mat {
        w.write_all(&v.to_le_bytes())
            .map_err(|source| ArmaError::Io {
                path: path.to_path_buf(),
                source,
            })?;
    }
    let term_id = (objects.len() + 1) as i32;
    w.write_all(&term_id.to_le_bytes())
        .map_err(|source| ArmaError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    w.write_all(&0i32.to_le_bytes())
        .map_err(|source| ArmaError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    Ok(())
}
