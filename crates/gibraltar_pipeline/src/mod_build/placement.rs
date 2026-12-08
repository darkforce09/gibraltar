//! Stage 5 (49.15 km `8WVR` assembly): places custom MLOD P3Ds, curated core Gibraltar trees
//! from `gibraltar_world.db`, and deterministic outer-Strait Mediterranean vegetation.

use std::collections::HashSet;

use gibraltar_arma::configs::CustomPlacementsManifest;
use gibraltar_arma::wrp::{
    RawF32Heightfield, WrpHeaderSpec, WrpObjectPlacement, build_layer_material_indices,
    build_layer_material_names, write_8wvr_from_raw_file,
};
use gibraltar_core::config::{BiomeVariantConfig, ProjectConfig, WorkspacePaths};
use gibraltar_db::WorldRegistry;
use gibraltar_spatial::dem::compute_slope_deg_grid;
use tracing::info;

use crate::error::PipelineResult;
use crate::mod_build::dem_49km::Dem49KmOutput;

/// Assembles and stream-writes `<build>/src/<world_name>/<world_name>.wrp` (`8WVR`),
/// returning the total placed object count.
pub fn build_wrp_stage(
    paths: &WorkspacePaths,
    project_cfg: &ProjectConfig,
    dem: &Dem49KmOutput,
    manifest: &CustomPlacementsManifest,
) -> PipelineResult<usize> {
    let w = &project_cfg.world_49km;
    let cf = &project_cfg.coordinate_frame;
    let world_name = &project_cfg.project.world_name;
    let extent_m = w.extent_m();
    let core_extent_m = cf.core_extent_m();
    let small_cell = (extent_m / dem.small_n as f64) as f32;
    let slope_nd = compute_slope_deg_grid(&dem.dem_small_nd, dem.small_n, dem.small_n, small_cell);

    let mut dem_reader = RawF32Heightfield::open(&dem.raw_su_path, w.grid_size, w.cell_size_m)?;
    let mut objects: Vec<WrpObjectPlacement> = Vec::new();
    let mut hero_exclusions: Vec<(f64, f64, f64)> = Vec::new();
    let mut building_blocked_8m: HashSet<(i32, i32)> = HashSet::new();

    // 1. Custom Gibraltar P3Ds shifted into 49.15 km world space.
    for (is_hero, is_building, list) in [
        (true, true, &manifest.heroes),
        (true, true, &manifest.authored),
        (false, false, &manifest.cliffs),
        (false, true, &manifest.skyline),
    ] {
        for item in list {
            let (ox, oz) = if item.world_space {
                (item.x, item.z)
            } else {
                (item.x + w.shift_easting_m, item.z + w.shift_northing_m)
            };
            let oy = item.y;
            objects.push(WrpObjectPlacement {
                model: item.model.clone(),
                x: ox as f32,
                y: oy as f32,
                z: oz as f32,
                yaw_deg: item.yaw_deg as f32,
                scale: item.scale as f32,
            });
            if is_hero {
                hero_exclusions.push((ox, oz, 18.0));
            }
            if is_building {
                let rad = if item.radius_m > 0.0 {
                    item.radius_m + 3.0
                } else if is_hero {
                    18.0
                } else {
                    10.0
                };
                mark_blocked_circle(&mut building_blocked_8m, ox, oz, rad, 8.0);
            }
        }
    }
    let n_custom = objects.len();

    // 2. Curated core Gibraltar/Algeciras trees from `gibraltar_world.db`.
    let mut core_trees = 0usize;
    if paths.world_db_path.is_file() {
        let reg = WorldRegistry::open(&paths.world_db_path)?;
        let rows = reg.load_tree_placements_in_extent(core_extent_m)?;
        let mut rng = SplitMix64::new(w.rng_seed_core);
        let mut occupied_2p5m: HashSet<(i32, i32)> = HashSet::new();
        let small_cell_f64 = extent_m / dem.small_n as f64;

        for row in rows {
            let fx = row.centroid_x + w.shift_easting_m;
            let fz = row.centroid_y + w.shift_northing_m;
            if !(20.0..=(extent_m - 20.0)).contains(&fx)
                || !(20.0..=(extent_m - 20.0)).contains(&fz)
            {
                continue;
            }
            let gz = dem_reader.sample_bilinear(fx, fz)?;
            if gz < 1.0 {
                continue;
            }
            let sc_c = ((fx / small_cell_f64) as usize).min(dem.small_n - 1);
            let sc_r = (((extent_m - fz) / small_cell_f64) as usize).min(dem.small_n - 1);
            if slope_nd[sc_r * dem.small_n + sc_c] > 40.0 {
                continue;
            }
            if hero_exclusions
                .iter()
                .any(|&(hx, hz, hr)| (fx - hx).powi(2) + (fz - hz).powi(2) < hr * hr)
            {
                continue;
            }
            if building_blocked_8m.contains(&((fx / 8.0).floor() as i32, (fz / 8.0).floor() as i32))
            {
                continue;
            }
            let cell_key = ((fx / 2.5).floor() as i32, (fz / 2.5).floor() as i32);
            if !occupied_2p5m.insert(cell_key) {
                continue;
            }
            let cls = row.class.as_deref().unwrap_or("rock_maquis_shrub");
            let Some(variant) = choose_biome_variant(&w.biomes, cls, &mut rng) else {
                continue;
            };
            let sc = rng.uniform(variant.scale_min, variant.scale_max);
            let yaw = rng.uniform(0.0, 360.0);
            objects.push(WrpObjectPlacement {
                model: variant.model.clone(),
                x: fx as f32,
                y: (gz + variant.bounding_center_y_m * sc) as f32,
                z: fz as f32,
                yaw_deg: yaw as f32,
                scale: sc as f32,
            });
            core_trees += 1;
        }
    }

    // 3. Deterministic weighted scatter across outer Spain & Morocco.
    let mut outer_trees = 0usize;
    let cell_f64 = extent_m / dem.small_n as f64;
    let mut cdf_cells: Vec<(f64, usize, usize)> = Vec::new();
    let mut total_w = 0.0f64;

    for r in 0..dem.small_n {
        let wy = extent_m - (r as f64 + 0.5) * cell_f64;
        for c in 0..dem.small_n {
            let wx = (c as f64 + 0.5) * cell_f64;
            let inside_core = wx >= w.shift_easting_m
                && wx <= w.shift_easting_m + core_extent_m
                && wy >= w.shift_northing_m
                && wy <= w.shift_northing_m + core_extent_m;
            if inside_core {
                continue;
            }
            let idx = r * dem.small_n + c;
            let z = dem.dem_small_nd[idx];
            if z <= 4.0 || slope_nd[idx] >= 35.0 {
                continue;
            }
            let in_urban = w
                .urban_zones
                .iter()
                .any(|u| wx >= u.min_x_m && wx <= u.max_x_m && wy >= u.min_y_m && wy <= u.max_y_m);
            if in_urban {
                continue;
            }
            let wt = if z > 140.0 { 3.0 } else { 1.0 };
            total_w += wt;
            cdf_cells.push((total_w, r, c));
        }
    }

    if total_w > 0.0 && w.outer_trees_target > 0 {
        let mut rng = SplitMix64::new(w.rng_seed_outer);
        let max_attempts = (w.outer_trees_target as f64 * 1.15).ceil() as usize;
        for _ in 0..max_attempts {
            if outer_trees >= w.outer_trees_target {
                break;
            }
            let u = rng.next_f64() * total_w;
            let pos = cdf_cells
                .partition_point(|&(cw, _, _)| cw < u)
                .min(cdf_cells.len() - 1);
            let (_, r, c) = cdf_cells[pos];
            let fx = (c as f64 + rng.next_f64()) * cell_f64;
            let fz = extent_m - (r as f64 + rng.next_f64()) * cell_f64;
            if !(40.0..=(extent_m - 40.0)).contains(&fx)
                || !(40.0..=(extent_m - 40.0)).contains(&fz)
            {
                continue;
            }
            let gz = dem_reader.sample_bilinear(fx, fz)?;
            if gz < 2.5 {
                continue;
            }
            if building_blocked_8m.contains(&((fx / 8.0).floor() as i32, (fz / 8.0).floor() as i32))
            {
                continue;
            }
            let u_v = rng.next_f64();
            let biome = if gz > 200.0 {
                if u_v < 0.72 {
                    "mediterranean_pine"
                } else {
                    "rock_maquis_shrub"
                }
            } else if gz < 35.0 && u_v < 0.10 {
                "urban_palm"
            } else if u_v < 0.50 {
                "olive_grove"
            } else {
                "rock_maquis_shrub"
            };
            let Some(variant) = choose_biome_variant(&w.biomes, biome, &mut rng) else {
                continue;
            };
            let sc = rng.uniform(variant.scale_min, variant.scale_max);
            let yaw = rng.uniform(0.0, 360.0);
            objects.push(WrpObjectPlacement {
                model: variant.model.clone(),
                x: fx as f32,
                y: (gz + variant.bounding_center_y_m * sc) as f32,
                z: fz as f32,
                yaw_deg: yaw as f32,
                scale: sc as f32,
            });
            outer_trees += 1;
        }
    }

    let mat_names = build_layer_material_names(world_name, w.num_tiles());
    let mat_indices = build_layer_material_indices(w);
    let wrp_path = paths
        .build_dir
        .join("src")
        .join(world_name)
        .join(format!("{world_name}.wrp"));
    let header = WrpHeaderSpec {
        layer_x: w.land_range as u32,
        layer_y: w.land_range as u32,
        map_x: w.grid_size as u32,
        map_y: w.grid_size as u32,
        layer_cell_size_m: w.layer_cell_m() as f32,
    };
    let bytes = write_8wvr_from_raw_file(
        &wrp_path,
        header,
        &dem.raw_su_path,
        &mat_indices,
        &mat_names,
        &objects,
    )?;

    info!(
        path = %wrp_path.display(),
        mb = bytes as f64 / (1024.0 * 1024.0),
        custom = n_custom,
        core_trees,
        outer_trees,
        total = objects.len(),
        "wrote 49.15 km 8WVR world file"
    );
    Ok(objects.len())
}

fn mark_blocked_circle(
    grid: &mut HashSet<(i32, i32)>,
    cx: f64,
    cz: f64,
    radius_m: f64,
    cell_m: f64,
) {
    let min_gx = ((cx - radius_m) / cell_m).floor() as i32;
    let max_gx = ((cx + radius_m) / cell_m).floor() as i32;
    let min_gz = ((cz - radius_m) / cell_m).floor() as i32;
    let max_gz = ((cz + radius_m) / cell_m).floor() as i32;
    let r2 = (radius_m + 0.5 * cell_m).powi(2);
    for gx in min_gx..=max_gx {
        let px = (gx as f64 + 0.5) * cell_m;
        for gz in min_gz..=max_gz {
            let pz = (gz as f64 + 0.5) * cell_m;
            if (px - cx).powi(2) + (pz - cz).powi(2) <= r2 {
                grid.insert((gx, gz));
            }
        }
    }
}

fn choose_biome_variant<'a>(
    biomes: &'a std::collections::BTreeMap<String, Vec<BiomeVariantConfig>>,
    class: &str,
    rng: &mut SplitMix64,
) -> Option<&'a BiomeVariantConfig> {
    let list = biomes
        .get(class)
        .or_else(|| biomes.get("rock_maquis_shrub"))
        .or_else(|| biomes.values().next())?;
    if list.is_empty() {
        return None;
    }
    let idx = (rng.next_u64() as usize) % list.len();
    Some(&list[idx])
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn next_f64(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    }

    fn uniform(&mut self, lo: f64, hi: f64) -> f64 {
        lo + self.next_f64() * (hi - lo)
    }
}
