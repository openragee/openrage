//! The shop entry of a texture is edited: its price, its restriction tags, its forced components, and any other element kept as
//! written. Each is an edit with Undo, an entry no file stated is made by the first edit and dropped by the last, and the shop
//! metadata a build writes reads back with exactly what was stated.
//!
//! No renderer, no install and no corpus; the suite that measures the staged shop files needs `OPENRAGE_REFERENCE_PACK`.

mod common;

use std::path::PathBuf;

use common::{garment, JBIB};
use or_wardrobe::edit::{self, Edit};
use or_wardrobe::shop;
use or_wardrobe::shop_edit::{self, Field};
use or_wardrobe::{Ped, ShopEntry, Wardrobe};

fn reference() -> Option<PathBuf> {
    let path = std::env::var_os("OPENRAGE_REFERENCE_PACK").map(PathBuf::from);
    match path.filter(|p| p.join("data").is_dir()) {
        Some(path) => Some(path),
        None => {
            or_test_support::skip_corpus(
                "the_staged_shop_files_state_only_the_elements_the_editor_names",
                "OPENRAGE_REFERENCE_PACK names no clothing resource; it is a pack of the owner's server, in no repository",
            );
            None
        }
    }
}

#[test]
fn the_staged_shop_files_state_only_the_elements_the_editor_names() {
    let Some(root) = reference() else {
        return;
    };
    let (mut entries, mut forced_items, mut tagged) = (0usize, 0usize, 0usize);
    let mut others = std::collections::BTreeSet::new();
    for file in std::fs::read_dir(root.join("data")).unwrap().flatten() {
        let Ok(bytes) = std::fs::read(file.path()) else {
            continue;
        };
        if !shop::looks_like_shop(&bytes) {
            continue;
        }
        let parsed = shop::parse(&String::from_utf8_lossy(&bytes), "staged").unwrap();
        for raw in &parsed.entries {
            entries += 1;
            others.extend(
                shop_edit::others(&raw.entry)
                    .into_iter()
                    .map(|(name, _)| name),
            );
            let forced = shop_edit::forced(&raw.entry).unwrap_or_else(|| {
                panic!(
                    "an entry states forced components this does not name: {:?}",
                    raw.entry.fields
                )
            });
            let tags = shop_edit::tags(&raw.entry);
            forced_items += forced.len();
            tagged += usize::from(!tags.is_empty());

            // Stating again what the file states writes it back as it was, in its place.
            let mut w = Wardrobe::new("x");
            let mut g = garment(Ped::Male, JBIB, Some(0), "x.ydd", &["x.ytd"]);
            g.variations[0].shop = Some(ShopEntry {
                fields: raw.entry.fields.clone(),
                ..ShopEntry::default()
            });
            let id = g.id.clone();
            w.garments.push(g);
            if !forced.is_empty() {
                edit::apply(&mut w, &id, Edit::Shop(0, Field::Forced(forced))).unwrap();
            }
            if !tags.is_empty() {
                edit::apply(&mut w, &id, Edit::Shop(0, Field::Tags(tags))).unwrap();
            }
            let now = w.garments[0].variations[0].shop.as_ref().unwrap();
            assert_eq!(
                now.fields, raw.entry.fields,
                "entry {} of {}",
                raw.entry.entry, raw.entry.from
            );
        }
    }
    assert!(entries > 1000, "only {entries} entries were read");
    assert!(forced_items > 0 && tagged > 0);
    assert!(
        others.is_empty(),
        "the staged files state elements this has no typed edit for: {others:?}"
    );
}
