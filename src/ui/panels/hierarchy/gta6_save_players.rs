//! A story save's players in the facts pane: what its blocks state of them, drawn as fields, and
//! the edits a block's own layout decides. The outline edits any value by its path; these edit
//! what a path alone cannot: a column found by a hash, an item added with its pocket, a list
//! written in order.

use std::collections::BTreeSet;

use or_io::gta6::save::{Block, Save, SaveError};
use or_io::gta6::save_story::{self, CharacterState, Inventory, Physique, CASH_PLACES};

/// The cash one place of a record holds.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) struct PlaceCash {
    /// How many cash items sit there.
    pub items: usize,
    /// The count of the first of them.
    pub each: i64,
    pub sum: i64,
}

/// What a story save states about its players, read again after each edit.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub(super) struct Players {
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
    pub(super) fn read(save: &Save) -> Self {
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
    pub(super) fn freeze(&self) -> Option<i64> {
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

/// A whole number in a text field: the number typed, once the field is left holding one that differs.
fn number(ui: &mut egui::Ui, salt: impl std::hash::Hash, current: i64) -> Option<i64> {
    let id = ui.id().with(salt);
    let mut text =
        (ui.data_mut(|d| d.get_temp::<String>(id))).unwrap_or_else(|| current.to_string());
    let size = egui::vec2(96.0, ui.spacing().interact_size.y);
    let response = ui.add_sized(size, egui::TextEdit::singleline(&mut text));
    if response.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(id));
        return text.trim().parse().ok().filter(|typed| *typed != current);
    }
    if response.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text));
    }
    None
}

/// A text the pane keeps between frames under `salt`, edited in a field of `width` points.
fn kept_text(ui: &mut egui::Ui, salt: &str, width: f32, lines: usize) -> String {
    let id = ui.id().with(salt);
    let mut text = ui
        .data_mut(|d| d.get_temp::<String>(id))
        .unwrap_or_default();
    let field = match lines {
        1 => egui::TextEdit::singleline(&mut text),
        _ => egui::TextEdit::multiline(&mut text).desired_rows(lines),
    };
    ui.add(field.desired_width(width));
    ui.data_mut(|d| d.insert_temp(id, text.clone()));
    text
}

/// The hash a typed token states: eight or fewer hex digits, with `0x` or bare.
fn typed_hash(token: &str) -> Option<u32> {
    let digits = token
        .strip_prefix("0x")
        .or_else(|| token.strip_prefix("0X"))
        .unwrap_or(token);
    u32::from_str_radix(digits, 16)
        .ok()
        .filter(|_| !digits.is_empty() && digits.len() <= 8)
}

/// What a container of cash is called.
fn container_name(container: u32) -> &'static str {
    match container {
        save_story::WALLET => tr!("Wallet"),
        save_story::BUCKME_ACCOUNT => tr!("BuckMe account"),
        _ => tr!("BuckMe savings"),
    }
}

fn draw_money(ui: &mut egui::Ui, players: &Players, action: &mut Option<SaveAction>) {
    for (record, places) in &players.cash {
        ui.label(tr!("Inventory record {record}", record = record));
        egui::Grid::new(("gta6_save_cash", record))
            .num_columns(3)
            .show(ui, |ui| {
                for (k, (place, held)) in CASH_PLACES.iter().zip(places).enumerate() {
                    let Some(held) = held else {
                        continue;
                    };
                    ui.label(container_name(place.container));
                    if let Some(amount) = number(ui, ("cash", record, k), held.each) {
                        *action = Some(SaveAction::Cash {
                            record: *record,
                            place: k,
                            amount,
                        });
                    }
                    ui.label(match held.items {
                        0 | 1 => tr!("$, at most {cap}", cap = place.cap),
                        items => tr!(
                            "$ in each of {items} items, at most {cap} each: {sum} $ in all",
                            items = items,
                            cap = place.cap,
                            sum = held.sum
                        ),
                    });
                    ui.end_row();
                }
            });
    }
    if players.off_cap > 0 && ui.button(tr!("Set every cash slot to its cap")).clicked() {
        *action = Some(SaveAction::MaxCash);
    }
    if let Some(state) = players.freeze() {
        let frozen = state == i64::from(save_story::UNLOCKED);
        let (said, offer) = match frozen {
            true => (
                tr!("BuckMe account: frozen"),
                tr!("Unfreeze the BuckMe account"),
            ),
            false => (
                tr!("BuckMe account: not frozen"),
                tr!("Freeze the BuckMe account"),
            ),
        };
        ui.horizontal(|ui| {
            ui.label(said);
            if ui.button(offer).clicked() {
                *action = Some(SaveAction::freeze(!frozen));
            }
        });
    }
}

fn draw_unlocks(ui: &mut egui::Ui, players: &Players, action: &mut Option<SaveAction>) {
    let on = |state: i64| state == i64::from(save_story::UNLOCKED);
    ui.label(tr!(
        "{on} of {count} unlocks are on",
        on = players
            .unlocks
            .iter()
            .filter(|(_, state)| on(*state))
            .count(),
        count = players.unlocks.len()
    ));
    ui.horizontal(|ui| {
        ui.label(tr!("Filter by hash"));
    });
    let filter = kept_text(ui, "unlock_filter", 140.0, 1)
        .trim()
        .to_ascii_uppercase();
    let filter = filter.trim_start_matches("0X").to_owned();
    let shown: Vec<&(u32, i64)> = (players.unlocks.iter())
        .filter(|(unlock, _)| filter.is_empty() || format!("{unlock:08X}").contains(&filter))
        .collect();
    let row = ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.y;
    egui::ScrollArea::vertical()
        .id_salt("gta6_save_unlocks")
        .max_height(220.0)
        .auto_shrink([false, true])
        .show_rows(ui, row, shown.len(), |ui, rows| {
            for (unlock, state) in &shown[rows] {
                let mut ticked = on(*state);
                let label = tr!(
                    "{unlock}, state {state}",
                    unlock = format!("{unlock:08X}"),
                    state = state
                );
                if ui.checkbox(&mut ticked, label).changed() {
                    *action = Some(SaveAction::Unlock {
                        unlock: *unlock,
                        state: [save_story::LOCKED, save_story::UNLOCKED][usize::from(ticked)],
                    });
                }
            }
        });
}

fn draw_characters(ui: &mut egui::Ui, players: &Players, action: &mut Option<SaveAction>) {
    for held in &players.characters {
        ui.horizontal(|ui| {
            ui.label(tr!(
                "Character {character}, flags",
                character = format!("{:08X}", held.character)
            ));
            let mut flags = held.flags;
            if let Some(typed) = number(ui, ("flags", held.character), i64::from(flags)) {
                flags = u32::try_from(typed).unwrap_or(flags);
            }
            let mut premium = flags & save_story::PREMIUM_CARD != 0;
            if ui.checkbox(&mut premium, tr!("Premium card")).changed() {
                flags ^= save_story::PREMIUM_CARD;
            }
            if flags != held.flags {
                *action = Some(SaveAction::Flags {
                    character: held.character,
                    flags,
                });
            }
            ui.label(tr!("reasons held: {reasons}", reasons = held.reasons));
        });
    }
}

fn draw_physique(ui: &mut egui::Ui, players: &Players, action: &mut Option<SaveAction>) {
    for held in &players.physiques {
        ui.horizontal(|ui| {
            ui.label(tr!(
                "{character}, three levels of at most {most}",
                character = held.character,
                most = held.most
            ));
            for (level, value) in held.levels.iter().enumerate() {
                if let Some(value) = number(ui, ("physique", &held.character, level), *value) {
                    *action = Some(SaveAction::Physique {
                        character: held.character.clone(),
                        level,
                        value,
                    });
                }
            }
        });
    }
    let low = (players.physiques.iter()).any(|p| p.levels.iter().any(|level| *level != p.most));
    if low
        && ui
            .button(tr!("Raise every physique level to its most"))
            .clicked()
    {
        *action = Some(SaveAction::MaxPhysique);
    }
}

fn draw_completion(ui: &mut egui::Ui, players: &Players, action: &mut Option<SaveAction>) {
    let groups: BTreeSet<i64> = players
        .completions
        .iter()
        .map(|(_, group)| *group)
        .collect();
    for group in groups {
        ui.label(tr!(
            "Group {group}: {count} contents",
            group = group,
            count = players
                .completions
                .iter()
                .filter(|(_, g)| *g == group)
                .count()
        ));
    }
    ui.label(tr!(
        "Content hashes to count as completed, one a line or with spaces between"
    ));
    let typed = kept_text(ui, "completion_hashes", 320.0, 3);
    ui.horizontal(|ui| {
        ui.label(tr!("in group"));
        let id = ui.id().with("completion_group");
        let mut group = ui.data_mut(|d| d.get_temp::<i64>(id)).unwrap_or(1);
        if let Some(typed) = number(ui, "completion_group_field", group) {
            group = typed;
            ui.data_mut(|d| d.insert_temp(id, group));
        }
        let contents: Vec<u32> = (typed.split(|c: char| c.is_whitespace() || c == ','))
            .filter_map(typed_hash)
            .collect();
        let add = ui.add_enabled(
            !contents.is_empty(),
            egui::Button::new(tr!("Count as completed")),
        );
        if add.clicked() {
            *action = Some(SaveAction::Complete { contents, group });
        }
    });
}

fn draw_discoveries(ui: &mut egui::Ui, players: &Players, action: &mut Option<SaveAction>) {
    for (category, count) in &players.discoveries {
        ui.horizontal(|ui| {
            ui.label(tr!(
                "Category {category}: {count} names",
                category = category,
                count = count
            ));
            let typed = kept_text(ui, &format!("discovery_{category}"), 220.0, 1);
            let typed = typed.trim();
            // A name is hashed as the game hashes one; a hash is taken as typed.
            let name = match typed.starts_with("0x") || typed.starts_with("0X") {
                true => typed_hash(typed),
                false => (!typed.is_empty()).then(|| or_io::hash::string_hash_str(typed)),
            };
            let add = ui.add_enabled(
                name.is_some(),
                egui::Button::new(tr!("List this name or 0x hash")),
            );
            if let (true, Some(name)) = (add.clicked(), name) {
                *action = Some(SaveAction::Discover {
                    category: *category,
                    name,
                    level: 1,
                });
            }
        });
    }
}

/// What the story states about its players, each section under its heading; the edit asked for.
pub(super) fn draw(ui: &mut egui::Ui, players: &Players) -> Option<SaveAction> {
    if *players == Players::default() {
        return None;
    }
    let mut action = None;
    ui.separator();
    type Section = fn(&mut egui::Ui, &Players, &mut Option<SaveAction>);
    let sections: [(&str, bool, bool, Section); 6] = [
        (
            tr!("Money"),
            !players.cash.is_empty() || players.freeze().is_some(),
            true,
            draw_money,
        ),
        (
            tr!("Unlocks"),
            !players.unlocks.is_empty(),
            false,
            draw_unlocks,
        ),
        (
            tr!("Characters"),
            !players.characters.is_empty(),
            false,
            draw_characters,
        ),
        (
            tr!("Physique"),
            !players.physiques.is_empty(),
            true,
            draw_physique,
        ),
        (
            tr!("Completed content"),
            !players.completions.is_empty(),
            false,
            draw_completion,
        ),
        (
            tr!("Discoveries"),
            !players.discoveries.is_empty(),
            false,
            draw_discoveries,
        ),
    ];
    for (title, held, open, section) in sections {
        if held {
            egui::CollapsingHeader::new(title)
                .default_open(open)
                .show(ui, |ui| section(ui, players, &mut action));
        }
    }
    action
}
