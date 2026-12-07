//! Law `test-file-reachability`: verifies every `tests.rs` / `*_tests.rs` under `src/` is
//! declared via `mod <stem>;` in its parent module file.

use std::path::Path;

use regex::Regex;

use crate::laws::{Finding, files_with_extension, members, relative};

pub(crate) const LAW: &str = "test-file-reachability";

pub(crate) fn check(root: &Path) -> Vec<Finding> {
    let list = match members(root, LAW) {
        Ok(m) => m,
        Err(f) => return f,
    };

    let mut findings = Vec::new();
    for m in &list {
        let src_dir = m.dir.join("src");
        for rs_file in files_with_extension(&src_dir, "rs") {
            let Some(fname) = rs_file.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if fname != "tests.rs" && !fname.ends_with("_tests.rs") {
                continue;
            }
            let stem = fname.strip_suffix(".rs").unwrap_or(fname);
            let Some(parent_dir) = rs_file.parent() else {
                continue;
            };
            let candidates = [
                parent_dir.join("mod.rs"),
                parent_dir.join("lib.rs"),
                parent_dir.join("main.rs"),
            ];
            let pattern = format!(r"\bmod\s+{}\s*;", regex::escape(stem));
            let re = Regex::new(&pattern).expect("valid regex");

            let declared = candidates.iter().any(|cand| {
                cand.is_file() && std::fs::read_to_string(cand).is_ok_and(|text| re.is_match(&text))
            });
            if !declared {
                findings.push(Finding::new(
                    LAW,
                    relative(root, &rs_file),
                    None,
                    format!(
                        "test module `{fname}` is not declared via `mod {stem};` in parent module"
                    ),
                ));
            }
        }
    }
    findings
}
