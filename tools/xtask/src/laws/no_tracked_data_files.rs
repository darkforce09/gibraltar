//! Law `no-tracked-data-files`: forbids tracking large binary datasets, build outputs, caches,
//! or `.workstation/` artifacts in git while explicitly permitting `assets/p3d/*.p3d`.

use std::path::Path;
use std::process::Command;

use crate::laws::Finding;

pub(crate) const LAW: &str = "no-tracked-data-files";

const FORBIDDEN_PREFIXES: [&str; 7] = [
    "data/",
    "build/",
    "blend/",
    ".workstation/",
    ".gibraltar/",
    ".worktrees/",
    "cyprus_poc/",
];

const FORBIDDEN_EXTENSIONS: [&str; 14] = [
    "npy", "tif", "tiff", "db", "db-wal", "db-shm", "pbo", "wrp", "paa", "glb", "ply", "blend",
    "blend1", "f32",
];

pub(crate) fn check(root: &Path) -> Vec<Finding> {
    if !root.join(".git").exists() {
        return Vec::new();
    }

    let output = match Command::new("git")
        .current_dir(root)
        .args(["ls-files", "-z"])
        .output()
    {
        Ok(o) if o.status.success() => o,
        _ => return Vec::new(),
    };

    let mut findings = Vec::new();
    for raw in output.stdout.split(|&b| b == 0) {
        if raw.is_empty() {
            continue;
        }
        let path_str = String::from_utf8_lossy(raw);
        let norm = path_str.replace('\\', "/");

        if norm == ".workstation/README.md"
            || norm == ".worktrees/README.md"
            || norm.starts_with("assets/p3d/")
        {
            continue;
        }

        if let Some(prefix) = FORBIDDEN_PREFIXES.iter().find(|p| norm.starts_with(**p)) {
            findings.push(Finding::new(
                LAW,
                norm.as_str(),
                None,
                format!("tracked file under gitignored directory `{prefix}`"),
            ));
            continue;
        }

        if let Some(ext) = Path::new(&norm).extension().and_then(|s| s.to_str())
            && FORBIDDEN_EXTENSIONS
                .iter()
                .any(|f| ext.eq_ignore_ascii_case(f))
        {
            findings.push(Finding::new(
                LAW,
                norm.as_str(),
                None,
                format!("tracked binary/data artifact extension `.{ext}` is forbidden"),
            ));
        }
    }

    findings
}
