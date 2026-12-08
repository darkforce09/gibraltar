---
name: cgal-ksr-and-stage3-facades
description: >-
  Run and debug Phase 3 per-building GLB clipping (gibraltar buildings clip),
  native CGAL 6.2.1 KSR architectural surface reconstruction (native/cgal_ksr,
  gibraltar buildings reconstruct), Stage 3 orthographic facade projection,
  opening/shutter stamping, and enterable interior shells (gibraltar buildings
  facades), and scene decomposition (gibraltar scene decompose). Use whenever
  reconstructing buildings, tuning CGAL KSR or facade parameters, or decomposing
  vehicles, trees, linear infrastructure, and >55 deg Rock cliffs.
---

# Phase 3: Clipping, CGAL 6.2 KSR, Stage 3 Facades & Scene Decomposition

Use this skill for per-building photogrammetry extraction, CGAL 6.2.1 Kinetic Surface Reconstruction (KSR), Stage 3 orthographic facade stamping & enterable shells, and non-building scene decomposition.

## 1. Building the Native CGAL 6.2.1 KSR Worker (`native/cgal_ksr/`)

System prerequisites (Debian/Ubuntu): `libcgal-dev (>= 6.2)`, `libeigen3-dev`, `libboost-dev`, `libboost-graph-dev`, `libboost-program-options-dev`, `libgmp-dev`, `libmpfr-dev`, `libtbb-dev`, `nlohmann-json3-dev`, `cmake`, `ninja-build`, `g++`.

```bash
cmake -S native/cgal_ksr -B native/cgal_ksr/build -G Ninja -DCMAKE_BUILD_TYPE=Release
cmake --build native/cgal_ksr/build -j4
./native/cgal_ksr/build/cgal_ksr --help
```

`CMakeLists.txt` compiles C++20 with `-O3 -Wall -Wextra -DCGAL_USE_EIGEN3` (required for Eigen-backed plane detection/regularization). Worker exit codes: `0` ok, `1` I/O or missing normals, `2` bad CLI args, `3` KSR produced `0` polygons.

## 2. Standard Phase 3 CLI Workflows

```bash
CARGO_BUILD_JOBS=4 cargo build --locked --release -p gibraltar_cli

# 1. Clip aligned Google 3D Tiles per building (OBB-rebased to (0,0,0), measures photo heights)
./target/release/gibraltar buildings clip --scope gibraltar

# 2. CGAL 6.2 KSR watertight low-poly shell reconstruction (5-building benchmark or --cell / --ids)
./target/release/gibraltar buildings reconstruct --benchmark-5 --force

# 3. Stage 3 orthographic facade projection + opening/shutter/stair stamping
./target/release/gibraltar buildings facades --benchmark-5 --interior-mode recessed --export-ortho --force

# 4. Enterable interior shell mode (through-punched walls, 3D-sliced floor slabs, stairwell, hinged door_N)
./target/release/gibraltar buildings facades --ids e47b2d4e,52b1fff5 --interior-mode shell --force

# 5. Scene decomposition (vehicles, CHM trees/shrubs, linear infra, DEM-gated >55 deg cliffs)
./target/release/gibraltar scene decompose --scope gibraltar
./target/release/gibraltar scene report

# Inspect any landmark by name or GERS UUID prefix
./target/release/gibraltar buildings inspect "Prior Park"
```

### Curated 5-Building Benchmark (`--benchmark-5` / `BENCHMARK_5_BUILDING_IDS`)
1. `cb7e8b0c-2698-4014-914f-4353e0af224a` — **Europa Mews** (pitched/hipped rowhouse)
2. `8c2a105e-78a2-4b7a-8427-faa6476181cc` — **Gibraltar Parliament** (Main St civic + blind party walls)
3. `e47b2d4e-2804-41ed-b1b5-1771292f72e3` — **Ark Royal House** (hollow triangular courtyard)
4. `52b1fff5-6c67-4196-9e5f-f5bc299d2e22` — **Prior Park School** (13.0 m Rock hillside + chapels/court)
5. `ac0e9a10-8e58-4169-ab56-c685d5ca7a93` — **Cathedral of the Holy Trinity** (multi-tier limestone landmark)

Baseline: **`33,957 → 2,066` KSR tris (`−93.9%`, `5/5` closed manifold in `4.15 s`)**, then **`33,516` Stage 3 recessed tris (`0.53 s`)** (`245` windows, `19` arches, `32` doors, `118` shuttered, `3` stepped stairs).

## 3. Five Non-Negotiable CGAL 6.2 KSR Invariants

Breaking any of these reintroduces open meshes, inverted buildings, or hallucinated fins:

1. **6-Face Outside Constraints (`KSP::Face_support`)**:
   - In `native/cgal_ksr/src/main.cpp`, `--mode closed` MUST populate all 6 bbox faces (`ZMIN, YMIN, XMAX, YMAX, XMIN, ZMAX`) as `false` (outside). Passing an empty `external_nodes` map lets min-cut leave sides open (`closed=false`).
2. **Stitch Borders Before Closing Check**:
   - Always run `PMP::stitch_borders(mesh)` immediately before `CGAL::is_closed(mesh)` to weld coincident halfedges along the bottom foundation cap.
3. **NEVER Trust `PMP::is_outward_oriented(mesh)` on Concave N-Gons**:
   - `PMP::is_outward_oriented` assumes triangulated faces and systematically flips valid concave n-gon KSR solids inside-out (broke 3/5 benchmark buildings!).
   - Always compute exact per-connected-component **Gauss Divergence Theorem** signed volume using Newell oriented polygon areas (`signed_vol += dot(fpts[0], newell_2a) / 6.0`) and reverse any component with `signed_vol < 0.0`.
4. **Degree-Guarded Collinear Simplification**:
   - `simplify_collinear_ring` MUST skip vertices with `mesh.degree(v) > 2` so simplifying one face never introduces a T-junction against a neighboring face.
5. **Tuned Parameters, Surgical Party Walls & Wing Guardrail**:
   - Tuned defaults: `--sample-density 30.0` (clamped `[4000, 45000]`), `--max-distance 0.40`, `--max-angle 26.0`, `--angle-tolerance 8.0`, `--max-offset 0.20`, `--lambda 0.50`, `--k-intersections 2`, `--mode auto` (→ `closed`), `.reorient_bbox(false)` (already OBB-aligned), `.regularize_axis_symmetry(true)` around `+Z`.
   - **`min_region_size` scales with cloud size**: `(N * 0.0028).clamp(55, 150)`. Static `40` on 80k points shatters walls into 300+ micro-planes; `lambda = 0.78` in `ground` mode collapses compact buildings to `0` polygons (exit code `3`).
   - **Surgical party-wall closure** (`sampler.rs`): Only synthesize a missing party wall when an edge has **real overhead roof mass** (`>= 35%` coverage, `>= 10` samples) AND `< 22%` outward wall coverage within `perp <= 2.4 m`. Never add unconditional skirts (hallucinates double-walls and fins over open courtyards/tennis courts).
   - **Footprint-coverage guardrail** (`reconstruct/worker.rs`): If `upward_projected_area < 0.55 * fp_area_m2` (e.g., hollow multi-wing courtyards like Ark Royal House), automatically retry with `k_intersections = 3` and `lambda = (lambda * 0.72).clamp(0.32, 0.38)`.

## 4. Google 3D Tiles Normals, Scene Decomposition & Stage 3 Invariants

- **`32.5%` Inverted Triangles in Google 3D Tiles**:
  - Even on dead-flat ground, ~1/3 of triangles have downward-facing normals (`nz < 0`).
  - For slopes, always fold via `normal.z.abs().acos().to_degrees()`.
  - For oriented KSR sampling, flip downward triangles `+Z` only when no mesh exists above them (`max_above <= centroid.z + 0.45` in a `0.5 m` grid) so genuine downward **overhang soffits** stay downward-facing.
- **DEM-Gated `>55°` Rock Cliff Isolation**:
  - Photogrammetry micro-noise on harbor quays/containers creates false `>55°` walls. Gate cliff candidates with `DemGrid::sample_max_slope_deg_radius(..., 6.0) >= 35.0°` (`cliff_min_dem_slope_deg`), reducing false positives from `157 → 60` chunks (`0` false cliffs in La Línea/Airport).
- **Road Vehicle Stripping**:
  - Cluster above-road triangles (`hag ∈ [0.35, 4.2] m`) with a **3D quantized vertex-proximity union-find (`0.35 m` weld)**, NOT 2D centroid gridding (which splits coarse car sides below the `1.5 m²` area filter).
- **Stage 3 Facade Detection & Enterable Floor Slicing**:
  - Rasterize walls at `24 px/m` (capped `1536×768`); reject blind party walls (`valid_coverage < 0.25` or `support_sample_count < 25`); keep `--procedural-fallback` **off** by default (no hallucinated windows on blank walls).
  - Keep vertical valley-split threshold at `3.25 m` (ratio `<= 0.28`) + `merge_vertical_transom_pairs` (protects tall arched Cathedral windows), elevated chroma weight `0.48` for saturated doors (`sat >= 0.24`), internal `22%` flank shutter check, cornice rejection `v_max > height_m - 0.40`, and omit hidden `-n` back faces on recessed trim/frame boxes (`−26.5%` tris).
  - **3D Cross-Section Floor Slicing (`--interior-mode shell`)**: Always slice floor slabs directly from the watertight CGAL KSR mesh at `z_sample = z_top + 0.45 m` (inset `wall_thickness_m + 0.06 m`). **Never** extrude Overture 2D footprints (Overture lacks interior courtyard holes on Ark Royal House and includes open yard/tennis-court ground on stepped hillsides like Prior Park School).

## 5. Reference Pointers

- Blender visual QA (`compare-ksr`, `compare-facades`): `.agents/skills/blender-5-gibraltar-authoring/SKILL.md`
- Complete Stage 3 & KSR bug catalog: `documentation/reference/bugs_and_troubleshooting.md`
- Benchmark tables & Stage 4 roadmap: `documentation/reference/decisions_and_benchmarks.md`
