//! Stage 3 3D facade stamping orchestrator: wall hole-punching, openings, stepped stairs,
//! enterable interior shells, and glTF `.glb` packaging.

mod interior;
mod openings;
mod pack;
mod primitives;
mod stairs;

use std::collections::BTreeMap;

use gibraltar_core::coords::LocalBounds;
use glam::DVec3;

use crate::clip::BuildingSidecarMeta;
use crate::error::SpatialResult;
use crate::facade::{
    DetectedOpening, FacadeConfig, InteriorFloorSlabMeta, InteriorMode, OpeningKind,
    SteppedStairMeta,
};
use crate::reconstruct::{ReconstructedBuildingMeta, SemanticFaceClass};

use interior::build_interior_floor_slabs;
use openings::{build_hinged_door_node, stamp_opening_3d};
use pack::pack_facade_glb;
use primitives::{
    FacadeMat, HingedDoorNode, PrimBuf, emit_planar_polygon_with_holes, opening_contour_2d,
};
use stairs::try_build_stepped_stair;

pub(crate) struct StampedAssemblyResult {
    pub glb_bytes: Vec<u8>,
    pub output_triangles: u64,
    pub output_vertices: u64,
    pub stairs_stepped: Vec<SteppedStairMeta>,
    pub interior_slabs: Vec<InteriorFloorSlabMeta>,
    pub local_bounds: LocalBounds,
}

/// Punches detected 2D openings into CGAL KSR walls, stamps 3D architectural windows/doors/arches/
/// shutters, steps qualifying exterior stair ramps, and optionally builds an enterable interior shell.
pub(crate) fn assemble_stamped_building_glb(
    recon_meta: &ReconstructedBuildingMeta,
    sidecar: &BuildingSidecarMeta,
    openings: &mut [DetectedOpening],
    config: &FacadeConfig,
) -> SpatialResult<StampedAssemblyResult> {
    let mut main_prims: BTreeMap<FacadeMat, PrimBuf> = BTreeMap::new();
    let mut door_nodes: Vec<HingedDoorNode> = Vec::new();
    let mut stairs_stepped: Vec<SteppedStairMeta> = Vec::new();
    let mut interior_slabs: Vec<InteriorFloorSlabMeta> = Vec::new();

    let mut openings_by_face: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (idx, op) in openings.iter().enumerate() {
        openings_by_face.entry(op.face_id).or_default().push(idx);
    }

    let ground_z = sidecar.world_transform.ground_z_m;
    let dem_min_local = sidecar.heights.dem_min_z_m - ground_z;
    let dem_max_local = sidecar.heights.dem_max_z_m - ground_z;

    let mut next_door_num = 1usize;

    for face in &recon_meta.faces {
        if face.polygon_2d.len() < 3 {
            continue;
        }

        if let Some(stair_meta) = try_build_stepped_stair(
            face,
            dem_min_local,
            dem_max_local,
            main_prims
                .entry(FacadeMat::StairStep)
                .or_insert_with(PrimBuf::new),
        ) {
            stairs_stepped.push(stair_meta);
            continue;
        }

        let origin = DVec3::from_array(face.origin);
        let u_axis = DVec3::from_array(face.u_axis).normalize_or_zero();
        let v_axis = DVec3::from_array(face.v_axis).normalize_or_zero();
        let n_axis = DVec3::from_array(face.normal).normalize_or_zero();

        let face_opening_indices = openings_by_face
            .get(&face.face_id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);

        if face.semantic_class == SemanticFaceClass::Wall && !face_opening_indices.is_empty() {
            let mut holes_cw: Vec<Vec<[f64; 2]>> = Vec::with_capacity(face_opening_indices.len());
            for &oi in face_opening_indices {
                let mut ring_cw = opening_contour_2d(&openings[oi]);
                ring_cw.reverse();
                holes_cw.push(ring_cw);
            }

            let wall_buf = main_prims
                .entry(FacadeMat::Wall)
                .or_insert_with(PrimBuf::new);
            emit_planar_polygon_with_holes(
                wall_buf,
                &face.polygon_2d,
                &holes_cw,
                origin,
                u_axis,
                v_axis,
                n_axis,
                false,
                face.median_rgb_srgb,
            );

            if config.interior_mode == InteriorMode::Shell {
                let inner_origin = origin - n_axis * config.wall_thickness_m;
                let inner_rgb = [232, 228, 218];
                let inner_buf = main_prims
                    .entry(FacadeMat::InteriorWall)
                    .or_insert_with(PrimBuf::new);
                emit_planar_polygon_with_holes(
                    inner_buf,
                    &face.polygon_2d,
                    &holes_cw,
                    inner_origin,
                    u_axis,
                    v_axis,
                    -n_axis,
                    true,
                    inner_rgb,
                );
            }

            for &oi in face_opening_indices {
                let op = &mut openings[oi];
                let is_through = config.interior_mode == InteriorMode::Shell;
                let is_hinged_door = is_through
                    && matches!(
                        op.kind,
                        OpeningKind::EntranceDoor | OpeningKind::BalconyDoor
                    );
                if is_through {
                    op.is_enterable_portal = true;
                }
                if is_hinged_door {
                    let dname = format!("door_{next_door_num}");
                    next_door_num += 1;
                    let pivot = origin + u_axis * (op.u_min + 0.06) + v_axis * (op.v_min + 0.03)
                        - n_axis * (config.wall_thickness_m * 0.55);
                    op.door_selection_name = Some(dname.clone());
                    op.hinge_pivot_local = Some([pivot.x, pivot.y, pivot.z]);
                    let node = build_hinged_door_node(dname, pivot, u_axis, v_axis, n_axis, op);
                    door_nodes.push(node);
                }
                stamp_opening_3d(
                    &mut main_prims,
                    origin,
                    u_axis,
                    v_axis,
                    n_axis,
                    face.median_rgb_srgb,
                    op,
                    config,
                    is_hinged_door,
                );
            }
        } else {
            let mat = FacadeMat::from_semantic(face.semantic_class);
            let buf = main_prims.entry(mat).or_insert_with(PrimBuf::new);
            emit_planar_polygon_with_holes(
                buf,
                &face.polygon_2d,
                &[],
                origin,
                u_axis,
                v_axis,
                n_axis,
                false,
                face.median_rgb_srgb,
            );

            if config.interior_mode == InteriorMode::Shell
                && face.semantic_class == SemanticFaceClass::Wall
                && face.area_m2 >= 4.0
            {
                let inner_origin = origin - n_axis * config.wall_thickness_m;
                let inner_buf = main_prims
                    .entry(FacadeMat::InteriorWall)
                    .or_insert_with(PrimBuf::new);
                emit_planar_polygon_with_holes(
                    inner_buf,
                    &face.polygon_2d,
                    &[],
                    inner_origin,
                    u_axis,
                    v_axis,
                    -n_axis,
                    true,
                    [232, 228, 218],
                );
            }
        }
    }

    if config.interior_mode == InteriorMode::Shell {
        build_interior_floor_slabs(
            recon_meta,
            config.wall_thickness_m,
            &mut main_prims,
            &mut interior_slabs,
        );
    }

    let (glb_bytes, output_triangles, output_vertices, local_bounds) =
        pack_facade_glb(&recon_meta.gers_id, &main_prims, &door_nodes)?;

    Ok(StampedAssemblyResult {
        glb_bytes,
        output_triangles,
        output_vertices,
        stairs_stepped,
        interior_slabs,
        local_bounds,
    })
}
