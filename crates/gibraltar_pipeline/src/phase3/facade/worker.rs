//! Per-building Stage 3 facade processing worker executed in parallel across buildings.

use gibraltar_core::config::WorkspacePaths;
use gibraltar_db::BuildingFacadeRow;
use gibraltar_spatial::{
    BuildingSidecarMeta, DecodedTileMesh, FacadeConfig, ReconstructedBuildingMeta,
    build_facade_detailed_building,
};
use serde_json::json;

use crate::phase3::facade::{FacadeBuildingMetric, FacadeRunConfig, PlannedFacadeItem};

pub(super) enum OneFacadeOutcome {
    Processed(Box<(BuildingFacadeRow, FacadeBuildingMetric)>),
    SkippedCached,
    Failed(String),
}

pub(super) fn process_one_building(
    item: &PlannedFacadeItem,
    paths: &WorkspacePaths,
    config: &FacadeRunConfig,
) -> OneFacadeOutcome {
    let cell_label = item.cell.folder_name();
    let out_dir = paths.facade_cell_dir(&cell_label);
    if let Err(err) = std::fs::create_dir_all(&out_dir) {
        return OneFacadeOutcome::Failed(format!("mkdir {}: {err}", out_dir.display()));
    }

    let out_glb = paths.facade_glb_path(&cell_label, &item.id_str);
    let out_meta = paths.facade_meta_path(&cell_label, &item.id_str);
    if !config.force && out_glb.is_file() && out_meta.is_file() {
        return OneFacadeOutcome::SkippedCached;
    }

    let src_glb = paths.root.join(&item.extraction.glb_path);
    let src_meta = paths.root.join(&item.extraction.meta_path);
    let recon_json_path = paths.root.join(&item.reconstruction.recon_json_path);

    let sidecar_bytes = match std::fs::read(&src_meta) {
        Ok(b) => b,
        Err(err) => {
            return OneFacadeOutcome::Failed(format!("read {}: {err}", src_meta.display()));
        }
    };
    let sidecar: BuildingSidecarMeta = match serde_json::from_slice(&sidecar_bytes) {
        Ok(s) => s,
        Err(err) => {
            return OneFacadeOutcome::Failed(format!("parse {}: {err}", src_meta.display()));
        }
    };

    let recon_bytes = match std::fs::read(&recon_json_path) {
        Ok(b) => b,
        Err(err) => {
            return OneFacadeOutcome::Failed(format!("read {}: {err}", recon_json_path.display()));
        }
    };
    let recon_meta: ReconstructedBuildingMeta = match serde_json::from_slice(&recon_bytes) {
        Ok(m) => m,
        Err(err) => {
            return OneFacadeOutcome::Failed(format!("parse {}: {err}", recon_json_path.display()));
        }
    };

    let raw_mesh = match DecodedTileMesh::load_aligned_glb(&item.id_str, &src_glb) {
        Ok(m) => m,
        Err(err) => {
            return OneFacadeOutcome::Failed(format!("decode {}: {err}", src_glb.display()));
        }
    };

    let export_ortho_dir = config
        .export_ortho
        .then(|| paths.facade_ortho_debug_dir(&cell_label, &item.id_str));

    let fcfg = FacadeConfig {
        px_per_m: config.px_per_m,
        interior_mode: config.interior_mode,
        wall_thickness_m: config.wall_thickness_m,
        recess_depth_m: config.recess_depth_m,
        procedural_fallback: config.procedural_fallback,
        export_ortho_dir,
    };

    let built = match build_facade_detailed_building(&raw_mesh, &sidecar, &recon_meta, &fcfg) {
        Ok(b) => b,
        Err(err) => {
            return OneFacadeOutcome::Failed(format!("stage3 {}: {err}", item.id_str));
        }
    };

    if let Err(err) = std::fs::write(&out_glb, &built.glb_bytes) {
        return OneFacadeOutcome::Failed(format!("write {}: {err}", out_glb.display()));
    }
    let meta_json = match serde_json::to_vec_pretty(&built.meta) {
        Ok(v) => v,
        Err(err) => {
            return OneFacadeOutcome::Failed(format!("serialize facade json: {err}"));
        }
    };
    if let Err(err) = std::fs::write(&out_meta, meta_json) {
        return OneFacadeOutcome::Failed(format!("write {}: {err}", out_meta.display()));
    }

    let rel_glb = out_glb
        .strip_prefix(&paths.root)
        .unwrap_or(&out_glb)
        .to_string_lossy()
        .into_owned();
    let rel_meta = out_meta
        .strip_prefix(&paths.root)
        .unwrap_or(&out_meta)
        .to_string_lossy()
        .into_owned();

    let params_json = json!({
        "px_per_m": config.px_per_m,
        "interior_mode": config.interior_mode.as_str(),
        "wall_thickness_m": config.wall_thickness_m,
        "recess_depth_m": config.recess_depth_m,
        "procedural_fallback": config.procedural_fallback,
    })
    .to_string();

    let row = BuildingFacadeRow {
        entity_id: item.entity_id,
        facade_glb_path: rel_glb.clone(),
        facade_json_path: rel_meta,
        interior_mode: config.interior_mode.as_str().to_owned(),
        facades_analyzed: built.meta.facades_analyzed,
        windows_stamped: built.meta.windows_stamped,
        doors_stamped: built.meta.doors_stamped,
        arches_stamped: built.meta.arches_stamped,
        shutters_stamped: built.meta.shutters_stamped,
        stairs_stepped: built.meta.stairs_stepped,
        floor_slabs_built: built.meta.floor_slabs_built,
        output_tris: built.meta.output_triangles,
        elapsed_ms: built.meta.elapsed_ms,
        params_json,
    };

    let metric = FacadeBuildingMetric {
        id_str: item.id_str.clone(),
        name: item
            .name
            .clone()
            .unwrap_or_else(|| item.id_str[..8].to_owned()),
        interior_mode: config.interior_mode.as_str().to_owned(),
        facades_analyzed: built.meta.facades_analyzed,
        windows_stamped: built.meta.windows_stamped,
        doors_stamped: built.meta.doors_stamped,
        arches_stamped: built.meta.arches_stamped,
        shutters_stamped: built.meta.shutters_stamped,
        stairs_stepped: built.meta.stairs_stepped,
        floor_slabs_built: built.meta.floor_slabs_built,
        ksr_tris: item.reconstruction.output_tris,
        output_tris: built.meta.output_triangles,
        elapsed_ms: built.meta.elapsed_ms,
        facade_glb_path: rel_glb,
    };

    OneFacadeOutcome::Processed(Box::new((row, metric)))
}
