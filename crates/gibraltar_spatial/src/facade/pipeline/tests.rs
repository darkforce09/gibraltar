//! Unit tests for Stage 3 orthographic detection, recessed stamping, and enterable shell assembly.

use std::collections::BTreeMap;

use gibraltar_core::coords::LocalBounds;
use gibraltar_core::ecs::{BuildingRebaseTransform, MeasuredBuildingHeights};
use image::{Rgb, RgbImage};

use crate::clip::BuildingSidecarMeta;
use crate::reconstruct::{ReconstructedBuildingMeta, ReconstructedFaceMeta, SemanticFaceClass};
use crate::tile_mesh::{DecodedPrimitive, DecodedTileMesh};

use super::{FacadeConfig, InteriorMode, OpeningKind, build_facade_detailed_building};

fn make_synthetic_building() -> (
    DecodedTileMesh,
    BuildingSidecarMeta,
    ReconstructedBuildingMeta,
) {
    let tex_w = 240u32;
    let tex_h = 140u32;
    let mut img = RgbImage::new(tex_w, tex_h);
    for py in 0..tex_h {
        let z_m = 6.0 - (py as f64 / tex_h as f64) * 7.0;
        for px in 0..tex_w {
            let u_m = (px as f64 / tex_w as f64) * 12.0;
            let shade = (180.0 + 4.0 * u_m + 3.0 * z_m).clamp(165.0, 236.0) as u8;
            let mut col = [shade, shade.saturating_sub(4), shade.saturating_sub(14)];

            let in_win_x = (1.6..=2.8).contains(&u_m)
                || (5.4..=6.6).contains(&u_m)
                || (9.2..=10.4).contains(&u_m);
            let in_upper_y = (3.6..=5.0).contains(&z_m);
            let in_lower_win = ((1.6..=2.8).contains(&u_m) || (9.2..=10.4).contains(&u_m))
                && (0.9..=2.3).contains(&z_m);
            let in_door = (5.4..=6.6).contains(&u_m) && (0.05..=2.25).contains(&z_m);

            if (in_win_x && in_upper_y) || in_lower_win {
                col = [36, 44, 54];
            } else if in_door {
                col = [42, 72, 138];
            } else if z_m < 0.0 {
                col = [25, 25, 25];
            }
            img.put_pixel(px, py, Rgb(col));
        }
    }

    let p_wall = DecodedPrimitive::from_raw(
        vec![
            [-6.0, -4.0, -1.0],
            [6.0, -4.0, -1.0],
            [6.0, -4.0, 6.0],
            [-6.0, -4.0, 6.0],
        ],
        vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
        vec![[0, 1, 2], [0, 2, 3]],
        Some(img),
    );
    let raw_mesh = DecodedTileMesh {
        tile_id: "test_facade".to_owned(),
        local_bounds: LocalBounds {
            min_x: -6.0,
            min_y: -4.0,
            min_z: -1.0,
            max_x: 6.0,
            max_y: 4.0,
            max_z: 6.0,
        },
        primitives: vec![p_wall],
    };

    let sidecar = BuildingSidecarMeta {
        gers_id: "test-stage3-01".to_owned(),
        name: Some("Synthetic Gibraltar House".to_owned()),
        class: Some("residential".to_owned()),
        subtype: None,
        world_transform: BuildingRebaseTransform {
            obb_cx: 18_200.0,
            obb_cy: 8_500.0,
            ground_z_m: 10.0,
            yaw_deg: 0.0,
            width_m: 8.0,
            length_m: 12.0,
        },
        heights: MeasuredBuildingHeights {
            dem_min_z_m: 10.0,
            dem_max_z_m: 10.0,
            dem_median_z_m: 10.0,
            photo_base_z_m: Some(10.0),
            photo_eave_z_m: Some(16.0),
            photo_roof_z_m: Some(16.0),
            photo_max_z_m: Some(16.0),
            photo_roof_height_m: Some(6.0),
            photo_eave_height_m: Some(6.0),
        },
        dem_perimeter_local_z: vec![
            [-6.0, -4.0, 0.0],
            [6.0, -4.0, 0.0],
            [6.0, 4.0, 0.0],
            [-6.0, 4.0, 0.0],
        ],
        local_footprint_outer: vec![
            [-6.0, -4.0],
            [6.0, -4.0],
            [6.0, 4.0],
            [-6.0, 4.0],
            [-6.0, -4.0],
        ],
        local_footprint_holes: vec![],
        buffer_m: 1.5,
        triangle_count: 2,
        vertex_count: 4,
        source_tile_count: 1,
        atlas_width: tex_w,
        atlas_height: tex_h,
        local_mesh_bounds: raw_mesh.local_bounds,
    };

    let south_wall = ReconstructedFaceMeta {
        face_id: 0,
        plane_id: 0,
        semantic_class: SemanticFaceClass::Wall,
        median_rgb_srgb: [208, 204, 194],
        support_sample_count: 600,
        area_m2: 84.0,
        normal: [0.0, -1.0, 0.0],
        centroid: [0.0, -4.0, 2.5],
        origin: [-6.0, -4.0, -1.0],
        u_axis: [1.0, 0.0, 0.0],
        v_axis: [0.0, 0.0, 1.0],
        width_m: 12.0,
        height_m: 7.0,
        polygon_2d: vec![[0.0, 0.0], [12.0, 0.0], [12.0, 7.0], [0.0, 7.0]],
    };

    let slope_angle = 28.0_f64.to_radians();
    let stair_face = ReconstructedFaceMeta {
        face_id: 1,
        plane_id: 1,
        semantic_class: SemanticFaceClass::StairRamp,
        median_rgb_srgb: [176, 172, 165],
        support_sample_count: 120,
        area_m2: 5.0,
        normal: [0.0, -slope_angle.sin(), slope_angle.cos()],
        centroid: [0.0, -5.1, 0.6],
        origin: [-1.0, -6.2, 0.0],
        u_axis: [1.0, 0.0, 0.0],
        v_axis: [0.0, slope_angle.cos(), slope_angle.sin()],
        width_m: 2.0,
        height_m: 2.5,
        polygon_2d: vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.5], [0.0, 2.5]],
    };
    let steep_buttress = ReconstructedFaceMeta {
        face_id: 2,
        plane_id: 2,
        semantic_class: SemanticFaceClass::StairRamp,
        median_rgb_srgb: [176, 172, 165],
        support_sample_count: 80,
        area_m2: 4.0,
        normal: [0.0, -0.88, 0.47],
        centroid: [4.0, -4.5, 0.5],
        origin: [3.0, -5.0, 0.0],
        u_axis: [1.0, 0.0, 0.0],
        v_axis: [0.0, 0.47, 0.88],
        width_m: 2.0,
        height_m: 2.0,
        polygon_2d: vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]],
    };
    let north_wall = ReconstructedFaceMeta {
        face_id: 3,
        plane_id: 3,
        semantic_class: SemanticFaceClass::Wall,
        median_rgb_srgb: [208, 204, 194],
        support_sample_count: 10,
        area_m2: 84.0,
        normal: [0.0, 1.0, 0.0],
        centroid: [0.0, 4.0, 2.5],
        origin: [6.0, 4.0, -1.0],
        u_axis: [-1.0, 0.0, 0.0],
        v_axis: [0.0, 0.0, 1.0],
        width_m: 12.0,
        height_m: 7.0,
        polygon_2d: vec![[0.0, 0.0], [12.0, 0.0], [12.0, 7.0], [0.0, 7.0]],
    };
    let east_wall = ReconstructedFaceMeta {
        face_id: 4,
        plane_id: 4,
        semantic_class: SemanticFaceClass::Wall,
        median_rgb_srgb: [208, 204, 194],
        support_sample_count: 10,
        area_m2: 56.0,
        normal: [1.0, 0.0, 0.0],
        centroid: [6.0, 0.0, 2.5],
        origin: [6.0, -4.0, -1.0],
        u_axis: [0.0, 1.0, 0.0],
        v_axis: [0.0, 0.0, 1.0],
        width_m: 8.0,
        height_m: 7.0,
        polygon_2d: vec![[0.0, 0.0], [8.0, 0.0], [8.0, 7.0], [0.0, 7.0]],
    };
    let west_wall = ReconstructedFaceMeta {
        face_id: 5,
        plane_id: 5,
        semantic_class: SemanticFaceClass::Wall,
        median_rgb_srgb: [208, 204, 194],
        support_sample_count: 10,
        area_m2: 56.0,
        normal: [-1.0, 0.0, 0.0],
        centroid: [-6.0, 0.0, 2.5],
        origin: [-6.0, 4.0, -1.0],
        u_axis: [0.0, -1.0, 0.0],
        v_axis: [0.0, 0.0, 1.0],
        width_m: 8.0,
        height_m: 7.0,
        polygon_2d: vec![[0.0, 0.0], [8.0, 0.0], [8.0, 7.0], [0.0, 7.0]],
    };

    let recon_meta = ReconstructedBuildingMeta {
        gers_id: sidecar.gers_id.clone(),
        name: sidecar.name.clone(),
        world_transform: sidecar.world_transform,
        input_triangles: 2,
        sampled_points: 600,
        detected_planes: 6,
        output_polygons: 6,
        output_triangles: 12,
        output_vertices: 24,
        is_manifold: true,
        is_closed: true,
        cgal_elapsed_ms: 15,
        estimated_floors: 2,
        estimated_floor_zs: vec![0.0, 3.0],
        semantic_counts: BTreeMap::new(),
        local_bounds: raw_mesh.local_bounds,
        faces: vec![
            south_wall,
            stair_face,
            steep_buttress,
            north_wall,
            east_wall,
            west_wall,
        ],
    };

    (raw_mesh, sidecar, recon_meta)
}

#[test]
fn ortho_detection_recovers_window_grid_blue_door_and_steps_only_walkable_stairs() {
    let (raw_mesh, sidecar, recon_meta) = make_synthetic_building();
    let cfg = FacadeConfig::default();
    let out = build_facade_detailed_building(&raw_mesh, &sidecar, &recon_meta, &cfg)
        .expect("build recessed facade");

    assert_eq!(out.meta.facades_analyzed, 1);
    assert_eq!(
        out.meta.windows_stamped, 5,
        "expected 3 upper + 2 lower windows"
    );
    assert_eq!(
        out.meta.doors_stamped, 1,
        "expected 1 ground-floor blue entrance door"
    );
    assert!(out.meta.openings.iter().all(|o| o.v_min >= 0.95));
    assert_eq!(out.meta.stairs_stepped, 1);
    assert!(out.meta.stairs[0].step_count >= 5);

    let reparsed = DecodedTileMesh::from_aligned_glb_bytes("stage3_recessed", &out.glb_bytes)
        .expect("valid stage3 glb");
    assert!(reparsed.primitives.len() >= 4);
}

#[test]
fn enterable_shell_mode_emits_floor_slabs_through_portals_and_hinged_door_nodes() {
    let (raw_mesh, sidecar, recon_meta) = make_synthetic_building();
    let cfg = FacadeConfig {
        interior_mode: InteriorMode::Shell,
        ..FacadeConfig::default()
    };
    let out = build_facade_detailed_building(&raw_mesh, &sidecar, &recon_meta, &cfg)
        .expect("build enterable shell");

    assert_eq!(out.meta.interior_mode, InteriorMode::Shell);
    assert_eq!(
        out.meta.floor_slabs_built, 2,
        "expected ground + upper interior floor slabs"
    );
    assert!(
        out.meta.interior_slabs[1].stairwell_cutout_xy.is_some(),
        "upper floor slab should have a stairwell cutout"
    );
    let door = out
        .meta
        .openings
        .iter()
        .find(|o| o.kind == OpeningKind::EntranceDoor)
        .expect("entrance door present");
    assert!(door.is_enterable_portal);
    assert_eq!(door.door_selection_name.as_deref(), Some("door_1"));
    assert!(door.hinge_pivot_local.is_some());

    let reparsed = DecodedTileMesh::from_aligned_glb_bytes("stage3_shell", &out.glb_bytes)
        .expect("valid shell glb");
    assert!(reparsed.primitives.len() >= 6);
}
