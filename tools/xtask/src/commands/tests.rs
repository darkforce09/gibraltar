//! Unit tests for `xtask` command helpers (`commit-scope` evaluation).

use super::commit_scope::{MAX_STAGED_FILES, MAX_STAGED_LINES, ScopeVerdict, evaluate_numstat};

#[test]
fn commit_scope_allows_normal_iteration_and_excludes_generated_files() {
    let sample = "\
25\t4\tcrates/gibraltar_arma/src/imagery/layers.rs
42\t0\tcrates/gibraltar_arma/src/imagery/tests.rs
1200\t800\tCargo.lock
180\t90\tdocumentation/architecture/code_map.md
-\t-\tassets/p3d/buildings/bldg_example.p3d
";
    let summary = evaluate_numstat(sample);
    assert_eq!(summary.files, 3);
    assert_eq!(summary.lines, 71);
    assert_eq!(summary.generated_files, 2);
    assert_eq!(summary.verdict(), ScopeVerdict::Ok);
}

#[test]
fn commit_scope_warns_on_large_iteration_without_blocking() {
    let sample = "400\t150\tscripts/blender/export_mod_p3ds.py\n";
    let summary = evaluate_numstat(sample);
    assert_eq!(summary.files, 1);
    assert_eq!(summary.lines, 550);
    assert_eq!(summary.verdict(), ScopeVerdict::Warn);
}

#[test]
fn commit_scope_rejects_excessive_files_or_lines() {
    let mut many_files = String::new();
    for i in 0..=MAX_STAGED_FILES {
        many_files.push_str(&format!("1\t0\tcrates/file_{i}.rs\n"));
    }
    assert_eq!(
        evaluate_numstat(&many_files).verdict(),
        ScopeVerdict::Exceeded
    );

    let huge_diff = format!("{}\t1\tcrates/big.rs\n", MAX_STAGED_LINES);
    assert_eq!(
        evaluate_numstat(&huge_diff).verdict(),
        ScopeVerdict::Exceeded
    );
}

#[test]
fn commit_scope_treats_empty_numstat_as_empty() {
    let summary = evaluate_numstat("");
    assert_eq!(summary.verdict(), ScopeVerdict::Empty);
}
