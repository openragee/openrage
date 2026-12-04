//! The Characters panel: a GTA VI character put together from the outfit kits of the build set,
//! drawn in the viewport, each part swapped, tinted or removed, and kept, pictured or exported.
//!
//! ⚠ Thin: every read and rule is `crate::state::gta6::characters`'s; the panel asks for a change.

use std::time::Duration;

use crate::platform::file_dialogs;
use crate::render::RenderBridge;
use crate::state::gta6::characters::{kept_compositions, said, Loaded};
use crate::state::AppState;
use crate::ui::theme;

/// How soon a frame is drawn again while a worker reads.
const POLL: Duration = Duration::from_millis(200);

pub fn draw(ui: &mut egui::Ui, state: &mut AppState, bridge: Option<&mut RenderBridge>) {
    if crate::state::gta_vi::install(&state.prefs).is_none() {
        empty(
            ui,
            tr!("Open a GTA VI build to put characters together from its outfit kits."),
        );
        return;
    }
    state.poll_characters();
    if state.characters.is_loading() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(tr!("Reading the build's ped catalogues and models…"));
        });
        ui.ctx().request_repaint_after(POLL);
        return;
    }
    let Some(loaded) = state.characters.loaded.clone() else {
        if let Some(why) = &state.characters.load_error {
            ui.colored_label(theme::ERROR, why.as_str());
        }
        empty(
            ui,
            tr!("The build's kits are read once, which takes a while the first time."),
        );
        ui.vertical_centered(|ui| {
            if ui.button(tr!("Read the kits")).clicked() {
                state.load_characters();
            }
        });
        return;
    };
    if state.characters.is_reading() || state.characters.changed {
        ui.ctx().request_repaint_after(POLL);
    }
    draw_search(ui, state, &loaded);
    ui.separator();
    draw_parts(ui, state, &loaded);
    ui.separator();
    draw_output(ui, state, bridge);
    ui.separator();
    draw_compositions(ui, state);
}

fn empty(ui: &mut egui::Ui, text: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(theme::SPACING_SECTION);
        ui.label(egui::RichText::new(text).color(theme::TEXT_SECONDARY));
    });
}

/// The search, the ped type and preset filters, the list of outfits and kits, and Assemble.
fn draw_search(ui: &mut egui::Ui, state: &mut AppState, loaded: &Loaded) {
    ui.horizontal(|ui| {
        ui.label(tr!("Search"));
        ui.text_edit_singleline(&mut state.characters.search);
    });
    ui.horizontal(|ui| {
        let (male, female) = (or_io::string_hash(b"Male"), or_io::string_hash(b"Female"));
        let ped = &mut state.characters.ped_type;
        let label = match *ped {
            0 => tr!("Every ped"),
            p if p == male => tr!("Male"),
            _ => tr!("Female"),
        };
        egui::ComboBox::from_id_salt("gta6_characters_ped_type")
            .selected_text(label)
            .show_ui(ui, |ui| {
                ui.selectable_value(ped, 0, tr!("Every ped"));
                ui.selectable_value(ped, male, tr!("Male"));
                ui.selectable_value(ped, female, tr!("Female"));
            });
        let current = state.characters.preset;
        let presets = || loaded.rows.iter().filter(|row| row.character);
        let label = (current.and_then(|id| presets().find(|row| row.id == id)))
            .map_or_else(|| tr!("Every kit").to_string(), |row| row.name.clone());
        let mut picked = current;
        egui::ComboBox::from_id_salt("gta6_characters_preset")
            .selected_text(label)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut picked, None, tr!("Every kit"));
                for row in presets() {
                    ui.selectable_value(&mut picked, Some(row.id), row.name.as_str());
                }
            })
            .response
            .on_hover_text(tr!("Show only the kits a character wears"));
        if picked != current {
            state.set_character_preset(picked);
        }
    });
    let shown = state.characters.shown_rows(&loaded.rows);
    ui.label(tr_n!(
        "{count} outfit or kit",
        "{count} outfits and kits",
        shown.len()
    ));
    let row_height = ui.text_style_height(&egui::TextStyle::Body);
    let mut clicked = None;
    egui::ScrollArea::vertical()
        .id_salt("gta6_characters_kits")
        .max_height(220.0)
        .auto_shrink([false, true])
        .show_rows(ui, row_height, shown.len(), |ui, range| {
            for &at in &shown[range] {
                let row = &loaded.rows[at];
                let text = format!("{} · {}", row.name, row.category_name);
                let picked = state.characters.picked == Some(at);
                if ui.selectable_label(picked, text).clicked() {
                    clicked = Some(at);
                }
            }
        });
    if clicked.is_some() {
        state.characters.picked = clicked;
    }
    let id = (state.characters.picked).and_then(|at| loaded.rows.get(at).map(|row| row.id));
    ui.horizontal(|ui| {
        let assemble = ui
            .add_enabled(id.is_some(), egui::Button::new(tr!("Assemble")))
            .on_hover_text(tr!(
                "Put the character together from the outfit or kit picked alone"
            ));
        if let (true, Some(id)) = (assemble.clicked(), id) {
            state.take_character_kit(id, false);
        }
        let add = ui
            .add_enabled(id.is_some(), egui::Button::new(tr!("Add")))
            .on_hover_text(tr!("Add the outfit or kit picked to the character"));
        if let (true, Some(id)) = (add.clicked(), id) {
            state.take_character_kit(id, true);
        }
    });
}

/// What a part's row asks for.
enum Change {
    Remove(u32),
    Swap(u32, u32),
    Tint(u32, [u8; 3]),
}

/// The parts of the character, each with Swap, its tints and Remove, and the hiding of what
/// clothes cover.
fn draw_parts(ui: &mut egui::Ui, state: &mut AppState, loaded: &Loaded) {
    let mut hide = state.characters.hide_covered;
    let toggled = ui
        .checkbox(&mut hide, tr!("Hide what clothes cover"))
        .on_hover_text(tr!("Leave out a layer another part covers wholly, such as hair under a hat or skin under a shirt, and wear the cut garment where one is covered in part"));
    if toggled.changed() {
        state.characters.hide_covered = hide;
        state.reassemble_character();
    }
    if state.characters.members.is_empty() {
        ui.label(tr!("Pick an outfit or a kit above, then Assemble."));
        return;
    }
    let mut change = None;
    let name_of = |id: u32| {
        (loaded.by_id.get(&id).and_then(|at| loaded.rows.get(*at))).map_or_else(
            || (said(state, id), String::new()),
            |row| (row.name.clone(), row.category_name.clone()),
        )
    };
    egui::ScrollArea::vertical()
        .id_salt("gta6_characters_parts")
        .max_height(260.0)
        .show(ui, |ui| {
            egui::Grid::new("gta6_characters_parts_grid")
                .striped(true)
                .show(ui, |ui| {
                    for (i, worn) in state.characters.assembled.parts.iter().enumerate() {
                        let part = &worn.part;
                        let (name, category) = name_of(part.kit.id);
                        ui.label(name);
                        ui.label(category);
                        let status = if part.hidden {
                            tr!("Covered")
                        } else if worn.model.is_none() {
                            tr!("No model found")
                        } else if part.cull_mask != [0; 32] {
                            tr!("Cut in part")
                        } else {
                            ""
                        };
                        ui.label(egui::RichText::new(status).color(theme::TEXT_SECONDARY));
                        egui::ComboBox::from_id_salt(("gta6_character_swap", i))
                            .selected_text(tr!("Swap"))
                            .show_ui(ui, |ui| {
                                let variants = (loaded.rows.iter()).filter(|row| {
                                    !row.set
                                        && row.category == part.kit.category
                                        && row.id != part.kit.id
                                });
                                for row in variants {
                                    if ui.selectable_label(false, row.name.as_str()).clicked() {
                                        change = Some(Change::Swap(part.kit.id, row.id));
                                    }
                                }
                            });
                        if part.kit.palette != 0 {
                            let chosen = (state.characters.members.iter())
                                .find(|m| m.kit == part.kit.id)
                                .and_then(|m| m.tints);
                            let mut tints = chosen.unwrap_or(part.kit.tints);
                            let mut moved = false;
                            ui.horizontal(|ui| {
                                for tint in &mut tints {
                                    moved |= ui
                                        .add(egui::DragValue::new(tint).range(0..=255))
                                        .on_hover_text(tr!("The row of the kit's palette this tint picks; 255 picks none"))
                                        .changed();
                                }
                            });
                            if moved {
                                change = Some(Change::Tint(part.kit.id, tints));
                            }
                        } else {
                            ui.label("");
                        }
                        if ui.small_button(tr!("Remove")).clicked() {
                            change = Some(Change::Remove(part.kit.id));
                        }
                        ui.end_row();
                    }
                });
        });
    let missing = state.characters.assembled.missing.len();
    if missing > 0 {
        ui.label(tr_n!(
            "{count} kit the outfit names is in no catalogue read",
            "{count} kits the outfit names are in no catalogue read",
            missing
        ));
    }
    let Some(change) = change else {
        return;
    };
    let members = &mut state.characters.members;
    match change {
        Change::Remove(kit) => members.retain(|m| m.kit != kit),
        Change::Swap(from, to) => {
            for member in members.iter_mut().filter(|m| m.kit == from) {
                member.kit = to;
                member.state = 0;
            }
        }
        Change::Tint(kit, tints) => {
            for member in members.iter_mut().filter(|m| m.kit == kit) {
                member.tints = Some(tints);
            }
        }
    }
    state.reassemble_character();
}

/// Show, Save PNG, Export glTF and Clear.
fn draw_output(ui: &mut egui::Ui, state: &mut AppState, bridge: Option<&mut RenderBridge>) {
    let anchor = state.characters.shown.as_ref().map(|shown| shown.anchor);
    if let Some(shown) = &state.characters.shown {
        let drawn = shown.names.len();
        ui.label(tr_n!("{count} part drawn", "{count} parts drawn", drawn))
            .on_hover_text(shown.names.join("\n"));
    }
    if state.characters.is_reading() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(tr!("Reading the character's parts…"));
        });
    }
    ui.horizontal(|ui| {
        let show = ui
            .add_enabled(anchor.is_some(), egui::Button::new(tr!("Show")))
            .on_hover_text(tr!(
                "Bring the character's tab to the front of the viewport"
            ));
        if let (true, Some(anchor)) = (show.clicked(), anchor) {
            state.set_active_document(anchor);
        }
        let can_picture = anchor.is_some() && bridge.is_some();
        let picture = ui
            .add_enabled(can_picture, egui::Button::new(tr!("Save PNG…")))
            .on_hover_text(tr!("Save the viewport's last frame as a picture"));
        if picture.clicked() {
            if let Some(bridge) = bridge.as_deref() {
                save_picture(state, bridge);
            }
        }
        let gltf = ui
            .add_enabled(anchor.is_some(), egui::Button::new(tr!("Export glTF…")))
            .on_hover_text(tr!(
                "Write the parts shown as one glTF binary on one skeleton"
            ));
        if gltf.clicked() {
            export_gltf(state);
        }
        if ui
            .add_enabled(anchor.is_some(), egui::Button::new(tr!("Clear")))
            .clicked()
        {
            state.clear_character();
            state.characters.members.clear();
            state.characters.assembled = Default::default();
        }
    });
    ui.label(
        egui::RichText::new(tr!(
            "A clip played on the anchor model in the Animation workspace poses every part."
        ))
        .small()
        .color(theme::TEXT_SECONDARY),
    );
}

fn save_picture(state: &mut AppState, bridge: &RenderBridge) {
    let picked = file_dialogs::ask(tr!("Save PNG"), |dialog| {
        dialog
            .set_file_name("character.png")
            .add_filter("PNG", &["png"])
            .save_file()
    });
    let Some(path) = picked else {
        return;
    };
    let saved = (bridge.view_picture()).and_then(|picture| {
        picture
            .save_with_format(&path, image::ImageFormat::Png)
            .map_err(|e| e.to_string())
    });
    match saved {
        Ok(()) => state.show_info_toast(tr!("Saved {path}", path = path.display())),
        Err(why) => state.show_error_toast(why),
    }
}

fn export_gltf(state: &mut AppState) {
    let picked = file_dialogs::ask(tr!("Export glTF"), |dialog| {
        dialog
            .set_file_name("character.glb")
            .add_filter("glTF binary", &["glb"])
            .save_file()
    });
    let Some(path) = picked else {
        return;
    };
    match state.export_character_gltf(&path) {
        Ok(()) => state.show_info_toast(tr!("Saved {path}", path = path.display())),
        Err(why) => state.show_error_toast(why),
    }
}

/// The composition's name with Save, and the compositions kept with Load.
fn draw_compositions(ui: &mut egui::Ui, state: &mut AppState) {
    ui.horizontal(|ui| {
        ui.label(tr!("Composition"));
        ui.text_edit_singleline(&mut state.characters.composition_name);
        let name = state.characters.composition_name.trim().to_string();
        let can = !state.characters.members.is_empty() && !name.is_empty();
        let save = ui
            .add_enabled(can, egui::Button::new(tr!("Save")))
            .on_hover_text(tr!(
                "Keep the kits, by their hashes, in the configuration folder"
            ));
        if save.clicked() {
            match state.save_character_composition(&name) {
                Ok(()) => state.show_info_toast(tr!("Kept the composition {name}", name = name)),
                Err(why) => state.show_error_toast(why),
            }
        }
    });
    let mut load = None;
    egui::CollapsingHeader::new(tr!("Kept compositions"))
        .id_salt("gta6_characters_kept")
        .show(ui, |ui| {
            let kept = kept_compositions();
            if kept.is_empty() {
                ui.label(tr!("None kept yet"));
            }
            for name in kept {
                ui.horizontal(|ui| {
                    ui.label(name.as_str());
                    if ui.small_button(tr!("Load")).clicked() {
                        load = Some(name.clone());
                    }
                });
            }
        });
    if let Some(name) = load {
        match state.load_character_composition(&name) {
            Ok(()) => state.characters.composition_name = name,
            Err(why) => state.show_error_toast(why),
        }
    }
}
