//! Unit tests for concave-with-holes clipping, vertical wall UV preservation, and building rebase.

use std::collections::HashSet;

use geo::MultiPolygon;
use gibraltar_core::coords::LocalBounds;
use image::{Rgb, RgbImage};

use crate::dem::DemGrid;
use crate::tile_mesh::{DecodedPrimitive, DecodedTileMesh};

use super::polygon::tri_area_3d_sq;
use super::{
    BuildingClipInput, ClipPolygon2D, ClipVertex, clip_building_from_tiles, rings_to_geo_polygon,
};

fn flat_dem(z: f32) -> DemGrid {
    DemGrid::from_raw(4, 4, vec![z; 16]).expect("flat dem")
}

#[test]
fn concave_l_shape_and_courtyard_hole_clip_exact_area() {
    let outer = vec![
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 10.0],
        [0.0, 10.0],
        [0.0, 0.0],
    ];
    let hole = vec![[3.0, 3.0], [7.0, 3.0], [7.0, 7.0], [3.0, 7.0], [3.0, 3.0]];
    let poly = rings_to_geo_polygon(&outer, &[hole]).expect("poly");
    let clip = ClipPolygon2D::from_multi_polygon(MultiPolygon::new(vec![poly])).expect("clip");

    let t1 = [
        ClipVertex {
            x: -2.0,
            y: -2.0,
            z: 15.0,
            u: 0.0,
            v: 0.0,
        },
        ClipVertex {
            x: 12.0,
            y: -2.0,
            z: 15.0,
            u: 1.0,
            v: 0.0,
        },
        ClipVertex {
            x: 12.0,
            y: 12.0,
            z: 15.0,
            u: 1.0,
            v: 1.0,
        },
    ];
    let t2 = [
        ClipVertex {
            x: -2.0,
            y: -2.0,
            z: 15.0,
            u: 0.0,
            v: 0.0,
        },
        ClipVertex {
            x: 12.0,
            y: 12.0,
            z: 15.0,
            u: 1.0,
            v: 1.0,
        },
        ClipVertex {
            x: -2.0,
            y: 12.0,
            z: 15.0,
            u: 0.0,
            v: 1.0,
        },
    ];

    let mut out = Vec::new();
    let mut dedup = HashSet::new();
    clip.clip_triangle_3d(t1, &mut out, &mut dedup);
    clip.clip_triangle_3d(t2, &mut out, &mut dedup);

    let total_area: f64 = out.iter().map(|&t| tri_area_3d_sq(t).sqrt()).sum();
    assert!(
        (total_area - 84.0).abs() < 1e-4,
        "expected 84.0 m^2, got {total_area}"
    );
}

#[test]
fn strictly_vertical_facade_wall_clips_with_exact_3d_area_and_uvs() {
    let outer = vec![
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 10.0],
        [0.0, 10.0],
        [0.0, 0.0],
    ];
    let poly = rings_to_geo_polygon(&outer, &[]).expect("poly");
    let clip = ClipPolygon2D::from_multi_polygon(MultiPolygon::new(vec![poly])).expect("clip");

    let wall_t1 = [
        ClipVertex {
            x: -5.0,
            y: 5.0,
            z: 0.0,
            u: 0.0,
            v: 0.0,
        },
        ClipVertex {
            x: 15.0,
            y: 5.0,
            z: 0.0,
            u: 1.0,
            v: 0.0,
        },
        ClipVertex {
            x: 15.0,
            y: 5.0,
            z: 10.0,
            u: 1.0,
            v: 1.0,
        },
    ];
    let wall_t2 = [
        ClipVertex {
            x: -5.0,
            y: 5.0,
            z: 0.0,
            u: 0.0,
            v: 0.0,
        },
        ClipVertex {
            x: 15.0,
            y: 5.0,
            z: 10.0,
            u: 1.0,
            v: 1.0,
        },
        ClipVertex {
            x: -5.0,
            y: 5.0,
            z: 10.0,
            u: 0.0,
            v: 1.0,
        },
    ];

    let mut out = Vec::new();
    let mut dedup = HashSet::new();
    clip.clip_triangle_3d(wall_t1, &mut out, &mut dedup);
    clip.clip_triangle_3d(wall_t2, &mut out, &mut dedup);

    let area: f64 = out.iter().map(|&t| tri_area_3d_sq(t).sqrt()).sum();
    assert!((area - 100.0).abs() < 1e-4, "vertical wall area={area}");
    for tri in &out {
        for v in tri {
            let expected_u = ((v.x + 5.0) / 20.0) as f32;
            assert!(
                (v.u - expected_u).abs() < 1e-4,
                "x={} u={} expected={}",
                v.x,
                v.u,
                expected_u
            );
        }
    }
}

#[test]
fn building_clip_rebases_obb_and_rejects_neighbor_roof_bleed() {
    let dem = flat_dem(10.0);
    let yaw_deg = 30.0_f64;
    let (s, c) = yaw_deg.to_radians().sin_cos();
    let to_world = |lx: f64, ly: f64| [100.0 + lx * c - ly * s, 100.0 + lx * s + ly * c];
    let outer = vec![
        to_world(-10.0, -5.0),
        to_world(10.0, -5.0),
        to_world(10.0, 5.0),
        to_world(-10.0, 5.0),
        to_world(-10.0, -5.0),
    ];

    let p_a = to_world(-10.0, -5.0);
    let p_b = to_world(10.0, -5.0);
    let p_c = to_world(10.0, 5.0);
    let p_d = to_world(-10.0, 5.0);
    let n_a = to_world(10.4, -5.0);
    let n_b = to_world(11.4, -5.0);
    let n_c = to_world(11.4, 5.0);
    let n_d = to_world(10.4, 5.0);

    let positions = vec![
        [p_a[0], p_a[1], 22.0],
        [p_b[0], p_b[1], 22.0],
        [p_c[0], p_c[1], 22.0],
        [p_d[0], p_d[1], 22.0],
        [n_a[0], n_a[1], 40.0],
        [n_b[0], n_b[1], 40.0],
        [n_c[0], n_c[1], 40.0],
        [n_d[0], n_d[1], 40.0],
    ];
    let uvs = vec![[0.0, 0.0]; 8];
    let tris = vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]];
    let img = RgbImage::from_pixel(64, 64, Rgb([200, 180, 160]));
    let tile = DecodedTileMesh {
        tile_id: "test_tile".to_owned(),
        local_bounds: LocalBounds {
            min_x: 50.0,
            min_y: 50.0,
            min_z: 0.0,
            max_x: 150.0,
            max_y: 150.0,
            max_z: 50.0,
        },
        primitives: vec![DecodedPrimitive::from_raw(positions, uvs, tris, Some(img))],
    };

    let input = BuildingClipInput {
        gers_id: "test-uuid",
        name: Some("Rowhouse A"),
        class: Some("residential"),
        subtype: None,
        outer_ring: &outer,
        holes: &[],
        extra_parts: &[],
        obb_yaw_deg: yaw_deg,
        obb_width_m: 10.0,
        obb_length_m: 20.0,
        buffer_m: 1.5,
        atlas_max_px: 1024,
    };

    let clipped = clip_building_from_tiles(&input, &[&tile], &dem, 1000.0)
        .expect("clip ok")
        .expect("non-empty");

    let rh = clipped
        .sidecar
        .heights
        .photo_roof_height_m
        .expect("roof height");
    assert!((rh - 12.0).abs() < 0.2, "roof height contaminated: {rh}");
    let wt = clipped.sidecar.world_transform;
    let loc = wt.world_to_local(p_c[0], p_c[1], 22.0);
    assert!(
        (loc[0] - 10.0).abs() < 1e-3 && (loc[1] - 5.0).abs() < 1e-3 && (loc[2] - 12.0).abs() < 1e-3
    );
    let back = wt.local_to_world(loc[0], loc[1], loc[2]);
    assert!(
        (back[0] - p_c[0]).abs() < 1e-4
            && (back[1] - p_c[1]).abs() < 1e-4
            && (back[2] - 22.0).abs() < 1e-4
    );
}
