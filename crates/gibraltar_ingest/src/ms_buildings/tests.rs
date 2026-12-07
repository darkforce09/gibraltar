//! Unit tests for Bing Maps QuadKey resolution over the Gibraltar Strait bounding box.

use crate::model::Wgs84Bbox;

use super::quadkeys_for_bbox;

#[test]
fn gibraltar_maps_to_expected_quadkey_033113000() {
    let bbox = Wgs84Bbox {
        west: -5.554,
        south: 36.058,
        east: -5.287,
        north: 36.286,
    };
    assert_eq!(quadkeys_for_bbox(bbox, 9), vec!["033113000".to_owned()]);
}
