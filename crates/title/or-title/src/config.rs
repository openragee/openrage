//! The directory the app and `openrage-cli` keep their state in: preferences, the keys cache, the
//! key snapshot, the shader pack and plugins.
//!
//! ⚠ One function names it, so a run redirected with `OPENRAGE_CONFIG_DIR` is redirected for the
//! app and the CLI alike. The CLI used to ask `dirs` for itself and ignored the variable in four of
//! its five places, so a CLI run meant to be contained read the owner's real preferences.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{OnceLock, PoisonError, RwLock};

/// The variable that redirects the configuration directory.
pub const CONFIG_DIR_VARIABLE: &str = "OPENRAGE_CONFIG_DIR";

fn process_override() -> &'static RwLock<Option<PathBuf>> {
    static OVERRIDE: OnceLock<RwLock<Option<PathBuf>>> = OnceLock::new();
    OVERRIDE.get_or_init(|| RwLock::new(None))
}

/// Redirect the configuration directory for this process without mutating OS environment variables.
pub fn set_config_dir_override(dir: PathBuf) {
    *process_override()
        .write()
        .unwrap_or_else(PoisonError::into_inner) = Some(dir);
}

/// The directory overriding the user's configuration directory: the in-process override if set,
/// otherwise what `OPENRAGE_CONFIG_DIR` names.
///
/// ⚠ An empty value is unset, not the current directory: PowerShell deletes a variable set to an
/// empty string, so the two have to mean the same thing on every platform.
pub fn config_dir_override() -> Option<PathBuf> {
    if let Some(dir) = process_override()
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
    {
        return Some(dir);
    }
    from_variable(std::env::var_os(CONFIG_DIR_VARIABLE))
}

fn from_variable(value: Option<OsString>) -> Option<PathBuf> {
    value.filter(|dir| !dir.is_empty()).map(PathBuf::from)
}

/// Where a real run keeps its state: `openrage` under the platform's configuration directory,
/// `%APPDATA%` on Windows, `~/.config` on Linux and `~/Library/Application Support` on macOS.
pub fn user_config_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("openrage"))
}

/// The configuration directory of this run: the override, else the user's.
pub fn config_dir() -> Option<PathBuf> {
    config_dir_override().or_else(user_config_dir)
}
