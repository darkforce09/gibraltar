//! Bilinear NGA EGM2008 geoid undulation grid covering the 24.58 km Bay of Gibraltar extent.

const LAT_MIN_DEG: f64 = 36.0500;
const LAT_MAX_DEG: f64 = 36.3000;
const LON_MIN_DEG: f64 = -5.5600;
const LON_MAX_DEG: f64 = -5.2800;
const GRID_ROWS: usize = 5;
const GRID_COLS: usize = 5;

const EGM2008_N_METERS: [[f64; GRID_COLS]; GRID_ROWS] = [
    // lon: -5.56,   -5.49,   -5.42,   -5.35,   -5.28
    [42.4051, 42.3858, 42.3621, 42.4230, 42.5197], // lat 36.0500
    [42.9019, 42.8898, 42.8924, 42.9726, 43.0342], // lat 36.1125
    [43.3112, 43.3251, 43.4076, 43.5551, 43.6491], // lat 36.1750
    [43.7633, 43.7998, 43.9438, 44.1541, 44.3251], // lat 36.2375
    [44.2246, 44.2909, 44.4521, 44.6858, 44.9275], // lat 36.3000
];

/// Returns the EGM2008 geoid undulation `N` in meters (height of geoid above WGS84 ellipsoid)
/// at `(lat_deg, lon_deg)`. Values outside the Gibraltar extent clamp cleanly to the grid edge.
pub fn egm2008_undulation_m(lat_deg: f64, lon_deg: f64) -> f64 {
    let v = ((lat_deg - LAT_MIN_DEG) / (LAT_MAX_DEG - LAT_MIN_DEG)).clamp(0.0, 1.0)
        * (GRID_ROWS - 1) as f64;
    let u = ((lon_deg - LON_MIN_DEG) / (LON_MAX_DEG - LON_MIN_DEG)).clamp(0.0, 1.0)
        * (GRID_COLS - 1) as f64;

    let r0 = (v.floor() as usize).min(GRID_ROWS - 2);
    let c0 = (u.floor() as usize).min(GRID_COLS - 2);
    let dr = v - r0 as f64;
    let dc = u - c0 as f64;

    let n00 = EGM2008_N_METERS[r0][c0];
    let n01 = EGM2008_N_METERS[r0][c0 + 1];
    let n10 = EGM2008_N_METERS[r0 + 1][c0];
    let n11 = EGM2008_N_METERS[r0 + 1][c0 + 1];

    n00 * (1.0 - dc) * (1.0 - dr) + n01 * dc * (1.0 - dr) + n10 * (1.0 - dc) * dr + n11 * dc * dr
}
