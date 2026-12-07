//! Law `dependency-firewalls`: enforces banned dependencies and role-scoped external crates.

use std::path::Path;

use crate::laws::{Finding, members, relative};

pub(crate) const LAW: &str = "dependency-firewalls";

const BANNED_WORKSPACE_WIDE: [&str; 4] = ["anyhow", "memmap2", "rkyv", "redb"];
const REPO_TOOL_ALLOWED_DEPS: [&str; 2] = ["regex", "walkdir"];
const REPO_TOOL_ALLOWED_DEV_DEPS: [&str; 1] = ["tempfile"];

fn allowed_roles_for_external(dep: &str) -> Option<&'static [&'static str]> {
    match dep {
        "rusqlite" => Some(&["storage"]),
        "reqwest" => Some(&["io"]),
        "bevy_ecs" => Some(&["foundation", "pipeline"]),
        "clap" => Some(&["app"]),
        "image" => Some(&["domain", "arma"]),
        "dotenvy" => Some(&["foundation"]),
        _ => None,
    }
}

pub(crate) fn check(root: &Path) -> Vec<Finding> {
    let list = match members(root, LAW) {
        Ok(m) => m,
        Err(f) => return f,
    };

    let mut findings = Vec::new();
    for m in &list {
        let rel = relative(root, &m.manifest);
        let role = m.role.as_deref().unwrap_or("");

        for dep in m.deps.iter().chain(m.dev_deps.iter()) {
            if BANNED_WORKSPACE_WIDE.contains(&dep.as_str()) {
                findings.push(Finding::new(
                    LAW,
                    rel.clone(),
                    None,
                    format!("banned dependency `{dep}` is not permitted in this workspace"),
                ));
            }
            if let Some(allowed) = allowed_roles_for_external(dep)
                && !allowed.contains(&role)
            {
                findings.push(Finding::new(
                    LAW,
                    rel.clone(),
                    None,
                    format!(
                        "dependency `{dep}` is restricted to roles [{}], not `{role}`",
                        allowed.join(", ")
                    ),
                ));
            }
        }

        if role == "repo-tool" {
            for dep in &m.deps {
                if !REPO_TOOL_ALLOWED_DEPS.contains(&dep.as_str()) {
                    findings.push(Finding::new(
                        LAW,
                        rel.clone(),
                        None,
                        format!(
                            "`repo-tool` may only depend on [{}], found `{dep}`",
                            REPO_TOOL_ALLOWED_DEPS.join(", ")
                        ),
                    ));
                }
            }
            for dep in &m.dev_deps {
                if !REPO_TOOL_ALLOWED_DEV_DEPS.contains(&dep.as_str()) {
                    findings.push(Finding::new(
                        LAW,
                        rel.clone(),
                        None,
                        format!(
                            "`repo-tool` dev-dependencies may only contain [{}], found `{dep}`",
                            REPO_TOOL_ALLOWED_DEV_DEPS.join(", ")
                        ),
                    ));
                }
            }
        }
    }

    findings
}
