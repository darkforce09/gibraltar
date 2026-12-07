//! Arma 3 road network compiler: Ramer-Douglas-Peucker simplification, Esri Shapefile writer,
//! and declarative `roadslib.cfg` renderer.

pub mod shapefile;

#[cfg(test)]
mod tests;

use gibraltar_core::config::RoadTypeConfig;

pub use shapefile::{RoadShapefileStats, write_roads_shapefile_set};

/// One road polyline tagged with its `roadslib.cfg` numeric road class ID (`1..=N`).
#[derive(Debug, Clone)]
pub struct RoadPolyline {
    pub road_id: i32,
    pub points: Vec<[f64; 2]>,
}

/// Simplifies a 2D polyline with iterative Ramer-Douglas-Peucker (`eps_m` max deviation in metres).
pub fn rdp_simplify(pts: &[[f64; 2]], eps_m: f64) -> Vec<[f64; 2]> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    let eps2 = eps_m * eps_m;

    while let Some((a, b)) = stack.pop() {
        if b - a <= 1 {
            continue;
        }
        let [ax, ay] = pts[a];
        let [bx, by] = pts[b];
        let dx = bx - ax;
        let dy = by - ay;
        let seg_len2 = dx * dx + dy * dy;
        let mut max_d2 = -1.0;
        let mut best_i = None;

        for (i, &[px, py]) in pts.iter().enumerate().take(b).skip(a + 1) {
            let d2 = if seg_len2 <= 1e-12 {
                (px - ax).powi(2) + (py - ay).powi(2)
            } else {
                let t = (((px - ax) * dx + (py - ay) * dy) / seg_len2).clamp(0.0, 1.0);
                let qx = ax + t * dx;
                let qy = ay + t * dy;
                (px - qx).powi(2) + (py - qy).powi(2)
            };
            if d2 > max_d2 {
                max_d2 = d2;
                best_i = Some(i);
            }
        }

        if max_d2 > eps2
            && let Some(idx) = best_i
        {
            keep[idx] = true;
            stack.push((a, idx));
            stack.push((idx, b));
        }
    }

    pts.iter()
        .zip(keep)
        .filter_map(|(&p, k)| k.then_some(p))
        .collect()
}

/// Renders Arma 3's `roadslib.cfg` from declarative `gibraltar.toml` `[[world_49km.road_types]]`.
pub fn render_roadslib_cfg(road_types: &[RoadTypeConfig]) -> String {
    let mut out = String::from("class RoadTypesLibrary {\n");
    for rt in road_types {
        out.push_str(&format!(
            "\tclass {} {{\n\
             \t\twidth = {:.1};\n\
             \t\tmainStrTex = \"{}\";\n\
             \t\tmainTerTex = \"{}\";\n\
             \t\tmainMat = \"{}\";\n\
             \t\tmap = \"{}\";\n\
             \t\tAIpathOffset = {};\n\
             \t}};\n",
            rt.class_name,
            rt.width_m,
            rt.main_str_tex,
            rt.main_ter_tex,
            rt.main_mat,
            rt.map_type,
            rt.ai_path_offset
        ));
    }
    out.push_str("};\n");
    out
}
