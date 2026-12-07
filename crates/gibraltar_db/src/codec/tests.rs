//! Unit tests for `gibraltar_db::codec`.

use super::*;

#[test]
fn geometry_blob_roundtrips_polygon_with_hole() {
    let orig = GeometryBlob::polygon(
        vec![
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 10.0],
            [0.0, 10.0],
            [0.0, 0.0],
        ],
        vec![vec![[2.0, 2.0], [4.0, 2.0], [4.0, 4.0], [2.0, 2.0]]],
    );
    let encoded = orig.encode();
    let decoded = GeometryBlob::decode(GeometryType::Polygon2D, &encoded).expect("decode");
    assert_eq!(orig, decoded);
}
