//! Law `doc-links`: verifies `snake_case` naming and `**Status:** live` headers in
//! `/documentation/`, and validates that every repository-absolute markdown link resolves.

use std::path::Path;

use regex::Regex;

use crate::laws::{Finding, files_with_extension, relative};

pub(crate) const LAW: &str = "doc-links";

const ROOT_DOCS: [&str; 3] = ["AGENTS.md", "README.md", "ROADMAP.md"];

pub(crate) fn check(root: &Path) -> Vec<Finding> {
    let mut findings = Vec::new();
    let link_re = Regex::new(r"\]\((/[^)\s]+)\)").expect("valid regex");
    let mut files_to_check = Vec::new();

    for name in ROOT_DOCS {
        let p = root.join(name);
        if p.is_file() {
            files_to_check.push(p);
        }
    }

    let doc_dir = root.join("documentation");
    for md in files_with_extension(&doc_dir, "md") {
        let rel = relative(root, &md);
        let fname = md.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if fname != "README.md" {
            if !is_snake_case_md(fname) {
                findings.push(Finding::new(
                    LAW,
                    rel.clone(),
                    None,
                    format!("documentation file `{fname}` must use `snake_case.md` naming"),
                ));
            }
            if let Ok(content) = std::fs::read_to_string(&md) {
                let has_status = content
                    .lines()
                    .take(5)
                    .any(|l| l.trim().starts_with("**Status:** live"));
                if !has_status {
                    findings.push(Finding::new(
                        LAW,
                        rel.clone(),
                        Some(1),
                        "documentation file must declare `**Status:** live` in its top header",
                    ));
                }
            }
        }
        files_to_check.push(md);
    }

    for md_path in files_to_check {
        let Ok(content) = std::fs::read_to_string(&md_path) else {
            continue;
        };
        let rel = relative(root, &md_path);
        let mut in_fence = false;
        for (idx, line) in content.lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("```") {
                in_fence = !in_fence;
                continue;
            }
            if in_fence {
                continue;
            }
            for cap in link_re.captures_iter(line) {
                let target_raw = &cap[1];
                let clean = target_raw
                    .split('#')
                    .next()
                    .unwrap_or("")
                    .trim_start_matches('/');
                if clean.is_empty() {
                    continue;
                }
                let resolved = root.join(clean);
                if !resolved.exists() {
                    findings.push(Finding::new(
                        LAW,
                        rel.clone(),
                        Some(idx + 1),
                        format!("broken repository-absolute link `{target_raw}`"),
                    ));
                }
            }
        }
    }

    findings
}

fn is_snake_case_md(fname: &str) -> bool {
    let Some(stem) = fname.strip_suffix(".md") else {
        return false;
    };
    !stem.is_empty()
        && stem
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}
