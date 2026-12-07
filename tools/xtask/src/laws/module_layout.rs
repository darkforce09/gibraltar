//! Law `module-layout`: enforces strict branch-vs-leaf folder structure under every crate's `src/`.

use std::path::Path;

use crate::laws::{Finding, branch_subfolders, members, relative, walk};

pub(crate) const LAW: &str = "module-layout";

pub(crate) fn check(root: &Path) -> Vec<Finding> {
    let list = match members(root, LAW) {
        Ok(m) => m,
        Err(f) => return f,
    };

    let mut findings = Vec::new();
    for m in &list {
        let src = m.dir.join("src");
        if !src.is_dir() {
            continue;
        }
        check_dir(root, &src, true, &mut findings);
        for entry in walk(&src) {
            if entry.file_type().is_dir() {
                check_dir(root, entry.path(), false, &mut findings);
            }
        }
    }
    findings
}

fn check_dir(root: &Path, dir: &Path, is_src_root: bool, findings: &mut Vec<Finding>) {
    let subdirs = branch_subfolders(dir);
    if subdirs.is_empty() {
        return;
    }

    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.filter_map(Result::ok) {
        let path = entry.path();
        if !path.is_file() || path.extension().and_then(|s| s.to_str()) != Some("rs") {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let stem = fname.strip_suffix(".rs").unwrap_or(fname);
        if subdirs.iter().any(|d| d == stem) {
            findings.push(Finding::new(
                LAW,
                relative(root, &path),
                None,
                format!("dual module layout: `{fname}` alongside subfolder `{stem}/`"),
            ));
            continue;
        }

        let allowed = if is_src_root {
            matches!(fname, "lib.rs" | "main.rs" | "error.rs")
        } else {
            fname == "mod.rs"
        };
        if !allowed {
            findings.push(Finding::new(
                LAW,
                relative(root, &path),
                None,
                format!(
                    "branch folder contains loose sibling `{fname}` alongside subfolders [{}]",
                    subdirs.join(", ")
                ),
            ));
        }
    }
}
