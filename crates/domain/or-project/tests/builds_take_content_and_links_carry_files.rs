//! A build ships exactly the content it takes, a Files content can be linked from another project, and a
//! project of links alone builds; a link is not followed into the links of the project it leads to.

use or_project::{cannot_ship, Contribution, Origin, OutputKind, PlannedFile};

#[test]
fn a_script_cannot_ship_in_a_singleplayer_dlc_and_the_reason_names_it() {
    let dlc = OutputKind::SingleplayerDlc;
    let mut scripts = Contribution::of("scripts");
    for path in ["client.lua", "assets.rpf/shirt.ydd", "data/vehicles.meta"] {
        scripts.files.push(PlannedFile {
            path: path.into(),
            origin: Origin::Document(String::new()),
        });
    }

    let why = cannot_ship(&scripts, &dlc).expect("a script has no type the game knows");
    assert!(why.contains("client.lua"), "{why}");
    assert!(
        cannot_ship(&scripts, &OutputKind::FivemResource).is_none(),
        "a resource runs scripts"
    );
    assert!(cannot_ship(&scripts, &OutputKind::OivPackage).is_none());

    // The game is told a type once the content states one, and a file in an archive is the archive's.
    let scripts = scripts.with_file_types(Some(&serde_json::json!({
        "client.lua": "HANDLING_FILE",
        "data/vehicles.meta": "VEHICLE_METADATA_FILE"
    })));
    assert!(cannot_ship(&scripts, &dlc).is_none());

    let mut asks_for_a_manifest = Contribution::of("scripts");
    asks_for_a_manifest
        .manifest
        .push(or_project::ManifestEntry {
            key: "client_script".into(),
            values: vec!["client.lua".into()],
        });
    let why = cannot_ship(&asks_for_a_manifest, &dlc).expect("a pack has no manifest");
    assert!(why.contains("client_script"), "{why}");
}
