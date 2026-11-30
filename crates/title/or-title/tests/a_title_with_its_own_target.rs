use or_io::generation::Generation;
use or_title::game::{registry, ContainerFamily, DlcPolicy, GameProfile, InstallLayout};
use or_title::Game;

const NEWLAND_V1: Generation = Generation::from_id("newland-v1");

#[derive(Debug, Clone, Copy, Default)]
struct Newland;

impl GameProfile for Newland {
    fn id(&self) -> &'static str {
        "newland"
    }

    fn label(&self) -> &'static str {
        "Newland"
    }

    fn description(&self) -> &'static str {
        "A title invented by a test, whose asset layouts are its own."
    }

    fn container(&self) -> ContainerFamily {
        ContainerFamily::Rpf7
    }

    fn native_target(&self) -> Generation {
        NEWLAND_V1
    }

    fn asset_targets(&self) -> &'static [Generation] {
        &[NEWLAND_V1]
    }

    fn executable_candidates(&self) -> &'static [&'static str] {
        &["Newland.exe"]
    }

    fn install_layout(&self) -> InstallLayout {
        InstallLayout {
            base_archive: "base.rpf",
            update_archive: None,
            dlc_directories: &[],
            platform_archive_prefix: "x64",
        }
    }

    fn dlc_policy(&self) -> DlcPolicy {
        DlcPolicy::MountAll
    }
}

fn newland() -> Game {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| {
        static PROFILE: Newland = Newland;
        registry::register(&PROFILE);
    });
    Game::by_id("newland").expect("registered above")
}

#[test]
fn a_title_can_declare_a_target_that_is_not_gta_vs() {
    let profile = newland().profile();

    assert_eq!(profile.native_target(), NEWLAND_V1);
    assert_eq!(profile.asset_targets(), &[NEWLAND_V1]);

    assert_ne!(NEWLAND_V1, Generation::Gen8);
    assert_ne!(NEWLAND_V1, Generation::Gen9);
    assert!(
        !NEWLAND_V1.is_gen9(),
        "a foreign target is not Enhanced either; `is_gen9` must be a test for \
         one target rather than a test for `!= Gen8`"
    );
    assert!(
        !profile.asset_targets().contains(&Generation::Gen8),
        "declaring a real target must not leave GTA V's in the list"
    );
}

#[test]
fn declaring_a_new_target_leaves_the_builtins_alone() {
    let _ = newland();

    assert_eq!(Generation::Gen8.edition_label(), "Legacy");
    assert_eq!(Generation::Gen9.edition_label(), "Enhanced");
    assert_eq!(Game::GtaVLegacy.generation(), Generation::Gen8);
    assert_eq!(Game::GtaVEnhanced.generation(), Generation::Gen9);
}
