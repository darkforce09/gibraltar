//! Zero-dependency Cargo manifest parser for reading workspace members, roles, and dependencies.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub(crate) struct Member {
    pub name: String,
    pub dir: PathBuf,
    pub manifest: PathBuf,
    pub role: Option<String>,
    pub description: Option<String>,
    pub raw_toml: String,
    pub deps: Vec<String>,
    pub dev_deps: Vec<String>,
}

/// Discovers all workspace member crates from the root `Cargo.toml` (`members = [...]`).
pub(crate) fn workspace_members(root: &Path) -> Result<Vec<Member>, String> {
    let root_manifest = root.join("Cargo.toml");
    let raw = std::fs::read_to_string(&root_manifest)
        .map_err(|e| format!("reading `{}`: {e}", root_manifest.display()))?;

    let patterns = parse_workspace_member_patterns(&raw)?;
    let mut dirs = Vec::new();
    for pat in patterns {
        if let Some(prefix) = pat.strip_suffix("/*") {
            let parent = root.join(prefix);
            if let Ok(rd) = std::fs::read_dir(&parent) {
                let mut sub: Vec<PathBuf> = rd
                    .filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| p.is_dir() && p.join("Cargo.toml").is_file())
                    .collect();
                sub.sort();
                dirs.extend(sub);
            }
        } else {
            let candidate = root.join(&pat);
            if candidate.join("Cargo.toml").is_file() {
                dirs.push(candidate);
            }
        }
    }

    let mut out = Vec::with_capacity(dirs.len());
    for dir in dirs {
        out.push(parse_member_manifest(&dir)?);
    }
    out.sort_by(|a, b| a.dir.cmp(&b.dir));
    Ok(out)
}

fn parse_workspace_member_patterns(raw: &str) -> Result<Vec<String>, String> {
    let mut in_workspace = false;
    let mut in_members = false;
    let mut buf = String::new();

    for line in raw.lines() {
        let trimmed = strip_comment(line).trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_workspace = trimmed == "[workspace]";
            in_members = false;
            continue;
        }
        if !in_workspace {
            continue;
        }
        if !in_members && let Some(rest) = trimmed.strip_prefix("members") {
            let rest = rest.trim();
            if let Some(after_eq) = rest.strip_prefix('=') {
                in_members = true;
                buf.push_str(after_eq);
                if after_eq.contains(']') {
                    break;
                }
            }
        } else if in_members {
            buf.push(' ');
            buf.push_str(trimmed);
            if trimmed.contains(']') {
                break;
            }
        }
    }

    let mut patterns = Vec::new();
    let mut chars = buf.chars();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            let mut s = String::new();
            for inner in chars.by_ref() {
                if inner == '"' {
                    break;
                }
                s.push(inner);
            }
            if !s.is_empty() {
                patterns.push(s);
            }
        }
    }

    if patterns.is_empty() {
        return Err("could not parse `[workspace] members` in Cargo.toml".to_owned());
    }
    Ok(patterns)
}

fn parse_member_manifest(dir: &Path) -> Result<Member, String> {
    let manifest = dir.join("Cargo.toml");
    let raw_toml = std::fs::read_to_string(&manifest)
        .map_err(|e| format!("reading `{}`: {e}", manifest.display()))?;

    let mut section = String::new();
    let mut name = None;
    let mut role = None;
    let mut description = None;
    let mut deps = Vec::new();
    let mut dev_deps = Vec::new();

    for line in raw_toml.lines() {
        let trimmed = strip_comment(line).trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            section = trimmed[1..trimmed.len() - 1].trim().to_owned();
            continue;
        }
        let Some((key_raw, val_raw)) = trimmed.split_once('=') else {
            continue;
        };
        let key = key_raw.trim();
        let val = val_raw.trim();
        match section.as_str() {
            "package" => {
                if key == "name" {
                    name = unquote(val);
                } else if key == "description" {
                    description = unquote(val);
                }
            }
            "package.metadata.boundary" => {
                if key == "role" {
                    role = unquote(val);
                }
            }
            "dependencies" => {
                deps.push(key.to_owned());
            }
            "dev-dependencies" => {
                dev_deps.push(key.to_owned());
            }
            _ => {}
        }
    }

    let name = name.ok_or_else(|| format!("missing `package.name` in `{}`", manifest.display()))?;
    Ok(Member {
        name,
        dir: dir.to_path_buf(),
        manifest,
        role,
        description,
        raw_toml,
        deps,
        dev_deps,
    })
}

fn strip_comment(line: &str) -> &str {
    let mut in_str = false;
    for (idx, ch) in line.char_indices() {
        if ch == '"' {
            in_str = !in_str;
        } else if ch == '#' && !in_str {
            return &line[..idx];
        }
    }
    line
}

fn unquote(val: &str) -> Option<String> {
    let trimmed = val.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        Some(trimmed[1..trimmed.len() - 1].to_owned())
    } else {
        None
    }
}
