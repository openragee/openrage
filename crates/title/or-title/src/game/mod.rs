pub mod overlay_loader;
pub mod paths;
pub mod profile;
pub mod profiles;
pub mod registry;

pub use overlay_loader::{check_overlay_loader, OverlayLoaderReport, OverlayLoaders};
pub use paths::GamePaths;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use or_io::Generation;

pub use profile::{
    Brand, ContainerFamily, DlcPolicy, GameId, GameProfile, InstallLayout, Platform, StoreHints,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Game(GameId);

#[allow(non_upper_case_globals)]
impl Game {
    pub const GtaVLegacy: Game = Game("gta-v-legacy");
    pub const GtaVEnhanced: Game = Game("gta-v-enhanced");
    pub const Rdr2: Game = Game(profiles::RDR2);
    /// The Xbox Series build, which keeps the id it had as the only build.
    pub const GtaVI: Game = Game(profiles::GTA_VI);
    pub const GtaVIPs5: Game = Game("gta-vi-ps5");
}

impl Game {
    pub fn all() -> impl Iterator<Item = Game> {
        registry::all().into_iter().map(|p| Game(p.id()))
    }

    pub fn by_id(id: &str) -> Option<Game> {
        registry::by_id(id).map(|p| Game(p.id()))
    }

    pub fn profile(self) -> &'static dyn GameProfile {
        registry::by_id(self.0)
            .expect("a Game can only be built from a registered id; see game::registry")
    }

    pub fn label(self) -> &'static str {
        self.profile().label()
    }

    pub fn description(self) -> &'static str {
        self.profile().description()
    }

    pub fn title_id(self) -> &'static str {
        self.profile().title_id()
    }

    /// Whether this is a build of GTA VI, on any platform.
    pub fn is_gta_vi(self) -> bool {
        self.title_id() == profiles::GTA_VI
    }

    pub fn executable_candidates(self) -> &'static [&'static str] {
        self.profile().executable_candidates()
    }

    pub fn executable_name(self) -> &'static str {
        self.profile().executable_name()
    }

    pub fn find_executable(self, install_root: &Path) -> Option<PathBuf> {
        self.profile().find_executable(install_root)
    }

    pub fn supports_key_extraction(self) -> bool {
        self.profile().supports_key_extraction()
    }

    pub fn asset_slug(self) -> GameId {
        self.0
    }

    /// The build whose markers the folder at `root` holds; `None` where no profile claims it.
    pub fn detect_from_root(root: &Path) -> Option<Self> {
        registry::detect(root).map(|p| Game(p.id()))
    }

    pub fn loads_gen9_content(self) -> bool {
        self.profile().native_target().is_gen9()
    }

    pub fn generation(self) -> Generation {
        self.profile().native_target()
    }

    pub fn accepts_dlc_pack(self, pack_name: &str) -> bool {
        self.profile().dlc_policy().accepts(pack_name)
    }

    /// RAGE's one-letter filename prefix for this build's platform, so a stored `#td` reads as
    /// `ytd` on PC and `ztd` on an Xbox Series build.
    pub fn platform_letter(self) -> char {
        self.profile().platform().extension_letter()
    }
}

impl Serialize for Game {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.0)
    }
}

impl<'de> Deserialize<'de> for Game {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(d)?;
        let id = match raw.as_str() {
            "GtaVLegacy" => "gta-v-legacy",
            "GtaVEnhanced" => "gta-v-enhanced",
            "Rdr2" => "rdr2",
            other => other,
        };
        Game::by_id(id).ok_or_else(|| serde::de::Error::custom(format!("unknown title `{raw}`")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_edition_does_not_load_gen9() {
        assert!(!Game::GtaVLegacy.loads_gen9_content());
        assert!(Game::GtaVEnhanced.loads_gen9_content());
        assert!(!Game::Rdr2.loads_gen9_content());
    }
}
