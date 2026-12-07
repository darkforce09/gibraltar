//! Law `crate-tiers`: enforces directed workspace crate dependency layering by boundary role.

use std::collections::HashMap;
use std::path::Path;

use crate::laws::{Finding, members, relative};

pub(crate) const LAW: &str = "crate-tiers";

const VALID_ROLES: [&str; 8] = [
    "foundation",
    "storage",
    "domain",
    "arma",
    "io",
    "pipeline",
    "app",
    "repo-tool",
];

fn allowed_internal_roles(role: &str) -> &'static [&'static str] {
    match role {
        "foundation" | "repo-tool" => &[],
        "storage" | "domain" => &["foundation"],
        "arma" | "io" => &["foundation", "domain"],
        "pipeline" => &["foundation", "storage", "domain", "arma", "io"],
        "app" => &["foundation", "storage", "domain", "arma", "io", "pipeline"],
        _ => &[],
    }
}

pub(crate) fn check(root: &Path) -> Vec<Finding> {
    let list = match members(root, LAW) {
        Ok(m) => m,
        Err(f) => return f,
    };

    let mut findings = Vec::new();
    let mut role_by_name: HashMap<String, String> = HashMap::new();

    for m in &list {
        let rel = relative(root, &m.manifest);
        match m.role.as_deref() {
            Some(r) if VALID_ROLES.contains(&r) => {
                role_by_name.insert(m.name.clone(), r.to_owned());
            }
            Some(r) => {
                findings.push(Finding::new(
                    LAW,
                    rel,
                    None,
                    format!(
                        "unknown boundary role `{r}`; expected one of: {}",
                        VALID_ROLES.join(", ")
                    ),
                ));
            }
            None => {
                findings.push(Finding::new(
                    LAW,
                    rel,
                    None,
                    "missing `[package.metadata.boundary] role = \"...\"`",
                ));
            }
        }
    }

    for m in &list {
        let Some(role) = m.role.as_deref() else {
            continue;
        };
        let allowed = allowed_internal_roles(role);
        let rel = relative(root, &m.manifest);
        for dep in m.deps.iter().chain(m.dev_deps.iter()) {
            if let Some(dep_role) = role_by_name.get(dep)
                && !allowed.contains(&dep_role.as_str())
            {
                findings.push(Finding::new(
                    LAW,
                    rel.clone(),
                    None,
                    format!(
                        "crate `{}` (role `{role}`) may not depend on workspace crate `{dep}` (role `{dep_role}`)",
                        m.name
                    ),
                ));
            }
        }
    }

    findings
}
