//! Centralized process environment and `.env` loader (the sole module allowed to call `std::env::var`).

use std::fmt;
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Resource;

use crate::error::{CoreError, CoreResult};

/// Redacted secret wrapper so API tokens never appear in debug logs.
#[derive(Clone)]
pub struct SecretString(String);

impl SecretString {
    pub fn new(value: String) -> Self {
        Self(value)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretString([REDACTED])")
    }
}

/// Machine-local environment configuration loaded from `.env` and process environment.
#[derive(Debug, Clone, Resource)]
pub struct EnvConfig {
    pub cesium_ion_token: Option<SecretString>,
    pub rubin_bin: Option<PathBuf>,
    pub hemtt_bin: Option<PathBuf>,
    pub armake2_bin: Option<PathBuf>,
    pub blender_bin: Option<PathBuf>,
    pub blender_scripts_modules: Option<PathBuf>,
    pub cgal_ksr_bin: Option<PathBuf>,
    pub arma3_dir: Option<PathBuf>,
    pub wine64_bin: Option<PathBuf>,
    pub wine_prefix: Option<PathBuf>,
    pub binarize_exe: Option<PathBuf>,
}

impl EnvConfig {
    /// Loads optional machine-local settings from `<root>/.env` and process environment.
    pub fn load_optional_from_workspace(root: &Path) -> Self {
        let env_file = root.join(".env");
        if env_file.is_file() {
            let _ = dotenvy::from_path(&env_file);
        } else {
            let _ = dotenvy::dotenv();
        }

        Self {
            cesium_ion_token: read_non_empty("CESIUM_ION_TOKEN").map(SecretString::new),
            rubin_bin: read_path("GIBRALTAR_RUBIN_BIN"),
            hemtt_bin: read_path("GIBRALTAR_HEMTT_BIN"),
            armake2_bin: read_path("GIBRALTAR_ARMAKE2_BIN"),
            blender_bin: read_path("GIBRALTAR_BLENDER_BIN"),
            blender_scripts_modules: read_path("GIBRALTAR_BLENDER_MODULES"),
            cgal_ksr_bin: read_path("GIBRALTAR_CGAL_KSR_BIN"),
            arma3_dir: read_path("GIBRALTAR_ARMA3_DIR"),
            wine64_bin: read_path("GIBRALTAR_WINE64_BIN"),
            wine_prefix: read_path("GIBRALTAR_WINE_PREFIX"),
            binarize_exe: read_path("GIBRALTAR_BINARIZE_EXE"),
        }
    }

    /// Loads environment configuration and requires `CESIUM_ION_TOKEN` to be set.
    pub fn load_from_workspace(root: &Path) -> CoreResult<Self> {
        let cfg = Self::load_optional_from_workspace(root);
        let _ = cfg.require_cesium_token()?;
        Ok(cfg)
    }

    /// Returns the Cesium ion API token or a structured missing-env error.
    pub fn require_cesium_token(&self) -> CoreResult<&SecretString> {
        self.cesium_ion_token
            .as_ref()
            .ok_or(CoreError::MissingEnvVar {
                name: "CESIUM_ION_TOKEN",
            })
    }

    /// Resolves an external executable override or falls back to a default command name on `PATH`.
    pub fn resolve_tool(override_path: Option<&PathBuf>, fallback_name: &str) -> PathBuf {
        override_path
            .cloned()
            .unwrap_or_else(|| PathBuf::from(fallback_name))
    }

    pub fn rubin_cmd(&self) -> PathBuf {
        Self::resolve_tool(self.rubin_bin.as_ref(), "rubin")
    }

    pub fn hemtt_cmd(&self) -> PathBuf {
        Self::resolve_tool(self.hemtt_bin.as_ref(), "hemtt")
    }

    pub fn armake2_cmd(&self) -> PathBuf {
        Self::resolve_tool(self.armake2_bin.as_ref(), "armake2")
    }

    pub fn blender_cmd(&self) -> PathBuf {
        Self::resolve_tool(self.blender_bin.as_ref(), "blender")
    }

    pub fn cgal_ksr_cmd(&self, default_path: &Path) -> PathBuf {
        self.cgal_ksr_bin
            .clone()
            .unwrap_or_else(|| default_path.to_path_buf())
    }
}

fn read_non_empty(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn read_path(name: &str) -> Option<PathBuf> {
    read_non_empty(name).map(PathBuf::from)
}
