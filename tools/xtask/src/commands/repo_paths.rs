//! Repository root discovery anchored by `.repository_root`.

use std::path::PathBuf;

/// Walks upwards from the current working directory to locate `.repository_root`.
pub(crate) fn root() -> Result<PathBuf, String> {
    let cwd = std::env::current_dir().map_err(|e| format!("reading current dir: {e}"))?;
    let mut cursor = Some(cwd.as_path());
    while let Some(dir) = cursor {
        if dir.join(".repository_root").is_file() {
            return Ok(dir.to_path_buf());
        }
        cursor = dir.parent();
    }
    Err(format!(
        "could not locate `.repository_root` above `{}`",
        cwd.display()
    ))
}
