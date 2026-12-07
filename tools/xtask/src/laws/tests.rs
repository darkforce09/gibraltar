//! Unit tests verifying each `xtask` static law rejects violations and accepts compliant fixtures
//! inside repo-contained `.gibraltar/tmp/` scratch directories.

use std::path::{Path, PathBuf};

use tempfile::TempDir;

use crate::laws::{
    central_env_config, crate_anatomy, crate_tiers, dependency_firewalls, doc_links, file_length,
    folder_readme, module_layout, no_duplicate_tooling, test_file_reachability,
};

fn repo_tmp_dir() -> TempDir {
    let root = crate::commands::repo_paths::root().unwrap_or_else(|_| PathBuf::from("."));
    let base = root.join(".gibraltar").join("tmp");
    std::fs::create_dir_all(&base).expect("create .gibraltar/tmp");
    tempfile::Builder::new()
        .prefix("xtask_law_test_")
        .tempdir_in(base)
        .expect("tempdir in .gibraltar/tmp")
}

fn write(root: &Path, rel: &str, content: &str) {
    let p = root.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).expect("mkdir");
    }
    std::fs::write(p, content).expect("write");
}

fn seed_minimal_workspace(root: &Path) {
    write(root, ".repository_root", "");
    write(
        root,
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/*\"]\n",
    );
    write(
        root,
        "crates/alpha/Cargo.toml",
        "[package]\nname = \"alpha\"\nversion.workspace = true\nedition.workspace = true\n\
         rust-version.workspace = true\nlicense.workspace = true\npublish.workspace = true\n\
         description = \"Core\"\n\n[package.metadata.boundary]\nrole = \"foundation\"\n\n\
         [lints]\nworkspace = true\n",
    );
    write(
        root,
        "crates/alpha/src/lib.rs",
        "//! Alpha crate.\n#![forbid(unsafe_code)]\npub mod leaf;\n",
    );
    write(
        root,
        "crates/alpha/src/leaf/mod.rs",
        "//! Leaf module.\n#[cfg(test)]\nmod tests;\n",
    );
    write(root, "crates/alpha/src/leaf/tests.rs", "//! Leaf tests.\n");
    write(root, "crates/README.md", "# Crates\n");
    write(root, "crates/alpha/README.md", "# alpha\n");
}

#[test]
fn crate_tiers_rejects_reverse_dependency() {
    let tmp = repo_tmp_dir();
    seed_minimal_workspace(tmp.path());
    write(
        tmp.path(),
        "crates/beta/Cargo.toml",
        "[package]\nname = \"beta\"\nversion.workspace = true\nedition.workspace = true\n\
         rust-version.workspace = true\nlicense.workspace = true\npublish.workspace = true\n\
         description = \"App\"\n\n[package.metadata.boundary]\nrole = \"app\"\n\n\
         [lints]\nworkspace = true\n",
    );
    write(
        tmp.path(),
        "crates/alpha/Cargo.toml",
        "[package]\nname = \"alpha\"\nversion.workspace = true\nedition.workspace = true\n\
         rust-version.workspace = true\nlicense.workspace = true\npublish.workspace = true\n\
         description = \"Core\"\n\n[package.metadata.boundary]\nrole = \"foundation\"\n\n\
         [dependencies]\nbeta = { workspace = true }\n\n[lints]\nworkspace = true\n",
    );
    let findings = crate_tiers::check(tmp.path());
    assert!(!findings.is_empty());
}

#[test]
fn crate_anatomy_rejects_missing_forbid_unsafe_and_doc() {
    let tmp = repo_tmp_dir();
    seed_minimal_workspace(tmp.path());
    write(tmp.path(), "crates/alpha/src/lib.rs", "pub fn x() {}\n");
    let findings = crate_anatomy::check(tmp.path());
    assert!(findings.len() >= 2);
}

#[test]
fn dependency_firewalls_rejects_banned_and_misplaced_crates() {
    let tmp = repo_tmp_dir();
    seed_minimal_workspace(tmp.path());
    write(
        tmp.path(),
        "crates/alpha/Cargo.toml",
        "[package]\nname = \"alpha\"\nversion.workspace = true\nedition.workspace = true\n\
         rust-version.workspace = true\nlicense.workspace = true\npublish.workspace = true\n\
         description = \"Core\"\n\n[package.metadata.boundary]\nrole = \"foundation\"\n\n\
         [dependencies]\nanyhow = \"1\"\nrusqlite = \"0.32\"\n\n[lints]\nworkspace = true\n",
    );
    let findings = dependency_firewalls::check(tmp.path());
    assert_eq!(findings.len(), 2);
}

#[test]
fn module_layout_rejects_loose_sibling_in_branch_dir() {
    let tmp = repo_tmp_dir();
    seed_minimal_workspace(tmp.path());
    write(tmp.path(), "crates/alpha/src/loose.rs", "//! Loose.\n");
    let findings = module_layout::check(tmp.path());
    assert_eq!(findings.len(), 1);
}

#[test]
fn file_length_rejects_over_500_prod_lines() {
    let tmp = repo_tmp_dir();
    seed_minimal_workspace(tmp.path());
    let big = format!("//! Big.\n{}", "// line\n".repeat(505));
    write(tmp.path(), "crates/alpha/src/leaf/mod.rs", &big);
    let findings = file_length::check(tmp.path());
    assert_eq!(findings.len(), 1);
}

#[test]
fn folder_readme_rejects_md_inside_src() {
    let tmp = repo_tmp_dir();
    seed_minimal_workspace(tmp.path());
    write(tmp.path(), "crates/alpha/src/notes.md", "# Notes\n");
    let findings = folder_readme::check(tmp.path());
    assert_eq!(findings.len(), 1);
}

#[test]
fn test_file_reachability_rejects_unreferenced_tests_rs() {
    let tmp = repo_tmp_dir();
    seed_minimal_workspace(tmp.path());
    write(
        tmp.path(),
        "crates/alpha/src/leaf/mod.rs",
        "//! No mod tests.\n",
    );
    let findings = test_file_reachability::check(tmp.path());
    assert_eq!(findings.len(), 1);
}

#[test]
fn central_env_config_rejects_direct_env_var() {
    let tmp = repo_tmp_dir();
    seed_minimal_workspace(tmp.path());
    write(
        tmp.path(),
        "crates/alpha/src/leaf/mod.rs",
        "//! Leak.\npub fn f() { let _ = std::env::var(\"SECRET\"); }\n",
    );
    let findings = central_env_config::check(tmp.path());
    assert_eq!(findings.len(), 1);
}

#[test]
fn no_duplicate_tooling_rejects_root_python_and_hardcoded_paths() {
    let tmp = repo_tmp_dir();
    seed_minimal_workspace(tmp.path());
    write(tmp.path(), "scripts/stray.py", "print(1)\n");
    write(
        tmp.path(),
        "scripts/blender/bad.py",
        "ROOT = '/home/alice/repo'\n",
    );
    let findings = no_duplicate_tooling::check(tmp.path());
    assert_eq!(findings.len(), 2);
}

#[test]
fn doc_links_rejects_broken_link_and_missing_status() {
    let tmp = repo_tmp_dir();
    seed_minimal_workspace(tmp.path());
    write(
        tmp.path(),
        "documentation/architecture/BadName.md",
        "# Missing status\nSee [nope](/missing/file.md).\n",
    );
    let findings = doc_links::check(tmp.path());
    assert_eq!(findings.len(), 3);
}
