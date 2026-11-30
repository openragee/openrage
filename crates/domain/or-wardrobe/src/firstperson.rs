//! The first person alternate of a drawable: the model the local player's first-person view streams in beside it.
//!
//! The game looks an asset up by the hash of `<ped>_<collection>/<slot>_<number>_<form>`, where the form is
//! `m`, `r` or `u` as the drawable's `propMask` says, and streams the file named like the drawable with the
//! stated alternate after it (`jbib_003_u_2.ydd`). A garment states the number it wears in
//! [`crate::model::Meta`] and keeps the model among its own alternates.
//!
//! ⚠ No staged file states a first person alternate, so the file is written from the engine's own table and read
//! back through the same reader; whether the game streams the model is not measured.

use or_io::meta::instance::HashedString;
use or_io::meta::{FirstPersonAlternate, FirstPersonAlternateData};

use crate::alloc::Allocation;
use crate::edit::Error;
use crate::import::LeftOut;
use crate::mask::{self, Property};
use crate::metadata::hashed;
use crate::model::{Garment, Wardrobe};
use crate::names::{Ped, Slot};

/// The data file type a manifest registers the file with.
pub const FILE_TYPE: &str = "PED_FIRST_PERSON_ALTERNATE_DATA";

/// The name the game hashes for the drawable of `garment` at `position` of `ped`: its collection, slot, number and form of its files.
pub fn asset_name(ped: Ped, collection: &str, garment: &Garment, position: u32) -> Option<String> {
    let Some(Slot::Component(slot)) = garment.slot else {
        return None;
    };
    let form = match (
        mask::has_property(garment, Property::MatchPrev),
        mask::has_property(garment, Property::RaceTex),
    ) {
        (true, _) => 'm',
        (_, true) => 'r',
        _ => 'u',
    };
    Some(format!(
        "{}_{collection}/{}_{position:03}_{form}",
        ped.model(),
        slot.name()
    ))
}

/// State alternate `number` as the first person alternate of the component drawable, or none to take it off.
pub fn set(garment: &mut Garment, number: Option<u8>) -> Result<(), Error> {
    if !matches!(garment.slot, Some(Slot::Component(_))) {
        return Err(Error::Refused(
            "only a component has a first person alternate".into(),
        ));
    }
    if let Some(n) = number {
        if n == 0 || n == u8::MAX {
            return Err(Error::Refused(format!(
                "a first person alternate is a number from 1 to 254, and {n} is not"
            )));
        }
    }
    garment.meta.first_person_alternate = number;
    Ok(())
}

/// What the plan writes of the first person alternates.
#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    pub root: FirstPersonAlternateData,
    pub count: usize,
}

/// The file the pack's garments make: none when no placed garment states one.
pub fn document(wardrobe: &Wardrobe, allocation: &Allocation) -> Option<Written> {
    let mut root = FirstPersonAlternateData::default();
    for placed in &allocation.placed {
        let garment = &wardrobe.garments[placed.garment];
        let Some(number) = garment.meta.first_person_alternate else {
            continue;
        };
        let Some(name) = asset_name(
            placed.ped,
            &wardrobe.collection_of(placed.ped, placed.part),
            garment,
            placed.position,
        ) else {
            continue;
        };
        let mut made = FirstPersonAlternate::default();
        (made.asset_name, made.alternate) = (HashedString::new(name), number);
        root.alternates.push(made);
    }
    let count = root.alternates.len();
    (count > 0).then_some(Written { root, count })
}

/// A first person alternate a garment states that the garment has no model for.
pub fn problems(wardrobe: &Wardrobe) -> Vec<(String, String)> {
    wardrobe
        .garments
        .iter()
        .filter_map(|g| {
            let number = g.meta.first_person_alternate?;
            let who = crate::rules::name_of(g);
            let message = if !matches!(g.slot, Some(Slot::Component(_))) {
                format!("{who} is a prop, and only a component has a first person alternate")
            } else if number == 0 || number == u8::MAX {
                format!("{who} states first person alternate {number}, which is no model's number")
            } else if usize::from(number) > g.alternates.len() {
                format!(
                    "{who} states first person alternate {number} and has {} alternate model(s)",
                    g.alternates.len()
                )
            } else {
                return None;
            };
            Some((g.id.clone(), message))
        })
        .collect()
}

/// What an import made of the first person file it read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Read {
    pub files: Vec<String>,
    pub entries: usize,
    /// The entries that are a garment of the pack's.
    pub matched: usize,
    pub left_out: Vec<LeftOut>,
}

/// Give each garment the first person alternate the file states for it.
pub fn apply(
    wardrobe: &mut Wardrobe,
    root: &FirstPersonAlternateData,
    shown: &str,
    read: &mut Read,
) {
    read.files.push(shown.to_string());
    let names: Vec<(u32, usize)> = wardrobe
        .garments
        .iter()
        .enumerate()
        .filter_map(|(at, g)| {
            let (ped, position) = (g.ped?, g.position?);
            let name = asset_name(ped, &wardrobe.collection(ped), g, position)?;
            Some((hashed(&name).hash, at))
        })
        .collect();
    for entry in &root.alternates {
        read.entries += 1;
        match names
            .iter()
            .find(|(hash, _)| *hash == entry.asset_name.hash)
        {
            Some((_, at)) => {
                wardrobe.garments[*at].meta.first_person_alternate = Some(entry.alternate);
                read.matched += 1;
            }
            None => read.left_out.push(LeftOut {
                path: shown.to_string(),
                why: format!(
                    "a first person alternate for {}, which is no drawable of the pack",
                    crate::metadata::text_of(&entry.asset_name)
                ),
            }),
        }
    }
}
