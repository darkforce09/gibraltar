//! Git pre-commit hook installer (`cargo xtask install-hooks`).

use std::path::Path;

const PRE_COMMIT_SCRIPT: &str = "#!/usr/bin/env sh
set -eu
CARGO_BUILD_JOBS=4 cargo xtask check commit-scope
CARGO_BUILD_JOBS=4 cargo xtask check fmt
CARGO_BUILD_JOBS=4 cargo xtask check laws
CARGO_BUILD_JOBS=4 cargo xtask check code-map
";

pub(crate) fn install(root: &Path) -> Result<u8, String> {
    let hooks_dir = root.join(".git").join("hooks");
    if !hooks_dir.is_dir() {
        return Err(format!(
            "git hooks directory not found at `{}`",
            hooks_dir.display()
        ));
    }
    let hook_path = hooks_dir.join("pre-commit");
    std::fs::write(&hook_path, PRE_COMMIT_SCRIPT)
        .map_err(|e| format!("writing `{}`: {e}", hook_path.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&hook_path, perms)
            .map_err(|e| format!("chmod +x `{}`: {e}", hook_path.display()))?;
    }

    println!("installed pre-commit hook at {}", hook_path.display());
    Ok(0)
}
