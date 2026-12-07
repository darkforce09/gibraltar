//! Unit tests for single-atlas rectangular slot layout sizing.

use super::compute_atlas_layout;

#[test]
fn full_128_tile_chunk_packs_16x8_native_256x512_in_4096() {
    let (cols, rows, sw, sh, aw, ah) = compute_atlas_layout(128, 4096);
    assert_eq!((cols, rows), (16, 8));
    assert_eq!((sw, sh), (256, 512));
    assert_eq!((aw, ah), (4096, 4096));
}

#[test]
fn sparse_chunk_shrinks_canvas_while_preserving_256x512_slots() {
    let (cols, rows, sw, sh, aw, ah) = compute_atlas_layout(14, 4096);
    assert!(cols * rows >= 14);
    assert_eq!((sw, sh), (256, 512));
    assert!(aw <= 2048 && ah <= 2048);
}
