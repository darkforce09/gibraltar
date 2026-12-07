//! Unit tests for OSM numeric record-ID parsing variants.

use super::parse_osm_numeric_id;

#[test]
fn parses_overture_osm_record_id_variants() {
    assert_eq!(parse_osm_numeric_id("w72487670@3"), Some(72_487_670));
    assert_eq!(parse_osm_numeric_id("r123456@12"), Some(123_456));
    assert_eq!(parse_osm_numeric_id("way/98765"), Some(98_765));
    assert_eq!(parse_osm_numeric_id("55555"), Some(55_555));
    assert_eq!(parse_osm_numeric_id("not_an_id"), None);
}
