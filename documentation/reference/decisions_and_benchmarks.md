**Status:** live

# Architectural Decisions, Empirical Benchmarks & Open Gaps

Permanent record of the locked design decisions, measured baselines, and deferred follow-up items established across the Gibraltar build history so future work never reverses validated choices or repeats benchmarks.

---

## 1. Locked Engineering & Design Decisions

| Decision | Chosen Approach | Rationale & Rejected Alternatives |
|---|---|---|
| **Terrain Grid & Extent** | **`49.152 × 49.152 km` (`16384 × 16384 @ 3.0 m`, `lx = 1024 @ 48 m`)** | Empirically proven maximum grid in `arma3_x64.exe` (`18 s` load, `6.12 GiB` RSS, `<= 3.9 mm` `float32` ULP). Captures Gibraltar, Algeciras Bay, Tarifa, Strait, Ceuta, Jebel Musa (`851 m`), and Tangier Med without downgrading `3.0 m` micro-terrain. Never silently downgrade grid resolution. |
| **Runway 27 & Kingsway Tunnel Elevation** | **Runway deck graded to `+7.5 m`, Kingsway floor at `+0.8 m`** | Arma 3's sea plane is fixed at `Z = 0.0`. `+7.5 m` deck yields dry `6.7 m` tunnel clearance without flooding. |
| **Gameplay Priority** | **PvP events first — dense vegetation & vertical micro-detail** | Real sightlines, micro-terrain, dense Mediterranean understory, and stable FPS matter more than AI navmesh shortcuts. Do not strip vegetation density artificially. |
| **Google 3D Tiles Access** | **Cesium ion Community `Asset 2275207`** (`.env` `CESIUM_ION_TOKEN`) | Official free path to Google Photorealistic 3D Tiles with no Google Cloud billing / BankID requirement; arrives already Draco-decoded (`0 / 17,749` Draco). |
| **Canonical Entity Identity** | **Overture Maps GERS UUIDs + WAL `WITHOUT ROWID` SQLite (`gibraltar_world.db`)** | Preserves upstream 128-bit GERS IDs (`99.69%` Tier-1 OSM join), links `BuildingPart`s, and streams `512 m` cells under `~2 GB` RAM for `1.2M–2.0M` future entities. |
| **Building Reconstruction** | **Per-building CGAL 6.2.1 KSR (`native/cgal_ksr`) + Stage 3 Ortho Facades** | Preserves unique overhangs, balconies, exterior stairs, real colors, and scales to enterable `--interior-mode shell` buildings. Rejected raw QEM decimation, footprint-only `3DBAG/roofer`, pure-Rust reimplementation of 3D space partitioning, and city-block merging for detailed Gibraltar buildings. |
| **Map-Wide Building Massing** | **Compact `200–250 m` OBB mockup cell P3Ds (`4,143` cells / `52,788` cubes)** | Exact OBB footprint + height + `-2.5 m` slope skirt + 4 LODs (`LOD1 + Geo + Fire + Roadway`), low draw calls (`130,781` WRP objects total), binarizes in `~2 s` via `rubin`. |
| **Steam Workshop Publishing** | **Hybrid `rubin` + `armake2` + `hemtt 1.24.0` (`--no-bin --no-rap --no-archive`)** | Native Linux signing + unlisted Steam Workshop upload (`publishedid = 3852441974`), avoiding Windows `Publisher.exe` and `binarize.exe`. |
| **Tooling & Config Architecture** | **Pure-Rust CLI (`gibraltar`) + declarative [`/gibraltar.toml`](/gibraltar.toml) + Blender-only `/scripts/blender/`** | Eliminates duplicate standalone Python pipelines and hardcoded paths; enforced by all 11 `cargo xtask check laws`. |
| **Blender Master Scene** | **Single canonical 49.15 km `blend/gibraltar_24km.blend`** | Upgraded in-place on core-local origin `(270000, 3993500)` with 12 toggleable collections; avoids drifting duplicate `.blend` pipelines. |

---

## 2. Empirical Benchmarks & Measured Baselines

### 2.1 `arma3_x64.exe` Terrain Grid Ceiling & `float32` Precision

| Terrain Grid | Layer Grid (`lx`) | Ratio (`tx/lx`) | Vertices | PBO Size | Load Time | `VmRSS` | Verdict |
|---|---|---:|---:|---:|---:|---:|---|
| `4096 × 4096` | `512` | 8 | 16.8 M | 149.3 MB | ~18 s | ~1.5 GiB | Works |
| `8192 × 8192 @ 3.0 m` (`250` peaks) | `512` | 16 | 67.1 M | 255.3 MB | 21 s | 2.5 GiB | Works |
| **`16384 × 16384 @ 3.0 m` (`300` peaks)** | **`1024`** | **16** | **268.4 M** | **500–769 MB** | **18 s** | **6.05–6.12 GiB** | **Verified production target (0 errors, Deformer OK)** |
| `32768 × 32768 @ 0.75 m` (`250` peaks) | `1024` | 32 | 1,073.7 M | 1.8 GiB | Hung | 24.05 GiB (`40.8` peak) | Hard engine hang in `rvMain` |

- **Cyprus `229.4 km` PoC (`@cyprus`, `16384² @ 14.0 m`, `401 MB` PBO, `9.24 GiB` RSS):** Empirically confirmed `float32` ULP curve: `0–65.5 km <= 3.9 mm` (jitter-free), `65.5–131 km = 7.8 mm`, `131–262 km = 15.6 mm` (subtle jitter observed at `x ≈ 220 km`).

### 2.2 Synthetic `8192 × 8192 @ 3.0 m` WRP Binarization (`rubin` vs. `binarize_x64.exe`)

| Tier | Objects | Input `8WVR` | Output `OPRW v25` | `rubin` Time | `rubin` Peak RSS | Throughput | `binarize_x64.exe` (Proton 10.0) |
|---|---:|---:|---:|---:|---:|---:|---|
| Altis / Tanoa | 2,000,000 | 471.1 MiB | 468.7 MiB | 22.14 s | 3.33 GiB | 90,338 obj/s | TIMEOUT (`> 180 s`) |
| TB 32-bit Wall | 6,500,000 | 883.1 MiB | 758.5 MiB | 37.34 s | 5.43 GiB | 174,081 obj/s | skipped |
| Zagorsk Record | 13,225,388 | 1,498.8 MiB | 1,155.5 MiB | 43.24 s | 8.57 GiB | 305,881 obj/s | skipped |
| PMC Record | 20,764,846 | 2,189.1 MiB | 1,589.5 MiB | 81.86 s | 12.02 GiB | 253,678 obj/s | skipped |

RAM scales linearly at `~2.4 GiB` base + `~480 B/object`.

### 2.3 Reference Audit of Compiled Arma 3 Workshop / CUP `.wrp` Maps

| Map | Extent | Terrain Grid | Layer Grid | Total Objects | Classed Buildings | Unique `.p3d`s | `.wrp` Size |
|---|---|---|---:|---:|---:|---:|---:|
| Sahrani (CUP) | 20.48 km | `2048² @ 10.0 m` | `512² @ 40 m` | 589,636 | 6,233 | 838 | 53.99 MiB |
| Sehreno Remaster | 20.48 km | `4096² @ 5.0 m` | `512² @ 40 m` | 388,442 | 14,645 | 942 | 70.66 MiB |
| CUP Chernarus 2020 | 15.36 km | `4096² @ 3.75 m` | `512² @ 30 m` | 2,191,326 | 45,727 | 1,707 | 199.3 MiB |
| Chernarus Redux | 16.38 km | `4096² @ 4.0 m` | `512² @ 32 m` | 1,481,781 | 20,315 | 3,781 | 151.0 MiB |
| Vortorsk `[Alpha]` | 20.48 km | `2048² @ 10.0 m` | `512² @ 40 m` | 362,418 | 1,701 | 511 | 34.7 MiB |

### 2.4 Phases 1–3 Pipeline Baselines (`--scope gibraltar`)

- **Phase 1 / 1B (Google 3D Tiles):** `17,826` sub-tilesets traversed → `17,749` finest-leaf tiles (`28,182,652` verts, `0` Draco, `0` `CESIUM_RTC`, sea median `-0.20 m`, Rock peak `428.67 m`), repacked into **`172`** `4096×4096` (`16×8` native `256×512`) chunks (`1,281 MB`, `4.38 GiB` Blender fresh-open RSS).
- **Phase 2 (GERS SQLite Registry):** `8,820` base entities across `69` cells (`2,737` buildings, `99.69%` Tier-1 exact OSM `record_id` join, `51/51` `BuildingPart`s linked, `112` tunnels, `0` conflicts; `1.2 s` conflation). Grows to **`64,374` entities** across `75` cells after Phase 3 decomposition.
- **Phase 3 Clipping & Decomposition:** `2,726 / 2,736` buildings clipped (`8,603,446` tris, `996.72 MB`, `1m 31s`); decomposition (`3m 02s`): `7,908` vehicle blobs stripped, `42,844` trees/shrubs (`34,927` trees + `7,917` shrubs), `12,650` linear infra segments, `60` DEM-gated `>55°` Rock cliff chunks (`1,662,191` tris), bare-ground median vs IGN DEM `-0.07 m`.
- **Phase 3 CGAL 6.2 KSR (`4.15 s` wall) & Stage 3 Facades (`0.53 s` wall) — 5-Building Benchmark:**

| Building (`GERS prefix`) | Raw Tris | KSR Tris | KSR Δ | Closed | Stage 3 (`recessed`) | Win / Arch / Door / Shutter | Stage 3 (`shell`) |
|---|---:|---:|---:|---|---:|---|---:|
| Europa Mews (`cb7e8b0c`) | 2,225 | 358 | −83.9% | Yes | 1,134 | 8 / 0 / 0 / 4 | — |
| Gibraltar Parliament (`8c2a105e`) | 6,584 | 544 | −91.7% | Yes | 998 | 3 / 0 / 1 / 1 | — |
| Ark Royal House (`e47b2d4e`) | 13,655 | 450 | −96.7% | Yes | 10,699 | 83 / 6 / 11 / 41 | 12,587 (`5` slabs, `10` doors) |
| Prior Park School (`52b1fff5`) | 5,985 | 344 | −94.3% | Yes | 17,332 | 133 / 12 / 14 / 67 | 19,713 (`6` slabs, `14` doors) |
| Cathedral of Holy Trinity (`ac0e9a10`) | 5,508 | 370 | −93.3% | Yes | 3,353 | 18 / 1 / 6 / 5 | — |
| **Total** | **33,957** | **2,066** | **−93.9%** | **5/5** | **33,516** | **245 / 19 / 32 / 118** | — |

- **Phase 4 `@gibraltar v0.1.0` Unlisted Steam Workshop Release (`3852441974`):** `698.72 MB` total (`gibraltar_gibraltar.pbo` `526.0 MB` + `gibraltar_gibraltar_assets.pbo` `206.7 MB`), **`52,788`** OBB mockup cubes across **`4,143`** 4-LOD cell P3Ds + `5` heroes + `1` authored (`King's Bastion Leisure Centre`) + `60` cliffs (`4,209` custom P3Ds), **`130,781`** WRP objects (`rubin` P3Ds `~2 s`, WRP `~37 s`, peaks `81,597 → 300`), GitHub Actions CI (`ubuntu-24.04` + `windows-2022`) passing (`58/58` tests, `11/11` laws).

---

## 3. Known Open Gaps & Tracked Follow-Ups

### Minor Code & Config Findings From Forensic Audit
1. **Runway 27 north-edge coordinate (`gibraltar.toml`):** `ils_local_core = [17460.0, 9950.0]` and keyplace `"Runway 27 (Airport)"` `(18320, 9950)` currently sample `-13.74 m` (water north of the runway) in `gibraltar_49km_su.f32`, while `y = 9700..9800` sits on the `+7.50 m` deck — verify and shift south if needed.
2. **Cargo parallelism default (`/.cargo/config.toml`):** Currently defines only `[alias] xtask`; adding `[build] jobs = 4` would enforce bounded builds automatically on raw `cargo` invocations outside `xtask`/CI.
3. **Blender script hygiene:** `scripts/blender/import_world_24km.py` (`L110, L132`) still sets `mat.use_nodes = True` unconditionally (Blender 6.0 deprecation warning); `scripts/blender/export_mod_p3ds.py` (`L1019`) retains an O(N²) `bm.faces` loop (fine at `<= 40` cubes/cell, hazardous if `mockup_max_per_cell` rises); `preview_phase3.py` left one empty A3OB temp collection.
4. **Public repository licensing & protection:** [`/Cargo.toml`](/Cargo.toml) declares `license = "UNLICENSED"` with no root `LICENSE` file; `main` has no GitHub branch protection rules yet; `.gitattributes` uses plain `binary` (not LFS) for `/assets/p3d/*.p3d` — decide on Git LFS before committing large batches of authored `.p3d` files.

### Pipeline & Content Follow-Ups (See Also [`/ROADMAP.md`](/ROADMAP.md))
5. **Stage 4 Arma 3 `.p3d` Stack for Stage 3 Facades & Full Gibraltar Batch:** Build the multi-LOD `.p3d` + `model.cfg` hinged `door_N` exporter for Stage 3 meshes and scale CGAL KSR + Stage 3 from the 5-building benchmark across all `2,726` Gibraltar buildings (with Overture height fallback for `10` empty-overlap / post-imagery buildings and optional area-adaptive `lambda ≈ 0.56–0.60` for compact rowhouses).
6. **Playable 3D Tunnels & Cut-and-Cap `.p3d`s:** Export the existing 3D tunnel bores (`Kingsway`, `Dudley Ward`, `Keightley Way`, `Admiralty`) and terrain trench cut-caps from Blender into `@gibraltar` alongside OSM caves/bunkers.
7. **Outer Strait Roads & Tree Exclusion Polish:** Run `gibraltar mod roads` (when Overpass is healthy) to populate `data/source/strait_outer_roads.json` for both `@gibraltar` and `blend/gibraltar_24km.blend`; extend outer-Strait tree exclusion beyond the 3 coarse `urban_zones` boxes to cover outer Overture footprints in Tarifa, Fnideq, Ksar es-Seghir, and Belyounech.
8. **Workstation & Workshop Polish:** Persist `GIBRALTAR_RUBIN_BIN` in local `.env`; author a custom `workshop/preview.png`; run live in-game Arma 3 QA of Workshop item `3852441974` and GUI inspection of the rebuilt 1.6 GB `blend/gibraltar_24km.blend`; author custom `CfgWorlds::Lighting` and Mediterranean clutter.
