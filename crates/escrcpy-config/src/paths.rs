use std::env;
use std::path::{Path, PathBuf};

use directories::BaseDirs;
use serde::{Deserialize, Serialize};

use crate::{ConfigError, Result};

pub const PORTABLE_SENTINEL: &str = ".portable";
pub const APP_DIR_NAME: &str = "escrcpy-rs";
pub const ENV_RUNTIME_DIR: &str = "ESCRCPY_RUNTIME_DIR";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StorageMode {
    Portable,
    Installed,
}

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub mode: StorageMode,
    pub exe_dir: PathBuf,
    pub data_dir: PathBuf,
    pub config_file: PathBuf,
    pub logs_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub keymaps_dir: PathBuf,
    pub workflows_dir: PathBuf,
    pub runtime_dir: PathBuf,
}

impl AppPaths {
    /// Resolves application storage and runtime paths based on the current executable
    /// location and OS user directories.
    pub fn resolve() -> Result<Self> {
        let exe_path = env::current_exe().map_err(ConfigError::Io)?;
        let exe_dir = exe_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let app_data_dir = default_installed_data_dir();
        Ok(Self::resolve_with(exe_dir, app_data_dir))
    }

    /// Deterministic path resolution for testing and explicit overrides.
    pub fn resolve_with(exe_dir: PathBuf, app_data_dir: Option<PathBuf>) -> Self {
        let portable_marker = exe_dir.join(PORTABLE_SENTINEL);
        let (mode, data_dir) = if portable_marker.exists() {
            (StorageMode::Portable, exe_dir.join("data"))
        } else {
            let installed = app_data_dir
                .or_else(default_installed_data_dir)
                .unwrap_or_else(|| exe_dir.join("data"));
            (StorageMode::Installed, installed)
        };

        let runtime_dir = resolve_runtime_dir(&exe_dir);

        Self {
            mode,
            exe_dir,
            config_file: data_dir.join("config.json"),
            logs_dir: data_dir.join("logs"),
            cache_dir: data_dir.join("cache"),
            keymaps_dir: data_dir.join("keymaps"),
            workflows_dir: data_dir.join("workflows"),
            data_dir,
            runtime_dir,
        }
    }

    /// Ensures all writable application data directories exist.
    pub fn ensure_dirs(&self) -> Result<()> {
        for dir in [
            &self.data_dir,
            &self.logs_dir,
            &self.cache_dir,
            &self.keymaps_dir,
            &self.workflows_dir,
        ] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    /// Resolves the `adb` binary path according to SPEC §2 priority:
    /// 1. User override directory
    /// 2. `ESCRCPY_RUNTIME_DIR/scrcpy/`
    /// 3. `<exe_dir>/runtime/scrcpy/` (or `<exe_dir>/` flat fallback)
    /// 4. Workspace-root `runtime/scrcpy/` fallback
    /// 5. System `PATH`
    pub fn resolve_adb_bin(&self, override_dir: Option<&Path>) -> Option<PathBuf> {
        let names = if cfg!(windows) {
            &["adb.exe", "adb"][..]
        } else {
            &["adb", "adb.exe"][..]
        };
        self.resolve_tool_bin(override_dir, "scrcpy", names)
    }

    /// Resolves the `scrcpy` binary path according to SPEC §2 priority.
    pub fn resolve_scrcpy_bin(&self, override_dir: Option<&Path>) -> Option<PathBuf> {
        let names = if cfg!(windows) {
            &["scrcpy.exe", "scrcpy"][..]
        } else {
            &["scrcpy", "scrcpy.exe"][..]
        };
        self.resolve_tool_bin(override_dir, "scrcpy", names)
    }

    /// Resolves the bundled `scrcpy-server` JAR/file according to SPEC §2 priority.
    pub fn resolve_scrcpy_server(&self, override_dir: Option<&Path>) -> Option<PathBuf> {
        let names = &["scrcpy-server", "scrcpy-server-v5.0.1"][..];
        if let Some(dir) = override_dir
            && let Some(found) = find_first_existing(dir, names)
        {
            return Some(found);
        }
        for base in self.runtime_search_bases() {
            if let Some(found) = find_first_existing(&base.join("scrcpy"), names) {
                return Some(found);
            }
            if let Some(found) = find_first_existing(&base, names) {
                return Some(found);
            }
        }
        find_first_existing(&self.exe_dir, names)
    }

    /// Resolves the `gnirehtet` binary path according to SPEC §2 priority.
    pub fn resolve_gnirehtet_bin(&self, override_dir: Option<&Path>) -> Option<PathBuf> {
        let names = if cfg!(windows) {
            &["gnirehtet.exe", "gnirehtet"][..]
        } else {
            &["gnirehtet", "gnirehtet.exe"][..]
        };
        self.resolve_tool_bin(override_dir, "gnirehtet", names)
    }

    /// Resolves `gnirehtet.apk` according to SPEC §2 priority.
    pub fn resolve_gnirehtet_apk(&self, override_dir: Option<&Path>) -> Option<PathBuf> {
        let names = &["gnirehtet.apk"][..];
        if let Some(dir) = override_dir
            && let Some(found) = find_first_existing(dir, names)
        {
            return Some(found);
        }
        for base in self.runtime_search_bases() {
            if let Some(found) = find_first_existing(&base.join("gnirehtet"), names) {
                return Some(found);
            }
            if let Some(found) = find_first_existing(&base, names) {
                return Some(found);
            }
        }
        find_first_existing(&self.exe_dir, names)
    }

    fn resolve_tool_bin(
        &self,
        override_dir: Option<&Path>,
        runtime_subdir: &str,
        names: &[&str],
    ) -> Option<PathBuf> {
        // 1. User override directory (or direct file path)
        if let Some(override_path) = override_dir {
            if override_path.is_file() {
                return Some(override_path.to_path_buf());
            }
            if let Some(found) = find_first_existing(override_path, names) {
                return Some(found);
            }
        }

        // 2..4. ESCRCPY_RUNTIME_DIR, <exe_dir>/runtime, workspace-root runtime
        for base in self.runtime_search_bases() {
            if let Some(found) = find_first_existing(&base.join(runtime_subdir), names) {
                return Some(found);
            }
        }

        // Flat fallback beside executable
        if let Some(found) = find_first_existing(&self.exe_dir, names) {
            return Some(found);
        }

        // 5. System PATH
        find_in_path(names)
    }

    fn runtime_search_bases(&self) -> Vec<PathBuf> {
        let mut bases = Vec::new();
        if let Ok(env_dir) = env::var(ENV_RUNTIME_DIR) {
            let trimmed = env_dir.trim();
            if !trimmed.is_empty() {
                bases.push(PathBuf::from(trimmed));
            }
        }
        let exe_runtime = self.exe_dir.join("runtime");
        bases.push(exe_runtime.clone());
        if self.runtime_dir != exe_runtime {
            bases.push(self.runtime_dir.clone());
        }
        if let Some(ws_runtime) = find_workspace_runtime_dir(&self.exe_dir)
            && !bases.contains(&ws_runtime)
        {
            bases.push(ws_runtime);
        }
        bases
    }
}

fn default_installed_data_dir() -> Option<PathBuf> {
    BaseDirs::new().map(|b| b.config_dir().join(APP_DIR_NAME))
}

fn resolve_runtime_dir(exe_dir: &Path) -> PathBuf {
    if let Ok(env_dir) = env::var(ENV_RUNTIME_DIR) {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    let exe_runtime = exe_dir.join("runtime");
    if exe_runtime.exists() {
        return exe_runtime;
    }
    if let Some(ws_runtime) = find_workspace_runtime_dir(exe_dir) {
        return ws_runtime;
    }
    exe_runtime
}

fn find_workspace_runtime_dir(start_dir: &Path) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    candidates.push(start_dir.to_path_buf());
    if let Ok(cwd) = env::current_dir() {
        candidates.push(cwd);
    }

    for origin in candidates {
        let mut cur = Some(origin.as_path());
        while let Some(dir) = cur {
            let runtime = dir.join("runtime");
            if runtime.is_dir() && dir.join("Cargo.toml").is_file() {
                return Some(runtime);
            }
            cur = dir.parent();
        }
    }
    None
}

fn find_first_existing(dir: &Path, names: &[&str]) -> Option<PathBuf> {
    for name in names {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn find_in_path(names: &[&str]) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        if let Some(found) = find_first_existing(&dir, names) {
            return Some(found);
        }
    }
    None
}
