//! Stage 3 facade pipeline DTOs and per-building orthographic detection + 3D stamping orchestrator.

#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::time::Instant;

use gibraltar_core::coords::LocalBounds;
use gibraltar_core::ecs::BuildingRebaseTransform;
use serde::{Deserialize, Serialize};

use crate::clip::BuildingSidecarMeta;
use crate::error::SpatialResult;
use crate::facade::detect::detect_facade_openings;
use crate::facade::ortho::project_facade_ortho;
use crate::facade::stamp::assemble_stamped_building_glb;
use crate::reconstruct::{ReconstructedBuildingMeta, SemanticFaceClass};
use crate::tile_mesh::DecodedTileMesh;

/// Controls whether wall openings are sealed as watertight recessed exterior pockets (`Recessed`)
/// or punched all the way through into a lined, multi-storey enterable interior shell (`Shell`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InteriorMode {
    Recessed,
    Shell,
}

impl InteriorMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Recessed => "recessed",
            Self::Shell => "shell",
        }
    }
}

/// Architectural classification for each detected 2D facade opening.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpeningKind {
    Window,
    ShutteredWindow,
    ArchedWindow,
    BalconyDoor,
    EntranceDoor,
    Shopfront,
}

/// Configuration for Stage 3 orthographic facade projection, detection, and 3D stamping.
#[derive(Debug, Clone)]
pub struct FacadeConfig {
    pub px_per_m: f64,
    pub interior_mode: InteriorMode,
    pub wall_thickness_m: f64,
    pub recess_depth_m: f64,
    pub procedural_fallback: bool,
    pub export_ortho_dir: Option<PathBuf>,
}

impl Default for FacadeConfig {
    fn default() -> Self {
        Self {
            px_per_m: 24.0,
            interior_mode: InteriorMode::Recessed,
            wall_thickness_m: 0.30,
            recess_depth_m: 0.20,
            procedural_fallback: false,
            export_ortho_dir: None,
        }
    }
}

/// One detected and regularized architectural opening on a planar CGAL wall face.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedOpening {
    pub opening_id: usize,
    pub face_id: usize,
    pub floor_idx: usize,
    pub kind: OpeningKind,
    pub u_min: f64,
    pub u_max: f64,
    pub v_min: f64,
    pub v_max: f64,
    pub confidence: f32,
    pub has_shutters: bool,
    pub shutter_rgb_srgb: Option<[u8; 3]>,
    pub frame_rgb_srgb: [u8; 3],
    pub is_enterable_portal: bool,
    pub door_selection_name: Option<String>,
    pub hinge_pivot_local: Option<[f64; 3]>,
}

/// Metadata for one exterior stair ramp replaced with stepped 3D geometry + Arma 3 `Roadway` quad.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SteppedStairMeta {
    pub face_id: usize,
    pub step_count: u32,
    pub riser_m: f64,
    pub tread_m: f64,
    pub width_m: f64,
    pub rise_m: f64,
    pub roadway_quad_local: [[f64; 3]; 4],
}

/// Metadata for one interior walkable floor slab generated in `InteriorMode::Shell`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InteriorFloorSlabMeta {
    pub floor_idx: usize,
    pub elevation_z_m: f64,
    pub thickness_m: f64,
    pub area_m2: f64,
    pub stairwell_cutout_xy: Option<[f64; 4]>,
}

/// Per-wall summary written into `bldg_<uuid>.facade.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyzedFacadeSummary {
    pub face_id: usize,
    pub width_m: f64,
    pub height_m: f64,
    pub area_m2: f64,
    pub valid_coverage: f64,
    pub openings_detected: usize,
    pub ortho_debug_png: Option<String>,
}

/// Complete Stage 3 sidecar (`bldg_<uuid>.facade.json`) ready for Stage 4 Arma 3 MLOD P3D export.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FacadeBuildingMeta {
    pub gers_id: String,
    pub name: Option<String>,
    pub world_transform: BuildingRebaseTransform,
    pub interior_mode: InteriorMode,
    pub wall_thickness_m: f64,
    pub recess_depth_m: f64,
    pub facades_analyzed: u32,
    pub windows_stamped: u32,
    pub doors_stamped: u32,
    pub arches_stamped: u32,
    pub shutters_stamped: u32,
    pub stairs_stepped: u32,
    pub floor_slabs_built: u32,
    pub output_triangles: u64,
    pub output_vertices: u64,
    pub elapsed_ms: u64,
    pub local_bounds: LocalBounds,
    pub facades: Vec<AnalyzedFacadeSummary>,
    pub openings: Vec<DetectedOpening>,
    pub stairs: Vec<SteppedStairMeta>,
    pub interior_slabs: Vec<InteriorFloorSlabMeta>,
}

/// Complete Stage 3 output bundle ready to persist to disk and SQLite.
#[derive(Debug, Clone)]
pub struct FacadeBuildingOutput {
    pub glb_bytes: Vec<u8>,
    pub meta: FacadeBuildingMeta,
}

/// Runs the full Stage 3 pipeline for one building:
/// 1. Projects raw `.glb` wall textures orthographically onto every eligible CGAL wall polygon.
/// 2. Detects & regularizes windows, shutters, arched windows, balconies, and ground-floor doors.
/// 3. Hole-punches walls, stamps 3D architectural assemblies, steps exterior stairs, and
///    optionally constructs an enterable multi-storey interior shell with hinged `door_N` nodes.
pub fn build_facade_detailed_building(
    raw_mesh: &DecodedTileMesh,
    sidecar: &BuildingSidecarMeta,
    recon_meta: &ReconstructedBuildingMeta,
    config: &FacadeConfig,
) -> SpatialResult<FacadeBuildingOutput> {
    let t0 = Instant::now();
    let mut all_openings: Vec<DetectedOpening> = Vec::new();
    let mut facade_summaries: Vec<AnalyzedFacadeSummary> = Vec::new();
    let mut next_opening_id = 0usize;

    let mut eligible_walls: Vec<&crate::reconstruct::ReconstructedFaceMeta> = recon_meta
        .faces
        .iter()
        .filter(|f| {
            f.semantic_class == SemanticFaceClass::Wall
                && f.width_m >= 2.0
                && f.height_m >= 2.0
                && f.area_m2 >= 5.0
                && f.support_sample_count >= 25
        })
        .collect();

    eligible_walls.sort_by(|a, b| b.area_m2.total_cmp(&a.area_m2));

    for face in eligible_walls {
        let Some(ortho) = project_facade_ortho(face, raw_mesh, sidecar, config.px_per_m) else {
            continue;
        };
        if ortho.valid_coverage < 0.22 {
            continue;
        }
        let detected = detect_facade_openings(
            &ortho,
            face,
            &recon_meta.estimated_floor_zs,
            &mut next_opening_id,
            config.procedural_fallback,
        );

        let ortho_png_rel = if let Some(ref dir) = config.export_ortho_dir {
            let png_name = format!(
                "face_{:03}_w{:.0}x{:.0}.png",
                face.face_id, face.width_m, face.height_m
            );
            let png_path = dir.join(&png_name);
            let vz = face.v_axis[2].abs().max(0.5);
            let floor_vs: Vec<f64> = recon_meta
                .estimated_floor_zs
                .iter()
                .map(|&fz| (fz - face.origin[2]) / vz)
                .collect();
            let _ = ortho.save_debug_png(&png_path, &detected, &floor_vs);
            Some(png_path.to_string_lossy().into_owned())
        } else {
            None
        };

        facade_summaries.push(AnalyzedFacadeSummary {
            face_id: face.face_id,
            width_m: face.width_m,
            height_m: face.height_m,
            area_m2: face.area_m2,
            valid_coverage: ortho.valid_coverage,
            openings_detected: detected.len(),
            ortho_debug_png: ortho_png_rel,
        });
        all_openings.extend(detected);
    }

    let assembled = assemble_stamped_building_glb(recon_meta, sidecar, &mut all_openings, config)?;

    let mut windows_stamped = 0u32;
    let mut doors_stamped = 0u32;
    let mut arches_stamped = 0u32;
    let mut shutters_stamped = 0u32;

    for op in &all_openings {
        match op.kind {
            OpeningKind::Window | OpeningKind::ShutteredWindow => windows_stamped += 1,
            OpeningKind::ArchedWindow => arches_stamped += 1,
            OpeningKind::BalconyDoor | OpeningKind::EntranceDoor | OpeningKind::Shopfront => {
                doors_stamped += 1;
            }
        }
        if op.has_shutters {
            shutters_stamped += 1;
        }
    }

    let elapsed_ms = t0.elapsed().as_millis() as u64;
    let meta = FacadeBuildingMeta {
        gers_id: recon_meta.gers_id.clone(),
        name: recon_meta.name.clone(),
        world_transform: recon_meta.world_transform,
        interior_mode: config.interior_mode,
        wall_thickness_m: config.wall_thickness_m,
        recess_depth_m: config.recess_depth_m,
        facades_analyzed: facade_summaries.len() as u32,
        windows_stamped,
        doors_stamped,
        arches_stamped,
        shutters_stamped,
        stairs_stepped: assembled.stairs_stepped.len() as u32,
        floor_slabs_built: assembled.interior_slabs.len() as u32,
        output_triangles: assembled.output_triangles,
        output_vertices: assembled.output_vertices,
        elapsed_ms,
        local_bounds: assembled.local_bounds,
        facades: facade_summaries,
        openings: all_openings,
        stairs: assembled.stairs_stepped,
        interior_slabs: assembled.interior_slabs,
    };

    Ok(FacadeBuildingOutput {
        glb_bytes: assembled.glb_bytes,
        meta,
    })
}
