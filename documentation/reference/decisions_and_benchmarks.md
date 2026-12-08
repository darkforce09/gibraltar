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
| **Map-Wide Building Massing** | **Instanced 1:1 unscaled (`scale = 1.0`) roof-anchored mockup archetypes (`128` P3Ds / `60,436` `<= 38 m` modules)** | Replaced `4,143` unique `200–250 m` `sky_*.p3d` cells (`145.5 MB` ODOL, `71%` exceeding Arma 3's `50 m` span limit) with `128` instanced `6-LOD` archetypes (`1.1 MB` ODOL total, `52 MB` `gibraltar_assets.pbo`, `134` `Land_*` classes, `0.39 s` `rubin` binarization, `ShadowVolume 0` + `Geometry` with `a3ob_mass` + `Fire` + `View` + `Roadway`, `100%` grounded on slopes). |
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

### 2.5 Live Arma 3 Before-vs-After Building Optimization Benchmark (`128` Archetypes vs. `4,143` `sky_*` Cells)

Measured live on Linux `GE-Proton11-7-arma` (`arma3_x64.exe`, RTX 3070, `1538×763` windowed, `-malloc=mimalloc_v250_20260820 -hugePages`) via `tbd_mcp`:

| Packaging & Asset Metric | Before (`v0.1.0` `sky_*` Cells) | After (`arch_*` Archetypes) | Change |
|---|---:|---:|---|
| Unique skyline `.p3d` files | `4,143` | **`128`** | **−96.9%** |
| Binarized `skyline/` ODOL payload | `145.5 MB` | **`1.1 MB`** | **132× smaller** |
| `gibraltar_assets.pbo` / Total mod size | `198 MB` / `724 MB` | **`52 MB`** / **`564 MB`** | **−74% assets** (`50 MB` is 60 cliffs) |
| `Land_*` `CfgVehicles` classes | `4,149` | **`134`** | **−96.8%** |
| Buildings exceeding Arma's `50 m` span | `2,944` (`71%`) | **`0` (`0%`, max `38 m`)** | **−100%** |
| `rubin` P3D binarization time | `~2.0 s` | **`0.39 s`** | **~5× faster** |
| LODs per mockup building | `4` (no Shadow / View / mass) | **`6`** (+ `ShadowVolume 0`, `View`, `a3ob_mass`) | Full gameplay parity |
| Core trees filtered from building footprints | `0` (`36,572` placed) | **`7,628` filtered (`28,944` placed)** | Zero trees inside buildings |
| Live grounding audit (`4` urban zones) | — | **`6,462 / 6,462` (`100%` grounded)** | `0` floating archetypes, `0` RPT errors |

| Live Static Scene (PvP `VD 3.8k / OVD 2.5k` · User `VD 27k / OVD 7.9k`) | Before (`sky_*`) | After (`arch_*`) | Notes |
|---|---:|---:|---|
| Open Strait (Sea Baseline) | `413.9` · `75.9 FPS` | `411.0` · `74.3 FPS` | Sea baseline |
| Gibraltar Old Town (`150 m` AGL) | `321.7` · `46.0 FPS` | **`330.0`** · `45.7 FPS` | `+8.3 FPS` at PvP VD (`7,628` overlapping trees removed) |
| Gibraltar Ground (`15 m` Clutter) | `303.3` · `50.0 FPS` | `291.8` · `48.8 FPS` | Full `ShadowVolume 0` + `View Geometry` active |
| La Línea Dense Urban (`120 m` AGL) | `404.8` · `51.2 FPS` | `310.9` · `47.6 FPS` | `~10×` more individual instances + real-time shadows; still `311 FPS` at PvP VD |
| Algeciras → Rock (`120 m` AGL) | `402.5` · `48.4 FPS` | `389.3` · `47.6 FPS` | Steady |
| Ceuta Outer Mockups (`120 m` AGL) | `402.9` · `64.6 FPS` | `348.5` · `64.5 FPS` | Steady (`0` hitches) |

- **Zero-Hitch Movement Proof on Full `49.15 km` (`16384² @ 3.0 m`, `lx = 1024`, `cell = 48.0 m`) at Ultra `TG = 2.6` (`arma3profiling_x64.exe`):** Switching `data/layers/p_*.rvmat` `TexGen0/1/2` from `uvSource = "worldPos"` to `uvSource = "tex"` (keeping `gibraltar.wrp`, `.paa`, `config.bin`, and `roads.*` byte-identical) reduced `Landscape::PrepareGroundClutter` (`lPGCl`) **`256×`** (`128.26 ms → 0.50 ms`) and `160 × tccci` / `lDGCJ` CPU time **`435×`** (`1,988.79 ms → 4.57 ms`), delivering **`0` spikes (`> 33 ms`)** across all 6 uncached corridors (`VD 3800 / OVD 2500`):
  - Hills `20 m` (`80 m/s`): **`430.0 FPS`**, `p99 5.0 ms`, `max 10.0 ms`, `0` spikes (was `304 FPS`, `max 156 ms`, `11` spikes).
  - Hills `120 m` (`80 m/s`): **`452.2 FPS`**, `p99 3.0 ms`, `max 10.0 ms`, `0` spikes (was `366 FPS`, `max 107 ms`, `10` spikes).
  - Bay Water `120 m` (`80 m/s`): **`442.9 FPS`**, `p99 3.0 ms`, `max 7.0 ms`, `0` spikes (was `366 FPS`, `max 84 ms`, `10` spikes).
  - La Línea → Gibraltar (`25 / 80 / 200 m/s`): **`278 / 318 / 325 FPS`**, `p99 8 / 5 / 5 ms`, `max 28 / 19 / 16 ms`, `0` spikes.

---

## 3. Known Open Gaps & Tracked Follow-Ups

### Minor Code & Config Findings From Forensic Audit
1. **Runway 27 north-edge coordinate (`gibraltar.toml`):** `ils_local_core = [17460.0, 9950.0]` and keyplace `"Runway 27 (Airport)"` `(18320, 9950)` currently sample `-14.04 m` (water north of the runway) live in-engine, while `y = 9750` sits on the `+7.50 m` deck — verify and shift south if needed.
2. **Cargo parallelism default (`/.cargo/config.toml`):** Currently defines only `[alias] xtask`; adding `[build] jobs = 4` would enforce bounded builds automatically on raw `cargo` invocations outside `xtask`/CI.
3. **Blender & hero slope hygiene:** `scripts/blender/import_world_24km.py` (`L110, L132`) still sets `mat.use_nodes = True` unconditionally (Blender 6.0 deprecation warning); `preview_phase3.py` left one empty A3OB temp collection; Stage-3 hero `Land_bldg_52b1fff5` (Prior Park School, on a steep Rock slope) has its downhill corner `+7.81 m` above terrain and needs a foundation skirt when Stage-3 hero P3Ds are rebuilt.
4. **Public repository licensing & protection:** [`/Cargo.toml`](/Cargo.toml) declares `license = "UNLICENSED"` with no root `LICENSE` file; `main` has no GitHub branch protection rules yet; `.gitattributes` uses plain `binary` (not LFS) for `/assets/p3d/*.p3d` — decide on Git LFS before committing large batches of authored `.p3d` files.

### Pipeline & Content Follow-Ups (See Also [`/ROADMAP.md`](/ROADMAP.md))
5. **Stage 4 Arma 3 `.p3d` Stack for Stage 3 Facades & Full Gibraltar Batch:** Build the multi-LOD `.p3d` + `model.cfg` hinged `door_N` exporter for Stage 3 meshes and scale CGAL KSR + Stage 3 from the 5-building benchmark across all `2,726` Gibraltar buildings (with Overture height fallback for `10` empty-overlap / post-imagery buildings and optional area-adaptive `lambda ≈ 0.56–0.60` for compact rowhouses).
6. **Playable 3D Tunnels & Cut-and-Cap `.p3d`s:** Export the existing 3D tunnel bores (`Kingsway`, `Dudley Ward`, `Keightley Way`, `Admiralty`) and terrain trench cut-caps from Blender into `@gibraltar` alongside OSM caves/bunkers.
7. **Outer Strait Roads:** Run `gibraltar mod roads` (when Overpass is healthy) to populate `data/source/strait_outer_roads.json` for both `@gibraltar` and `blend/gibraltar_24km.blend`. (Core + outer building-footprint tree exclusion is now active in [`/crates/gibraltar_pipeline/src/mod_build/placement.rs`](/crates/gibraltar_pipeline/src/mod_build/placement.rs).)
8. **Workstation & Workshop Polish:** Persist `GIBRALTAR_RUBIN_BIN` in local `.env`; author a custom `workshop/preview.png`; run GUI inspection of the rebuilt 1.6 GB `blend/gibraltar_24km.blend`; author custom `CfgWorlds::Lighting` and Mediterranean clutter. (`@gibraltar v0.2.0` is now published to unlisted Workshop item `3852441974` at `563.39 MB`.)
