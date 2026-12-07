//! Unit tests for ECEF OBB and bounding-volume intersection against Gibraltar's target bounds.

use gibraltar_core::coords::{CoordinateFrame, LocalBounds, LocalPoint};
use glam::DMat4;

use super::{BoundingVolume, TargetRegionEcef};

#[test]
fn obb_intersection_accepts_gibraltar_and_rejects_madrid() {
    let frame = CoordinateFrame::default();
    let gib_bounds = LocalBounds::from_utm_peninsula_default(&frame);
    let target = TargetRegionEcef::from_local_bounds(&frame, gib_bounds);

    let rock_ecef = frame.local_to_ecef(LocalPoint::new(18_700.0, 8_400.0, 200.0));
    let rock_bv = BoundingVolume {
        obb: Some([
            rock_ecef.x,
            rock_ecef.y,
            rock_ecef.z,
            100.0,
            0.0,
            0.0,
            0.0,
            100.0,
            0.0,
            0.0,
            0.0,
            100.0,
        ]),
        region: None,
        sphere: None,
    };
    assert!(target.intersects_bounding_volume(&rock_bv, DMat4::IDENTITY));

    let madrid_ecef = gibraltar_core::coords::geodetic_to_ecef(gibraltar_core::Geodetic {
        lat_deg: 40.4168,
        lon_deg: -3.7038,
        height_ellip_m: 700.0,
    });
    let madrid_bv = BoundingVolume {
        obb: Some([
            madrid_ecef.x,
            madrid_ecef.y,
            madrid_ecef.z,
            5_000.0,
            0.0,
            0.0,
            0.0,
            5_000.0,
            0.0,
            0.0,
            0.0,
            5_000.0,
        ]),
        region: None,
        sphere: None,
    };
    assert!(!target.intersects_bounding_volume(&madrid_bv, DMat4::IDENTITY));

    let earth_bv = BoundingVolume {
        obb: None,
        region: None,
        sphere: Some([0.0, 0.0, 0.0, 7_000_000.0]),
    };
    assert!(target.intersects_bounding_volume(&earth_bv, DMat4::IDENTITY));
}
