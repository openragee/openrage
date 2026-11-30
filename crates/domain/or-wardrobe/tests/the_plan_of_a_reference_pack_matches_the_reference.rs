//! The planner's output for a reference pack, held to the reference: the structure the resource has,
//! the variation metadata its own `.ymt` states, and the creature metadata it ships.
//!
//! The reference is a clothing resource somebody built and a server runs: it is not in the repository
//! and not in the corpus, so `OPENRAGE_REFERENCE_PACK` names its folder, the one that holds
//! `stream/` and `data/`. Without it this suite skips, which is not a pass. The pack is only read.
//!
//! ⚠ The pack is imported in place and planned at `Depth::Stat`, because what is held to the
//! reference is the layout and the metadata, and its 3.8 GB of drawables and textures are not read.

mod common;

use std::collections::BTreeSet;
use std::path::PathBuf;

use common::shop;
use or_wardrobe::import::{import, Options};
use or_wardrobe::{inspect, layout, plan, Depth, Ped};

const WHAT: &str = "the_plan_of_a_reference_pack_matches_the_reference";

fn reference() -> Option<PathBuf> {
    let path = std::env::var_os("OPENRAGE_REFERENCE_PACK").map(PathBuf::from);
    match path.filter(|p| p.join("stream").is_dir()) {
        Some(path) => Some(path),
        None => {
            or_test_support::skip_corpus(
                WHAT,
                "OPENRAGE_REFERENCE_PACK names no clothing resource; it is a pack of the owner's server, in no repository",
            );
            None
        }
    }
}

/// Of the Durty-named entries of a reference the plan names, all but a few: the reference lists some
/// entries for a texture it has no file for. The shop metadata itself is held to the reference entry for
/// entry, ids included, in `a_server_pack_with_its_own_shop_metadata_is_imported_and_written_back`.
const SHARE_OF_THE_REFERENCE: usize = 98;

#[test]
fn the_plan_states_the_shop_metadata_the_reference_registers_its_collections_with() {
    let Some(root) = reference() else {
        return;
    };
    let imported = import(&root, &Options::default()).expect("the reference imports");
    let facts = inspect(&root, &imported.wardrobe, Depth::Stat);
    let planned = plan(&imported.wardrobe, &facts, "wardrobe", &root);
    let files: Vec<shop::Shop> = Ped::ALL
        .map(|ped| {
            let path = root.join(layout::shop_path(ped, &imported.wardrobe.collection(ped)));
            shop::read(&std::fs::read_to_string(path).expect("the reference ships it"))
        })
        .into();
    for (ped, shipped) in Ped::ALL.into_iter().zip(&files) {
        let made = shop::read(&planned.documents.shops[&ped]);

        // The elements outside the entries, by name and value: the ped, the collection, the character and the creature metadata.
        assert_eq!(made.header, shipped.header, "{ped}: the header");

        for (section, made, shipped, both, unmodelled) in [
            (
                "pedComponents",
                &made.components,
                &shipped.components,
                files
                    .iter()
                    .flat_map(|s| s.components.clone())
                    .collect::<Vec<_>>(),
                Vec::<&str>::new(),
            ),
            (
                "pedProps",
                &made.props,
                &shipped.props,
                files
                    .iter()
                    .flat_map(|s| s.props.clone())
                    .collect::<Vec<_>>(),
                Vec::<&str>::new(),
            ),
        ] {
            // The elements of an entry: the plan states every element the reference's entries have (an import keeps what it does not name).
            // The name the game hashes (`uniqueNameHash`) is left out of what is compared, since two tools do not write it alike.
            let keep: BTreeSet<&str> = shop::names(made)
                .into_iter()
                .filter(|n| *n != "uniqueNameHash")
                .collect();
            let beyond: Vec<&str> = shop::names(shipped)
                .into_iter()
                .filter(|n| *n != "uniqueNameHash" && !keep.contains(n))
                .collect();
            assert_eq!(beyond, unmodelled, "{ped}: {section}");

            // Every entry of the reference has the elements of the plan's, in their order.
            let (made, shipped) = (shop::only(made, &keep), shop::only(shipped, &keep));
            assert_eq!(
                shop::shapes(&made),
                shop::shapes(&shipped),
                "{ped}: {section}"
            );
            // Every value the plan writes for an element that is no index is one the reference writes, in either ped's file:
            // the female file lists no wrist anchor, which the male file does.
            let both = shop::only(&both, &keep);
            for name in keep.iter().filter(|n| !n.ends_with("Index")) {
                let (ours, theirs) = (shop::values(&made, name), shop::values(&both, name));
                assert!(
                    ours.is_subset(&theirs),
                    "{ped}: {section}: {name} {ours:?} against {theirs:?}"
                );
            }
            // Every entry of the reference is the plan's: an entry that points at no garment is kept as stated.
            let common = shop::common(&made, &shipped);
            assert_eq!(
                common,
                shipped.len(),
                "{ped}: {section}: {common} of the {} entries of the reference are the plan's",
                shipped.len()
            );
        }
    }
}

/// The names of a shop's entries, as the `uniqueNameHash` of each states them.
fn unique_names(shop: &shop::Shop) -> BTreeSet<String> {
    shop.components
        .iter()
        .chain(&shop.props)
        .flatten()
        .filter(|(name, _)| name == "uniqueNameHash")
        .map(|(_, value)| value.clone())
        .collect()
}

/// When the reference was built by Durty Cloth Tool its entries are named `CLO_DCT_…`, and the pack's
/// option then writes the names the plan lacks; a reference built by anything else says nothing about
/// the option, and the test says so and holds nothing against it.
#[test]
fn the_durty_option_writes_the_names_a_durty_built_reference_has() {
    let Some(root) = reference() else {
        return;
    };
    let mut imported = import(&root, &Options::default()).expect("the reference imports");
    let theirs: BTreeSet<String> = Ped::ALL
        .into_iter()
        .flat_map(|ped| {
            let path = root.join(layout::shop_path(ped, &imported.wardrobe.collection(ped)));
            let text = std::fs::read_to_string(path).expect("the reference ships it");
            unique_names(&shop::read(&text))
        })
        .collect();
    let durty = !theirs.is_empty() && theirs.iter().all(|n| n.starts_with("CLO_DCT_"));
    eprintln!(
        "the reference names {} entries; built by Durty Cloth Tool: {durty}",
        theirs.len()
    );
    if !durty {
        return;
    }
    imported.wardrobe.shop.durty_hashes = true;
    let facts = inspect(&root, &imported.wardrobe, Depth::Stat);
    let planned = plan(&imported.wardrobe, &facts, "wardrobe", &root);
    let ours: BTreeSet<String> = Ped::ALL
        .into_iter()
        .flat_map(|ped| unique_names(&shop::read(&planned.documents.shops[&ped])))
        .collect();
    let found = theirs.intersection(&ours).count();
    assert!(
        found * 100 >= theirs.len() * SHARE_OF_THE_REFERENCE,
        "{found} of the {} names of the reference are the plan's",
        theirs.len()
    );
}
