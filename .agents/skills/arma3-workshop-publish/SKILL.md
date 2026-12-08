---
name: arma3-workshop-publish
description: >-
  Stage, sign, dry-run validate, and publish or update the @gibraltar Arma 3
  mod on Steam Workshop (item 3852441974, unlisted) via gibraltar mod
  publish-prep, gibraltar mod publish, and HEMTT 1.24.0. Use whenever releasing
  a new @gibraltar version, updating Workshop metadata/changelogs, or debugging
  HEMTT publish or PBO signing issues.
---

# Arma 3 Steam Workshop Publishing (`hemtt`)

`@gibraltar` uses a **hybrid native Linux pipeline**: `rubin` + `armake2` perform binarization and rapification, while `hemtt` (`1.24.0`) handles PBO staging, `.bikey`/`.bisign` signing, BBCode conversion, and Steam Workshop upload (`https://steamcommunity.com/sharedfiles/filedetails/?id=3852441974`, visibility `unlisted`).

## 1. Standard Release & Update Workflow

1. **Bump version & release notes** before staging:
   - Update `[workshop].version` in `gibraltar.toml` (e.g., `"0.1.0"` → `"0.2.0"`).
   - Add a matching Keep a Changelog section `## [0.2.0]` in `workshop/CHANGELOG.md`.
   - Update `workshop/DESCRIPTION.md` if features changed, and optionally place a custom `workshop/preview.png` (falls back to `build/src/gibraltar/data/picturemap_ca.png`).
2. **Rebuild & pack fresh binarized addons**:
   ```bash
   CARGO_BUILD_JOBS=4 cargo build --locked --release -p gibraltar_cli
   ./target/release/gibraltar mod configs
   ./target/release/gibraltar mod wrp
   ./target/release/gibraltar mod pack --force
   ```
3. **Dry-run stage, sign & validate (no Steam client required)**:
   ```bash
   ./target/release/gibraltar mod publish-prep
   ```
   This stages `build/hemtt_workshop/` via zero-copy hardlinks (`link_or_copy_tree`), generates `.hemtt/project.toml`, signs all PBOs (`keys/gibraltar_<version>.bikey` + `addons/*.bisign`), and runs `hemtt publish --no-bin --no-rap --no-archive --dry-run`.
4. **Verify packed PBO prefixes & checksums**:
   ```bash
   ls -lh build/hemtt_workshop/.hemttout/release/addons/ build/hemtt_workshop/.hemttout/release/keys/
   hemtt utils pbo inspect build/hemtt_workshop/.hemttout/release/addons/gibraltar_gibraltar.pbo
   hemtt utils pbo inspect build/hemtt_workshop/.hemttout/release/addons/gibraltar_gibraltar_assets.pbo
   ```
   Confirm exact prefixes `gibraltar` and `gibraltar_assets` (NOT `gibraltar\addons\...`) and valid SHA1 checksums.
5. **Publish live to Steam Workshop** (requires a running, logged-in local Steam desktop client and accepted Steam Workshop Legal Agreement):
   ```bash
   ./target/release/gibraltar mod publish --yes
   ```
   - `workshop/meta.cpp` (`protocol = 1; publishedid = 3852441974;`) is tracked in Git and copied into `build/hemtt_workshop/meta.cpp` so HEMTT updates the existing unlisted Workshop item directly.
   - If `meta.cpp` changes, `run_hemtt_publish` automatically copies it back to `workshop/meta.cpp`.

## 2. Critical `hemtt 1.24.0` Invariants & Pitfalls

- **`[version] git_hash = 0` is mandatory in generated `.hemtt/project.toml`**:
  - Because `build/hemtt_workshop/` sits inside a Git repo, HEMTT appends `-<8-char-sha>` (e.g., `0.1.0-b5fc1c29`), which fails Workshop preflight with `No changelog entry found for version 0.1.0-<sha>`. `crates/gibraltar_pipeline/src/mod_build/publish.rs` sets `git_hash = 0` to keep clean semver matching `workshop/CHANGELOG.md`.
- **Always pass `--no-bin --no-rap --no-archive` and `[hemtt.paa] enabled = false`**:
  - Prevents HEMTT from trying to invoke Windows `binarize.exe`, re-rapifying `armake2`-rapified files, or re-converting `.paa`/`.png` textures.
- **First-Time Item Creation Menu Blocks Even With `--yes`**:
  - In `hemtt 1.24.0`, `--yes` skips only the final confirmation prompt — if `workshop/meta.cpp` is absent (creating a brand-new Workshop item), HEMTT still displays an interactive menu (`Create a new Workshop item` / `Input existing Workshop ID` / `Cancel`). Once `workshop/meta.cpp` is tracked, subsequent updates run non-interactively.
- **Explicit `$PBOPREFIX$` Files**:
  - Staging writes `$PBOPREFIX$` (`gibraltar` and `gibraltar_assets`) inside each addon folder so Arma 3 virtual paths match `gibraltar\gibraltar.wrp` and `gibraltar_assets\...`.
- **Expected Benign Warnings (Do NOT Treat as Build Failures)**:
  - `warning[FNL]: File /addons/gibraltar/data/layers/p_XXX-YYY.rvmat is missing a newline at the end` — expected because pre-rapified binary `.rvmat`s are staged under `--no-rap`.
  - `warning[INVALID-PBOPREFIX]: Unexpected pboprefix for addon: gibraltar` — expected because we deliberately override HEMTT's default `gibraltar\addons\...` prefix; verify via `hemtt utils pbo inspect`.
- **PBO vs. P3D Inspection Tooling**:
  - `hemtt utils inspect` prints `Unsupported file type` on binarized ODOL `.p3d` files. Use `hemtt utils pbo inspect <file.pbo>` or `armake2 inspect <file.pbo>` to inspect packed PBO headers.

## 3. Reference Pointers

- Publish pipeline implementation: `crates/gibraltar_pipeline/src/mod_build/publish.rs`
- Tracked Workshop metadata: `workshop/DESCRIPTION.md`, `workshop/CHANGELOG.md`, `workshop/meta.cpp`
- Config section: `[workshop]` in `gibraltar.toml`
