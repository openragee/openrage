//! A story save's player data and layout-driven edits: what its blocks state of the players, and
//! the edits a block's own layout decides.

use std::collections::BTreeSet;

use or_io::gta6::save::{Block, Save, SaveError};
use or_io::gta6::save_story::{self, CharacterState, Inventory, Physique, CASH_PLACES};

/// The cash one place of a record holds.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct PlaceCash {
    /// How many cash items sit there.
    pub items: usize,
    /// The count of the first of them.
    pub each: i64,
    pub sum: i64,
}

/// What a story save states about its players, read again after each edit.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub(crate) struct Players {
    /// Each inventory record that holds a wallet or an account, with the cash of every place of
    /// [`CASH_PLACES`], in that order: `None` where the record lacks the place's container.
    pub cash: Vec<(usize, Vec<Option<PlaceCash>>)>,
    /// How many cash items are not at the cap of their slot.
    pub off_cap: usize,
    pub unlocks: Vec<(u32, i64)>,
    pub characters: Vec<CharacterState>,
    pub physiques: Vec<Physique>,
    pub completions: Vec<(u32, i64)>,
    /// Each discovery category with how many names it lists.
    pub discoveries: Vec<(i64, usize)>,
}

impl Players {
    pub(crate) fn read(save: &Save) -> Self {
        let Save::Story(story) = save else {
            return Self::default();
        };
        let block = |hash: u32| story.blocks().find(|block| block.hash == hash);
        let mut players = Self {
            unlocks: block(save_story::UNLOCKS_BLOCK)
                .and_then(|b| save_story::unlocks(b).ok())
                .unwrap_or_default(),
            characters: block(save_story::CHARACTERS_BLOCK)
                .and_then(|b| save_story::character_states(b).ok())
                .unwrap_or_default(),
            physiques: block(save_story::PHYSIQUE_BLOCK)
                .and_then(|b| save_story::physiques(b).ok())
                .unwrap_or_default(),
            completions: block(save_story::COMPLETION_BLOCK)
                .and_then(|b| save_story::completions(b).ok())
                .unwrap_or_default(),
            discoveries: block(save_story::DISCOVERIES_BLOCK)
                .and_then(|b| save_story::discovery_categories(b).ok())
                .unwrap_or_default(),
            ..Self::default()
        };
        let inventory = block(save_story::INVENTORY_BLOCK).and_then(|b| Inventory::read(b).ok());
        if let Some(inventory) = inventory {
            let holds = |key: u32| CASH_PLACES.iter().any(|place| place.container == key);
            let records: BTreeSet<usize> = (inventory.items.iter())
                .filter(|item| holds(item.key))
                .map(|item| item.record)
                .collect();
            let cash_at = |record: usize, place: &save_story::CashPlace| {
                let of_record = || {
                    inventory
                        .items
                        .iter()
                        .filter(move |item| item.record == record)
                };
                of_record().find(|item| item.key == place.container)?;
                let mut held = PlaceCash::default();
                for item in of_record().filter(|item| {
                    item.key == save_story::CASH
                        && item.slot == place.slot
                        && (inventory.holders(item).iter()).any(|h| h.key == place.container)
                }) {
                    if held.items == 0 {
                        held.each = item.count;
                    }
                    held.items += 1;
                    held.sum += item.count;
                }
                Some(held)
            };
            players.cash = (records.into_iter())
                .map(|record| {
                    (
                        record,
                        CASH_PLACES.iter().map(|p| cash_at(record, p)).collect(),
                    )
                })
                .collect();
            players.off_cap = (inventory.cash())
                .filter(|item| save_story::cash_cap(item.slot).is_some_and(|cap| cap != item.count))
                .count();
        }
        players
    }

    /// The state of the BuckMe freeze unlock, where the save lists it.
    pub(crate) fn freeze(&self) -> Option<i64> {
        (self.unlocks.iter())
            .find_map(|(unlock, state)| (*unlock == save_story::BUCKME_FROZEN).then_some(*state))
    }
}

/// An edit of a story save that a block's own layout decides, not a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SaveAction {
    /// Every cash item of a slot whose cap was measured, at that cap.
    MaxCash,
    /// The cash at place `place` of [`CASH_PLACES`] in the record `record`, added with its pocket where the record lacks it.
    Cash {
        record: usize,
        place: usize,
        amount: i64,
    },
    /// The state of an unlock.
    Unlock { unlock: u32, state: u8 },
    /// The flags of a character.
    Flags { character: u32, flags: u32 },
    /// Every physique level at the most its character's entry states.
    MaxPhysique,
    /// One physique level of the character written under a key.
    Physique {
        character: String,
        level: usize,
        value: i64,
    },
    /// Contents counted as completed in a group of the completion evaluator.
    Complete { contents: Vec<u32>, group: i64 },
    /// A name listed in a discovery category.
    Discover {
        category: i64,
        name: u32,
        level: i64,
    },
}

impl SaveAction {
    /// The BuckMe freeze unlock on or off.
    pub(crate) fn freeze(on: bool) -> Self {
        Self::Unlock {
            unlock: save_story::BUCKME_FROZEN,
            state: [save_story::LOCKED, save_story::UNLOCKED][usize::from(on)],
        }
    }

    /// The block the action edits.
    pub(super) fn block(&self) -> u32 {
        match self {
            Self::MaxCash | Self::Cash { .. } => save_story::INVENTORY_BLOCK,
            Self::Unlock { .. } => save_story::UNLOCKS_BLOCK,
            Self::Flags { .. } => save_story::CHARACTERS_BLOCK,
            Self::MaxPhysique | Self::Physique { .. } => save_story::PHYSIQUE_BLOCK,
            Self::Complete { .. } => save_story::COMPLETION_BLOCK,
            Self::Discover { .. } => save_story::DISCOVERIES_BLOCK,
        }
    }

    /// Make the action on `block`, which is [`Self::block`].
    pub(super) fn apply(&self, block: &mut Block) -> Result<(), SaveError> {
        match self {
            Self::MaxCash => save_story::max_cash(block).map(drop),
            Self::Cash {
                record,
                place,
                amount,
            } => match CASH_PLACES.get(*place) {
                Some(place) => save_story::set_place_cash(block, *record, place, *amount),
                None => Ok(()),
            },
            Self::Unlock { unlock, state } => save_story::set_unlock_state(block, *unlock, *state),
            Self::Flags { character, flags } => {
                save_story::set_character_flags(block, *character, *flags)
            }
            Self::MaxPhysique => save_story::max_physique(block).map(drop),
            Self::Physique {
                character,
                level,
                value,
            } => save_story::set_physique_level(block, character, *level, *value),
            Self::Complete { contents, group } => {
                save_story::set_completions(block, contents, *group)
            }
            Self::Discover {
                category,
                name,
                level,
            } => save_story::add_discovery(block, *category, *name, *level).map(drop),
        }
    }
}
