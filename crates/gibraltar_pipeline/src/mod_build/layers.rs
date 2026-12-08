//! Stage 2 (49.15 km satellite & surface layers): cloud-free PNOA + Esri + HD Gibraltar
//! compositing, 4-material surface masks, 169 `.rvmat` files, and parallel `hemtt` `.paa` conversion.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gibraltar_arma::imagery::{
    LayerTileSpec, compose_and_save_land_tile, compute_layer_tile_specs, load_hd_gibraltar_canvas,
    render_layer_rvmat, render_surface_mask_rgba, save_mask_tile_png, save_ocean_tile_png,
    save_world_overview_pngs,
};
use gibraltar_arma::toolchain::ToolchainRunner;
use gibraltar_core::config::{EnvConfig, ProjectConfig, WorkspacePaths, World49KmConfig};
use gibraltar_ingest::rasters::{download_esri_epsg25830_export, download_ign_pnoa_wms_tile};
use rayon::prelude::*;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tracing::info;

use crate::error::{PipelineError, PipelineResult};
use crate::mod_build::dem_49km::Dem49KmOutput;

/// Builds all `num_tiles x num_tiles` (`13 x 13 = 169`) satellite + mask PNG/PAA layers,
/// `picturemap_ca.paa`, `satout_ca.paa`, and `.rvmat` files.
pub fn build_layers_stage(
    paths: &WorkspacePaths,
    project_cfg: &ProjectConfig,
    env: &EnvConfig,
    dem: &Dem49KmOutput,
    force: bool,
) -> PipelineResult<()> {
    let w = &project_cfg.world_49km;
    let cf = &project_cfg.coordinate_frame;
    let world_name = &project_cfg.project.world_name;
    let world_src = paths.build_dir.join("src").join(world_name);
    let data_dir = world_src.join("data");
    let layers_dir = data_dir.join("layers");
    let expected_tiles = w.num_tiles() * w.num_tiles();

    if !force
        && layers_dir.is_dir()
        && data_dir.join("picturemap_ca.paa").is_file()
        && count_ext(&layers_dir, "paa") == expected_tiles * 2
    {
        let refreshed = refresh_layer_rvmats(world_name, w, &layers_dir)?;
        info!(
            tiles = expected_tiles,
            refreshed, "reusing cached 49.15 km layer PAAs (verified RVMATs)"
        );
        return Ok(());
    }

    if layers_dir.exists() {
        let _ = std::fs::remove_dir_all(&layers_dir);
    }
    std::fs::create_dir_all(&layers_dir).map_err(|source| PipelineError::Io {
        path: layers_dir.clone(),
        source,
    })?;
    std::fs::create_dir_all(&paths.strait_sat_cache_dir).map_err(|source| PipelineError::Io {
        path: paths.strait_sat_cache_dir.clone(),
        source,
    })?;

    let core_frame = project_cfg.core_coordinate_frame();
    let hd_canvas =
        load_hd_gibraltar_canvas(&paths.sat_hd_dir, &cf.hd_sub_tiles, core_frame.sub_m, w)?;
    let small_cell = (w.extent_m() / dem.small_n as f64) as f32;
    let slope_nd = gibraltar_spatial::dem::compute_slope_deg_grid(
        &dem.dem_small_nd,
        dem.small_n,
        dem.small_n,
        small_cell,
    );
    let full_mask = render_surface_mask_rgba(
        &dem.dem_small_nd,
        &slope_nd,
        dem.small_n,
        w.extent_m(),
        &w.urban_zones,
    );
    let specs = compute_layer_tile_specs(w, &dem.dem_small_nd, dem.small_n);

    let land_specs: Vec<LayerTileSpec> = specs.iter().copied().filter(|s| s.has_land).collect();
    let ocean_specs: Vec<LayerTileSpec> = specs.iter().copied().filter(|s| !s.has_land).collect();
    info!(
        total = specs.len(),
        land = land_specs.len(),
        ocean = ocean_specs.len(),
        "fetching and compositing Strait of Gibraltar satellite layer tiles"
    );

    // 1. Download Esri EPSG:25830 + IGN PNOA WMS tiles concurrently.
    let origin_e = w.origin_easting_m(cf);
    let origin_n = w.origin_northing_m(cf);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|source| PipelineError::RuntimeBuild { source })?;

    let downloaded: Vec<(LayerTileSpec, PathBuf, Option<PathBuf>)> = rt.block_on(async {
        let sem = Arc::new(Semaphore::new(12));
        let mut join_set = JoinSet::new();
        for spec in &land_specs {
            let spec = *spec;
            let sem_c = Arc::clone(&sem);
            let sources = project_cfg.sources.clone();
            let cache_dir = paths.strait_sat_cache_dir.clone();
            join_set.spawn(async move {
                let _permit = sem_c.acquire().await;
                let e0 = origin_e + spec.wx0;
                let e1 = origin_e + spec.wx1;
                let n0 = origin_n + spec.wy_south;
                let n1 = origin_n + spec.wy_north;
                let esri_path = cache_dir.join(format!(
                    "esri_{:02}_{:02}_{}.jpg",
                    spec.tx, spec.ty, spec.out_px
                ));
                let pnoa_path = cache_dir.join(format!(
                    "pnoa_{:02}_{:02}_{}.jpg",
                    spec.tx, spec.ty, spec.out_px
                ));
                let utm_bbox = [e0, n0, e1, n1];
                let _ = download_esri_epsg25830_export(
                    &sources,
                    utm_bbox,
                    spec.out_px,
                    &esri_path,
                    false,
                )
                .await?;
                let has_pnoa =
                    download_ign_pnoa_wms_tile(&sources, utm_bbox, spec.out_px, &pnoa_path, false)
                        .await?;
                Ok::<_, gibraltar_ingest::IngestError>((
                    spec,
                    esri_path,
                    has_pnoa.then_some(pnoa_path),
                ))
            });
        }
        let mut items = Vec::with_capacity(land_specs.len());
        while let Some(joined) = join_set.join_next().await {
            match joined {
                Ok(Ok(v)) => items.push(v),
                Ok(Err(err)) => return Err(PipelineError::from(err)),
                Err(je) => {
                    return Err(PipelineError::ProcessFailed {
                        tool: "sat_downloader".to_owned(),
                        reason: je.to_string(),
                    });
                }
            }
        }
        Ok(items)
    })?;

    // 2. Composite land satellite PNGs in parallel and collect 96x96 thumbnails.
    let thumbs: Vec<_> = downloaded
        .par_iter()
        .map(|(spec, esri_path, pnoa_path)| {
            let out_png = layers_dir.join(format!("s_{:03}_{:03}_lco.png", spec.tx, spec.ty));
            let th = compose_and_save_land_tile(
                *spec,
                w,
                esri_path,
                pnoa_path.as_deref(),
                hd_canvas.as_ref(),
                &dem.dist_small_nd,
                dem.small_n,
                &out_png,
            )?;
            Ok::<_, PipelineError>(((spec.tx, spec.ty), th))
        })
        .collect::<PipelineResult<Vec<_>>>()?;

    for spec in &ocean_specs {
        let out_png = layers_dir.join(format!("s_{:03}_{:03}_lco.png", spec.tx, spec.ty));
        save_ocean_tile_png(w.ocean_rgb, &out_png)?;
    }

    // 3. Save mask PNGs and `.rvmat` files for all 169 tiles.
    let extent_m = w.extent_m();
    specs
        .par_iter()
        .try_for_each(|spec| -> PipelineResult<()> {
            let mask_png = layers_dir.join(format!("m_{:03}_{:03}_lca.png", spec.tx, spec.ty));
            save_mask_tile_png(*spec, extent_m, &full_mask, &mask_png)?;
            let rvmat_path = layers_dir.join(format!("p_{:03}-{:03}.rvmat", spec.tx, spec.ty));
            let rvmat = render_layer_rvmat(world_name, w, spec.tx, spec.ty);
            std::fs::write(&rvmat_path, rvmat).map_err(|source| PipelineError::Io {
                path: rvmat_path,
                source,
            })?;
            Ok(())
        })?;

    save_world_overview_pngs(
        w,
        &thumbs,
        &data_dir.join("picturemap_ca.png"),
        &data_dir.join("satout_ca.png"),
    )?;

    // 4. Convert all generated PNGs under `<world_src>/data/` to `.paa` via `hemtt`.
    let pngs = collect_pngs(&data_dir)?;
    info!(
        count = pngs.len(),
        "converting world PNG textures to PAA via hemtt"
    );
    ToolchainRunner::from_env(env).convert_pngs_to_paa_parallel(&pngs)?;
    Ok(())
}

fn refresh_layer_rvmats(
    world_name: &str,
    world_cfg: &World49KmConfig,
    layers_dir: &Path,
) -> PipelineResult<usize> {
    let n = world_cfg.num_tiles();
    let mut refreshed = 0usize;
    for tx in 0..n {
        for ty in 0..n {
            let rvmat_path = layers_dir.join(format!("p_{tx:03}-{ty:03}.rvmat"));
            let expected = render_layer_rvmat(world_name, world_cfg, tx, ty);
            let up_to_date = std::fs::read_to_string(&rvmat_path)
                .ok()
                .is_some_and(|existing| existing == expected);
            if !up_to_date {
                std::fs::write(&rvmat_path, expected).map_err(|source| PipelineError::Io {
                    path: rvmat_path,
                    source,
                })?;
                refreshed += 1;
            }
        }
    }
    Ok(refreshed)
}

fn count_ext(dir: &Path, ext: &str) -> usize {
    std::fs::read_dir(dir)
        .ok()
        .map(|rd| {
            rd.filter_map(Result::ok)
                .filter(|e| {
                    e.path()
                        .extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|s| s.eq_ignore_ascii_case(ext))
                })
                .count()
        })
        .unwrap_or(0)
}

fn collect_pngs(root: &Path) -> PipelineResult<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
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
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("png"))
            {
                out.push(path);
            }
        }
    }
    out.sort();
    Ok(out)
}
