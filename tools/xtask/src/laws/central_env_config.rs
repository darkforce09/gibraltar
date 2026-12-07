//! Law `central-env-config`: bans `std::env::var`, `std::env::var_os`, and `dotenvy` outside
//! `crates/gibraltar_core/src/config/env.rs`.

use std::path::Path;

use regex::Regex;

use crate::laws::{Finding, files_with_extension, members, relative};

pub(crate) const LAW: &str = "central-env-config";

const ALLOWED_REL: &str = "crates/gibraltar_core/src/config/env.rs";

pub(crate) fn check(root: &Path) -> Vec<Finding> {
    let list = match members(root, LAW) {
        Ok(m) => m,
        Err(f) => return f,
    };

    let forbidden =
        Regex::new(r"\b(?:std::env::var(?:_os)?|env::var(?:_os)?|dotenvy)\b").expect("valid regex");
    let mut findings = Vec::new();

    for m in &list {
        if m.role.as_deref() == Some("repo-tool") {
            continue;
        }
        let src_dir = m.dir.join("src");
        for rs_file in files_with_extension(&src_dir, "rs") {
            let rel = relative(root, &rs_file);
            let rel_norm = rel.to_string_lossy().replace('\\', "/");
            if rel_norm == ALLOWED_REL {
                continue;
            }
            let Ok(content) = std::fs::read_to_string(&rs_file) else {
                continue;
            };
            for (idx, line) in content.lines().enumerate() {
                let code_part = line.split("//").next().unwrap_or("");
                if let Some(m) = forbidden.find(code_part) {
                    findings.push(Finding::new(
                        LAW,
                        rel.clone(),
                        Some(idx + 1),
                        format!(
                            "forbidden direct env read `{}`; route all env vars through `{ALLOWED_REL}`",
                            m.as_str()
                        ),
                    ));
                }
            }
        }
    }

    findings
}
