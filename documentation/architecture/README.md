# Architecture

System design and living structural reference for the Gibraltar Arma 3 pipeline:

- [`workspace_layout.md`](/documentation/architecture/workspace_layout.md) — Top-level repository zones, data/build/scratch boundaries, and crate dependency DAG.
- [`pipeline_architecture.md`](/documentation/architecture/pipeline_architecture.md) — End-to-end data flow from 24.58 km core ingestion through 49.15 km `@gibraltar` Arma 3 PBO output.
- [`code_map.md`](/documentation/architecture/code_map.md) — Auto-generated index of every Rust crate and module (updated via `cargo xtask code-map`).
