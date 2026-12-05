//! The list of known titles, and lookup over it.
//!
//! ⚠ Detection order is load-bearing: a title with a looser install marker
//! asked before one with a more specific marker claims installs that are not
//! its own. An Enhanced install ships `GTA5.exe` beside `GTA5_Enhanced.exe`,
//! so Legacy asked first reads every Enhanced install as Legacy. Registered
//! titles are asked after every builtin. A GTA VI build's title id is the
//! most specific marker, so those are asked first.

use std::path::Path;
use std::sync::{OnceLock, PoisonError, RwLock};

use super::profile::GameProfile;
use super::profiles::{Gta6, Gta6Ps5, GtaVEnhanced, GtaVLegacy, Rdr2};

static BUILTIN: &[&dyn GameProfile] = &[&Gta6, &Gta6Ps5, &GtaVEnhanced, &GtaVLegacy, &Rdr2];

fn registered() -> &'static RwLock<Vec<&'static dyn GameProfile>> {
    static REGISTERED: OnceLock<RwLock<Vec<&'static dyn GameProfile>>> = OnceLock::new();
    REGISTERED.get_or_init(|| RwLock::new(Vec::new()))
}

pub fn register(profile: &'static dyn GameProfile) -> bool {
    let id = profile.id();
    if by_id(id).is_some() {
        return false;
    }
    publish_targets(profile);
    let mut list = registered().write().unwrap_or_else(PoisonError::into_inner);
    if list.iter().any(|p| p.id() == id) {
        return false;
    }
    list.push(profile);
    true
}

fn publish_targets(profile: &'static dyn GameProfile) {
    for descriptor in profile.target_labels() {
        or_io::generation::register(descriptor);
    }
}

pub fn all() -> Vec<&'static dyn GameProfile> {
    let mut out: Vec<&'static dyn GameProfile> = BUILTIN.to_vec();
    out.extend(
        registered()
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter(),
    );
    out
}

pub fn supported() -> impl Iterator<Item = &'static dyn GameProfile> {
    all().into_iter().filter(|p| p.is_supported())
}

pub fn by_id(id: &str) -> Option<&'static dyn GameProfile> {
    BUILTIN.iter().copied().find(|p| p.id() == id).or_else(|| {
        registered()
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .copied()
            .find(|p| p.id() == id)
    })
}

pub fn detect(root: &Path) -> Option<&'static dyn GameProfile> {
    all().into_iter().find(|p| p.matches_install(root))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::profile::ContainerFamily;

    /// A folder removed when the first of the pair drops, so hold it as long as the second is used.
    fn scratch(name: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let scratch = tempfile::Builder::new()
            .prefix(&format!("or-title-profile-{name}-"))
            .tempdir()
            .expect("scratch");
        let dir = scratch.path().to_path_buf();
        (scratch, dir)
    }

    fn touch(dir: &Path, name: &str) {
        std::fs::write(dir.join(name), b"").expect("touch");
    }

    #[test]
    fn or_io_already_knows_every_builtin_title_target() {
        for profile in BUILTIN {
            for descriptor in profile.target_labels() {
                assert_eq!(
                    or_io::generation::by_id(descriptor.id),
                    Some(*descriptor),
                    "{} states a target or-io's builtin list does not hold as stated",
                    profile.id()
                );
            }
        }
    }

    #[test]
    fn an_enhanced_install_is_not_mistaken_for_legacy() {
        let (_scratch, dir) = scratch("enhanced");
        touch(&dir, "GTA5_Enhanced.exe");
        touch(&dir, "GTA5.exe");

        let detected = detect(&dir).expect("should detect a title");
        assert_eq!(detected.id(), "gta-v-enhanced");
    }

    #[test]
    fn rdr2_is_browsable_but_extracts_no_gta_keys() {
        let rdr2 = by_id("rdr2").expect("rdr2");
        assert_eq!(rdr2.container(), ContainerFamily::Rpf8);
        assert!(rdr2.is_supported());
        assert!(!rdr2.supports_key_extraction());

        assert!(supported().any(|p| p.id() == "rdr2"));
        assert!(all().iter().any(|p| p.id() == "rdr2"));
    }

    #[test]
    fn gta6_profiles_are_supported_and_ps5_names_its_executable() {
        let xbox = by_id("gta-vi").expect("gta-vi");
        let ps5 = by_id("gta-vi-ps5").expect("gta-vi-ps5");
        assert!(xbox.is_supported());
        assert!(ps5.is_supported());
        assert_eq!(xbox.executable_name(), "game_scarlett_master.exe");
        assert_eq!(ps5.executable_name(), "eboot.bin");
    }
}
