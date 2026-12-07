//! Per-building CGAL 6.2 KSR worker, footprint-coverage guardrail, and bounded subprocess runner.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use gibraltar_core::config::WorkspacePaths;
use gibraltar_db::BuildingReconstructionRow;
use gibraltar_spatial::{
    BuildingSidecarMeta, DecodedTileMesh, ReconstructedBuildingMeta, SampleConfig,
    build_reconstructed_building_glb, sample_building_oriented_points, write_oriented_ply,
};
use serde_json::json;

use crate::phase3::reconstruct::{
    KsrMode, PlannedReconstructItem, ReconstructBuildingMetric, ReconstructConfig,
};

pub(super) enum OneReconstructOutcome {
    Reconstructed(Box<(BuildingReconstructionRow, ReconstructBuildingMetric)>),
    SkippedCached,
    Failed(String),
}

pub(super) fn reconstruct_one_building(
    item: &PlannedReconstructItem,
    paths: &WorkspacePaths,
    cgal_bin: &Path,
    config: &ReconstructConfig,
) -> OneReconstructOutcome {
    let cell_label = item.cell.folder_name();
    let out_dir = paths.reconstructed_cell_dir(&cell_label);
    if let Err(err) = std::fs::create_dir_all(&out_dir) {
        return OneReconstructOutcome::Failed(format!("mkdir {}: {err}", out_dir.display()));
    }

    let out_glb = paths.reconstructed_glb_path(&cell_label, &item.id_str);
    let out_meta = paths.reconstructed_meta_path(&cell_label, &item.id_str);
    if !config.force && out_glb.is_file() && out_meta.is_file() {
        return OneReconstructOutcome::SkippedCached;
    }

    let src_glb = paths.root.join(&item.extraction.glb_path);
    let src_meta = paths.root.join(&item.extraction.meta_path);

    let sidecar_bytes = match std::fs::read(&src_meta) {
        Ok(b) => b,
        Err(err) => {
            return OneReconstructOutcome::Failed(format!(
                "read sidecar {}: {err}",
                src_meta.display()
            ));
        }
    };
    let sidecar: BuildingSidecarMeta = match serde_json::from_slice(&sidecar_bytes) {
        Ok(s) => s,
        Err(err) => {
            return OneReconstructOutcome::Failed(format!(
                "parse sidecar {}: {err}",
                src_meta.display()
            ));
        }
    };

    let decoded = match DecodedTileMesh::load_aligned_glb(&item.id_str, &src_glb) {
        Ok(m) => m,
        Err(err) => {
            return OneReconstructOutcome::Failed(format!("decode {}: {err}", src_glb.display()));
        }
    };

    let use_closed = match config.mode {
        KsrMode::Auto | KsrMode::Closed => true,
        KsrMode::Ground => false,
    };

    let sample_cfg = SampleConfig {
        density_pts_per_m2: config.sample_density,
        min_points: 4_000,
        max_points: 45_000,
        filter_outside_foliage: true,
        add_bottom_cap: use_closed,
        close_party_walls: true,
    };

    let sampled = sample_building_oriented_points(&decoded, &sidecar, &sample_cfg);
    if sampled.samples.len() < 120 {
        return OneReconstructOutcome::Failed(format!(
            "too few oriented samples ({}) for {}",
            sampled.samples.len(),
            item.id_str
        ));
    }

    let mut effective_cfg = config.clone();
    let scaled_min_region = ((sampled.samples.len() as f64) * 0.0028).round() as usize;
    effective_cfg.min_region_size = scaled_min_region.clamp(
        config.min_region_size.min(55),
        config.min_region_size.max(150),
    );

    let scratch_dir = if config.keep_samples {
        out_dir.clone()
    } else {
        match paths.ensure_tmp_dir() {
            Ok(d) => d.join("cgal_ksr"),
            Err(_) => out_dir.clone(),
        }
    };
    let _ = std::fs::create_dir_all(&scratch_dir);
    let tmp_ply = scratch_dir.join(format!("tmp_{}.ply", item.id_str));
    let tmp_obj = scratch_dir.join(format!("tmp_{}.obj", item.id_str));
    let tmp_cgal_json = scratch_dir.join(format!("tmp_{}_cgal.json", item.id_str));

    if let Err(err) = write_oriented_ply(&sampled.samples, &tmp_ply) {
        return OneReconstructOutcome::Failed(format!("write ply: {err}"));
    }

    let mode_arg = if use_closed { "closed" } else { "ground" };
    let mut mode_used = mode_arg.to_owned();

    let mut run_res = invoke_cgal_ksr(
        cgal_bin,
        &tmp_ply,
        &tmp_obj,
        &tmp_cgal_json,
        &effective_cfg,
        mode_arg,
    );

    if run_res.is_err() && effective_cfg.lambda > 0.38 {
        effective_cfg.lambda = (effective_cfg.lambda * 0.72).clamp(0.35, 0.42);
        effective_cfg.k_intersections = effective_cfg.k_intersections.max(3);
        mode_used = format!("{mode_arg}_retry");
        run_res = invoke_cgal_ksr(
            cgal_bin,
            &tmp_ply,
            &tmp_obj,
            &tmp_cgal_json,
            &effective_cfg,
            mode_arg,
        );
    }

    if let Err(err) = run_res {
        if !config.keep_samples {
            let _ = std::fs::remove_file(&tmp_ply);
            let _ = std::fs::remove_file(&tmp_obj);
            let _ = std::fs::remove_file(&tmp_cgal_json);
        }
        return OneReconstructOutcome::Failed(format!("{}: {err}", item.id_str));
    }

    let mut built = match build_reconstructed_building_glb(
        &tmp_obj,
        &tmp_cgal_json,
        &sampled.samples,
        sampled.input_triangle_count,
        &sidecar,
    ) {
        Ok(b) => b,
        Err(err) => {
            if !config.keep_samples {
                let _ = std::fs::remove_file(&tmp_ply);
                let _ = std::fs::remove_file(&tmp_obj);
                let _ = std::fs::remove_file(&tmp_cgal_json);
            }
            return OneReconstructOutcome::Failed(format!("stage2 build {}: {err}", item.id_str));
        }
    };

    let fp_area_m2 = footprint_area_2d(
        &sidecar.local_footprint_outer,
        &sidecar.local_footprint_holes,
    );
    let proj_area_m2 = upward_projected_area(&built.meta);
    if fp_area_m2 >= 25.0 && proj_area_m2 < fp_area_m2 * 0.55 && !mode_used.ends_with("_retry") {
        let mut retry_cfg = effective_cfg.clone();
        retry_cfg.lambda = (retry_cfg.lambda * 0.72).clamp(0.32, 0.38);
        retry_cfg.k_intersections = retry_cfg.k_intersections.max(3);
        if invoke_cgal_ksr(
            cgal_bin,
            &tmp_ply,
            &tmp_obj,
            &tmp_cgal_json,
            &retry_cfg,
            mode_arg,
        )
        .is_ok()
            && let Ok(retry_built) = build_reconstructed_building_glb(
                &tmp_obj,
                &tmp_cgal_json,
                &sampled.samples,
                sampled.input_triangle_count,
                &sidecar,
            )
            && upward_projected_area(&retry_built.meta) > proj_area_m2
        {
            built = retry_built;
            effective_cfg = retry_cfg;
            mode_used = format!("{mode_arg}_k3");
        }
    }

    if !config.keep_samples {
        let _ = std::fs::remove_file(&tmp_ply);
        let _ = std::fs::remove_file(&tmp_obj);
        let _ = std::fs::remove_file(&tmp_cgal_json);
    }

    if let Err(err) = std::fs::write(&out_glb, &built.glb_bytes) {
        return OneReconstructOutcome::Failed(format!("write {}: {err}", out_glb.display()));
    }
    let meta_json = match serde_json::to_vec_pretty(&built.meta) {
        Ok(v) => v,
        Err(err) => {
            return OneReconstructOutcome::Failed(format!("serialize recon json: {err}"));
        }
    };
    if let Err(err) = std::fs::write(&out_meta, meta_json) {
        return OneReconstructOutcome::Failed(format!("write {}: {err}", out_meta.display()));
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
        "sample_density": effective_cfg.sample_density,
        "max_distance": effective_cfg.max_distance,
        "max_angle": effective_cfg.max_angle,
        "min_region_size": effective_cfg.min_region_size,
        "angle_tolerance": effective_cfg.angle_tolerance,
        "max_offset": effective_cfg.max_offset,
        "k_intersections": effective_cfg.k_intersections,
        "lambda": effective_cfg.lambda,
        "mode_used": mode_used,
    })
    .to_string();

    let row = BuildingReconstructionRow {
        entity_id: item.entity_id,
        ksr_glb_path: rel_glb.clone(),
        recon_json_path: rel_meta,
        input_tris: built.meta.input_triangles,
        output_polys: built.meta.output_polygons as u64,
        output_tris: built.meta.output_triangles,
        plane_count: built.meta.detected_planes as u32,
        wall_count: built.wall_count,
        roof_count: built.roof_count,
        overhang_count: built.overhang_count,
        stair_ramp_count: built.stair_ramp_count,
        is_watertight: built.meta.is_closed,
        elapsed_ms: built.meta.cgal_elapsed_ms,
        params_json,
    };

    let metric = ReconstructBuildingMetric {
        id_str: item.id_str.clone(),
        name: item
            .name
            .clone()
            .unwrap_or_else(|| format!("bldg_{}", &item.id_str[..8])),
        mode_used,
        input_tris: built.meta.input_triangles,
        output_polys: built.meta.output_polygons as u64,
        output_tris: built.meta.output_triangles,
        planes: built.meta.detected_planes as u32,
        walls: built.wall_count,
        roofs: built.roof_count,
        overhangs: built.overhang_count,
        stair_ramps: built.stair_ramp_count,
        is_closed: built.meta.is_closed,
        elapsed_ms: built.meta.cgal_elapsed_ms,
        ksr_glb_path: rel_glb,
    };

    OneReconstructOutcome::Reconstructed(Box::new((row, metric)))
}

fn invoke_cgal_ksr(
    bin: &Path,
    ply_path: &Path,
    obj_path: &Path,
    meta_path: &Path,
    config: &ReconstructConfig,
    mode: &str,
) -> Result<(), String> {
    let mut cmd = Command::new(bin);
    cmd.arg("--input")
        .arg(ply_path)
        .arg("--output-obj")
        .arg(obj_path)
        .arg("--output-meta")
        .arg(meta_path)
        .arg("--max-distance")
        .arg(config.max_distance.to_string())
        .arg("--max-angle")
        .arg(config.max_angle.to_string())
        .arg("--min-region-size")
        .arg(config.min_region_size.to_string())
        .arg("--angle-tolerance")
        .arg(config.angle_tolerance.to_string())
        .arg("--max-offset")
        .arg(config.max_offset.to_string())
        .arg("--k-intersections")
        .arg(config.k_intersections.to_string())
        .arg("--lambda")
        .arg(config.lambda.to_string())
        .arg("--mode")
        .arg(mode)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    if config.reorient_bbox {
        cmd.arg("--reorient-bbox");
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to spawn {}: {e}", bin.display()))?;

    let stderr_pipe = child.stderr.take();
    let stderr_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stderr_pipe {
            let _ = std::io::Read::read_to_end(&mut pipe, &mut buf);
        }
        buf
    });

    let deadline = Instant::now() + Duration::from_secs(config.timeout_secs.max(5));
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = stderr_handle.join();
                    return Err(format!("cgal_ksr timed out after {}s", config.timeout_secs));
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(err) => {
                let _ = stderr_handle.join();
                return Err(format!("cgal_ksr wait error: {err}"));
            }
        }
    };

    let stderr_bytes = stderr_handle.join().unwrap_or_default();
    if status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&stderr_bytes).trim().to_owned();
    Err(format!("cgal_ksr exited {status}: {stderr}"))
}

fn ring_area_2d(ring: &[[f64; 2]]) -> f64 {
    if ring.len() < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..ring.len() {
        let a = ring[i];
        let b = ring[(i + 1) % ring.len()];
        sum += a[0] * b[1] - b[0] * a[1];
    }
    0.5 * sum.abs()
}

fn footprint_area_2d(outer: &[[f64; 2]], holes: &[Vec<[f64; 2]>]) -> f64 {
    let outer_a = ring_area_2d(outer);
    let holes_a: f64 = holes.iter().map(|h| ring_area_2d(h)).sum();
    (outer_a - holes_a).max(0.0)
}

fn upward_projected_area(meta: &ReconstructedBuildingMeta) -> f64 {
    meta.faces
        .iter()
        .filter(|f| f.normal[2] > 0.30)
        .map(|f| f.area_m2 * f.normal[2])
        .sum()
}
