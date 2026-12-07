//! Synthetic 8192×8192 WRP binarization benchmark (`rubin` vs. optional Wine `binarize_x64.exe`),
//! replacing legacy `scripts/bench_wrp_8192.py` with repo-contained `.gibraltar/tmp/` scratch and
//! `.workstation/scratch/benchmarks/` reports.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gibraltar_arma::toolchain::ToolchainRunner;
use gibraltar_arma::wrp::{WrpHeaderSpec, WrpObjectPlacement, write_8wvr_from_slice};
use gibraltar_core::config::{EnvConfig, ProjectConfig, WorkspacePaths};
use serde::Serialize;
use tracing::info;

use crate::error::{PipelineError, PipelineResult};

/// Runtime options for [`run_bench_wrp`].
#[derive(Debug, Clone, Default)]
pub struct BenchWrpConfig {
    pub compare_binarize: bool,
    pub max_tiers: Option<usize>,
}

/// Result row for one synthetic benchmark tier.
#[derive(Debug, Clone, Serialize)]
pub struct BenchTierResult {
    pub tier: String,
    pub objects: usize,
    pub gen_s: f64,
    pub input_mb: f64,
    pub rubin_ok: bool,
    pub rubin_wall_s: f64,
    pub rubin_output_mb: f64,
    pub rubin_objs_per_sec: u64,
    pub binarize_wall_s: Option<f64>,
    pub parity: String,
}

/// Report saved by [`run_bench_wrp`].
#[derive(Debug, Clone, Serialize)]
pub struct BenchWrpReport {
    pub results: Vec<BenchTierResult>,
    pub report_json_path: PathBuf,
    pub report_md_path: PathBuf,
}

/// Runs the configured synthetic `8WVR` -> `OPRW` benchmark tiers and writes JSON + Markdown
/// reports into `.workstation/scratch/benchmarks/`.
pub fn run_bench_wrp(
    paths: &WorkspacePaths,
    project_cfg: &ProjectConfig,
    env: &EnvConfig,
    cfg: &BenchWrpConfig,
) -> PipelineResult<BenchWrpReport> {
    let bcfg = &project_cfg.benchmark_wrp;
    let tools = ToolchainRunner::from_env(env);
    let tmp_root = paths
        .ensure_tmp_dir()
        .map_err(|source| PipelineError::Io {
            path: paths.tmp_dir.clone(),
            source,
        })?
        .join("bench_wrp");
    std::fs::create_dir_all(&paths.benchmarks_dir).map_err(|source| PipelineError::Io {
        path: paths.benchmarks_dir.clone(),
        source,
    })?;

    let map_n = bcfg.map_size;
    let layer_n = bcfg.layer_size;
    let cell_m = bcfg.cell_size_m;
    let extent_m = map_n as f64 * cell_m;
    let heights = build_procedural_heights(map_n);
    let tex_idx = vec![0u16; layer_n * layer_n];
    let mat_names = vec![String::new()];
    let model_pool = build_model_pool();

    let mut compare_binarize = cfg.compare_binarize && tools.has_wine_binarize();
    let tiers_iter = bcfg
        .tiers
        .iter()
        .take(cfg.max_tiers.unwrap_or(bcfg.tiers.len()));
    let mut results = Vec::new();

    for tier in tiers_iter {
        let tier_dir = tmp_root.join(format!("tier_{}", tier.object_count));
        let src_dir = tier_dir.join("src");
        let out_rubin_dir = tier_dir.join("out_rubin");
        let out_bin_dir = tier_dir.join("out_binarize");
        let _ = std::fs::remove_dir_all(&tier_dir);
        for d in [&src_dir, &out_rubin_dir, &out_bin_dir] {
            std::fs::create_dir_all(d).map_err(|source| PipelineError::Io {
                path: d.clone(),
                source,
            })?;
        }

        let wrp_name = "bench_8192.wrp";
        let src_wrp = src_dir.join(wrp_name);
        let t_gen = Instant::now();
        let objects = generate_synthetic_objects(
            tier.object_count,
            map_n,
            cell_m,
            extent_m,
            &heights,
            &model_pool,
        );
        let in_bytes = write_8wvr_from_slice(
            &src_wrp,
            WrpHeaderSpec {
                layer_x: layer_n as u32,
                layer_y: layer_n as u32,
                map_x: map_n as u32,
                map_y: map_n as u32,
                layer_cell_size_m: cell_m as f32,
            },
            &heights,
            &tex_idx,
            &mat_names,
            &objects,
        )?;
        let gen_s = t_gen.elapsed().as_secs_f64();
        let input_mb = in_bytes as f64 / (1024.0 * 1024.0);

        let r_out = ToolchainRunner::run_isolated_timed(
            &tools.rubin,
            &[
                "-always".to_owned(),
                src_dir.to_string_lossy().into_owned(),
                out_rubin_dir.to_string_lossy().into_owned(),
                "*.wrp".to_owned(),
            ],
            &[],
            Duration::from_secs(bcfg.rubin_timeout_s),
        )?;
        let rubin_wrp = out_rubin_dir.join(wrp_name);
        let rubin_ok = r_out.exit_code == Some(0) && rubin_wrp.is_file();
        let rubin_output_mb = std::fs::metadata(&rubin_wrp)
            .map(|m| m.len() as f64 / (1024.0 * 1024.0))
            .unwrap_or(0.0);
        let rubin_objs_per_sec = if rubin_ok && r_out.wall_s > 0.0 {
            (tier.object_count as f64 / r_out.wall_s).round() as u64
        } else {
            0
        };

        let mut binarize_wall_s = None;
        let mut parity = "n/a".to_owned();
        if compare_binarize
            && rubin_ok
            && let (Some(wine64), Some(bin_exe), Some(pfx)) =
                (&tools.wine64, &tools.binarize_exe, &tools.wine_prefix)
        {
            let wsrc = format!("Z:{}", src_dir.to_string_lossy().replace('/', "\\"));
            let wdst = format!("Z:{}", out_bin_dir.to_string_lossy().replace('/', "\\"));
            let b_out = ToolchainRunner::run_isolated_timed(
                wine64,
                &[
                    bin_exe.to_string_lossy().into_owned(),
                    "-always".to_owned(),
                    wsrc,
                    wdst,
                    "*.wrp".to_owned(),
                ],
                &[
                    ("WINEPREFIX", pfx.to_string_lossy().into_owned()),
                    ("WINEDEBUG", "-all".to_owned()),
                ],
                Duration::from_secs(bcfg.binarize_timeout_s),
            )?;
            let bin_wrp = out_bin_dir.join(wrp_name);
            if b_out.exit_code == Some(0) && bin_wrp.is_file() {
                binarize_wall_s = Some(b_out.wall_s);
                parity = if files_byte_identical(&rubin_wrp, &bin_wrp)? {
                    "100% BYTE-IDENTICAL".to_owned()
                } else {
                    "DIFF".to_owned()
                };
            } else {
                parity = if b_out.timed_out {
                    "binarize TIMEOUT".to_owned()
                } else {
                    format!("binarize EXIT {:?}", b_out.exit_code)
                };
                compare_binarize = false;
            }
        }

        info!(
            tier = %tier.label,
            objects = tier.object_count,
            rubin_ok,
            wall_s = r_out.wall_s,
            "completed WRP benchmark tier"
        );
        results.push(BenchTierResult {
            tier: tier.label.clone(),
            objects: tier.object_count,
            gen_s,
            input_mb,
            rubin_ok,
            rubin_wall_s: r_out.wall_s,
            rubin_output_mb,
            rubin_objs_per_sec,
            binarize_wall_s,
            parity,
        });

        let _ = std::fs::remove_dir_all(&tier_dir);
    }
    let _ = std::fs::remove_dir_all(&tmp_root);

    let report_json_path = paths.benchmarks_dir.join("bench_wrp_8192_results.json");
    let report_md_path = paths.benchmarks_dir.join("bench_wrp_8192_report.md");
    let json_bytes = serde_json::to_vec_pretty(&results).map_err(|e| PipelineError::Io {
        path: report_json_path.clone(),
        source: std::io::Error::other(e.to_string()),
    })?;
    std::fs::write(&report_json_path, json_bytes).map_err(|source| PipelineError::Io {
        path: report_json_path.clone(),
        source,
    })?;

    let mut md = format!(
        "# WRP Binarization Benchmark (`{map_n} x {map_n}` @ `{cell_m:.1} m`)\n\n\
         | Tier | Objects | Input 8WVR | Output OPRW | rubin Time | Throughput | Parity |\n\
         |---|---:|---:|---:|---:|---:|---|\n"
    );
    for r in &results {
        md.push_str(&format!(
            "| {} | {} | {:.1} MiB | {:.1} MiB | {:.2}s | {} obj/s | {} |\n",
            r.tier,
            r.objects,
            r.input_mb,
            r.rubin_output_mb,
            r.rubin_wall_s,
            r.rubin_objs_per_sec,
            r.parity
        ));
    }
    std::fs::write(&report_md_path, md).map_err(|source| PipelineError::Io {
        path: report_md_path.clone(),
        source,
    })?;

    Ok(BenchWrpReport {
        results,
        report_json_path,
        report_md_path,
    })
}

fn build_procedural_heights(map_n: usize) -> Vec<f32> {
    let mut sx = vec![0.0f32; map_n];
    let mut cy = vec![0.0f32; map_n];
    let scale = (6.0 * std::f64::consts::PI) / (map_n.saturating_sub(1).max(1) as f64);
    for i in 0..map_n {
        let t = (i as f64 * scale) as f32;
        sx[i] = t.sin() + 0.5 * (2.7 * t + 0.4).sin() + 0.25 * (7.1 * t).cos();
        cy[i] = t.cos() + 0.5 * (2.3 * t - 0.7).sin() + 0.25 * (6.5 * t).sin();
    }
    let mut out = vec![0.0f32; map_n * map_n];
    for r in 0..map_n {
        for c in 0..map_n {
            out[r * map_n + c] = ((cy[r] * sx[c] + 1.1) * 140.0).clamp(-25.0, 420.0);
        }
    }
    out
}

fn build_model_pool() -> Vec<String> {
    let mut pool = Vec::with_capacity(40);
    for i in 1..=10 {
        pool.push(format!("a3\\structures_f\\house_gibraltar_{i:04}.p3d"));
        pool.push(format!("a3\\rocks_f\\cliff_gibraltar_rock_{i:04}.p3d"));
        pool.push(format!("a3\\plants_f\\tree_mediterraneanx_{i:04}.p3d"));
        pool.push(format!("a3\\props_f\\gibraltar_prop_items_{i:04}.p3d"));
    }
    pool
}

fn generate_synthetic_objects(
    count: usize,
    map_n: usize,
    cell_m: f64,
    extent_m: f64,
    heights: &[f32],
    pool: &[String],
) -> Vec<WrpObjectPlacement> {
    let mut state = 42u64;
    let mut next_u64 = || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let u1 = ((next_u64() >> 11) as f64) / ((1u64 << 53) as f64);
        let u2 = ((next_u64() >> 11) as f64) / ((1u64 << 53) as f64);
        let u3 = ((next_u64() >> 11) as f64) / ((1u64 << 53) as f64);
        let px = (10.0 + u1 * (extent_m - 20.0)) as f32;
        let pz = (10.0 + u2 * (extent_m - 20.0)) as f32;
        let gx = ((f64::from(px) / cell_m) as usize).min(map_n - 1);
        let gz = ((f64::from(pz) / cell_m) as usize).min(map_n - 1);
        let py = heights[gz * map_n + gx];
        let model = pool[(next_u64() as usize) % pool.len()].clone();
        out.push(WrpObjectPlacement {
            model,
            x: px,
            y: py,
            z: pz,
            yaw_deg: (u3 * 360.0) as f32,
            scale: 1.0,
        });
    }
    out
}

fn files_byte_identical(a: &Path, b: &Path) -> PipelineResult<bool> {
    let ma = std::fs::metadata(a).map_err(|source| PipelineError::Io {
        path: a.to_path_buf(),
        source,
    })?;
    let mb = std::fs::metadata(b).map_err(|source| PipelineError::Io {
        path: b.to_path_buf(),
        source,
    })?;
    if ma.len() != mb.len() {
        return Ok(false);
    }
    let mut ra = BufReader::new(File::open(a).map_err(|source| PipelineError::Io {
        path: a.to_path_buf(),
        source,
    })?);
    let mut rb = BufReader::new(File::open(b).map_err(|source| PipelineError::Io {
        path: b.to_path_buf(),
        source,
    })?);
    let mut ba = vec![0u8; 256 * 1024];
    let mut bb = vec![0u8; 256 * 1024];
    loop {
        let na = ra.read(&mut ba).map_err(|source| PipelineError::Io {
            path: a.to_path_buf(),
            source,
        })?;
        let nb = rb.read(&mut bb).map_err(|source| PipelineError::Io {
            path: b.to_path_buf(),
            source,
        })?;
        if na != nb || ba[..na] != bb[..nb] {
            return Ok(false);
        }
        if na == 0 {
            return Ok(true);
        }
    }
}
