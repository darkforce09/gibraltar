//! Law `file-length`: caps production Rust files at 500 lines and test files at 1,000 lines.

use std::path::Path;

use crate::laws::{Finding, files_with_extension, members, relative};

pub(crate) const LAW: &str = "file-length";

const MAX_PROD_LINES: usize = 500;
const MAX_TEST_LINES: usize = 1_000;

pub(crate) fn check(root: &Path) -> Vec<Finding> {
    let list = match members(root, LAW) {
        Ok(m) => m,
        Err(f) => return f,
    };

    let mut findings = Vec::new();
    for m in &list {
        for rs_file in files_with_extension(&m.dir, "rs") {
            let Ok(content) = std::fs::read_to_string(&rs_file) else {
                continue;
            };
            let lines = content.lines().count();
            let is_test = is_test_file(&rs_file);
            let limit = if is_test {
                MAX_TEST_LINES
            } else {
                MAX_PROD_LINES
            };
            if lines > limit {
                let kind = if is_test { "test" } else { "production" };
                findings.push(Finding::new(
                    LAW,
                    relative(root, &rs_file),
                    Some(lines),
                    format!("{kind} file has {lines} lines (limit {limit})"),
                ));
            }
        }
    }
    findings
}

fn is_test_file(path: &Path) -> bool {
    let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    if fname == "tests.rs" || fname.ends_with("_tests.rs") {
        return true;
    }
    path.components()
        .any(|c| c.as_os_str().to_str() == Some("tests"))
}
