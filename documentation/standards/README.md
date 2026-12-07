# Engineering Standards

Live engineering policies enforced mechanically by `cargo xtask check laws`:

- [`crate_boundary_rules.md`](/documentation/standards/crate_boundary_rules.md) — Workspace crate roles, allowed internal dependency DAG, and external dependency firewalls.
- [`code_and_documentation.md`](/documentation/standards/code_and_documentation.md) — Rust safety, module layout, file-length caps, centralized env config, Python scope, and doc rules.
- [`testing.md`](/documentation/standards/testing.md) — Unit/integration test layout, repo-contained temp directories, and bounded parallelism.
