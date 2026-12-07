//! Unit tests for `code_map` doc extraction and rendering.

use crate::code_map::render::render_code_map;
use crate::code_map::scan::{CrateMapEntry, ModuleEntry, extract_module_doc};

#[test]
fn extracts_multiline_module_doc_around_inner_attributes() {
    let src = "#![forbid(unsafe_code)]\n//! First line.\n//! Second line.\n\nfn main() {}\n";
    assert_eq!(
        extract_module_doc(src).as_deref(),
        Some("First line. Second line.")
    );
}

#[test]
fn returns_none_when_module_doc_missing() {
    let src = "#![forbid(unsafe_code)]\nfn main() {}\n";
    assert_eq!(extract_module_doc(src), None);
}

#[test]
fn rendered_code_map_starts_with_live_status_and_links() {
    let md = render_code_map(&[CrateMapEntry {
        name: "gibraltar_core".to_owned(),
        role: "foundation".to_owned(),
        rel_dir: "crates/gibraltar_core".to_owned(),
        description: "Core types.".to_owned(),
        modules: vec![ModuleEntry {
            rel_path: "crates/gibraltar_core/src/lib.rs".to_owned(),
            summary: "Root crate exports.".to_owned(),
        }],
    }]);
    assert!(md.starts_with("**Status:** live\n"));
    assert!(
        md.contains("[`/crates/gibraltar_core/src/lib.rs`](/crates/gibraltar_core/src/lib.rs)")
    );
}
