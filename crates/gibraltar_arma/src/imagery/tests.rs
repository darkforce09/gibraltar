//! Unit tests for Arma 3 HDR calibration, PNOA compositing, and ImageryTiler `.rvmat` math.

use gibraltar_core::config::{HdrCalibrationConfig, ProjectConfig, WorkspacePaths};
use image::{Rgb, RgbImage};

use super::{composite_pnoa_over_esri, darken_for_arma3, render_layer_rvmat};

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

#[test]
fn layer_rvmat_uses_tex_uv_source_for_detail_and_clutter_texgens() {
    let paths = WorkspacePaths::discover();
    let cfg =
        ProjectConfig::load_from_path(&paths.project_config_path).expect("load gibraltar.toml");
    let rvmat = render_layer_rvmat("gibraltar", &cfg.world_49km, 2, 3);

    // Prevent f-string / format-string double-brace regressions.
    assert!(!rvmat.contains("{{") && !rvmat.contains("}}"));

    // Satmap (TexGen3) and mask (TexGen4) must remain worldPos-projected.
    assert!(rvmat.contains("class TexGen3 {\n\tuvSource=\"worldPos\";"));
    assert!(rvmat.contains("class TexGen4 {\n\tuvSource=\"worldPos\";"));

    // Detail/CDT TexGen0/1/2 MUST use uvSource="tex"; using "worldPos" triggers
    // a 250x-435x slower Landscape::DoGroundClutterJob (lPGCl/tccci) CPU path.
    assert!(rvmat.contains("class TexGen0 {\n\tuvSource=\"tex\";"));
    assert!(rvmat.contains("class TexGen1 {\n\tuvSource=\"tex\";"));
    assert!(rvmat.contains("class TexGen2 {\n\tuvSource=\"tex\";"));
    assert!(!rvmat.contains("class TexGen0 {\n\tuvSource=\"worldPos\";"));

    // Verify exact stage -> TexGen wiring (CDT=0, *_nopx=1, *_co=2, sat=3, mask=4).
    assert!(rvmat.contains(
        "class Stage0 {\n\ttexture=\"gibraltar\\data\\layers\\s_002_003_lco.paa\";\n\ttexGen=3;"
    ));
    assert!(rvmat.contains(
        "class Stage1 {\n\ttexture=\"gibraltar\\data\\layers\\m_002_003_lca.paa\";\n\ttexGen=4;"
    ));
    assert!(rvmat.contains(
        "class Stage2 {\n\ttexture=\"#(argb,8,8,3)color(0.5,0.5,0.5,1,cdt)\";\n\ttexGen=0;"
    ));
    for (stage, tex_name, tex_gen) in [
        (3, "gdt_seabed_nopx.paa", 1),
        (4, "gdt_seabed_co.paa", 2),
        (5, "gdt_grass_green_nopx.paa", 1),
        (6, "gdt_grass_green_co.paa", 2),
        (7, "gdt_rock_nopx.paa", 1),
        (8, "gdt_rock_co.paa", 2),
        (9, "gdt_concrete_nopx.paa", 1),
        (10, "gdt_concrete_co.paa", 2),
    ] {
        let needle = format!(
            "class Stage{stage} {{\n\ttexture=\"a3\\map_data\\{tex_name}\";\n\ttexGen={tex_gen};"
        );
        assert!(
            rvmat.contains(&needle),
            "missing expected stage block: {needle}"
        );
    }
}
