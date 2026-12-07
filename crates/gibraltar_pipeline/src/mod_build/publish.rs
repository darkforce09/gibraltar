//! HEMTT Steam Workshop staging and unlisted publishing (`gibraltar mod publish-prep` / `publish`).

use std::path::{Path, PathBuf};
use std::process::Command;

use gibraltar_core::config::{EnvConfig, ProjectConfig, WorkspacePaths};
use tracing::info;

use crate::error::{PipelineError, PipelineResult};

/// Summary returned by [`prepare_hemtt_workshop_stage`] and [`run_hemtt_publish`].
#[derive(Debug, Clone)]
pub struct HemttPublishSummary {
    pub staging_dir: PathBuf,
    pub preview_path: PathBuf,
    pub visibility: String,
    pub version: String,
    pub dry_run: bool,
    pub meta_synced: bool,
}

/// Stages `build/hemtt_workshop/` from `build/bin/{gibraltar,gibraltar_assets}` and `workshop/`
/// metadata so `hemtt publish --no-bin --no-rap --no-archive` can sign and upload the mod.
pub fn prepare_hemtt_workshop_stage(
    paths: &WorkspacePaths,
    project_cfg: &ProjectConfig,
) -> PipelineResult<HemttPublishSummary> {
    let ws = &project_cfg.workshop;
    let (major, minor, patch) = parse_semver(&ws.version)?;

    let world_name = &project_cfg.project.world_name;
    let assets_name = &project_cfg.project.assets_addon_name;
    let bin_root = paths.build_dir.join("bin");
    let world_bin = bin_root.join(world_name);
    let assets_bin = bin_root.join(assets_name);

    for required in [&world_bin, &assets_bin] {
        if !required.is_dir() {
            return Err(PipelineError::Config {
                reason: format!(
                    "missing binarized addon directory `{}`; run `gibraltar mod pack` first",
                    required.display()
                ),
            });
        }
    }

    let stage = &paths.hemtt_workshop_dir;
    if stage.exists() {
        std::fs::remove_dir_all(stage).map_err(|source| PipelineError::Io {
            path: stage.clone(),
            source,
        })?;
    }
    let hemtt_dir = stage.join(".hemtt");
    let addons_dir = stage.join("addons");
    std::fs::create_dir_all(&hemtt_dir).map_err(|source| PipelineError::Io {
        path: hemtt_dir.clone(),
        source,
    })?;
    std::fs::create_dir_all(&addons_dir).map_err(|source| PipelineError::Io {
        path: addons_dir.clone(),
        source,
    })?;

    // Stage pre-binarized addons with hardlinks (zero extra disk copy) and explicit `$PBOPREFIX$`.
    for (addon_name, src_dir) in [(world_name, &world_bin), (assets_name, &assets_bin)] {
        let dst = addons_dir.join(addon_name);
        link_or_copy_tree(src_dir, &dst)?;
        let prefix_path = dst.join("$PBOPREFIX$");
        std::fs::write(&prefix_path, format!("{addon_name}\n")).map_err(|source| {
            PipelineError::Io {
                path: prefix_path,
                source,
            }
        })?;
    }

    // Copy mod.cpp from built @gibraltar directory.
    let mod_cpp_src = paths
        .build_dir
        .join(&project_cfg.project.mod_dir_name)
        .join("mod.cpp");
    if !mod_cpp_src.is_file() {
        return Err(PipelineError::Config {
            reason: format!(
                "missing `{}`; run `gibraltar mod configs` first",
                mod_cpp_src.display()
            ),
        });
    }
    copy_file(&mod_cpp_src, &stage.join("mod.cpp"))?;

    // Copy tracked Workshop description, changelog, and optional existing meta.cpp.
    let desc_src = paths.workshop_dir.join("DESCRIPTION.md");
    let changelog_src = paths.workshop_dir.join("CHANGELOG.md");
    for req_doc in [&desc_src, &changelog_src] {
        if !req_doc.is_file() {
            return Err(PipelineError::Config {
                reason: format!("missing Workshop metadata file `{}`", req_doc.display()),
            });
        }
    }
    copy_file(&desc_src, &stage.join("DESCRIPTION.md"))?;
    copy_file(&changelog_src, &stage.join("CHANGELOG.md"))?;

    let meta_src = paths.workshop_dir.join("meta.cpp");
    let has_meta = meta_src.is_file();
    if has_meta {
        copy_file(&meta_src, &stage.join("meta.cpp"))?;
    }

    // Resolve preview image: prefer workshop/preview.png, fall back to satellite picturemap_ca.png.
    let custom_preview = paths.workshop_dir.join("preview.png");
    let fallback_preview = paths
        .build_dir
        .join("src")
        .join(world_name)
        .join("data")
        .join("picturemap_ca.png");
    let preview_src = if custom_preview.is_file() {
        custom_preview
    } else if fallback_preview.is_file() {
        fallback_preview
    } else {
        return Err(PipelineError::Config {
            reason: format!(
                "missing Workshop preview image (checked `{}` and `{}`)",
                custom_preview.display(),
                fallback_preview.display()
            ),
        });
    };
    let preview_dst = stage.join("preview.png");
    copy_file(&preview_src, &preview_dst)?;

    // Write .hemtt/project.toml
    let include_meta = if has_meta { "    \"meta.cpp\",\n" } else { "" };
    let project_toml = format!(
        "name = \"{}\"\n\
         prefix = \"{}\"\n\
         author = \"{}\"\n\n\
         [version]\n\
         major = {major}\n\
         minor = {minor}\n\
         patch = {patch}\n\
         git_hash = 0\n\n\
         [files]\n\
         include = [\n\
             \"mod.cpp\",\n\
         {include_meta}\
         ]\n\n\
         [hemtt.paa]\n\
         enabled = false\n\n\
         [hemtt.release]\n\
         sign = true\n\
         archive = false\n",
        escape_toml(&project_cfg.project.name),
        escape_toml(&ws.prefix),
        escape_toml(&project_cfg.project.author),
    );
    let project_toml_path = hemtt_dir.join("project.toml");
    std::fs::write(&project_toml_path, project_toml).map_err(|source| PipelineError::Io {
        path: project_toml_path,
        source,
    })?;

    // Write .hemtt/publish.toml
    let tags_toml = ws
        .tags
        .iter()
        .map(|t| format!("\"{}\"", escape_toml(t)))
        .collect::<Vec<_>>()
        .join(", ");
    let publish_toml = format!(
        "title = \"{}\"\n\
         language = \"{}\"\n\
         visibility = \"{}\"\n\
         tags = [{tags_toml}]\n\
         description = \"DESCRIPTION.md\"\n\
         changelog = \"CHANGELOG.md\"\n\
         preview = \"preview.png\"\n",
        escape_toml(&ws.title),
        escape_toml(&ws.language),
        escape_toml(&ws.visibility),
    );
    let publish_toml_path = hemtt_dir.join("publish.toml");
    std::fs::write(&publish_toml_path, publish_toml).map_err(|source| PipelineError::Io {
        path: publish_toml_path,
        source,
    })?;

    info!(
        staging = %stage.display(),
        visibility = %ws.visibility,
        version = %ws.version,
        "staged HEMTT Steam Workshop project"
    );

    Ok(HemttPublishSummary {
        staging_dir: stage.clone(),
        preview_path: preview_dst,
        visibility: ws.visibility.clone(),
        version: ws.version.clone(),
        dry_run: true,
        meta_synced: false,
    })
}

/// Stages `build/hemtt_workshop/` and invokes `hemtt publish --no-bin --no-rap --no-archive`.
///
/// When `dry_run` is `false` and HEMTT creates/updates `meta.cpp`, it is synced back to
/// `workshop/meta.cpp` so subsequent publishes update the same Steam Workshop item.
pub fn run_hemtt_publish(
    paths: &WorkspacePaths,
    project_cfg: &ProjectConfig,
    env: &EnvConfig,
    dry_run: bool,
    yes: bool,
) -> PipelineResult<HemttPublishSummary> {
    let mut summary = prepare_hemtt_workshop_stage(paths, project_cfg)?;
    summary.dry_run = dry_run;

    let hemtt_bin = env.hemtt_cmd();
    let mut cmd = Command::new(&hemtt_bin);
    cmd.current_dir(&summary.staging_dir)
        .arg("publish")
        .arg("--no-bin")
        .arg("--no-rap")
        .arg("--no-archive");
    if dry_run {
        cmd.arg("--dry-run");
    }
    if yes {
        cmd.arg("--yes");
    }

    info!(
        hemtt = %hemtt_bin.display(),
        cwd = %summary.staging_dir.display(),
        dry_run,
        yes,
        "running hemtt publish"
    );

    let status = cmd.status().map_err(|source| PipelineError::Io {
        path: hemtt_bin.clone(),
        source,
    })?;
    if !status.success() {
        return Err(PipelineError::ProcessFailed {
            tool: hemtt_bin.display().to_string(),
            reason: format!("`hemtt publish` exited with {status}"),
        });
    }

    if !dry_run {
        let staged_meta = summary.staging_dir.join("meta.cpp");
        if staged_meta.is_file() {
            std::fs::create_dir_all(&paths.workshop_dir).map_err(|source| PipelineError::Io {
                path: paths.workshop_dir.clone(),
                source,
            })?;
            copy_file(&staged_meta, &paths.workshop_dir.join("meta.cpp"))?;
            summary.meta_synced = true;
            info!(
                meta = %paths.workshop_dir.join("meta.cpp").display(),
                "synced Workshop meta.cpp back to workshop/meta.cpp"
            );
        }
    }

    Ok(summary)
}

fn parse_semver(version: &str) -> PipelineResult<(u32, u32, u32)> {
    let mut parts = version.trim().split('.');
    let parse_one = |s: Option<&str>| -> PipelineResult<u32> {
        s.and_then(|v| v.parse::<u32>().ok())
            .ok_or_else(|| PipelineError::Config {
                reason: format!("workshop.version `{version}` must be `major.minor.patch`"),
            })
    };
    let major = parse_one(parts.next())?;
    let minor = parse_one(parts.next())?;
    let patch = parse_one(parts.next())?;
    Ok((major, minor, patch))
}

fn escape_toml(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn copy_file(src: &Path, dst: &Path) -> PipelineResult<()> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|source| PipelineError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    std::fs::copy(src, dst).map_err(|source| PipelineError::Io {
        path: dst.to_path_buf(),
        source,
    })?;
    Ok(())
}

fn link_or_copy_tree(src_root: &Path, dst_root: &Path) -> PipelineResult<()> {
    std::fs::create_dir_all(dst_root).map_err(|source| PipelineError::Io {
        path: dst_root.to_path_buf(),
        source,
    })?;
    let mut stack = vec![src_root.to_path_buf()];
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
            let rel = path.strip_prefix(src_root).unwrap_or(&path);
            let out = dst_root.join(rel);
            if path.is_dir() {
                std::fs::create_dir_all(&out)
                    .map_err(|source| PipelineError::Io { path: out, source })?;
                stack.push(path);
            } else if std::fs::hard_link(&path, &out).is_err() {
                std::fs::copy(&path, &out)
                    .map_err(|source| PipelineError::Io { path: out, source })?;
            }
        }
    }
    Ok(())
}
