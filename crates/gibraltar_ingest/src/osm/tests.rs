//! Unit tests for OSM tag height/width parsing and Spain district classification.

use std::collections::HashMap;

use super::classify::{
    classify_spain_district, parse_building_heights, parse_numeric_tag, parse_road_width,
};

#[test]
fn numeric_tag_parser_handles_metres_and_feet() {
    assert_eq!(parse_numeric_tag(Some("12.5 m")), Some(12.5));
    let ft = parse_numeric_tag(Some("10 ft")).expect("feet");
    assert!((ft - 3.048).abs() < 1e-4);
    assert_eq!(parse_numeric_tag(Some("unknown")), None);
}

#[test]
fn building_height_and_road_width_infer_realistic_defaults() {
    let mut tags = HashMap::new();
    tags.insert("building".to_owned(), "apartments".to_owned());
    tags.insert("building:levels".to_owned(), "5".to_owned());
    let (min_h, h) = parse_building_heights(&tags);
    assert_eq!(min_h, 0.0);
    assert!((h - 16.0).abs() < 1e-3);

    let mut rtags = HashMap::new();
    rtags.insert("highway".to_owned(), "primary".to_owned());
    assert_eq!(parse_road_width(&rtags), 9.0);
    rtags.insert("lanes".to_owned(), "4".to_owned());
    assert_eq!(parse_road_width(&rtags), 13.6);
}

#[test]
fn spain_district_classifier_separates_la_linea_and_algeciras() {
    assert_eq!(classify_spain_district(18_800.0, 12_000.0), "LaLinea");
    assert_eq!(classify_spain_district(10_000.0, 8_000.0), "Algeciras");
    assert_eq!(classify_spain_district(15_000.0, 16_400.0), "SanRoque");
}
