//! The allocator: where each garment sits among the drawables of its slot.
//!
//! A garment keeps the position somebody pinned it at, whatever happens around it, and one with no
//! pin takes the lowest place no pin holds, in the order of the pack's list. So a pack of pinned
//! garments never renumbers, and a pack of unpinned ones renumbers when a garment before another
//! leaves, which is what the build's diff reports with a migration map.
//!
//! A place is a number among every drawable of a slot of one ped. A collection holds as many of
//! them as the cap of the pack (128 unless the project says another, 255 at the most), so a slot
//! past the cap is written as several collections: place 130 of a cap of 128 is drawable 2 of the
//! second. Both are in [`Placed`], and a pin states the place.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::Wardrobe;
use crate::names::{Ped, Slot};

/// The last drawable a collection holds of a slot: a selection set states 255 for none, so a drawable is one of 255.
pub const MAX_POSITION: u32 = 254;

/// The most collections one ped's slot is cut into. A bound OpenRage sets to keep a pin from asking for millions; the engine states none.
pub const MAX_PARTS: u32 = 64;

/// A garment at its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    /// Its index in the pack's list.
    pub garment: usize,
    pub ped: Ped,
    pub slot: Slot,
    /// Its drawable number in its collection, which is the number the files and the metadata give it.
    pub position: u32,
    /// Which collection of the ped holds it: 0 is the pack's own and n is `<collection>_<n>`.
    pub part: u32,
    /// Its place among every drawable of the slot, the number a pin states.
    pub place: u32,
}

/// Why a garment has no place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Another garment is pinned at the same place.
    Taken { by: usize },
    /// The place is past the last one a slot holds.
    PastTheEnd,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Allocation {
    /// Every garment that has a place, by ped, slot and place.
    pub placed: Vec<Placed>,
    /// Every garment that could not have one, with the reason.
    pub refused: Vec<(usize, Refused)>,
}

impl Allocation {
    pub fn of(&self, garment: usize) -> Option<&Placed> {
        self.placed.iter().find(|p| p.garment == garment)
    }

    /// The garments of one slot of one ped, by place, whichever collection holds them.
    pub fn in_slot(&self, ped: Ped, slot: Slot) -> impl Iterator<Item = &Placed> {
        self.placed
            .iter()
            .filter(move |p| p.ped == ped && p.slot == slot)
    }

    /// The garments of one slot of one collection of a ped, by position.
    pub fn in_part(&self, ped: Ped, part: u32, slot: Slot) -> impl Iterator<Item = &Placed> {
        self.in_slot(ped, slot).filter(move |p| p.part == part)
    }

    /// The collections of `ped` that hold a garment, the pack's own first.
    pub fn parts_of(&self, ped: Ped) -> Vec<u32> {
        let parts: BTreeSet<u32> = (self.placed.iter())
            .filter(|p| p.ped == ped)
            .map(|p| p.part)
            .collect();
        parts.into_iter().collect()
    }
}

/// How many drawables a collection of `ped` holds of a slot, and how many collections a slot is cut into.
fn room(wardrobe: &Wardrobe, ped: Ped) -> (u32, u32) {
    match wardrobe.replaces(ped) {
        // ⚠ The files of a game collection are the game's numbers: there is no `_1` to cut into.
        Some(_) => (MAX_POSITION + 1, 1),
        None => (wardrobe.rules.slot_cap(), MAX_PARTS),
    }
}

/// How many places one slot of `ped` holds in all: the cap of a collection, times the collections the slot may be cut into.
pub fn places_of(wardrobe: &Wardrobe, ped: Ped) -> u32 {
    let (cap, parts) = room(wardrobe, ped);
    cap * parts
}

/// Place the garments of `wardrobe` that have a ped and a slot.
pub fn allocate(wardrobe: &Wardrobe) -> Allocation {
    let mut groups: BTreeMap<(Ped, Slot), Vec<usize>> = BTreeMap::new();
    for (index, garment) in wardrobe.garments.iter().enumerate() {
        if let (Some(ped), Some(slot)) = (garment.ped, garment.slot) {
            groups.entry((ped, slot)).or_default().push(index);
        }
    }
    let mut found = Allocation::default();
    for ((ped, slot), members) in groups {
        let (cap, _) = room(wardrobe, ped);
        let end = places_of(wardrobe, ped);
        let mut taken: BTreeMap<u32, usize> = BTreeMap::new();
        for &index in &members {
            let Some(position) = wardrobe.garments[index].position else {
                continue;
            };
            match taken.get(&position) {
                Some(&by) => found.refused.push((index, Refused::Taken { by })),
                None if position >= end => found.refused.push((index, Refused::PastTheEnd)),
                None => {
                    taken.insert(position, index);
                }
            }
        }
        let pinned: BTreeSet<u32> = taken.keys().copied().collect();
        let mut free = (0..end).filter(|p| !pinned.contains(p));
        for &index in &members {
            if wardrobe.garments[index].position.is_some() {
                continue;
            }
            match free.next() {
                Some(position) => {
                    taken.insert(position, index);
                }
                None => found.refused.push((index, Refused::PastTheEnd)),
            }
        }
        found
            .placed
            .extend(taken.into_iter().map(|(place, garment)| Placed {
                garment,
                ped,
                slot,
                position: place % cap,
                part: place / cap,
                place,
            }));
    }
    found
}
