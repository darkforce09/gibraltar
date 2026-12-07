//! Law `no-duplicate-tooling`: enforces Python consolidation (`scripts/blender/*.py` only),
//! bans hardcoded personal paths in Blender scripts, and forbids `tools/cgal_ksr/`.

use std::path::Path;

use regex::Regex;

use crate::laws::{Finding, files_with_extension, relative};

pub(crate) const LAW: &str = "no-duplicate-tooling";

pub(crate) fn check(root: &Path) -> Vec<Finding> {
    let mut findings = Vec::new();

    let legacy_cgal = root.join("tools").join("cgal_ksr");
    if legacy_cgal.exists() {
        findings.push(Finding::new(
            LAW,
            "tools/cgal_ksr",
            None,
            "native C++ workers belong under `native/cgal_ksr/`, not `tools/`",
        ));
    }

    let hardcoded_path =
        Regex::new(r#"(?:/home/[A-Za-z0-9._-]+|/var/home/[A-Za-z0-9._-]+|C:\\Users\\)"#)
            .expect("valid regex");

    for py_file in files_with_extension(root, "py") {
        let rel = relative(root, &py_file);
        let rel_norm = rel.to_string_lossy().replace('\\', "/");

        if !rel_norm.starts_with("scripts/blender/") {
            findings.push(Finding::new(
                LAW,
                rel,
                None,
                "Python scripts outside `scripts/blender/` are forbidden; use the Rust CLI (`gibraltar`)",
            ));
            continue;
        }

        if let Ok(content) = std::fs::read_to_string(&py_file) {
            for (idx, line) in content.lines().enumerate() {
                if let Some(m) = hardcoded_path.find(line) {
                    findings.push(Finding::new(
                        LAW,
                        rel.clone(),
                        Some(idx + 1),
                        format!(
                            "hardcoded machine path `{}` found in Blender script; use `_config.load_config()`",
                            m.as_str()
                        ),
                    ));
                }
            }
        }
    }

    findings
}
