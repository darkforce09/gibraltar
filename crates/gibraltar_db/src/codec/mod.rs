//! Compact little-endian binary 2D geometry codec for SQLite storage.

#[cfg(test)]
mod tests;

use crate::error::{DbError, DbResult};

/// Geometry representation stored in `geometries.coords_blob` in local `EPSG:25830` metres.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum GeometryType {
    Polygon2D = 0,
    MultiPolygon2D = 1,
    LineString2D = 2,
    Point2D = 3,
}

impl GeometryType {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Polygon2D),
            1 => Some(Self::MultiPolygon2D),
            2 => Some(Self::LineString2D),
            3 => Some(Self::Point2D),
            _ => None,
        }
    }
}

/// Compact little-endian binary geometry container for fast cell-streamed ECS hydration.
#[derive(Debug, Clone, PartialEq)]
pub struct GeometryBlob {
    pub geom_type: GeometryType,
    pub rings: Vec<Vec<[f64; 2]>>,
}

impl GeometryBlob {
    pub fn polygon(outer: Vec<[f64; 2]>, holes: Vec<Vec<[f64; 2]>>) -> Self {
        let mut rings = Vec::with_capacity(1 + holes.len());
        rings.push(outer);
        rings.extend(holes);
        Self {
            geom_type: GeometryType::Polygon2D,
            rings,
        }
    }

    pub fn linestring(points: Vec<[f64; 2]>) -> Self {
        Self {
            geom_type: GeometryType::LineString2D,
            rings: vec![points],
        }
    }

    pub fn point(x: f64, y: f64) -> Self {
        Self {
            geom_type: GeometryType::Point2D,
            rings: vec![vec![[x, y]]],
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let total_pts: usize = self.rings.iter().map(Vec::len).sum();
        let mut out = Vec::with_capacity(4 + self.rings.len() * 4 + total_pts * 16);
        out.extend_from_slice(&(self.rings.len() as u32).to_le_bytes());
        for ring in &self.rings {
            out.extend_from_slice(&(ring.len() as u32).to_le_bytes());
            for &[x, y] in ring {
                out.extend_from_slice(&x.to_le_bytes());
                out.extend_from_slice(&y.to_le_bytes());
            }
        }
        out
    }

    pub fn decode(geom_type: GeometryType, bytes: &[u8]) -> DbResult<Self> {
        if bytes.len() < 4 {
            return Err(DbError::InvalidGeometryBlob {
                reason: "blob shorter than 4-byte ring count".to_owned(),
            });
        }
        let ring_count = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
        let mut off = 4usize;
        let mut rings = Vec::with_capacity(ring_count);

        for _ in 0..ring_count {
            if off + 4 > bytes.len() {
                return Err(DbError::InvalidGeometryBlob {
                    reason: "truncated ring point count".to_owned(),
                });
            }
            let pt_count =
                u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
                    as usize;
            off += 4;
            let needed = pt_count.saturating_mul(16);
            if off + needed > bytes.len() {
                return Err(DbError::InvalidGeometryBlob {
                    reason: "truncated coordinate array".to_owned(),
                });
            }
            let mut ring = Vec::with_capacity(pt_count);
            for _ in 0..pt_count {
                let x = f64::from_le_bytes([
                    bytes[off],
                    bytes[off + 1],
                    bytes[off + 2],
                    bytes[off + 3],
                    bytes[off + 4],
                    bytes[off + 5],
                    bytes[off + 6],
                    bytes[off + 7],
                ]);
                let y = f64::from_le_bytes([
                    bytes[off + 8],
                    bytes[off + 9],
                    bytes[off + 10],
                    bytes[off + 11],
                    bytes[off + 12],
                    bytes[off + 13],
                    bytes[off + 14],
                    bytes[off + 15],
                ]);
                off += 16;
                ring.push([x, y]);
            }
            rings.push(ring);
        }

        Ok(Self { geom_type, rings })
    }
}
