//! Analytical ellipsoid projections: WGS84 ECEF, ETRS89/UTM Zone 30N (`EPSG:25830`), and Web Mercator (`EPSG:3857`).

use crate::coords::frames::{Ecef, Geodetic};

// WGS84 ellipsoid (used by Google 3D Tiles ECEF EPSG:4978)
const WGS84_A: f64 = 6_378_137.0;
const WGS84_F: f64 = 1.0 / 298.257_223_563;
const WGS84_E2: f64 = WGS84_F * (2.0 - WGS84_F);

// GRS80 ellipsoid (used by ETRS89 / UTM Zone 30N EPSG:25830)
const GRS80_A: f64 = 6_378_137.0;
const GRS80_F: f64 = 1.0 / 298.257_222_101;
const UTM30N_LON0_RAD: f64 = -3.0_f64 * std::f64::consts::PI / 180.0;
const UTM_K0: f64 = 0.9996;
const UTM_FALSE_EASTING: f64 = 500_000.0;
const UTM_FALSE_NORTHING: f64 = 0.0;

/// Half circumference of the WGS84 Web Mercator (`EPSG:3857`) projection in metres.
pub const HALF_WORLD_3857: f64 = 20_037_508.342_789_244;

/// Converts WGS84 geodetic `(lat_deg, lon_deg, height_ellip_m)` to WGS84 ECEF metres.
pub fn geodetic_to_ecef(geo: Geodetic) -> Ecef {
    let lat = geo.lat_deg.to_radians();
    let lon = geo.lon_deg.to_radians();
    let (sin_lat, cos_lat) = lat.sin_cos();
    let (sin_lon, cos_lon) = lon.sin_cos();
    let n = WGS84_A / (1.0 - WGS84_E2 * sin_lat * sin_lat).sqrt();

    let x = (n + geo.height_ellip_m) * cos_lat * cos_lon;
    let y = (n + geo.height_ellip_m) * cos_lat * sin_lon;
    let z = (n * (1.0 - WGS84_E2) + geo.height_ellip_m) * sin_lat;
    Ecef::new(x, y, z)
}

/// Converts WGS84 ECEF metres to WGS84 geodetic `(lat_deg, lon_deg, height_ellip_m)`.
/// Uses Bowring initial guess + Newton-Raphson iteration to `< 1e-13` rad (< 1 micrometer).
pub fn ecef_to_geodetic(ecef: Ecef) -> Geodetic {
    let p = (ecef.x * ecef.x + ecef.y * ecef.y).sqrt();
    let lon = ecef.y.atan2(ecef.x);

    if p < 1e-12 {
        let b = WGS84_A * (1.0 - WGS84_F);
        let lat_deg = if ecef.z >= 0.0 { 90.0 } else { -90.0 };
        return Geodetic {
            lat_deg,
            lon_deg: lon.to_degrees(),
            height_ellip_m: ecef.z.abs() - b,
        };
    }

    let mut lat = (ecef.z / (p * (1.0 - WGS84_E2))).atan();
    for _ in 0..8 {
        let (sin_lat, cos_lat) = lat.sin_cos();
        let n = WGS84_A / (1.0 - WGS84_E2 * sin_lat * sin_lat).sqrt();
        let next = (ecef.z + WGS84_E2 * n * sin_lat).atan2(p);
        let delta = (next - lat).abs();
        lat = next;
        if delta < 1e-14 || cos_lat.abs() < 1e-15 {
            break;
        }
    }

    let (sin_lat, cos_lat) = lat.sin_cos();
    let n = WGS84_A / (1.0 - WGS84_E2 * sin_lat * sin_lat).sqrt();
    let height_ellip_m = if cos_lat.abs() > 1e-6 {
        p / cos_lat - n
    } else {
        ecef.z / sin_lat - n * (1.0 - WGS84_E2)
    };

    Geodetic {
        lat_deg: lat.to_degrees(),
        lon_deg: lon.to_degrees(),
        height_ellip_m,
    }
}

/// Forward Transverse Mercator (Krüger/Karney 4th-order in `n`, < 0.001 mm accuracy) for
/// `EPSG:25830` (ETRS89 / UTM Zone 30N).
pub fn geodetic_to_utm30n(lat_deg: f64, lon_deg: f64) -> (f64, f64) {
    let phi = lat_deg.to_radians();
    let dlam = lon_deg.to_radians() - UTM30N_LON0_RAD;

    let n = GRS80_F / (2.0 - GRS80_F);
    let n2 = n * n;
    let n3 = n2 * n;
    let n4 = n2 * n2;
    let n6 = n3 * n3;

    let a_bar = (GRS80_A / (1.0 + n)) * (1.0 + n2 / 4.0 + n4 / 64.0 + n6 / 256.0);

    let e_factor = 2.0 * n.sqrt() / (1.0 + n);
    let sin_phi = phi.sin();
    let t = (phi.tan().asinh() - e_factor * (e_factor * sin_phi).atanh()).sinh();

    let (sin_dl, cos_dl) = dlam.sin_cos();
    let xi_p = t.atan2(cos_dl);
    let eta_p = (sin_dl / (t * t + cos_dl * cos_dl).sqrt()).asinh();

    let alpha = [
        0.5 * n - (2.0 / 3.0) * n2 + (5.0 / 16.0) * n3 + (41.0 / 180.0) * n4,
        (13.0 / 48.0) * n2 - (3.0 / 5.0) * n3 + (557.0 / 1440.0) * n4,
        (61.0 / 240.0) * n3 - (103.0 / 140.0) * n4,
        (49_561.0 / 161_280.0) * n4,
    ];

    let mut xi = xi_p;
    let mut eta = eta_p;
    for (idx, &a_j) in alpha.iter().enumerate() {
        let k = 2.0 * (idx + 1) as f64;
        xi += a_j * (k * xi_p).sin() * (k * eta_p).cosh();
        eta += a_j * (k * xi_p).cos() * (k * eta_p).sinh();
    }

    let easting = UTM_FALSE_EASTING + UTM_K0 * a_bar * eta;
    let northing = UTM_FALSE_NORTHING + UTM_K0 * a_bar * xi;
    (easting, northing)
}

/// Inverse Transverse Mercator (Krüger/Karney 4th-order in `n`, < 0.001 mm accuracy) for
/// `EPSG:25830` (ETRS89 / UTM Zone 30N).
pub fn utm30n_to_geodetic(easting_m: f64, northing_m: f64) -> (f64, f64) {
    let n = GRS80_F / (2.0 - GRS80_F);
    let n2 = n * n;
    let n3 = n2 * n;
    let n4 = n2 * n2;
    let n6 = n3 * n3;

    let a_bar = (GRS80_A / (1.0 + n)) * (1.0 + n2 / 4.0 + n4 / 64.0 + n6 / 256.0);

    let xi = (northing_m - UTM_FALSE_NORTHING) / (UTM_K0 * a_bar);
    let eta = (easting_m - UTM_FALSE_EASTING) / (UTM_K0 * a_bar);

    let beta = [
        0.5 * n - (2.0 / 3.0) * n2 + (37.0 / 96.0) * n3 - (1.0 / 360.0) * n4,
        (1.0 / 48.0) * n2 + (1.0 / 15.0) * n3 - (437.0 / 1440.0) * n4,
        (17.0 / 480.0) * n3 - (37.0 / 840.0) * n4,
        (4_397.0 / 161_280.0) * n4,
    ];

    let mut xi_p = xi;
    let mut eta_p = eta;
    for (idx, &b_j) in beta.iter().enumerate() {
        let k = 2.0 * (idx + 1) as f64;
        xi_p -= b_j * (k * xi).sin() * (k * eta).cosh();
        eta_p -= b_j * (k * xi).cos() * (k * eta).sinh();
    }

    let chi = (xi_p.sin() / eta_p.cosh()).asin();
    let lon = UTM30N_LON0_RAD + eta_p.sinh().atan2(xi_p.cos());

    let delta = [
        2.0 * n - (2.0 / 3.0) * n2 - 2.0 * n3 + (116.0 / 45.0) * n4,
        (7.0 / 3.0) * n2 - (8.0 / 5.0) * n3 - (227.0 / 45.0) * n4,
        (56.0 / 15.0) * n3 - (136.0 / 35.0) * n4,
        (4_279.0 / 630.0) * n4,
    ];

    let mut phi = chi;
    for (idx, &d_j) in delta.iter().enumerate() {
        let k = 2.0 * (idx + 1) as f64;
        phi += d_j * (k * chi).sin();
    }

    (phi.to_degrees(), lon.to_degrees())
}

/// Converts WGS84 `(lat_deg, lon_deg)` to Spherical Web Mercator (`EPSG:3857`) `(x_m, y_m)`.
pub fn geodetic_to_web_mercator(lat_deg: f64, lon_deg: f64) -> (f64, f64) {
    let clamped_lat = lat_deg.clamp(-85.051_128_78, 85.051_128_78);
    let x = lon_deg.to_radians() * WGS84_A;
    let lat_rad = clamped_lat.to_radians();
    let y = WGS84_A * ((std::f64::consts::FRAC_PI_4 + 0.5 * lat_rad).tan()).ln();
    (x, y)
}

/// Converts Spherical Web Mercator (`EPSG:3857`) `(x_m, y_m)` to WGS84 `(lat_deg, lon_deg)`.
pub fn web_mercator_to_geodetic(x_m: f64, y_m: f64) -> (f64, f64) {
    let lon_deg = (x_m / WGS84_A).to_degrees();
    let lat_deg = (2.0 * (y_m / WGS84_A).exp().atan() - std::f64::consts::FRAC_PI_2).to_degrees();
    (lat_deg, lon_deg)
}

/// Maps WGS84 `(lat_deg, lon_deg)` at `zoom` to standard XYZ Web Mercator slippy tile indices `(tx, ty)`.
pub fn deg_to_slippy_tile(lat_deg: f64, lon_deg: f64, zoom: u8) -> (i32, i32) {
    let lat_rad = lat_deg.to_radians();
    let n = f64::from(1u32 << zoom);
    let x = ((lon_deg + 180.0) / 360.0 * n).floor() as i32;
    let y = ((1.0 - (lat_rad.tan().asinh()) / std::f64::consts::PI) / 2.0 * n).floor() as i32;
    (x, y)
}
