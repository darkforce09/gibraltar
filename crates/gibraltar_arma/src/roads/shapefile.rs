//! Binary Esri Shapefile (`.shp`, `.shx`, `.dbf`) writer for Arma 3 `newRoadsShape`.

use std::path::Path;

use gibraltar_core::config::RoadTypeConfig;

use crate::error::{ArmaError, ArmaResult};
use crate::roads::{RoadPolyline, render_roadslib_cfg};

#[derive(Debug, Clone, Copy)]
pub struct RoadShapefileStats {
    pub polyline_count: usize,
    pub vertex_count: usize,
}

/// Writes `roads.shp`, `roads.shx`, `roads.dbf`, and `roadslib.cfg` inside `roads_dir`.
///
/// Shifts every coordinate by `+false_easting_m` along X to match Arma 3's `200,000 m` false
/// easting convention for `newRoadsShape`.
pub fn write_roads_shapefile_set(
    roads_dir: &Path,
    roads: &[RoadPolyline],
    road_types: &[RoadTypeConfig],
    false_easting_m: f64,
) -> ArmaResult<RoadShapefileStats> {
    std::fs::create_dir_all(roads_dir).map_err(|source| ArmaError::Io {
        path: roads_dir.to_path_buf(),
        source,
    })?;

    let mut sorted: Vec<RoadPolyline> = roads
        .iter()
        .filter(|r| r.points.len() >= 2)
        .map(|r| RoadPolyline {
            road_id: r.road_id,
            points: r
                .points
                .iter()
                .map(|&[x, y]| [x + false_easting_m, y])
                .collect(),
        })
        .collect();
    sorted.sort_by_key(|r| r.road_id);

    let mut shp_records: Vec<u8> = Vec::new();
    let mut shx_entries: Vec<(i32, i32)> = Vec::with_capacity(sorted.len());
    let mut g_xmin = f64::INFINITY;
    let mut g_ymin = f64::INFINITY;
    let mut g_xmax = f64::NEG_INFINITY;
    let mut g_ymax = f64::NEG_INFINITY;
    let mut offset_words: i32 = 50;
    let mut vertex_count = 0usize;

    for (idx, road) in sorted.iter().enumerate() {
        let rec_idx = (idx + 1) as i32;
        let mut rxmin = f64::INFINITY;
        let mut rymin = f64::INFINITY;
        let mut rxmax = f64::NEG_INFINITY;
        let mut rymax = f64::NEG_INFINITY;
        for &[px, py] in &road.points {
            rxmin = rxmin.min(px);
            rxmax = rxmax.max(px);
            rymin = rymin.min(py);
            rymax = rymax.max(py);
        }
        g_xmin = g_xmin.min(rxmin);
        g_xmax = g_xmax.max(rxmax);
        g_ymin = g_ymin.min(rymin);
        g_ymax = g_ymax.max(rymax);

        let n_pts = road.points.len();
        vertex_count += n_pts;
        let content_bytes = 4 + 32 + 4 + 4 + 4 + 16 * n_pts;
        let content_words = (content_bytes / 2) as i32;

        shp_records.extend_from_slice(&rec_idx.to_be_bytes());
        shp_records.extend_from_slice(&content_words.to_be_bytes());
        shp_records.extend_from_slice(&3i32.to_le_bytes()); // PolyLine
        shp_records.extend_from_slice(&rxmin.to_le_bytes());
        shp_records.extend_from_slice(&rymin.to_le_bytes());
        shp_records.extend_from_slice(&rxmax.to_le_bytes());
        shp_records.extend_from_slice(&rymax.to_le_bytes());
        shp_records.extend_from_slice(&1i32.to_le_bytes()); // numParts
        shp_records.extend_from_slice(&(n_pts as i32).to_le_bytes());
        shp_records.extend_from_slice(&0i32.to_le_bytes()); // part 0 start
        for &[px, py] in &road.points {
            shp_records.extend_from_slice(&px.to_le_bytes());
            shp_records.extend_from_slice(&py.to_le_bytes());
        }

        shx_entries.push((offset_words, content_words));
        offset_words += 4 + content_words;
    }

    if sorted.is_empty() {
        g_xmin = 0.0;
        g_ymin = 0.0;
        g_xmax = 0.0;
        g_ymax = 0.0;
    }

    let make_header = |file_len_words: i32| -> [u8; 100] {
        let mut hdr = [0u8; 100];
        hdr[0..4].copy_from_slice(&9994i32.to_be_bytes());
        hdr[24..28].copy_from_slice(&file_len_words.to_be_bytes());
        hdr[28..32].copy_from_slice(&1000i32.to_le_bytes());
        hdr[32..36].copy_from_slice(&3i32.to_le_bytes());
        hdr[36..44].copy_from_slice(&g_xmin.to_le_bytes());
        hdr[44..52].copy_from_slice(&g_ymin.to_le_bytes());
        hdr[52..60].copy_from_slice(&g_xmax.to_le_bytes());
        hdr[60..68].copy_from_slice(&g_ymax.to_le_bytes());
        hdr
    };

    let mut shp_bytes = Vec::with_capacity(100 + shp_records.len());
    shp_bytes.extend_from_slice(&make_header(offset_words));
    shp_bytes.extend_from_slice(&shp_records);
    let shp_path = roads_dir.join("roads.shp");
    std::fs::write(&shp_path, shp_bytes).map_err(|source| ArmaError::Io {
        path: shp_path,
        source,
    })?;

    let mut shx_bytes = Vec::with_capacity(100 + shx_entries.len() * 8);
    shx_bytes.extend_from_slice(&make_header(50 + (shx_entries.len() as i32) * 4));
    for (off_w, len_w) in shx_entries {
        shx_bytes.extend_from_slice(&off_w.to_be_bytes());
        shx_bytes.extend_from_slice(&len_w.to_be_bytes());
    }
    let shx_path = roads_dir.join("roads.shx");
    std::fs::write(&shx_path, shx_bytes).map_err(|source| ArmaError::Io {
        path: shx_path,
        source,
    })?;

    let n_rec = sorted.len() as u32;
    let hdr_len: u16 = 32 + 2 * 32 + 1;
    let rec_len: u16 = 1 + 10 + 10;
    let mut dbf =
        Vec::with_capacity(usize::from(hdr_len) + sorted.len() * usize::from(rec_len) + 1);
    dbf.extend_from_slice(&[3u8, 26, 12, 7]);
    dbf.extend_from_slice(&n_rec.to_le_bytes());
    dbf.extend_from_slice(&hdr_len.to_le_bytes());
    dbf.extend_from_slice(&rec_len.to_le_bytes());
    dbf.extend_from_slice(&[0u8; 20]);

    for field in [b"ID\0\0\0\0\0\0\0\0\0", b"ORDER\0\0\0\0\0\0"] {
        dbf.extend_from_slice(field);
        dbf.push(b'N');
        dbf.extend_from_slice(&[0u8; 4]);
        dbf.push(10);
        dbf.push(0);
        dbf.extend_from_slice(&[0u8; 14]);
    }
    dbf.push(0x0D);
    for (i, road) in sorted.iter().enumerate() {
        let order_i = i + 1;
        dbf.extend_from_slice(format!(" {:10}{:10}", road.road_id, order_i).as_bytes());
    }
    dbf.push(0x1A);

    let dbf_path = roads_dir.join("roads.dbf");
    std::fs::write(&dbf_path, dbf).map_err(|source| ArmaError::Io {
        path: dbf_path,
        source,
    })?;

    let cfg_path = roads_dir.join("roadslib.cfg");
    std::fs::write(&cfg_path, render_roadslib_cfg(road_types)).map_err(|source| ArmaError::Io {
        path: cfg_path,
        source,
    })?;

    Ok(RoadShapefileStats {
        polyline_count: sorted.len(),
        vertex_count,
    })
}
