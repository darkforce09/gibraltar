//! Unit tests for `gibraltar_cesium::cache`.

use super::stable_tile_id;

#[test]
fn stable_tile_id_ignores_ephemeral_key_and_session() {
    let a =
        "https://tile.googleapis.com/v1/3dtiles/datasets/CgA/files/abc.glb?key=KEY1&session=SESS1";
    let b =
        "https://tile.googleapis.com/v1/3dtiles/datasets/CgA/files/abc.glb?key=KEY2&session=SESS2";
    assert_eq!(stable_tile_id(a), stable_tile_id(b));
}
