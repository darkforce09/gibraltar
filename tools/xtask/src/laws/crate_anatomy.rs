//! Law `crate-anatomy`: enforces workspace manifest inheritance, `[lints] workspace = true`,
//! `#![forbid(unsafe_code)]`, and top-level `//!` module doc on every Rust source file.

use std::path::Path;

use crate::code_map::scan::extract_module_doc;
use crate::laws::{Finding, files_with_extension, members, relative};

pub(crate) const LAW: &str = "crate-anatomy";

const REQUIRED_SNIPPETS: [&str; 6] = [
    "version.workspace = true",
    "edition.workspace = true",
    "rust-version.workspace = true",
    "license.workspace = true",
    "publish.workspace = true",
    "[lints]",
];

pub(crate) fn check(root: &Path) -> Vec<Finding> {
    let list = match members(root, LAW) {
        Ok(m) => m,
        Err(f) => return f,
    };

    let mut findings = Vec::new();
    for m in &list {
        let rel_manifest = relative(root, &m.manifest);
        for snippet in REQUIRED_SNIPPETS {
            if !m.raw_toml.contains(snippet) {
                findings.push(Finding::new(
                    LAW,
                    rel_manifest.clone(),
                    None,
                    format!("manifest missing `{snippet}`"),
                ));
            }
        }
        if !m.raw_toml.contains("workspace = true") {
            findings.push(Finding::new(
                LAW,
                rel_manifest.clone(),
                None,
                "manifest missing `[lints] workspace = true`",
            ));
        }
        if m.description.as_deref().is_none_or(|d| d.trim().is_empty()) {
            findings.push(Finding::new(
                LAW,
                rel_manifest.clone(),
                None,
                "manifest missing non-empty `package.description`",
            ));
        }

        let src_dir = m.dir.join("src");
        for entry_name in ["lib.rs", "main.rs"] {
            let entry = src_dir.join(entry_name);
            if entry.is_file()
                && let Ok(content) = std::fs::read_to_string(&entry)
                && !content.contains("#![forbid(unsafe_code)]")
            {
                findings.push(Finding::new(
                    LAW,
                    relative(root, &entry),
                    Some(1),
                    "crate entrypoint must declare `#![forbid(unsafe_code)]`",
                ));
            }
        }

        for rs_file in files_with_extension(&src_dir, "rs") {
            if let Ok(content) = std::fs::read_to_string(&rs_file)
                && extract_module_doc(&content).is_none()
            {
                findings.push(Finding::new(
                    LAW,
                    relative(root, &rs_file),
                    Some(1),
                    "Rust source file missing top-level `//!` module doc",
                ));
            }
        }
    }

    findings
}
