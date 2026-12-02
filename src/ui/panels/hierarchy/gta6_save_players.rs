//! A story save's players in the facts pane: what its blocks state of them, drawn as fields, and
//! the edits a block's own layout decides. The outline edits any value by its path; these edit
//! what a path alone cannot: a column found by a hash, an item added with its pocket, a list
//! written in order.

use std::collections::BTreeSet;

use or_io::gta6::save_story::{self, CASH_PLACES};

use crate::state::gta6_save::{Players, SaveAction};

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
