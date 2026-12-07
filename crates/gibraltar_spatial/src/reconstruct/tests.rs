//! Unit tests for oriented point sampling, party-wall closure, and Stage 2 color/semantic GLB roundtrips.

use gibraltar_core::coords::LocalBounds;
use gibraltar_core::ecs::{BuildingRebaseTransform, MeasuredBuildingHeights};
use image::{Rgb, RgbImage};

use crate::clip::BuildingSidecarMeta;
use crate::tile_mesh::{DecodedPrimitive, DecodedTileMesh};

use super::{
    CgalKsrFace, CgalKsrOutputMeta, ColoredOrientedSample, SampleConfig, SemanticFaceClass,
    build_reconstructed_from_parsed, sample_building_oriented_points,
};

fn sample_sidecar() -> BuildingSidecarMeta {
    BuildingSidecarMeta {
        gers_id: "test-ksr-01".to_owned(),
        name: Some("Test Villa".to_owned()),
        class: Some("residential".to_owned()),
        subtype: None,
        world_transform: BuildingRebaseTransform {
            obb_cx: 18_500.0,
            obb_cy: 8_500.0,
            ground_z_m: 20.0,
            yaw_deg: 10.0,
            width_m: 8.0,
            length_m: 10.0,
        },
        heights: MeasuredBuildingHeights {
            dem_min_z_m: 19.5,
            dem_max_z_m: 20.5,
            dem_median_z_m: 20.0,
            photo_base_z_m: Some(20.0),
            photo_eave_z_m: Some(26.0),
            photo_roof_z_m: Some(29.0),
            photo_max_z_m: Some(29.2),
            photo_roof_height_m: Some(9.0),
            photo_eave_height_m: Some(6.0),
        },
        dem_perimeter_local_z: vec![[-5.0, -4.0, 0.0], [5.0, 4.0, 0.0]],
        local_footprint_outer: vec![
            [-5.0, -4.0],
            [5.0, -4.0],
            [5.0, 4.0],
            [-5.0, 4.0],
            [-5.0, -4.0],
        ],
        local_footprint_holes: vec![],
        buffer_m: 1.5,
        triangle_count: 100,
        vertex_count: 80,
        source_tile_count: 1,
        atlas_width: 256,
        atlas_height: 256,
        local_mesh_bounds: LocalBounds {
            min_x: -6.0,
            min_y: -5.0,
            min_z: -0.5,
            max_x: 6.0,
            max_y: 5.0,
            max_z: 9.0,
        },
    }
}

#[test]
fn sampler_filters_outside_foliage_and_preserves_building_roof_color() {
    let sidecar = sample_sidecar();
    let roof_img = RgbImage::from_pixel(8, 8, Rgb([180, 95, 65]));
    let p_roof = DecodedPrimitive::from_raw(
        vec![
            [-4.0, -3.0, 7.0],
            [4.0, -3.0, 7.0],
            [4.0, 3.0, 7.0],
            [-4.0, 3.0, 7.0],
        ],
        vec![[0.5, 0.5]; 4],
        vec![[0, 1, 2], [0, 2, 3]],
        Some(roof_img),
    );
    let tree_img = RgbImage::from_pixel(8, 8, Rgb([45, 128, 42]));
    let p_tree = DecodedPrimitive::from_raw(
        vec![
            [5.8, -1.0, 3.5],
            [6.4, -1.0, 3.5],
            [6.4, 1.0, 4.5],
            [5.8, 1.0, 4.5],
        ],
        vec![[0.5, 0.5]; 4],
        vec![[0, 1, 2], [0, 2, 3]],
        Some(tree_img),
    );
    let mesh = DecodedTileMesh {
        tile_id: "bldg_test".to_owned(),
        local_bounds: sidecar.local_mesh_bounds,
        primitives: vec![p_roof, p_tree],
    };
    let sampled = sample_building_oriented_points(&mesh, &sidecar, &SampleConfig::default());
    assert_eq!(sampled.filtered_clutter_triangles, 2);
    assert!(sampled.samples.len() >= 4_000);
    assert_eq!(sampled.samples[0].rgb, [180, 95, 65]);
    assert!(sampled.party_wall_points > 0);
}

#[test]
fn party_wall_closure_fills_blind_edges_but_skips_photogrammetry_covered_facade() {
    let sidecar = sample_sidecar();
    let wall_img = RgbImage::from_pixel(8, 8, Rgb([218, 204, 182]));
    let roof_img = RgbImage::from_pixel(8, 8, Rgb([175, 92, 66]));
    let p_roof = DecodedPrimitive::from_raw(
        vec![
            [-5.0, -4.0, 6.0],
            [5.0, -4.0, 6.0],
            [5.0, 4.0, 6.0],
            [-5.0, 4.0, 6.0],
        ],
        vec![[0.5, 0.5]; 4],
        vec![[0, 1, 2], [0, 2, 3]],
        Some(roof_img),
    );
    let p_south_wall = DecodedPrimitive::from_raw(
        vec![
            [-5.0, -4.0, 0.0],
            [5.0, -4.0, 0.0],
            [5.0, -4.0, 6.0],
            [-5.0, -4.0, 6.0],
        ],
        vec![[0.5, 0.5]; 4],
        vec![[0, 1, 2], [0, 2, 3]],
        Some(wall_img),
    );
    let mesh = DecodedTileMesh {
        tile_id: "bldg_party_test".to_owned(),
        local_bounds: sidecar.local_mesh_bounds,
        primitives: vec![p_roof, p_south_wall],
    };
    let cfg = SampleConfig {
        add_bottom_cap: false,
        close_party_walls: true,
        ..SampleConfig::default()
    };
    let sampled = sample_building_oriented_points(&mesh, &sidecar, &cfg);
    assert!(sampled.party_wall_points > 0);
    let synth_start = sampled.samples.len() - sampled.party_wall_points;
    let synth = &sampled.samples[synth_start..];
    assert!(
        synth.iter().all(|s| s.normal[1] > -0.5),
        "Covered South facade must stay 100% photogrammetry-driven"
    );
    assert!(synth.iter().any(|s| s.normal[0] > 0.9));
    assert!(synth.iter().any(|s| s.normal[1] > 0.9));
    assert!(synth.iter().any(|s| s.normal[0] < -0.9));

    let flat_ground = DecodedPrimitive::from_raw(
        vec![
            [-5.0, -4.0, 0.1],
            [5.0, -4.0, 0.1],
            [5.0, 4.0, 0.1],
            [-5.0, 4.0, 0.1],
        ],
        vec![[0.5, 0.5]; 4],
        vec![[0, 1, 2], [0, 2, 3]],
        Some(RgbImage::from_pixel(8, 8, Rgb([60, 100, 180]))),
    );
    let court_mesh = DecodedTileMesh {
        tile_id: "bldg_court_test".to_owned(),
        local_bounds: sidecar.local_mesh_bounds,
        primitives: vec![flat_ground],
    };
    let court_sampled = sample_building_oriented_points(&court_mesh, &sidecar, &cfg);
    assert_eq!(court_sampled.party_wall_points, 0);
}

#[test]
fn color_transfer_and_semantic_glb_roundtrip_preserves_colors_and_classes() {
    let sidecar = sample_sidecar();
    let verts = vec![
        [-5.0, -4.0, 0.0],
        [5.0, -4.0, 0.0],
        [5.0, -4.0, 6.0],
        [-5.0, -4.0, 6.0],
        [-6.0, -5.0, 6.0],
        [6.0, -5.0, 6.0],
        [6.0, 0.0, 9.0],
        [-6.0, 0.0, 9.0],
    ];
    let cgal_meta = CgalKsrOutputMeta {
        input_points: 500,
        detected_planes: 3,
        total_planes: 3,
        merged_coplanar_edges: 0,
        output_vertices: verts.len(),
        output_polygons: 3,
        output_triangles: 6,
        is_manifold: true,
        is_closed: true,
        elapsed_ms: 42,
        faces: vec![
            CgalKsrFace {
                face_id: 0,
                plane_id: 0,
                vertex_indices: vec![0, 1, 2, 3],
                normal: [0.0, -1.0, 0.0],
                area_m2: 60.0,
                centroid: [0.0, -4.0, 3.0],
                origin: [-5.0, -4.0, 0.0],
                u_axis: [1.0, 0.0, 0.0],
                v_axis: [0.0, 0.0, 1.0],
                width_m: 10.0,
                height_m: 6.0,
            },
            CgalKsrFace {
                face_id: 1,
                plane_id: 1,
                vertex_indices: vec![4, 5, 6, 7],
                normal: [0.0, -0.5145, 0.8575],
                area_m2: 70.0,
                centroid: [0.0, -2.5, 7.5],
                origin: [-6.0, -5.0, 6.0],
                u_axis: [1.0, 0.0, 0.0],
                v_axis: [0.0, 0.8575, 0.5145],
                width_m: 12.0,
                height_m: 5.83,
            },
            CgalKsrFace {
                face_id: 2,
                plane_id: 2,
                vertex_indices: vec![4, 5, 2, 3],
                normal: [0.0, 0.0, -1.0],
                area_m2: 11.0,
                centroid: [0.0, -4.5, 6.0],
                origin: [-6.0, -5.0, 6.0],
                u_axis: [1.0, 0.0, 0.0],
                v_axis: [0.0, 1.0, 0.0],
                width_m: 12.0,
                height_m: 1.0,
            },
        ],
    };

    let mut samples = Vec::new();
    for i in 0..20 {
        let x = -4.0 + i as f32 * 0.4;
        samples.push(ColoredOrientedSample {
            pos: [x, -4.0, 3.0],
            normal: [0.0, -1.0, 0.0],
            rgb: [225, 210, 185],
        });
        samples.push(ColoredOrientedSample {
            pos: [x, -2.5, 7.5],
            normal: [0.0, -0.5145, 0.8575],
            rgb: [175, 90, 62],
        });
    }
    samples.push(ColoredOrientedSample {
        pos: [0.0, -4.0, 3.0],
        normal: [0.0, -1.0, 0.0],
        rgb: [12, 12, 12],
    });
    samples.push(ColoredOrientedSample {
        pos: [0.1, -4.0, 3.0],
        normal: [0.0, -1.0, 0.0],
        rgb: [15, 14, 14],
    });

    let out = build_reconstructed_from_parsed(&verts, &cgal_meta, &samples, 1000, &sidecar)
        .expect("build glb");

    assert_eq!(out.wall_count, 1);
    assert_eq!(out.roof_count, 1);
    assert_eq!(out.overhang_count, 1);
    assert_eq!(out.meta.faces[0].semantic_class, SemanticFaceClass::Wall);
    assert_eq!(out.meta.faces[0].median_rgb_srgb, [225, 210, 185]);
    assert_eq!(
        out.meta.faces[1].semantic_class,
        SemanticFaceClass::RoofPitched
    );
    assert_eq!(out.meta.faces[1].median_rgb_srgb, [175, 90, 62]);
    assert_eq!(
        out.meta.faces[2].semantic_class,
        SemanticFaceClass::OverhangSoffit
    );
    let reparsed =
        DecodedTileMesh::from_aligned_glb_bytes("ksr", &out.glb_bytes).expect("valid glb");
    assert_eq!(reparsed.primitives.len(), 3);
}
