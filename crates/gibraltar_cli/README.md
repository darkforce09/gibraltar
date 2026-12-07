# `gibraltar_cli` (`app`)

Thin `clap` CLI binary (`gibraltar`) exposing all pipeline stages, SQLite inspection/registration commands, Arma 3 mod builds, WRP benchmarks, and Blender task launchers.

## Command Groups

- `gibraltar data` — Base 24.58 km dataset acquisition (`fetch-24km`)
- `gibraltar tiles` — Phase 1 Google 3D Tiles (`inspect`, `fetch`, `merge`, `verify`)
- `gibraltar entities` — Phase 2 GERS registry (`ingest`, `conflate`, `report`)
- `gibraltar buildings` — Phase 3 buildings (`clip`, `reconstruct`, `facades`, `inspect`)
- `gibraltar assets` — Authored P3D & archetype registration (`register`, `archetype-add`, `assign-archetype`, `list`)
- `gibraltar scene` — Phase 3 scene decomposition (`decompose`, `report`)
- `gibraltar mod` — 49.15 km mod build & benchmark (`build`, `dem-49km`, `layers`, `roads`, `configs`, `wrp`, `pack`, `bench-wrp`)
- `gibraltar blender` — Parameterized Blender workflows (`export-p3ds`, `author-building`, `import-world`, `import-tiles`, `preview-phase3`, `compare-ksr`, `compare-facades`)
