//! GTA VI's keys in the app: the executable in the GTA VI install folder the user set unmasks the
//! bundled key snapshot, or yields a fresh one, cached masked beside the keys cache.

use std::path::PathBuf;

use or_io::container::rpf::{GtaViKeys, GTA6_EXE_ENV};
use or_title::Game;

use crate::state::prefs::{config_root, prefs_path, read_prefs};

/// GTA VI's keys from the user's snapshot, unmasked with `exe`, or the GTA VI executable `exe`; else
/// a sentence that says what to do.
pub(crate) fn load_gta6_keys_with(exe: Option<&std::path::Path>) -> Result<GtaViKeys, String> {
    said(GtaViKeys::for_install_with(config_root().as_deref(), exe))
}

/// The executable that unmasks the keys: [`GTA6_EXE_ENV`], else the one in the install folder set.
pub(crate) fn executable() -> Option<PathBuf> {
    std::env::var_os(GTA6_EXE_ENV)
        .map(PathBuf::from)
        .or_else(configured_executable)
}

/// The executable in the install folder the preferences hold for either build: the Xbox package's
/// `game_scarlett_master.exe`, the PlayStation 5 dump's `eboot.bin`.
///
/// ⚠ Read from the file and not through `load_prefs`, which would reset the base a later save merges
/// against, from a reader's thread.
fn configured_executable() -> Option<PathBuf> {
    let prefs = read_prefs(&prefs_path()?).0;
    // The active game's build first, so the keys held are those of the build the user works in.
    (prefs.active_game.into_iter())
        .chain([Game::GtaVI, Game::GtaVIPs5])
        .filter(|game| game.is_gta_vi())
        .find_map(|game| game.find_executable(prefs.game_paths.get(game)?))
}

/// The executable in the install folder the preferences hold for the build of `platform`.
pub(crate) fn executable_of(platform: or_io::Platform) -> Option<PathBuf> {
    let prefs = read_prefs(&prefs_path()?).0;
    [Game::GtaVI, Game::GtaVIPs5]
        .into_iter()
        .filter(|game| game.profile().platform() == platform)
        .find_map(|game| game.find_executable(prefs.game_paths.get(game)?))
}

fn said(found: or_io::Result<Option<GtaViKeys>>) -> Result<GtaViKeys, String> {
    match found {
        Ok(Some(keys)) => Ok(keys),
        Ok(None) => Err(no_keys()),
        Err(e) => Err(e.to_string()),
    }
}

/// Why no keys are held: no install folder is set, or the build set has no executable to read them from.
fn no_keys() -> String {
    let prefs = prefs_path().map(|file| read_prefs(&file).0);
    let install = prefs.as_ref().and_then(crate::state::gta_vi::install);
    match install {
        Some((build, folder)) if build.find_executable(folder).is_none() => tr!(
            "No GTA VI keys: the {platform} build's folder holds no executable OpenRage reads them \
             from, so they come only from a key snapshot of that build.",
            platform = build.profile().platform().label()
        ),
        _ => tr!(
            "No GTA VI keys: set the GTA VI install folder in Settings ▸ Games so its executable can unlock them."
        )
        .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_executable_that_keys_nothing_is_refused_naming_it_and_nothing_is_cached() {
        // A snapshot the environment names is the user's own and wins over any executable.
        if std::env::var_os(or_io::container::rpf::GTA6_SNAPSHOT_ENV).is_some() {
            return;
        }
        let config = tempfile::tempdir().expect("a config folder");
        let install = tempfile::tempdir().expect("an install folder");
        let exe = install.path().join(Game::GtaVI.executable_name());
        std::fs::write(&exe, b"not an executable").expect("write");
        let found = GtaViKeys::for_install_with(Some(config.path()), Some(exe.as_path()));
        let err = said(found).err().expect("it keys nothing");
        assert!(err.contains(&exe.display().to_string()), "{err}");
        let cache = or_io::container::rpf::gta6_extract::KEYS_CACHE_FILE_NAME;
        assert!(!config.path().join(cache).exists());
    }
}
