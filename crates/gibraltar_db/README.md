# `gibraltar_db` (`storage`)

Canonical SQLite + R*-tree spatial registry (`data/gibraltar_world.db`) and binary geometry codecs. The sole crate permitted to depend on `rusqlite`.

## Contents

- `src/codec/` — Compact binary `GeometryBlob` encoder/decoder for 2D points, linestrings, polygons, and multipolygons.
- `src/registry/` — Schema migration, WAL-mode batch writers, R*-tree bbox queries, building extraction/reconstruction/facade tables, authoring assets/archetypes, scene decomposition telemetry, tree placement queries, and QA report generators.
- `src/error.rs` — Structured `DbError` (`thiserror`).
