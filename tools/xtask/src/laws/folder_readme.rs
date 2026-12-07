//! Law `folder-readme`: requires concise `README.md` (`<= 80` lines) on every zone and member
//! folder and bans `.md` files anywhere under `src/`.

use std::path::Path;

use crate::laws::{Finding, files_with_extension, members, relative};

pub(crate) const LAW: &str = "folder-readme";

const MAX_README_LINES: usize = 80;
const ZONE_DIRS: [&str; 5] = ["crates", "tools", "native", "scripts", "documentation"];

pub(crate) fn check(root: &Path) -> Vec<Finding> {
    let mut findings = Vec::new();

    for zone in ZONE_DIRS {
        let dir = root.join(zone);
        if dir.is_dir() {
            check_readme(root, &dir, &mut findings);
        }
    }

    let native_dir = root.join("native");
    if let Ok(rd) = std::fs::read_dir(&native_dir) {
        for entry in rd.filter_map(Result::ok) {
            let p = entry.path();
            if p.is_dir() && p.file_name().and_then(|s| s.to_str()) != Some("build") {
                check_readme(root, &p, &mut findings);
            }
        }
    }

    let doc_dir = root.join("documentation");
    if let Ok(rd) = std::fs::read_dir(&doc_dir) {
        for entry in rd.filter_map(Result::ok) {
            let p = entry.path();
            if p.is_dir() {
                check_readme(root, &p, &mut findings);
            }
        }
    }

    let list = match members(root, LAW) {
        Ok(m) => m,
        Err(mut f) => {
            findings.append(&mut f);
            return findings;
        }
    };

    for m in &list {
        check_readme(root, &m.dir, &mut findings);
        let src_dir = m.dir.join("src");
        for md_file in files_with_extension(&src_dir, "md") {
            findings.push(Finding::new(
                LAW,
                relative(root, &md_file),
                None,
                "markdown files are forbidden inside `src/` directories",
            ));
        }
    }

    findings
}

fn check_readme(root: &Path, dir: &Path, findings: &mut Vec<Finding>) {
    let readme = dir.join("README.md");
    if !readme.is_file() {
        findings.push(Finding::new(
            LAW,
            relative(root, &readme),
            None,
            "missing folder index `README.md`",
        ));
        return;
    }
    if let Ok(content) = std::fs::read_to_string(&readme) {
        let lines = content.lines().count();
        if lines > MAX_README_LINES {
            findings.push(Finding::new(
                LAW,
                relative(root, &readme),
                Some(lines),
                format!("folder README.md has {lines} lines (limit {MAX_README_LINES})"),
            ));
        }
    }
}
