//! Unit tests for `gibraltar_cesium::client`.

use super::*;

#[test]
fn google_key_and_session_propagate_to_nested_children() {
    let root = Url::parse("https://tile.googleapis.com/v1/3dtiles/root.json?key=SECRET_KEY")
        .expect("parse root url");
    let (sub, sess) = resolve_tile_url(
        &root,
        "/v1/3dtiles/datasets/CgA/files/sub.json?session=SESS_123",
        Some("SECRET_KEY"),
        None,
    )
    .expect("resolve sub tileset url");
    assert_eq!(query_param(&sub, "key").as_deref(), Some("SECRET_KEY"));
    assert_eq!(sess.as_deref(), Some("SESS_123"));

    let (leaf, sess2) = resolve_tile_url(
        &sub,
        "/v1/3dtiles/datasets/CgA/files/leaf.glb",
        Some("SECRET_KEY"),
        sess.as_deref(),
    )
    .expect("resolve leaf glb url");
    assert_eq!(query_param(&leaf, "key").as_deref(), Some("SECRET_KEY"));
    assert_eq!(query_param(&leaf, "session").as_deref(), Some("SESS_123"));
    assert_eq!(sess2.as_deref(), Some("SESS_123"));
}

#[test]
fn redact_url_hides_key_and_session() {
    let u = "https://tile.googleapis.com/v1/3dtiles/root.json?key=AIza123&session=XYZ";
    let r = redact_url(u);
    assert!(!r.contains("AIza123"));
    assert!(!r.contains("XYZ"));
    assert!(r.contains("key=REDACTED"));
}
