//! Pure-Rust vector-to-raster helpers for the 2026 OSM coastline flood-fill dry-land mask.

use std::collections::VecDeque;

use gibraltar_core::config::Dem24KmConfig;

/// Vector features rasterized into the 2026 modern dry-land mask.
pub struct LandMaskInputs<'a> {
    pub coastline_lines: &'a [Vec<[f64; 2]>],
    pub land_polygons: &'a [Vec<[f64; 2]>],
    pub gibraltar_buildings: &'a [Vec<[f64; 2]>],
    pub runways: &'a [(Vec<[f64; 2]>, f64)],
    pub piers: &'a [(Vec<[f64; 2]>, f64)],
}

/// Rasterizes the 2026 OSM coastline flood-fill + reclamation/building/runway/pier dry-land mask.
pub fn build_modern_land_mask(
    grid_size: usize,
    extent_m: f64,
    cell_size_m: f64,
    cfg: &Dem24KmConfig,
    inputs: &LandMaskInputs<'_>,
) -> Vec<bool> {
    let scale = (grid_size - 1) as f64 / extent_m;
    let mut coast = vec![0u8; grid_size * grid_size];

    let to_px = |p: [f64; 2]| -> (i32, i32) {
        (
            (p[0] * scale).round() as i32,
            ((extent_m - p[1]) * scale).round() as i32,
        )
    };

    for line in inputs.coastline_lines {
        for w in line.windows(2) {
            draw_thick_segment(&mut coast, grid_size, to_px(w[0]), to_px(w[1]), 1, 255);
        }
    }

    for &[sx, sy] in &cfg.sea_seeds_local_m {
        let (px, py) = to_px([sx, sy]);
        if px >= 0 && py >= 0 && (px as usize) < grid_size && (py as usize) < grid_size {
            flood_fill_zero(&mut coast, grid_size, px as usize, py as usize, 128);
        }
    }

    let mut extra = vec![false; grid_size * grid_size];
    for poly in inputs
        .land_polygons
        .iter()
        .chain(inputs.gibraltar_buildings.iter())
    {
        if poly.len() >= 3 {
            let pts: Vec<(i32, i32)> = poly.iter().map(|&p| to_px(p)).collect();
            rasterize_polygon(&mut extra, grid_size, &pts);
        }
    }
    for (pts, width_m) in inputs.runways {
        let radius = (((*width_m / cell_size_m).round() as i32).max(3)) / 2;
        for w in pts.windows(2) {
            draw_thick_segment_bool(&mut extra, grid_size, to_px(w[0]), to_px(w[1]), radius);
        }
    }
    for (pts, width_m) in inputs.piers {
        let radius = (((*width_m / cell_size_m).round() as i32).max(2)) / 2;
        for w in pts.windows(2) {
            draw_thick_segment_bool(&mut extra, grid_size, to_px(w[0]), to_px(w[1]), radius);
        }
    }

    let dilated = binary_dilate_cross(&extra, grid_size, cfg.reclamation_dilation_iters);
    let mut land = vec![false; grid_size * grid_size];
    for i in 0..land.len() {
        land[i] = coast[i] != 128 || dilated[i];
    }
    land
}

fn flood_fill_zero(grid: &mut [u8], size: usize, sx: usize, sy: usize, fill: u8) {
    if grid[sy * size + sx] != 0 {
        return;
    }
    let mut queue = VecDeque::new();
    grid[sy * size + sx] = fill;
    queue.push_back((sx, sy));
    while let Some((x, y)) = queue.pop_front() {
        let neighbors = [
            x.checked_sub(1).map(|nx| (nx, y)),
            (x + 1 < size).then_some((x + 1, y)),
            y.checked_sub(1).map(|ny| (x, ny)),
            (y + 1 < size).then_some((x, y + 1)),
        ];
        for (nx, ny) in neighbors.into_iter().flatten() {
            let idx = ny * size + nx;
            if grid[idx] == 0 {
                grid[idx] = fill;
                queue.push_back((nx, ny));
            }
        }
    }
}

fn draw_thick_segment(
    grid: &mut [u8],
    size: usize,
    a: (i32, i32),
    b: (i32, i32),
    radius: i32,
    val: u8,
) {
    let steps = (b.0 - a.0).abs().max((b.1 - a.1).abs()).max(1);
    for s in 0..=steps {
        let t = s as f64 / steps as f64;
        let x = (a.0 as f64 + (b.0 - a.0) as f64 * t).round() as i32;
        let y = (a.1 as f64 + (b.1 - a.1) as f64 * t).round() as i32;
        for dy in -radius..=radius {
            let py = y + dy;
            if py < 0 || py >= size as i32 {
                continue;
            }
            for dx in -radius..=radius {
                let px = x + dx;
                if px >= 0 && px < size as i32 {
                    grid[py as usize * size + px as usize] = val;
                }
            }
        }
    }
}

fn draw_thick_segment_bool(
    grid: &mut [bool],
    size: usize,
    a: (i32, i32),
    b: (i32, i32),
    radius: i32,
) {
    let steps = (b.0 - a.0).abs().max((b.1 - a.1).abs()).max(1);
    for s in 0..=steps {
        let t = s as f64 / steps as f64;
        let x = (a.0 as f64 + (b.0 - a.0) as f64 * t).round() as i32;
        let y = (a.1 as f64 + (b.1 - a.1) as f64 * t).round() as i32;
        for dy in -radius..=radius {
            let py = y + dy;
            if py < 0 || py >= size as i32 {
                continue;
            }
            for dx in -radius..=radius {
                let px = x + dx;
                if px >= 0 && px < size as i32 {
                    grid[py as usize * size + px as usize] = true;
                }
            }
        }
    }
}

fn rasterize_polygon(grid: &mut [bool], size: usize, pts: &[(i32, i32)]) {
    let min_y = pts.iter().map(|p| p.1).min().unwrap_or(0).max(0);
    let max_y = pts
        .iter()
        .map(|p| p.1)
        .max()
        .unwrap_or(0)
        .min(size as i32 - 1);
    if min_y > max_y {
        return;
    }
    let mut xs = Vec::new();
    for y in min_y..=max_y {
        xs.clear();
        let yf = y as f64 + 0.5;
        for i in 0..pts.len() {
            let (x0, y0) = pts[i];
            let (x1, y1) = pts[(i + 1) % pts.len()];
            let (y0f, y1f) = (y0 as f64, y1 as f64);
            if (y0f <= yf && y1f > yf) || (y1f <= yf && y0f > yf) {
                let t = (yf - y0f) / (y1f - y0f);
                xs.push(x0 as f64 + t * (x1 - x0) as f64);
            }
        }
        xs.sort_by(f64::total_cmp);
        for &[x0_f, x1_f] in xs.as_chunks::<2>().0 {
            let x_start = (x0_f.floor() as i32).max(0);
            let x_end = (x1_f.ceil() as i32).min(size as i32 - 1);
            for x in x_start..=x_end {
                grid[y as usize * size + x as usize] = true;
            }
        }
    }
}

fn binary_dilate_cross(src: &[bool], size: usize, iterations: usize) -> Vec<bool> {
    let mut cur = src.to_vec();
    let mut next = vec![false; cur.len()];
    for _ in 0..iterations {
        for r in 0..size {
            let base = r * size;
            for c in 0..size {
                let idx = base + c;
                next[idx] = cur[idx]
                    || (c > 0 && cur[idx - 1])
                    || (c + 1 < size && cur[idx + 1])
                    || (r > 0 && cur[idx - size])
                    || (r + 1 < size && cur[idx + size]);
            }
        }
        std::mem::swap(&mut cur, &mut next);
    }
    cur
}
