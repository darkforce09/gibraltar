//! Static repository laws enforced by `cargo xtask check laws`. Each law is a pure function
//! from the repository root to a list of findings; an empty list means the law holds.

pub(crate) mod cargo_manifest;
mod central_env_config;
mod crate_anatomy;
mod crate_tiers;
mod dependency_firewalls;
mod doc_links;
mod file_length;
mod folder_readme;
mod module_layout;
mod no_duplicate_tooling;
mod no_tracked_data_files;
mod test_file_reachability;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use cargo_manifest::Member;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Finding {
    pub(crate) law: &'static str,
    pub(crate) path: PathBuf,
    pub(crate) line: Option<usize>,
    pub(crate) message: String,
}

impl Finding {
    pub(crate) fn new(
        law: &'static str,
        path: impl Into<PathBuf>,
        line: Option<usize>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            law,
            path: path.into(),
            line,
            message: message.into(),
        }
    }

    pub(crate) fn render(&self) -> String {
        let path = self.path.to_string_lossy().replace('\\', "/");
        match self.line {
            Some(line) => format!("{path}:{line}: {}", self.message),
            None => format!("{path}: {}", self.message),
        }
    }
}

pub(crate) struct Law {
    pub(crate) name: &'static str,
    pub(crate) check: fn(&Path) -> Vec<Finding>,
}

pub(crate) const LAWS: &[Law] = &[
    Law {
        name: crate_tiers::LAW,
        check: crate_tiers::check,
    },
    Law {
        name: crate_anatomy::LAW,
        check: crate_anatomy::check,
    },
    Law {
        name: dependency_firewalls::LAW,
        check: dependency_firewalls::check,
    },
    Law {
        name: module_layout::LAW,
        check: module_layout::check,
    },
    Law {
        name: file_length::LAW,
        check: file_length::check,
    },
    Law {
        name: folder_readme::LAW,
        check: folder_readme::check,
    },
    Law {
        name: test_file_reachability::LAW,
        check: test_file_reachability::check,
    },
    Law {
        name: central_env_config::LAW,
        check: central_env_config::check,
    },
    Law {
        name: no_duplicate_tooling::LAW,
        check: no_duplicate_tooling::check,
    },
    Law {
        name: no_tracked_data_files::LAW,
        check: no_tracked_data_files::check,
    },
    Law {
        name: doc_links::LAW,
        check: doc_links::check,
    },
];

/// Directories skipped by all law walkers.
pub(crate) const SKIPPED_DIRS: [&str; 8] = [
    "target",
    ".git",
    ".gibraltar",
    ".workstation",
    ".worktrees",
    "build",
    "data",
    "blend",
];

pub(crate) fn walk(dir: &Path) -> impl Iterator<Item = walkdir::DirEntry> {
    walkdir::WalkDir::new(dir)
        .min_depth(1)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| {
            !(entry.file_type().is_dir()
                && SKIPPED_DIRS.contains(&entry.file_name().to_string_lossy().as_ref()))
        })
        .filter_map(Result::ok)
}

pub(crate) fn files_with_extension(dir: &Path, extension: &str) -> Vec<PathBuf> {
    if !dir.is_dir() {
        return Vec::new();
    }
    walk(dir)
        .filter(|e| e.file_type().is_file())
        .map(walkdir::DirEntry::into_path)
        .filter(|p| p.extension().is_some_and(|ext| ext == extension))
        .collect()
}

pub(crate) fn relative(root: &Path, path: &Path) -> PathBuf {
    path.strip_prefix(root).unwrap_or(path).to_path_buf()
}

pub(crate) fn members(root: &Path, law: &'static str) -> Result<Vec<Member>, Vec<Finding>> {
    cargo_manifest::workspace_members(root)
        .map_err(|message| vec![Finding::new(law, "Cargo.toml", None, message)])
}

pub(crate) fn branch_subfolders(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name != "tests")
        .collect();
    names.sort();
    names
}

pub(crate) fn run(
    root: &Path,
    only: &[String],
) -> Result<(Vec<&'static str>, Vec<Finding>), String> {
    if let Some(unknown) = only.iter().find(|n| !LAWS.iter().any(|l| l.name == *n)) {
        let names: Vec<&str> = LAWS.iter().map(|l| l.name).collect();
        return Err(format!(
            "unknown law `{unknown}`; expected one of: {}",
            names.join(", ")
        ));
    }
    let selected: Vec<&Law> = LAWS
        .iter()
        .filter(|law| only.is_empty() || only.iter().any(|n| n == law.name))
        .collect();
    let names = selected.iter().map(|law| law.name).collect();
    let findings = selected.iter().flat_map(|law| (law.check)(root)).collect();
    Ok((names, findings))
}
