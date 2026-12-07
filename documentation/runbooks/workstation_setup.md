**Status:** live

# Workstation Setup Runbook

## 1. Required Toolchain

- **Rust**: `1.100.0` (pinned by `rust-version` in [`/Cargo.toml`](/Cargo.toml)) with `rustfmt` and `clippy`.
- **C++20 / CGAL 6.2** (only required for `gibraltar buildings reconstruct`): `cmake`, `ninja`, `g++`, `CGAL >= 6.2`, `Eigen3`, `Boost`, `GMP`, `MPFR`.
- **Arma 3 Build Tools** (only required for `gibraltar mod layers|pack|build|bench-wrp`):
  - `hemtt` (`.png` → `.paa` conversion)
  - `rubin` (`ru_bin` — MLOD → ODOL v75 `.p3d`, `-texheader`, `8WVR` → `OPRW v25`)
  - `armake2` (`rapify` configs/RVMATs and `pack` PBOs)
- **Blender 5.x + Arma3ObjectBuilder** (only required for `gibraltar blender ...`).

## 2. Configure `.env`

Copy [`/.env.example`](/.env.example) to `.env` and populate your machine-local values (`.env` is gitignored and read solely by [`/crates/gibraltar_core/src/config/env.rs`](/crates/gibraltar_core/src/config/env.rs)):

```bash
cp .env.example .env
```

Key variables:
- `CESIUM_ION_TOKEN` — required for `gibraltar tiles inspect|fetch`.
- `GIBRALTAR_RUBIN_BIN`, `GIBRALTAR_HEMTT_BIN`, `GIBRALTAR_ARMAKE2_BIN`, `GIBRALTAR_BLENDER_BIN`, `GIBRALTAR_CGAL_KSR_BIN` — optional overrides if executables are not on `PATH` (or default `native/cgal_ksr/build/cgal_ksr`).
- `GIBRALTAR_BLENDER_MODULES` — optional `PYTHONPATH` to Blender's script modules directory.
- `GIBRALTAR_ARMA3_DIR` — optional Arma 3 install directory used by `--link-arma3`.

## 3. Build Native CGAL 6.2 KSR Worker

```bash
cmake -S native/cgal_ksr -B native/cgal_ksr/build -G Ninja
cmake --build native/cgal_ksr/build -j4
./native/cgal_ksr/build/cgal_ksr --help
```

## 4. Install Git Pre-Commit Hook & Verify

```bash
CARGO_BUILD_JOBS=4 cargo xtask install-hooks
CARGO_BUILD_JOBS=4 RUST_TEST_THREADS=4 cargo xtask check all
```
