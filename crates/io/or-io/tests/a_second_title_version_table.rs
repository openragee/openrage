use or_io::container::resource::{ResourceType, TitleId, VersionRegistry, VersionSupport, GTA5};

const SYNTHETIC: TitleId = "synthetic";

const SYNTHETIC_YPT_VERSIONS: [u32; 2] = [900, 901];

const SYNTHETIC_YDR_VERSIONS: [u32; 1] = [910];

const SHARED_YBN_VERSION: u32 = 43;

fn two_titles() -> VersionRegistry {
    let mut registry = VersionRegistry::default();
    registry.register(VersionSupport::multiple(
        SYNTHETIC,
        ResourceType::Ypt,
        SYNTHETIC_YPT_VERSIONS,
        SYNTHETIC_YPT_VERSIONS[0],
    ));
    registry.register(VersionSupport::multiple(
        SYNTHETIC,
        ResourceType::Ydr,
        SYNTHETIC_YDR_VERSIONS,
        SYNTHETIC_YDR_VERSIONS[0],
    ));
    registry.register(VersionSupport::single(
        SYNTHETIC,
        ResourceType::Ybn,
        SHARED_YBN_VERSION,
    ));
    registry
}

#[test]
fn the_shipped_registry_holds_exactly_one_title() {
    let registry = VersionRegistry::default();
    assert_eq!(
        registry.titles(),
        vec![GTA5],
        "the default registry is GTA V's table and nothing else"
    );
    // Compared with the list rather than pinned to a literal, which goes red
    // every time a format is added.
    let registered = ResourceType::ALL
        .iter()
        .filter(|rt| registry.get(GTA5, **rt).is_some())
        .count();
    assert_eq!(
        registered,
        ResourceType::ALL.len(),
        "every GTA V resource type has a table"
    );
    // The floor is what stops the comparison above from passing vacuously if
    // the walk breaks and the list reads as empty.
    assert!(
        ResourceType::ALL.len() >= 10,
        "{} resource types is too few to be the list — the walk is broken, not the table",
        ResourceType::ALL.len()
    );
}

#[test]
fn a_second_title_is_a_register_call() {
    let registry = two_titles();
    assert_eq!(registry.titles(), vec![GTA5, SYNTHETIC]);

    let declared = ResourceType::ALL
        .iter()
        .filter(|rt| registry.get(SYNTHETIC, **rt).is_some())
        .count();
    assert_eq!(
        declared,
        3,
        "the synthetic title declares Ypt, Ydr and Ybn out of {} types",
        ResourceType::ALL.len()
    );
    assert!(registry.get(SYNTHETIC, ResourceType::Ytd).is_none());
    assert!(registry.get(GTA5, ResourceType::Ytd).is_some());
}

#[test]
fn neither_titles_versions_are_visible_through_the_other() {
    let registry = two_titles();

    for version in [68, 71] {
        assert!(
            registry.is_supported(GTA5, ResourceType::Ypt, version),
            "gta5 reads its own YPT {version}"
        );
        assert!(
            !registry.is_supported(SYNTHETIC, ResourceType::Ypt, version),
            "the synthetic title must not inherit gta5's YPT {version}"
        );
    }
    for version in [165, 159, 154] {
        assert!(registry.is_supported(GTA5, ResourceType::Ydr, version));
        assert!(!registry.is_supported(SYNTHETIC, ResourceType::Ydr, version));
    }

    for version in SYNTHETIC_YPT_VERSIONS {
        assert!(registry.is_supported(SYNTHETIC, ResourceType::Ypt, version));
        assert!(
            !registry.is_supported(GTA5, ResourceType::Ypt, version),
            "gta5 must not gain YPT {version} from a second title's table"
        );
    }
    for version in SYNTHETIC_YDR_VERSIONS {
        assert!(registry.is_supported(SYNTHETIC, ResourceType::Ydr, version));
        assert!(!registry.is_supported(GTA5, ResourceType::Ydr, version));
    }
}
