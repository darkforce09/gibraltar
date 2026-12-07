//! External Arma 3 build toolchain runners (`hemtt`, `rubin`, `armake2`, optional Wine `binarize_x64.exe`).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use gibraltar_core::config::EnvConfig;
use rayon::prelude::*;

use crate::error::{ArmaError, ArmaResult};

/// Outcome of a timed isolated subprocess run (used by `bench-wrp`).
#[derive(Debug, Clone)]
pub struct TimedToolOutcome {
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub wall_s: f64,
    pub stdout_tail: String,
    pub stderr_tail: String,
}

/// Wrapper around external Arma 3 CLI binaries configured via [`EnvConfig`].
#[derive(Debug, Clone)]
pub struct ToolchainRunner {
    pub hemtt: PathBuf,
    pub rubin: PathBuf,
    pub armake2: PathBuf,
    pub wine64: Option<PathBuf>,
    pub wine_prefix: Option<PathBuf>,
    pub binarize_exe: Option<PathBuf>,
}

impl ToolchainRunner {
    pub fn from_env(env: &EnvConfig) -> Self {
        Self {
            hemtt: env.hemtt_cmd(),
            rubin: env.rubin_cmd(),
            armake2: env.armake2_cmd(),
            wine64: env.wine64_bin.clone(),
            wine_prefix: env.wine_prefix.clone(),
            binarize_exe: env.binarize_exe.clone(),
        }
    }

    pub fn has_wine_binarize(&self) -> bool {
        self.wine64.as_ref().is_some_and(|p| p.is_file())
            && self.binarize_exe.as_ref().is_some_and(|p| p.is_file())
            && self.wine_prefix.as_ref().is_some_and(|p| p.is_dir())
    }

    /// Converts all PNG textures to Arma 3 `.paa` in parallel via `hemtt utils paa convert`.
    pub fn convert_pngs_to_paa_parallel(&self, pngs: &[PathBuf]) -> ArmaResult<()> {
        pngs.par_iter().try_for_each(|png| {
            let paa = png.with_extension("paa");
            let _ = std::fs::remove_file(&paa);
            self.run_checked(
                &self.hemtt,
                &[
                    "utils".to_owned(),
                    "paa".to_owned(),
                    "convert".to_owned(),
                    png.to_string_lossy().into_owned(),
                    paa.to_string_lossy().into_owned(),
                ],
            )
        })
    }

    /// Rapifies a single config or `.rvmat` via `armake2 rapify`.
    pub fn rapify_file(
        &self,
        src: &Path,
        dst: &Path,
        include_dir: Option<&Path>,
    ) -> ArmaResult<()> {
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).map_err(|source| ArmaError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let mut args = vec!["rapify".to_owned(), "-f".to_owned()];
        if let Some(inc) = include_dir {
            args.push("-i".to_owned());
            args.push(inc.to_string_lossy().into_owned());
        }
        args.push(src.to_string_lossy().into_owned());
        args.push(dst.to_string_lossy().into_owned());
        self.run_checked(&self.armake2, &args)
    }

    /// Rapifies a batch of `(src, dst)` `.rvmat` files in parallel.
    pub fn rapify_pairs_parallel(&self, pairs: &[(PathBuf, PathBuf)]) -> ArmaResult<()> {
        pairs
            .par_iter()
            .try_for_each(|(src, dst)| self.rapify_file(src, dst, None))
    }

    /// Packs a binarized addon directory into a `.pbo` with prefix header via `armake2 pack`.
    pub fn pack_pbo(&self, prefix: &str, src_dir: &Path, out_pbo: &Path) -> ArmaResult<()> {
        if let Some(parent) = out_pbo.parent() {
            std::fs::create_dir_all(parent).map_err(|source| ArmaError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        self.run_checked(
            &self.armake2,
            &[
                "pack".to_owned(),
                "-f".to_owned(),
                "-e".to_owned(),
                format!("prefix={prefix}"),
                src_dir.to_string_lossy().into_owned(),
                out_pbo.to_string_lossy().into_owned(),
            ],
        )
    }

    /// Binarizes MLOD `.p3d` models inside `assets_src` to ODOL v75 inside `assets_bin`.
    pub fn binarize_p3ds(
        &self,
        pdrive_root: &Path,
        assets_src: &Path,
        assets_bin: &Path,
    ) -> ArmaResult<()> {
        self.run_checked(
            &self.rubin,
            &[
                format!("-pdrive={}", pdrive_root.display()),
                "-noencrypt".to_owned(),
                "-always".to_owned(),
                assets_src.to_string_lossy().into_owned(),
                assets_bin.to_string_lossy().into_owned(),
                "*.p3d".to_owned(),
            ],
        )
    }

    /// Generates `texHeaders.bin` via `rubin -texheader`.
    pub fn generate_tex_headers(&self, bin_dir: &Path) -> ArmaResult<()> {
        let dir_s = bin_dir.to_string_lossy().into_owned();
        self.run_checked(
            &self.rubin,
            &["-texheader".to_owned(), dir_s.clone(), dir_s],
        )
    }

    /// Binarizes `*.wrp` (`8WVR` -> `OPRW v25`) using `rubin`.
    pub fn binarize_wrp(
        &self,
        pdrive_root: &Path,
        textures_root: &Path,
        addon_dir: &Path,
        world_src: &Path,
        world_bin: &Path,
    ) -> ArmaResult<()> {
        self.run_checked(
            &self.rubin,
            &[
                format!("-pdrive={}", pdrive_root.display()),
                format!("-textures={}", textures_root.display()),
                format!("-addon={}", addon_dir.display()),
                "-always".to_owned(),
                "-v".to_owned(),
                world_src.to_string_lossy().into_owned(),
                world_bin.to_string_lossy().into_owned(),
                "*.wrp".to_owned(),
            ],
        )
    }

    /// Executes an isolated process with a hard wall-clock timeout (for `bench-wrp`).
    pub fn run_isolated_timed(
        program: &Path,
        args: &[String],
        extra_env: &[(&str, String)],
        timeout: Duration,
    ) -> ArmaResult<TimedToolOutcome> {
        let t0 = Instant::now();
        let mut cmd = Command::new(program);
        cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        let mut child = cmd.spawn().map_err(|source| ArmaError::Io {
            path: program.to_path_buf(),
            source,
        })?;

        let stdout_pipe = child.stdout.take();
        let stderr_pipe = child.stderr.take();
        let stdout_thread = std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut pipe) = stdout_pipe {
                let _ = std::io::Read::read_to_end(&mut pipe, &mut buf);
            }
            buf
        });
        let stderr_thread = std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut pipe) = stderr_pipe {
                let _ = std::io::Read::read_to_end(&mut pipe, &mut buf);
            }
            buf
        });

        let mut timed_out = false;
        let status = loop {
            match child.try_wait().map_err(|source| ArmaError::Io {
                path: program.to_path_buf(),
                source,
            })? {
                Some(st) => break st,
                None if t0.elapsed() >= timeout => {
                    timed_out = true;
                    let _ = child.kill();
                    break child.wait().map_err(|source| ArmaError::Io {
                        path: program.to_path_buf(),
                        source,
                    })?;
                }
                None => std::thread::sleep(Duration::from_millis(50)),
            }
        };

        let wall_s = t0.elapsed().as_secs_f64();
        let stdout_bytes = stdout_thread.join().unwrap_or_default();
        let stderr_bytes = stderr_thread.join().unwrap_or_default();
        let stdout_s = String::from_utf8_lossy(&stdout_bytes);
        let stderr_s = String::from_utf8_lossy(&stderr_bytes);
        Ok(TimedToolOutcome {
            exit_code: status.code(),
            timed_out,
            wall_s,
            stdout_tail: tail_chars(stdout_s.trim(), 300),
            stderr_tail: tail_chars(stderr_s.trim(), 300),
        })
    }

    fn run_checked(&self, program: &Path, args: &[String]) -> ArmaResult<()> {
        let out = Command::new(program)
            .args(args)
            .output()
            .map_err(|source| ArmaError::Io {
                path: program.to_path_buf(),
                source,
            })?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let stdout = String::from_utf8_lossy(&out.stdout);
            return Err(ArmaError::ToolFailed {
                tool: program.display().to_string(),
                exit_code: out.status.code(),
                stderr: format!(
                    "STDOUT:\n{}\nSTDERR:\n{}",
                    tail_chars(stdout.trim(), 1500),
                    tail_chars(stderr.trim(), 1500)
                ),
            });
        }
        Ok(())
    }
}

fn tail_chars(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        text.to_owned()
    } else {
        chars[chars.len() - max_chars..].iter().collect()
    }
}
