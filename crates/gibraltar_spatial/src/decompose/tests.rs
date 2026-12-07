//! Unit tests for cell-streamed vehicle stripping, tree clustering, wall segmentation, and cliffs.

use gibraltar_core::coords::LocalBounds;
use gibraltar_core::ecs::CellKey;
use image::{Rgb, RgbImage};

use crate::clip::rings_to_geo_polygon;
use crate::dem::DemGrid;
use crate::tile_mesh::{DecodedPrimitive, DecodedTileMesh};

use super::{
    DecomposeConfig, LinearInfraInput, RoadLineInput, VegPriorKind, VegPriorPolygon, decompose_cell,
};

fn add_quad(
    pos: &mut Vec<[f64; 3]>,
    uvs: &mut Vec<[f32; 2]>,
    tris: &mut Vec<[u32; 3]>,
    pts: [[f64; 3]; 4],
) {
    let base = pos.len() as u32;
    pos.extend_from_slice(&pts);
    uvs.extend_from_slice(&[[0.5, 0.5]; 4]);
    tris.push([base, base + 1, base + 2]);
    tris.push([base, base + 2, base + 3]);
}

#[test]
fn scene_decomposition_strips_vehicles_clusters_trees_segments_walls_and_isolates_cliffs() {
    let n = 101usize;
    let mut dem_data = vec![10.0f32; n * n];
    for r in 0..n {
        let y = 1000.0 * (1.0 - r as f64 / (n - 1) as f64);
        let z = if y <= 190.0 {
            10.0
        } else if y >= 210.0 {
            40.0
        } else {
            10.0 + (y - 190.0) * 1.5
        } as f32;
        for c in 0..n {
            dem_data[r * n + c] = z;
        }
    }
    let dem = DemGrid::from_raw(n, n, dem_data).expect("dem");
    let cell = CellKey::from_coords(0, 0);

    let mut p1_pos = Vec::new();
    let mut p1_uv = Vec::new();
    let mut p1_tri = Vec::new();

    for x in (20..80).step_by(4) {
        let xf = x as f64;
        add_quad(
            &mut p1_pos,
            &mut p1_uv,
            &mut p1_tri,
            [
                [xf, 46.0, 10.0],
                [xf + 4.0, 46.0, 10.0],
                [xf + 4.0, 54.0, 10.0],
                [xf, 54.0, 10.0],
            ],
        );
    }
    let (x0, x1, y0, y1, z0, z1) = (48.0, 52.0, 49.0, 51.0, 10.1, 11.6);
    add_quad(
        &mut p1_pos,
        &mut p1_uv,
        &mut p1_tri,
        [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
    );
    add_quad(
        &mut p1_pos,
        &mut p1_uv,
        &mut p1_tri,
        [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
    );
    add_quad(
        &mut p1_pos,
        &mut p1_uv,
        &mut p1_tri,
        [[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]],
    );
    add_quad(
        &mut p1_pos,
        &mut p1_uv,
        &mut p1_tri,
        [[x1, y1, z0], [x0, y1, z0], [x0, y1, z1], [x1, y1, z1]],
    );
    add_quad(
        &mut p1_pos,
        &mut p1_uv,
        &mut p1_tri,
        [[x0, y1, z0], [x0, y0, z0], [x0, y0, z1], [x0, y1, z1]],
    );

    add_quad(
        &mut p1_pos,
        &mut p1_uv,
        &mut p1_tri,
        [
            [200.0, 200.0, 22.0],
            [220.0, 200.0, 22.0],
            [220.0, 204.0, 37.0],
            [200.0, 204.0, 37.0],
        ],
    );
    add_quad(
        &mut p1_pos,
        &mut p1_uv,
        &mut p1_tri,
        [
            [10.0, 10.0, 10.0],
            [10.0, 20.0, 10.0],
            [20.0, 20.0, 10.0],
            [20.0, 10.0, 10.0],
        ],
    );

    let gray_img = RgbImage::from_pixel(16, 16, Rgb([130, 130, 130]));
    let prim_gray = DecodedPrimitive::from_raw(p1_pos, p1_uv, p1_tri, Some(gray_img));

    let mut p2_pos = Vec::new();
    let mut p2_uv = Vec::new();
    let mut p2_tri = Vec::new();
    for ix in -3i32..3 {
        for iy in -3i32..3 {
            let x = 120.0 + ix as f64;
            let y = 120.0 + iy as f64;
            let h_at = |px: f64, py: f64| -> f64 {
                let r2 = (px - 120.0).powi(2) + (py - 120.0).powi(2);
                10.0 + (9.0 * (1.0 - r2 / 18.0)).max(2.0)
            };
            add_quad(
                &mut p2_pos,
                &mut p2_uv,
                &mut p2_tri,
                [
                    [x, y, h_at(x, y)],
                    [x + 1.0, y, h_at(x + 1.0, y)],
                    [x + 1.0, y + 1.0, h_at(x + 1.0, y + 1.0)],
                    [x, y + 1.0, h_at(x, y + 1.0)],
                ],
            );
        }
    }
    let green_img = RgbImage::from_pixel(16, 16, Rgb([62, 115, 52]));
    let prim_green = DecodedPrimitive::from_raw(p2_pos, p2_uv, p2_tri, Some(green_img));

    let tile = DecodedTileMesh {
        tile_id: "synth_cell".to_owned(),
        local_bounds: LocalBounds {
            min_x: 0.0,
            min_y: 0.0,
            min_z: 0.0,
            max_x: 300.0,
            max_y: 300.0,
            max_z: 50.0,
        },
        primitives: vec![prim_gray, prim_green],
    };

    let roads = vec![RoadLineInput {
        class: "primary".to_owned(),
        half_width_m: 4.5,
        points: vec![[20.0, 50.0], [80.0, 50.0]],
    }];

    let forest_poly = rings_to_geo_polygon(
        &[
            [105.0, 105.0],
            [135.0, 105.0],
            [135.0, 135.0],
            [105.0, 135.0],
            [105.0, 105.0],
        ],
        &[],
    )
    .expect("forest poly");
    let veg_priors = vec![VegPriorPolygon {
        kind_tag: VegPriorKind::Forest,
        poly: forest_poly,
    }];

    let infra_lines = vec![LinearInfraInput {
        entity_id_bytes: [7u8; 16],
        id_str: "07070707-0707-0707-0707-070707070707".to_owned(),
        class: "city_wall".to_owned(),
        subtype: Some("barrier".to_owned()),
        name: Some("Line Wall".to_owned()),
        points: vec![[300.0, 300.0], [324.0, 300.0]],
    }];

    let out = decompose_cell(
        cell,
        &[&tile],
        &[],
        &roads,
        &veg_priors,
        &infra_lines,
        &dem,
        1000.0,
        &DecomposeConfig::default(),
    )
    .expect("decompose");

    assert!(
        out.vehicle_tris_stripped >= 8,
        "expected car stripped, got {}",
        out.vehicle_tris_stripped
    );
    assert_eq!(out.vehicle_clusters, 1);
    assert_eq!(
        out.trees.len(),
        1,
        "expected 1 pine cluster, got {:?}",
        out.trees
    );
    assert!(out.trees[0].canopy_height_m > 7.5);
    assert_eq!(out.trees[0].biome_class, "mediterranean_pine");
    assert_eq!(
        out.infra_segments.len(),
        3,
        "24 m city wall -> 3 x 8 m segments"
    );
    assert!((out.infra_segments[0].length_m - 8.0).abs() < 1e-4);
    assert_eq!(out.cliff_tris, 2);
    assert!(out.cliff_area_m2 > 250.0);
    assert_eq!(out.cliff_chunks.len(), 1);
}
