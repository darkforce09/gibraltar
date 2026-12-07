//! Generates and verifies `/documentation/architecture/code_map.md` from workspace crate
//! metadata and `//!` module doc headers.

mod render;
pub(crate) mod scan;

#[cfg(test)]
mod tests;

use std::path::Path;

pub(crate) const CODE_MAP_REL: &str = "documentation/architecture/code_map.md";

/// Scans workspace crates and writes `/documentation/architecture/code_map.md`.
pub(crate) fn write_code_map(root: &Path) -> Result<u8, String> {
    let report = scan::scan_workspace(root)?;
    if !report.errors.is_empty() {
        for err in &report.errors {
            eprintln!("code-map: {err}");
        }
        return Ok(1);
    }

    let rendered = render::render_code_map(&report.crates);
    let target = root.join(CODE_MAP_REL);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("creating `{}`: {e}", parent.display()))?;
    }
    std::fs::write(&target, rendered.as_bytes())
        .map_err(|e| format!("writing `{}`: {e}", target.display()))?;
    println!("wrote {CODE_MAP_REL} ({} crates)", report.crates.len());
    Ok(0)
}

/// Verifies `/documentation/architecture/code_map.md` matches the generated output byte-for-byte.
pub(crate) fn check_code_map(root: &Path) -> Result<u8, String> {
    let report = scan::scan_workspace(root)?;
    if !report.errors.is_empty() {
        for err in &report.errors {
            eprintln!("code-map: {err}");
        }
        return Ok(1);
    }

    let expected = render::render_code_map(&report.crates);
    let target = root.join(CODE_MAP_REL);
    match std::fs::read_to_string(&target) {
        Ok(actual) if actual == expected => {
            println!(
                "{CODE_MAP_REL} is up to date ({} crates)",
                report.crates.len()
            );
            Ok(0)
        }
        Ok(_) => {
            eprintln!("{CODE_MAP_REL} is out of date. Run: cargo xtask code-map");
            Ok(1)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("missing {CODE_MAP_REL}. Run: cargo xtask code-map");
            Ok(1)
        }
        Err(e) => Err(format!("reading `{}`: {e}", target.display())),
    }
}
