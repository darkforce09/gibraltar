//! Pre-commit scope guardrail (`cargo xtask check commit-scope`): prevents accidental
//! multi-feature mega-commits while allowing normal single-iteration changes without friction.

use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;

pub(crate) const MAX_STAGED_FILES: usize = 12;
pub(crate) const MAX_STAGED_LINES: usize = 800;
pub(crate) const WARN_STAGED_FILES: usize = 8;
pub(crate) const WARN_STAGED_LINES: usize = 500;

const OVERRIDE_ENV: &str = "GIBRALTAR_ALLOW_LARGE_COMMIT";
const GENERATED_EXCLUDED: [&str; 2] = ["Cargo.lock", "documentation/architecture/code_map.md"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScopeVerdict {
    Empty,
    Ok,
    Warn,
    Exceeded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CommitScopeSummary {
    pub(crate) files: usize,
    pub(crate) lines: usize,
    pub(crate) generated_files: usize,
}

impl CommitScopeSummary {
    pub(crate) fn verdict(self) -> ScopeVerdict {
        if self.files == 0 && self.generated_files == 0 {
            ScopeVerdict::Empty
        } else if self.files > MAX_STAGED_FILES || self.lines > MAX_STAGED_LINES {
            ScopeVerdict::Exceeded
        } else if self.files > WARN_STAGED_FILES || self.lines > WARN_STAGED_LINES {
            ScopeVerdict::Warn
        } else {
            ScopeVerdict::Ok
        }
    }
}

pub(crate) fn evaluate_numstat(numstat: &str) -> CommitScopeSummary {
    let mut files = 0usize;
    let mut lines = 0usize;
    let mut generated_files = 0usize;

    for raw in numstat.lines() {
        let mut parts = raw.splitn(3, '\t');
        let (Some(added_s), Some(deleted_s), Some(path_s)) =
            (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let norm = path_s.trim().replace('\\', "/");
        if GENERATED_EXCLUDED.contains(&norm.as_str()) {
            generated_files += 1;
            continue;
        }
        files += 1;
        let added = added_s.trim().parse::<usize>().unwrap_or(0);
        let deleted = deleted_s.trim().parse::<usize>().unwrap_or(0);
        lines = lines.saturating_add(added).saturating_add(deleted);
    }

    CommitScopeSummary {
        files,
        lines,
        generated_files,
    }
}

pub(crate) fn check(root: &Path) -> Result<u8, String> {
    if !root.join(".git").exists() {
        return Ok(0);
    }

    let output = Command::new("git")
        .current_dir(root)
        .args(["diff", "--cached", "--numstat"])
        .output()
        .map_err(|e| format!("running `git diff --cached --numstat`: {e}"))?;
    if !output.status.success() {
        return Err("`git diff --cached --numstat` failed".to_owned());
    }

    let numstat = String::from_utf8_lossy(&output.stdout);
    let summary = evaluate_numstat(&numstat);

    if let Ok(unstaged) = Command::new("git")
        .current_dir(root)
        .args(["diff", "--name-only"])
        .output()
        && unstaged.status.success()
    {
        let n_unstaged = String::from_utf8_lossy(&unstaged.stdout)
            .lines()
            .filter(|l| !l.trim().is_empty())
            .count();
        if n_unstaged > 0 {
            println!(
                "[note]   commit-scope: {n_unstaged} unstaged tracked file(s) remain in working tree"
            );
        }
    }

    match summary.verdict() {
        ScopeVerdict::Empty => {
            println!("[ok]     commit-scope: no staged changes");
            Ok(0)
        }
        ScopeVerdict::Ok => {
            println!(
                "[ok]     commit-scope: {} file(s), {} changed line(s) (limits: <= {MAX_STAGED_FILES} files, <= {MAX_STAGED_LINES} lines)",
                summary.files, summary.lines
            );
            Ok(0)
        }
        ScopeVerdict::Warn => {
            println!(
                "[warn]   commit-scope: large iteration ({} file(s), {} changed line(s)) — keep commits scoped to one coherent iteration",
                summary.files, summary.lines
            );
            Ok(0)
        }
        ScopeVerdict::Exceeded => {
            if std::env::var_os(OVERRIDE_ENV).as_deref() == Some(OsStr::new("1")) {
                println!(
                    "[warn]   commit-scope bypassed via {OVERRIDE_ENV}=1 ({} file(s), {} changed line(s))",
                    summary.files, summary.lines
                );
                return Ok(0);
            }
            println!(
                "[failed] commit-scope: staged {} non-generated file(s) and {} changed line(s) (ceiling: <= {MAX_STAGED_FILES} files, <= {MAX_STAGED_LINES} lines)",
                summary.files, summary.lines
            );
            println!(
                "  Split unrelated iterations into separate commits so `git bisect` stays clean."
            );
            println!(
                "  For a rare unavoidable single-iteration rewrite/import, re-run with `{OVERRIDE_ENV}=1`."
            );
            Ok(1)
        }
    }
}
