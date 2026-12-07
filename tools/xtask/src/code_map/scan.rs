//! Workspace Rust source scanner for extracting crate roles and `//!` module doc summaries.

use std::path::Path;

use crate::laws::cargo_manifest;

#[derive(Debug, Clone)]
pub(crate) struct ModuleEntry {
    pub rel_path: String,
    pub summary: String,
}

#[derive(Debug, Clone)]
pub(crate) struct CrateMapEntry {
    pub name: String,
    pub role: String,
    pub rel_dir: String,
    pub description: String,
    pub modules: Vec<ModuleEntry>,
}

#[derive(Debug, Default)]
pub(crate) struct ScanReport {
    pub crates: Vec<CrateMapEntry>,
    pub errors: Vec<String>,
}

pub(crate) fn scan_workspace(root: &Path) -> Result<ScanReport, String> {
    let members = cargo_manifest::workspace_members(root)?;
    let mut report = ScanReport::default();

    for member in members {
        let src_dir = member.dir.join("src");
        let mut modules = Vec::new();
        for file in crate::laws::files_with_extension(&src_dir, "rs") {
            let rel = crate::laws::relative(root, &file)
                .to_string_lossy()
                .replace('\\', "/");
            let content = std::fs::read_to_string(&file)
                .map_err(|e| format!("reading `{}`: {e}", file.display()))?;
            match extract_module_doc(&content) {
                Some(summary) => modules.push(ModuleEntry {
                    rel_path: rel,
                    summary,
                }),
                None => report
                    .errors
                    .push(format!("{rel}: missing top-level `//!` module doc")),
            }
        }
        modules.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
        report.crates.push(CrateMapEntry {
            name: member.name,
            role: member.role.unwrap_or_else(|| "unknown".to_owned()),
            rel_dir: crate::laws::relative(root, &member.dir)
                .to_string_lossy()
                .replace('\\', "/"),
            description: member.description.unwrap_or_default(),
            modules,
        });
    }

    report.crates.sort_by(|a, b| a.rel_dir.cmp(&b.rel_dir));
    Ok(report)
}

pub(crate) fn extract_module_doc(content: &str) -> Option<String> {
    let mut lines = Vec::new();
    for raw in content.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with("#![") {
            if !lines.is_empty() && trimmed.is_empty() {
                break;
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("//!") {
            let clean = rest.trim();
            if !clean.is_empty() {
                lines.push(clean);
            }
        } else {
            break;
        }
    }
    if lines.is_empty() {
        None
    } else {
        Some(lines.join(" "))
    }
}
