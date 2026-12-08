---
name: github-release-and-ci
description: >-
  Audit git history for secrets, local paths, and oversized blobs, push changes
  to the public darkforce09/gibraltar GitHub repository, manage collaborators,
  and verify cross-platform GitHub Actions CI (ubuntu-24.04 and windows-2022).
  Use before pushing to GitHub, inviting collaborators, onboarding contributors,
  or troubleshooting CI runs.
---

# GitHub Repository Hygiene, Publishing & CI Verification

Canonical remote: `https://github.com/darkforce09/gibraltar` (`PUBLIC`, default branch `main`, GitHub CLI authenticated as `darkforce09`).

## 1. Pre-Push Audit & Verification Checklist

Run before pushing sensitive or large changes to `origin/main`:

```bash
# 1. Confirm git state and gh CLI scopes (MUST include both 'repo' and 'workflow')
git status --short --branch && git remote -v
gh auth status

# 2. Verify .env was never committed anywhere in history
git log --all --full-history -- .env

# 3. Check top largest blobs across history and total .git size
git rev-list --objects --all \
  | git cat-file --batch-check='%(objecttype) %(objectname) %(objectsize) %(rest)' \
  | awk '$1=="blob" {print $3, $4}' | sort -rn | head -n 15
du -sh .git

# 4. Scan tracked files (excluding Cargo.lock) for secrets or hardcoded home paths
git grep -n -i -E "(gho_|ghp_|AKIA|BEGIN (RSA|OPENSSH|EC) PRIVATE KEY|api_key\s*=\s*['\"][^'\"]{8}|/home/[A-Za-z0-9._-]+|/var/home/[A-Za-z0-9._-]+)" -- ':!Cargo.lock' || echo "Clean"

# 5. Run full local quality gate (must exit 0)
CARGO_BUILD_JOBS=4 RUST_TEST_THREADS=4 cargo xtask check all
```

## 2. Push & Mandatory CI Completion Verification

**Never stop at "workflow triggered"** — always verify both matrix legs (`ubuntu-24.04` and `windows-2022`) pass green:

```bash
git push origin main
gh run list --repo darkforce09/gibraltar --limit 3
gh run watch --repo darkforce09/gibraltar
# If a job fails, inspect failed logs directly:
gh run view <run-id> --repo darkforce09/gibraltar --log-failed
```

### Difference Between Local Hook, Local Gate & GitHub Actions CI
- **`.git/hooks/pre-commit`** (`cargo xtask install-hooks`): Fast checks only (`commit-scope` → `fmt` → `laws` → `code-map`). Commit every verified iteration cleanly (`<= 12` non-generated files / `<= 800` changed lines) rather than bundling multiple features into one dump.
- **`cargo xtask check all`**: Full local gate (`fmt` → `clippy` → `test` → `laws` → `code-map`).
- **`.github/workflows/ci.yml`** (`ubuntu-24.04` + `windows-2022`, Rust `1.100.0`): Fail-fast static order (`fmt` → `laws` → `code-map` → `clippy` → `test`), bounded to `CARGO_BUILD_JOBS=4 RUST_TEST_THREADS=4`.

## 3. Collaborator Management & Onboarding

On personal GitHub repositories, collaborator invitations require explicit invitee acceptance and map `permission=push` to `"write"`:

```bash
# Verify GitHub login exists before inviting
gh api users/<username> --jq '{login: .login, name: .name, html_url: .html_url}'

# Send write-access invitation
gh api --method PUT /repos/darkforce09/gibraltar/collaborators/<username> \
  -f permission=push \
  --jq '{id: .id, invitee: .invitee.login, permissions: .permissions, html_url: .html_url}'

# Check pending invitations
gh api /repos/darkforce09/gibraltar/invitations \
  --jq '.[] | {invitee: .invitee.login, permissions: .permissions, html_url: .html_url}'
```

Share `https://github.com/darkforce09/gibraltar/invitations` with the invitee so they can accept.

## 4. Known Git & GitHub Pitfalls

- **Missing `workflow` OAuth scope**: Pushing any change to `.github/workflows/*.yml` fails with HTTP 403 unless `gh auth status` includes `'workflow'`. Fix with `gh auth refresh -s workflow`.
- **Plain `binary` vs. Git LFS for `/assets/p3d/`**: `.gitattributes` marks `*.p3d` and other binaries as plain `binary` (not `filter=lfs`). Revisit enabling Git LFS before committing large batches of authored `.p3d` files under `/assets/p3d/`.
- **Cross-platform line endings**: `.gitattributes` enforces `* text=auto eol=lf`; `CLAUDE.md` and `GEMINI.md` are plain `@AGENTS.md` pointer files (not symlinks) for Windows compatibility.
- **License notice**: Workspace `Cargo.toml` currently declares `license = "UNLICENSED"` with no root `LICENSE` file (all rights reserved despite public visibility). Confirm before accepting external open-source PRs.

## 5. Reference Pointers

- Testing & CI runbook: `documentation/runbooks/testing_and_ci.md`
- GitHub workflow definition: `.github/workflows/ci.yml`
