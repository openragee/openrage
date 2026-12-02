use std::path::{Path, PathBuf};

use super::gta6_modding::mod_package::inside;
use super::prefs::{Game, Prefs};

/// What a path is, as far as the edit gate is concerned.
///
/// More states than a bool: the overlay is *inside* an install and yet
/// writable, so "in an install?" alone would refuse it, and GTA VI's install is
/// refused in every mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathClass {
    /// Not in any game install. Always writable.
    Outside,
    /// Inside an install, under its `mods` directory.
    Overlay,
    /// Inside an install, and part of the game as shipped.
    ShippedGame,
    /// Inside GTA VI's install, which OpenRage writes into only when it installs a mod package.
    PackagesOnly,
}

/// ⚠ **Membership of an install, not a list of filenames.** A basename list
/// was measured and dropped: of 172 `.rpf` files in a Legacy install it matched
/// 27, missing 82 `dlc.rpf` and 4 `dlc1.rpf` under `update/x64/dlcpacks/`
/// (Enhanced: 27 of 169), and its 31 `patchday*.rpf` entries matched nothing
/// in either install. `the_guard_covers_every_archive_in_an_install` holds the
/// coverage total.
///
/// ⚠ **The overlay rule is `or-title`'s, the one the mount reads through.** A
/// second spelling of "mods" deciding what is writable could disagree with the
/// one deciding what is read, and nothing would see it.
///
/// ⚠ GTA VI's install is asked first and to the root, its `mods` folder and the
/// install's own folder included: no mode writes there.
pub fn classify(path: &Path, prefs: &Prefs) -> PathClass {
    if path.as_os_str().is_empty() {
        return PathClass::Outside;
    }
    if in_a_gta_vi_install(path, prefs) {
        return PathClass::PackagesOnly;
    }
    let Some(root) = install_root_of(path, prefs) else {
        return PathClass::Outside;
    };
    if or_title::is_under_overlay(root, path) {
        return PathClass::Overlay;
    }
    PathClass::ShippedGame
}

/// Which game's install `path` is inside: the configured one that holds it, else the one a folder above it is detected as, none where a marker there is no profile's.
pub fn game_of(path: &Path, prefs: &Prefs) -> Option<Game> {
    Game::all()
        .find(|&game| {
            (prefs.game_paths.get(game)).is_some_and(|root| path.starts_with(root.as_path()))
        })
        .or_else(|| nearest_marked_install_root(path).and_then(Game::detect_from_root))
}

/// Where the mods overlay would hold its copy of this shipped `.rpf`; `None` for anything else.
pub fn overlay_copy_target(path: &Path, prefs: &Prefs) -> Option<PathBuf> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("rpf"))
    {
        return None;
    }
    or_title::vfs::overlay_path_for(install_root_of(path, prefs)?, path)
}

/// Where the install holds what the mods overlay's copy at `path` stands in for; `None` outside the overlay.
pub fn install_original(path: &Path, prefs: &Prefs) -> Option<PathBuf> {
    or_title::vfs::install_path_for(install_root_of(path, prefs)?, path)
}

pub(super) fn install_root_of<'a>(path: &'a Path, prefs: &'a Prefs) -> Option<&'a Path> {
    configured_install_root(path, prefs).or_else(|| nearest_marked_install_root(path))
}

/// Which configured install this path is inside, if any.
fn configured_install_root<'a>(path: &Path, prefs: &'a Prefs) -> Option<&'a Path> {
    Game::all().find_map(|g| {
        prefs
            .game_paths
            .get(g)
            .map(|root| root.as_path())
            .filter(|root| path.starts_with(root))
    })
}

/// The nearest ancestor directory holding a title's install marker, if there is one.
fn nearest_marked_install_root(path: &Path) -> Option<&Path> {
    let mut cur = path;
    for _ in 0..32 {
        let parent = match cur.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => return None,
        };
        if holds_install_marker(parent) {
            return Some(parent);
        }
        cur = parent;
    }
    None
}

/// Whether `dir` is an install a title's profile claims, or holds a profile's executable or launcher.
///
/// ⚠ A console package has no executable on disk; what it carries is a marker only when a profile
/// claims it. The names are looked for in lowercase too: detection reads each as its profile spells
/// it, and a case-sensitive file system holds a lowercase copy as another file.
fn holds_install_marker(dir: &Path) -> bool {
    use or_title::game::registry;
    registry::detect(dir).is_some()
        || registry::all().into_iter().any(|title| {
            (title.executable_candidates().iter())
                .chain(title.launcher_candidates())
                .any(|name| dir.join(name.to_ascii_lowercase()).exists())
        })
}

/// Whether `path` is, or is under, an install of GTA VI: a configured one, as spelled or resolved,
/// or a folder its profile claims.
fn in_a_gta_vi_install(path: &Path, prefs: &Prefs) -> bool {
    let gta_vi = |game: Game| game.is_gta_vi() || super::gta_vi::read_by_scan(game);
    (Game::all().filter(|&game| gta_vi(game)))
        .filter_map(|game| prefs.game_paths.get(game))
        .any(|root| inside(root, path))
        || (path.ancestors()).any(|dir| Game::detect_from_root(dir).is_some_and(gta_vi))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::prefs::Prefs;

    #[test]
    fn a_launcher_marks_an_install_and_gta_vi_s_is_written_by_its_packages_alone() {
        let prefs = Prefs::default();
        let gta_v = tempfile::tempdir().expect("scratch");
        std::fs::write(gta_v.path().join("playgtav.exe"), b"").expect("launcher");
        let shipped = gta_v.path().join("x64a.rpf");
        assert_eq!(classify(&shipped, &prefs), PathClass::ShippedGame);

        let gta_vi = tempfile::tempdir().expect("scratch");
        let config = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Game configVersion=\"1\">\n  <TitleId>{}</TitleId>\n</Game>\n",
            Game::GtaVI.profile().gdk_title_id().expect("GTA VI's title id")
        );
        let marker = gta_vi.path().join(or_title::game::profile::GDK_CONFIG);
        std::fs::write(marker, config).expect("config");
        for path in [
            gta_vi.path().to_path_buf(),
            gta_vi.path().join("mods").join("a.rpf"),
        ] {
            assert_eq!(classify(&path, &prefs), PathClass::PackagesOnly, "{path:?}");
        }
    }
}
