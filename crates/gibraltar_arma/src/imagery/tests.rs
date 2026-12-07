//! Unit tests for Arma 3 HDR calibration, PNOA compositing, and ImageryTiler `.rvmat` math.

use gibraltar_core::config::HdrCalibrationConfig;
use image::{Rgb, RgbImage};

use super::{composite_pnoa_over_esri, darken_for_arma3};

#[test]
fn hdr_darkening_reduces_albedo_luminance_deterministically() {
    let mut img = RgbImage::from_pixel(4, 4, Rgb([200, 180, 160]));
    darken_for_arma3(
        &mut img,
        HdrCalibrationConfig {
            gain: 0.72,
            gamma: 1.12,
            saturation: 0.92,
        },
    );
    let px = img.get_pixel(0, 0).0;
    assert!(
        px[0] < 150 && px[0] > 120,
        "unexpected darkened R: {}",
        px[0]
    );
    assert!(px[0] > px[1] && px[1] > px[2]);
}

#[test]
fn pnoa_compositing_keeps_valid_pixels_and_ignores_black_or_white_nodata() {
    let mut base = RgbImage::from_pixel(3, 1, Rgb([100, 110, 120]));
    let mut pnoa = RgbImage::from_pixel(3, 1, Rgb([0, 0, 0]));
    pnoa.put_pixel(1, 0, Rgb([140, 130, 115]));
    pnoa.put_pixel(2, 0, Rgb([255, 255, 255]));
    composite_pnoa_over_esri(&mut base, &pnoa);
    assert_eq!(base.get_pixel(0, 0).0, [100, 110, 120]);
    assert_eq!(base.get_pixel(1, 0).0, [140, 130, 115]);
    assert_eq!(base.get_pixel(2, 0).0, [100, 110, 120]);
}
