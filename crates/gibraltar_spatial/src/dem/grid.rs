//! Pure-Rust 2D NumPy `.npy` and Esri ASCII `.asc` Digital Terrain Model grid I/O and sampling.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use gibraltar_core::coords::LocalBounds;
use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::error::{SpatialError, SpatialResult};

/// Pure-Rust 2D Digital Terrain Model (north-down row-major `f32` elevations in metres).
#[derive(Debug, Clone)]
pub struct DemGrid {
    rows: usize,
    cols: usize,
    data: Vec<f32>,
}

/// Terrain elevation statistics sampled under a building footprint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DemFootprintStats {
    pub center_z_m: f64,
    pub min_z_m: f64,
    pub max_z_m: f64,
    pub median_z_m: f64,
    pub perimeter_local_z: Vec<[f64; 3]>,
}

impl DemGrid {
    /// Creates an in-memory DEM grid.
    pub fn from_raw(rows: usize, cols: usize, data: Vec<f32>) -> SpatialResult<Self> {
        if rows < 2 || cols < 2 || data.len() != rows * cols {
            return Err(SpatialError::InvalidDemNpy {
                path: Path::new("<memory>").to_path_buf(),
                reason: format!(
                    "invalid dimensions ({rows}x{cols}) for {} samples",
                    data.len()
                ),
            });
        }
        Ok(Self { rows, cols, data })
    }

    pub fn load_npy(path: &Path) -> SpatialResult<Self> {
        let bytes = std::fs::read(path).map_err(|source| SpatialError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        if bytes.len() < 10 || &bytes[0..6] != b"\x93NUMPY" {
            return Err(SpatialError::InvalidDemNpy {
                path: path.to_path_buf(),
                reason: "missing NPY magic header".to_owned(),
            });
        }
        let major = bytes[6];
        let (header_len, header_start) = match major {
            1 => (u16::from_le_bytes([bytes[8], bytes[9]]) as usize, 10usize),
            2 | 3 => {
                if bytes.len() < 12 {
                    return Err(SpatialError::InvalidDemNpy {
                        path: path.to_path_buf(),
                        reason: "truncated v2/v3 NPY header".to_owned(),
                    });
                }
                (
                    u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize,
                    12usize,
                )
            }
            _ => {
                return Err(SpatialError::InvalidDemNpy {
                    path: path.to_path_buf(),
                    reason: format!("unsupported NPY major version {major}"),
                });
            }
        };

        let data_start = header_start + header_len;
        if data_start > bytes.len() {
            return Err(SpatialError::InvalidDemNpy {
                path: path.to_path_buf(),
                reason: "header length exceeds file size".to_owned(),
            });
        }

        let header = std::str::from_utf8(&bytes[header_start..data_start]).map_err(|_| {
            SpatialError::InvalidDemNpy {
                path: path.to_path_buf(),
                reason: "header is not valid UTF-8".to_owned(),
            }
        })?;

        let (rows, cols) = parse_npy_shape(header).ok_or_else(|| SpatialError::InvalidDemNpy {
            path: path.to_path_buf(),
            reason: format!("failed to parse 2D shape from header: {header}"),
        })?;

        let is_f32 = header.contains("'<f4'") || header.contains("\"<f4\"");
        let is_f64 = header.contains("'<f8'") || header.contains("\"<f8\"");
        let payload = &bytes[data_start..];
        let count = rows * cols;

        let data = if is_f32 {
            if payload.len() < count * 4 {
                return Err(SpatialError::InvalidDemNpy {
                    path: path.to_path_buf(),
                    reason: "truncated f32 DEM payload".to_owned(),
                });
            }
            let mut out = Vec::with_capacity(count);
            for &chunk in payload[..count * 4].as_chunks::<4>().0 {
                out.push(f32::from_le_bytes(chunk));
            }
            out
        } else if is_f64 {
            if payload.len() < count * 8 {
                return Err(SpatialError::InvalidDemNpy {
                    path: path.to_path_buf(),
                    reason: "truncated f64 DEM payload".to_owned(),
                });
            }
            let mut out = Vec::with_capacity(count);
            for &chunk in payload[..count * 8].as_chunks::<8>().0 {
                out.push(f64::from_le_bytes(chunk) as f32);
            }
            out
        } else {
            return Err(SpatialError::InvalidDemNpy {
                path: path.to_path_buf(),
                reason: format!("unsupported NPY dtype in header: {header}"),
            });
        };

        Ok(Self { rows, cols, data })
    }

    /// Writes this grid as a NumPy v1.0 little-endian `<f4` `.npy` file.
    pub fn save_npy(&self, path: &Path) -> SpatialResult<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| SpatialError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let mut dict = format!(
            "{{'descr': '<f4', 'fortran_order': False, 'shape': ({}, {}), }}",
            self.rows, self.cols
        );
        let preamble_len = 10usize;
        let pad = (64 - ((preamble_len + dict.len() + 1) % 64)) % 64;
        for _ in 0..pad {
            dict.push(' ');
        }
        dict.push('\n');
        let header_len = dict.len() as u16;

        let file = File::create(path).map_err(|source| SpatialError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let mut writer = BufWriter::with_capacity(4 * 1024 * 1024, file);
        writer
            .write_all(b"\x93NUMPY\x01\x00")
            .and_then(|()| writer.write_all(&header_len.to_le_bytes()))
            .and_then(|()| writer.write_all(dict.as_bytes()))
            .map_err(|source| SpatialError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        let mut buf = Vec::with_capacity(self.cols * 4);
        for row in 0..self.rows {
            buf.clear();
            let slice = &self.data[row * self.cols..(row + 1) * self.cols];
            for &v in slice {
                buf.extend_from_slice(&v.to_le_bytes());
            }
            writer.write_all(&buf).map_err(|source| SpatialError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        }
        writer.flush().map_err(|source| SpatialError::Io {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Writes this grid as an Esri ASCII `.asc` heightmap (SW corner at `(0, 0)`).
    pub fn save_asc(&self, path: &Path, cell_size_m: f64) -> SpatialResult<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| SpatialError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let file = File::create(path).map_err(|source| SpatialError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let mut writer = BufWriter::with_capacity(4 * 1024 * 1024, file);
        writeln!(
            writer,
            "ncols {}\nnrows {}\nxllcorner 0.0\nyllcorner 0.0\ncellsize {}\nNODATA_value -9999",
            self.cols, self.rows, cell_size_m
        )
        .map_err(|source| SpatialError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        for row in 0..self.rows {
            let slice = &self.data[row * self.cols..(row + 1) * self.cols];
            for (c, &v) in slice.iter().enumerate() {
                if c > 0 {
                    writer.write_all(b" ").map_err(|source| SpatialError::Io {
                        path: path.to_path_buf(),
                        source,
                    })?;
                }
                write!(writer, "{v:.2}").map_err(|source| SpatialError::Io {
                    path: path.to_path_buf(),
                    source,
                })?;
            }
            writer.write_all(b"\n").map_err(|source| SpatialError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        }
        writer.flush().map_err(|source| SpatialError::Io {
            path: path.to_path_buf(),
            source,
        })
    }

    pub const fn dimensions(&self) -> (usize, usize) {
        (self.rows, self.cols)
    }

    pub fn data(&self) -> &[f32] {
        &self.data
    }

    pub fn data_mut(&mut self) -> &mut [f32] {
        &mut self.data
    }

    pub fn min_max(&self) -> (f32, f32) {
        let mut mn = f32::INFINITY;
        let mut mx = f32::NEG_INFINITY;
        for &v in &self.data {
            if v < mn {
                mn = v;
            }
            if v > mx {
                mx = v;
            }
        }
        (mn, mx)
    }

    pub fn get(&self, row: usize, col: usize) -> f32 {
        self.data[row * self.cols + col]
    }

    pub fn sample_bilinear(&self, extent_m: f64, x: f64, y: f64) -> f64 {
        let u = (x / extent_m).clamp(0.0, 1.0);
        let v = (y / extent_m).clamp(0.0, 1.0);
        let cf = u * (self.cols - 1) as f64;
        let rf = (1.0 - v) * (self.rows - 1) as f64;

        let c0 = (cf.floor() as usize).min(self.cols - 1);
        let r0 = (rf.floor() as usize).min(self.rows - 1);
        let c1 = (c0 + 1).min(self.cols - 1);
        let r1 = (r0 + 1).min(self.rows - 1);

        let dc = cf - c0 as f64;
        let dr = rf - r0 as f64;

        let z00 = self.data[r0 * self.cols + c0] as f64;
        let z01 = self.data[r0 * self.cols + c1] as f64;
        let z10 = self.data[r1 * self.cols + c0] as f64;
        let z11 = self.data[r1 * self.cols + c1] as f64;

        z00 * (1.0 - dc) * (1.0 - dr)
            + z01 * dc * (1.0 - dr)
            + z10 * (1.0 - dc) * dr
            + z11 * dc * dr
    }

    /// Computes unit surface normal and terrain slope in degrees via central finite difference.
    pub fn sample_normal_and_slope_deg(&self, extent_m: f64, x: f64, y: f64) -> (DVec3, f64) {
        let step = (extent_m / (self.cols - 1) as f64).max(1.0);
        let zx_p = self.sample_bilinear(extent_m, x + step, y);
        let zx_m = self.sample_bilinear(extent_m, x - step, y);
        let zy_p = self.sample_bilinear(extent_m, x, y + step);
        let zy_m = self.sample_bilinear(extent_m, x, y - step);
        let dz_dx = (zx_p - zx_m) / (2.0 * step);
        let dz_dy = (zy_p - zy_m) / (2.0 * step);
        let n = DVec3::new(-dz_dx, -dz_dy, 1.0).normalize();
        let slope_deg = n.z.clamp(-1.0, 1.0).acos().to_degrees();
        (n, slope_deg)
    }

    /// Returns the maximum bare-earth DEM slope (degrees) across the center and 4 cardinal points
    /// at `radius_m`.
    pub fn sample_max_slope_deg_radius(&self, extent_m: f64, x: f64, y: f64, radius_m: f64) -> f64 {
        let mut max_s = self.sample_normal_and_slope_deg(extent_m, x, y).1;
        if radius_m > 0.0 {
            for (dx, dy) in [
                (radius_m, 0.0),
                (-radius_m, 0.0),
                (0.0, radius_m),
                (0.0, -radius_m),
            ] {
                max_s = max_s.max(self.sample_normal_and_slope_deg(extent_m, x + dx, y + dy).1);
            }
        }
        max_s
    }

    /// Samples terrain elevations densely along a building's perimeter + OBB center.
    pub fn sample_footprint_stats(
        &self,
        extent_m: f64,
        outer_ring: &[[f64; 2]],
        obb_cx: f64,
        obb_cy: f64,
        yaw_deg: f64,
    ) -> DemFootprintStats {
        let center_z = self.sample_bilinear(extent_m, obb_cx, obb_cy);
        let mut zs = vec![center_z];
        let mut perimeter_local_z = Vec::new();
        let (sin_y, cos_y) = yaw_deg.to_radians().sin_cos();

        for win in outer_ring.windows(2) {
            let p0 = win[0];
            let p1 = win[1];
            let dx = p1[0] - p0[0];
            let dy = p1[1] - p0[1];
            let seg_len = (dx * dx + dy * dy).sqrt();
            let steps = (seg_len / 2.0).ceil().clamp(1.0, 64.0) as usize;
            for i in 0..steps {
                let t = i as f64 / steps as f64;
                let wx = p0[0] + dx * t;
                let wy = p0[1] + dy * t;
                let wz = self.sample_bilinear(extent_m, wx, wy);
                zs.push(wz);
                let rdx = wx - obb_cx;
                let rdy = wy - obb_cy;
                let lx = rdx * cos_y + rdy * sin_y;
                let ly = -rdx * sin_y + rdy * cos_y;
                let lz = wz - center_z;
                perimeter_local_z.push([lx, ly, lz]);
            }
        }

        zs.sort_by(f64::total_cmp);
        let min_z_m = zs.first().copied().unwrap_or(center_z);
        let max_z_m = zs.last().copied().unwrap_or(center_z);
        let median_z_m = zs[zs.len() / 2];

        DemFootprintStats {
            center_z_m: center_z,
            min_z_m,
            max_z_m,
            median_z_m,
            perimeter_local_z,
        }
    }

    /// Returns `true` if any DEM cell inside `bounds` expanded by `buffer_m` has elevation > 0.05 m.
    pub fn has_land_near_bounds(&self, extent_m: f64, bounds: LocalBounds, buffer_m: f64) -> bool {
        let x0 = (bounds.min_x - buffer_m).clamp(0.0, extent_m);
        let x1 = (bounds.max_x + buffer_m).clamp(0.0, extent_m);
        let y0 = (bounds.min_y - buffer_m).clamp(0.0, extent_m);
        let y1 = (bounds.max_y + buffer_m).clamp(0.0, extent_m);

        if x1 <= x0 || y1 <= y0 {
            return false;
        }

        let c0 = (((x0 / extent_m) * (self.cols - 1) as f64).floor() as usize).min(self.cols - 1);
        let c1 = (((x1 / extent_m) * (self.cols - 1) as f64).ceil() as usize).min(self.cols - 1);
        let r0 =
            (((1.0 - y1 / extent_m) * (self.rows - 1) as f64).floor() as usize).min(self.rows - 1);
        let r1 =
            (((1.0 - y0 / extent_m) * (self.rows - 1) as f64).ceil() as usize).min(self.rows - 1);

        let mut r = r0;
        while r <= r1 {
            let row_off = r * self.cols;
            let mut c = c0;
            while c <= c1 {
                if self.data[row_off + c] > 0.05 {
                    return true;
                }
                c += 4;
            }
            if self.data[row_off + c1] > 0.05 {
                return true;
            }
            r += 4;
        }
        false
    }
}

fn parse_npy_shape(header: &str) -> Option<(usize, usize)> {
    let idx = header.find("'shape'")?;
    let rest = &header[idx..];
    let open = rest.find('(')?;
    let close = rest[open..].find(')')?;
    let inner = &rest[open + 1..open + close];
    let parts: Vec<usize> = inner
        .split(',')
        .filter_map(|s| s.trim().parse::<usize>().ok())
        .collect();
    if parts.len() == 2 {
        Some((parts[0], parts[1]))
    } else {
        None
    }
}
