//! End-to-end 49.15 km Strait of Gibraltar Arma 3 mod builder (replaces `build_arma3_mod.py`
//! and `bench_wrp_8192.py`): DEM + bathymetry, satellite layers, roads shapefile, configs,
//! `8WVR` assembly, `rubin` + `armake2` binarization/packing, and WRP benchmarks.

mod bench_wrp;
mod dem_49km;
mod layers;
mod placement;
mod publish;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gibraltar_arma::configs::{
    CustomPlacementsManifest, write_assets_config_cpp, write_world_configs,
};
use gibraltar_arma::roads::{RoadPolyline, rdp_simplify, write_roads_shapefile_set};
use gibraltar_arma::toolchain::ToolchainRunner;
use gibraltar_arma::wrp::cap_oprw_peaks;
use gibraltar_core::config::{EnvConfig, ProjectConfig, WorkspacePaths};
use gibraltar_core::coords::CoordinateFrame;
use gibraltar_core::ecs::EntityScope;
use gibraltar_ingest::osm::fetch_overpass_outer_roads;
use gibraltar_ingest::{Wgs84Bbox, fetch_outer_strait_buildings, load_local_osm};
use tracing::info;

use crate::error::{PipelineError, PipelineResult};

pub use bench_wrp::{BenchWrpConfig, BenchWrpReport, run_bench_wrp};
pub use dem_49km::{Dem49KmOutput, build_dem_49km_stage};
pub use layers::build_layers_stage;
pub use placement::build_wrp_stage;
pub use publish::{HemttPublishSummary, prepare_hemtt_workshop_stage, run_hemtt_publish};

/// Summary returned by [`build_full_mod`].
#[derive(Debug, Clone)]
pub struct ModBuildSummary {
    pub mod_dir: PathBuf,
    pub assets_pbo: PathBuf,
    pub world_pbo: PathBuf,
    pub world_wrp: PathBuf,
    pub road_count: usize,
    pub road_vertices: usize,
    pub keyplaces: usize,
    pub asset_classes: usize,
    pub wrp_objects: usize,
}

/// Runs the complete 49.15 km Strait of Gibraltar Arma 3 mod build pipeline.
pub fn build_full_mod(
    paths: &WorkspacePaths,
    project_cfg: &ProjectConfig,
    env: &EnvConfig,
    force: bool,
    link_arma3: bool,
) -> PipelineResult<ModBuildSummary> {
    let manifest = CustomPlacementsManifest::load_from_path(&paths.placements_custom_json)?;
    let dem = build_dem_49km_stage(paths, project_cfg, force)?;
    build_layers_stage(paths, project_cfg, env, &dem, force)?;
    let (road_count, road_vertices) = build_roads_stage(paths, project_cfg, force)?;
    let (asset_classes, keyplaces) = build_configs_stage(paths, project_cfg, &manifest)?;
    let wrp_objects = build_wrp_stage(paths, project_cfg, &dem, &manifest)?;
    let (assets_pbo, world_pbo, world_wrp, mod_dir) =
        binarize_and_pack_stage(paths, project_cfg, env, force, link_arma3)?;

    Ok(ModBuildSummary {
        mod_dir,
        assets_pbo,
        world_pbo,
        world_wrp,
        road_count,
        road_vertices,
        keyplaces,
        asset_classes,
        wrp_objects,
    })
}

/// Fetches and caches outer 49.15 km Strait of Gibraltar buildings (Ceuta, Tarifa, Morocco)
/// from Overture Maps GeoParquet into `data/source/strait_outer_buildings.json`.
pub fn build_outer_buildings_stage(
    paths: &WorkspacePaths,
    project_cfg: &ProjectConfig,
    force: bool,
) -> PipelineResult<usize> {
    let w = &project_cfg.world_49km;
    let cf = &project_cfg.coordinate_frame;
    let extent_m = w.extent_m();
    let world_frame = CoordinateFrame {
        crs: cf.crs.clone(),
        grid_size: w.grid_size as u32,
        cell_size_m: w.cell_size_m,
        extent_m,
        sub_n: 1,
        sub_m: extent_m,
        origin_easting_m: w.origin_easting_m(cf),
        origin_northing_m: w.origin_northing_m(cf),
        hd_sub_tiles: Vec::new(),
        z_calibration_m: 0.0,
        x_calibration_m: 0.0,
        y_calibration_m: 0.0,
    };
    let bbox = Wgs84Bbox {
        south: w.overpass_bbox_wgs84[0],
        west: w.overpass_bbox_wgs84[1],
        north: w.overpass_bbox_wgs84[2],
        east: w.overpass_bbox_wgs84[3],
    };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|source| PipelineError::RuntimeBuild { source })?;
    let records = rt.block_on(fetch_outer_strait_buildings(
        &paths.outer_buildings_cache_json,
        &paths.overture_cache_dir,
        &project_cfg.sources.overture_release,
        &world_frame,
        extent_m,
        w.shift_easting_m,
        w.shift_northing_m,
        cf.core_extent_m(),
        bbox,
        force,
    ))?;
    Ok(records.len())
}

/// Compiles core 24 km OSM roads (shifted into 49 km local space) + Overpass outer-Strait
/// highways into Arma 3 `roads.shp`/`roads.shx`/`roads.dbf` and `roadslib.cfg`.
pub fn build_roads_stage(
    paths: &WorkspacePaths,
    project_cfg: &ProjectConfig,
    force: bool,
) -> PipelineResult<(usize, usize)> {
    let w = &project_cfg.world_49km;
    let cf = &project_cfg.coordinate_frame;
    let extent_m = w.extent_m();
    let world_src = paths
        .build_dir
        .join("src")
        .join(&project_cfg.project.world_name);
    let roads_dir = world_src.join("data").join("roads");
    std::fs::create_dir_all(&roads_dir).map_err(|source| PipelineError::Io {
        path: roads_dir.clone(),
        source,
    })?;

    let mut hw_to_id: HashMap<&str, i32> = HashMap::new();
    for rt in &w.road_types {
        for hw in &rt.osm_highways {
            hw_to_id.insert(hw.as_str(), rt.id);
        }
    }

    let core_frame = project_cfg.core_coordinate_frame();
    let core_bounds = EntityScope::Full24Km.local_bounds(&core_frame);
    let osm = load_local_osm(&paths.osm_24km_json, EntityScope::Full24Km, core_bounds)?;

    let mut eligible: Vec<RoadPolyline> = Vec::new();
    for road in &osm.roads {
        let Some(&rid) = hw_to_id.get(road.highway.as_str()) else {
            continue;
        };
        let pts: Vec<[f64; 2]> = road
            .points
            .iter()
            .filter_map(|&[x, y]| {
                let lx = x + w.shift_easting_m;
                let ly = y + w.shift_northing_m;
                ((20.0..=(extent_m - 20.0)).contains(&lx)
                    && (20.0..=(extent_m - 20.0)).contains(&ly))
                .then_some([lx, ly])
            })
            .collect();
        if pts.len() < 2 || polyline_length_m(&pts) < 10.0 {
            continue;
        }
        let simp = rdp_simplify(&pts, 1.5);
        if simp.len() >= 2 {
            eligible.push(RoadPolyline {
                road_id: rid,
                points: simp,
            });
        }
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|source| PipelineError::RuntimeBuild { source })?;
    let bbox = Wgs84Bbox {
        south: w.overpass_bbox_wgs84[0],
        west: w.overpass_bbox_wgs84[1],
        north: w.overpass_bbox_wgs84[2],
        east: w.overpass_bbox_wgs84[3],
    };
    let outer = rt.block_on(fetch_overpass_outer_roads(
        &paths.outer_roads_cache_json,
        &project_cfg.sources,
        w.origin_easting_m(cf),
        w.origin_northing_m(cf),
        extent_m,
        w.shift_easting_m,
        w.shift_northing_m,
        cf.core_extent_m(),
        bbox,
        force,
    ))?;

    for way in outer {
        let Some(&rid) = hw_to_id.get(way.hw.as_str()) else {
            continue;
        };
        let simp = rdp_simplify(&way.pts, 2.5);
        if simp.len() >= 2 {
            eligible.push(RoadPolyline {
                road_id: rid,
                points: simp,
            });
        }
    }

    let stats = write_roads_shapefile_set(
        &roads_dir,
        &eligible,
        &w.road_types,
        w.arma3_false_easting_m,
    )?;

    info!(
        roads = stats.polyline_count,
        vertices = stats.vertex_count,
        "compiled Arma 3 roads shapefile + roadslib.cfg"
    );
    Ok((stats.polyline_count, stats.vertex_count))
}

/// Renders `gibraltar_assets/config.cpp`, `gibraltar/names.hpp`, `gibraltar/config.cpp`, and
/// `@gibraltar/mod.cpp` from `gibraltar.toml` and `placements_custom.json`.
pub fn build_configs_stage(
    paths: &WorkspacePaths,
    project_cfg: &ProjectConfig,
    manifest: &CustomPlacementsManifest,
) -> PipelineResult<(usize, usize)> {
    let src_root = paths.build_dir.join("src");
    let assets_src = src_root.join(&project_cfg.project.assets_addon_name);
    let world_src = src_root.join(&project_cfg.project.world_name);
    let mod_dir = paths.build_dir.join(&project_cfg.project.mod_dir_name);

    let asset_classes = write_assets_config_cpp(&assets_src, project_cfg, manifest)?;
    let keyplaces = write_world_configs(&world_src, &mod_dir, project_cfg)?;
    info!(
        asset_classes,
        keyplaces, "wrote Arma 3 assets & world configs"
    );
    Ok((asset_classes, keyplaces))
}

/// Binarizes P3Ds & `8WVR` via `rubin`, caps `OPRW v25` peaks, rapifies configs & `.rvmat`s,
/// packs PBOs via `armake2`, and optionally symlinks into `GIBRALTAR_ARMA3_DIR`.
pub fn binarize_and_pack_stage(
    paths: &WorkspacePaths,
    project_cfg: &ProjectConfig,
    env: &EnvConfig,
    force: bool,
    link_arma3: bool,
) -> PipelineResult<(PathBuf, PathBuf, PathBuf, PathBuf)> {
    let tools = ToolchainRunner::from_env(env);
    let src_root = paths.build_dir.join("src");
    let bin_root = paths.build_dir.join("bin");
    let mod_dir = paths.build_dir.join(&project_cfg.project.mod_dir_name);
    let addons_dir = mod_dir.join("addons");
    std::fs::create_dir_all(&addons_dir).map_err(|source| PipelineError::Io {
        path: addons_dir.clone(),
        source,
    })?;

    let assets_name = &project_cfg.project.assets_addon_name;
    let world_name = &project_cfg.project.world_name;
    let assets_src = src_root.join(assets_name);
    let assets_bin = bin_root.join(assets_name);
    let world_src = src_root.join(world_name);
    let world_bin = bin_root.join(world_name);
    let assets_pbo = addons_dir.join(format!("{assets_name}.pbo"));
    let world_pbo = addons_dir.join(format!("{world_name}.pbo"));

    let reuse_assets = !force
        && assets_pbo.is_file()
        && assets_bin.join("config.bin").is_file()
        && std::fs::metadata(&assets_pbo).is_ok_and(|m| m.len() > 10_000_000);

    if !reuse_assets {
        if assets_bin.exists() {
            let _ = std::fs::remove_dir_all(&assets_bin);
        }
        std::fs::create_dir_all(&assets_bin).map_err(|source| PipelineError::Io {
            path: assets_bin.clone(),
            source,
        })?;
        info!("binarizing custom MLOD P3Ds via rubin");
        tools.binarize_p3ds(&src_root, &assets_src, &assets_bin)?;
        let asset_pngs = collect_files_with_ext(&assets_src, "png")?;
        if !asset_pngs.is_empty() {
            info!(
                count = asset_pngs.len(),
                "converting asset PNG textures to PAA via hemtt"
            );
            tools.convert_pngs_to_paa_parallel(&asset_pngs)?;
        }
        copy_matching_files(&assets_src, &assets_bin, &["paa"])?;
        tools.generate_tex_headers(&assets_bin)?;
        tools.rapify_file(
            &assets_src.join("config.cpp"),
            &assets_bin.join("config.bin"),
            None,
        )?;
        tools.pack_pbo(assets_name, &assets_bin, &assets_pbo)?;
    } else {
        info!(pbo = %assets_pbo.display(), "reusing fresh binarized assets PBO");
    }

    if world_bin.exists() {
        let _ = std::fs::remove_dir_all(&world_bin);
    }
    std::fs::create_dir_all(&world_bin).map_err(|source| PipelineError::Io {
        path: world_bin.clone(),
        source,
    })?;

    info!("binarizing 8WVR -> OPRW v25 via rubin");
    tools.binarize_wrp(&src_root, &bin_root, &assets_src, &world_src, &world_bin)?;

    let world_wrp = world_bin.join(format!("{world_name}.wrp"));
    let peak_stats = cap_oprw_peaks(
        &world_wrp,
        project_cfg.world_49km.max_oprw_peaks,
        project_cfg.world_49km.min_peak_dist_m,
    )?;
    info!(
        old_peaks = peak_stats.original_peaks,
        new_peaks = peak_stats.kept_peaks,
        "capped OPRW v25 terrain peaks"
    );

    copy_matching_files(
        &world_src.join("data"),
        &world_bin.join("data"),
        &["paa", "shp", "shx", "dbf", "cfg"],
    )?;

    let rvmat_pairs =
        collect_file_pairs(&world_src.join("data"), &world_bin.join("data"), "rvmat")?;
    tools.rapify_pairs_parallel(&rvmat_pairs)?;
    tools.generate_tex_headers(&world_bin)?;
    tools.rapify_file(
        &world_src.join("config.cpp"),
        &world_bin.join("config.bin"),
        Some(&world_src),
    )?;
    tools.pack_pbo(world_name, &world_bin, &world_pbo)?;

    if link_arma3 {
        let Some(arma3_dir) = &env.arma3_dir else {
            return Err(PipelineError::Config {
                reason: "--link-arma3 requested but GIBRALTAR_ARMA3_DIR is not configured in .env"
                    .to_owned(),
            });
        };
        let sym = arma3_dir.join(&project_cfg.project.mod_dir_name);
        if sym.symlink_metadata().is_ok() {
            let _ = std::fs::remove_file(&sym);
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&mod_dir, &sym).map_err(|source| PipelineError::Io {
            path: sym.clone(),
            source,
        })?;
        info!(link = %sym.display(), target = %mod_dir.display(), "linked Arma 3 mod directory");
    }

    Ok((assets_pbo, world_pbo, world_wrp, mod_dir))
}

fn polyline_length_m(pts: &[[f64; 2]]) -> f64 {
    pts.windows(2)
        .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
        .sum()
}

pub(super) fn copy_matching_files(src: &Path, dst: &Path, exts: &[&str]) -> PipelineResult<()> {
    if !src.is_dir() {
        return Ok(());
    }
    let mut stack = vec![src.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).map_err(|source| PipelineError::Io {
            path: dir.clone(),
            source,
        })? {
            let entry = entry.map_err(|source| PipelineError::Io {
                path: dir.clone(),
                source,
            })?;
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)))
            {
                let rel = path.strip_prefix(src).unwrap_or(&path);
                let out = dst.join(rel);
                if let Some(parent) = out.parent() {
                    std::fs::create_dir_all(parent).map_err(|source| PipelineError::Io {
                        path: parent.to_path_buf(),
                        source,
                    })?;
                }
                std::fs::copy(&path, &out)
                    .map_err(|source| PipelineError::Io { path: out, source })?;
            }
        }
    }
    Ok(())
}

fn collect_file_pairs(
    src: &Path,
    dst: &Path,
    ext: &str,
) -> PipelineResult<Vec<(PathBuf, PathBuf)>> {
    let mut pairs = Vec::new();
    if !src.is_dir() {
        return Ok(pairs);
    }
    let mut stack = vec![src.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).map_err(|source| PipelineError::Io {
            path: dir.clone(),
            source,
        })? {
            let entry = entry.map_err(|source| PipelineError::Io {
                path: dir.clone(),
                source,
            })?;
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case(ext))
            {
                let rel = path.strip_prefix(src).unwrap_or(&path);
                pairs.push((path.clone(), dst.join(rel)));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(pairs)
}

fn collect_files_with_ext(src: &Path, ext: &str) -> PipelineResult<Vec<PathBuf>> {
    Ok(collect_file_pairs(src, src, ext)?
        .into_iter()
        .map(|(p, _)| p)
        .collect())
}
