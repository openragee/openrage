//! The Selection section of the World screen for a panel with sections of its own: the one
//! section `world_viewer_plain` draws, and what it asked for done once that panel holds nothing
//! of the session.

use or_world::gizmo::Mode;

use super::world_viewer_change::Typed;
use super::world_viewer_plain::{looking_at, selection, selection_alone, Asked, ViewKeys};
use crate::state::workbench::NoWorldEdit;
use crate::state::world_session::Picking;
use crate::state::AppState;
use crate::ui::theme;

/// The pose being typed for what is selected, kept between frames by a panel with sections of its own.
#[derive(Default)]
pub struct SelectionTyped {
    pub(super) typed: Option<Typed>,
}

impl crate::ui::panel_state::PanelState for SelectionTyped {
    const KEY: &'static str = "world-selection-held";
}

/// What changes what is picked in a world whose edits the documents of its maps hold.
pub(super) struct Edits<'a> {
    /// Why nothing can be changed, where nothing can.
    pub refused: Option<&'a NoWorldEdit>,
    pub typed: &'a mut Option<Typed>,
    pub tool: Mode,
    /// The keys the panel's hints say the view's commands are on.
    pub keys: &'a ViewKeys,
    /// Whether the map document last changed here still fits its place in its archive, where one was changed.
    pub fit: Option<&'a crate::state::WorldFit>,
    /// A removal is reading the maps it renumbers.
    pub removing: bool,
}

/// What the Selection section asked for in a panel with sections of its own, which [`selection_done`] does once that panel holds nothing of the session.
pub(super) struct SelectionAsked {
    asked: Option<Asked>,
    /// The button that opens what is picked in the Map screen was pressed.
    open: bool,
}

/// The Selection section for a panel with sections of its own: what `picking` holds with its buttons, and where `opens`, the button that opens it in the Map screen.
pub(super) fn selection_drawn(
    ui: &mut egui::Ui,
    picking: &Picking,
    opens: bool,
    edits: Option<Edits<'_>>,
    let_go: Option<String>,
) -> SelectionAsked {
    let asked = match edits {
        // ⚠ No tool, field or button where nothing can change: what was clicked has no record of its own, and the section says so.
        Some(Edits {
            refused: Some(NoWorldEdit::Said(why)),
            ..
        }) if picking.picked().is_some() => {
            let asked = selection_alone(ui, picking, let_go);
            super::world_viewer_plain::warned(ui, why);
            asked
        }
        Some(edits) => {
            let (refused, tool) = (Some(edits.refused), edits.tool);
            let (typed, keys) = (edits.typed, edits.keys);
            // ⚠ One removal at a time: the button is greyed while one reads the maps it renumbers.
            let busy = (edits.removing).then(|| {
                tr!("An entity is being taken out: the maps that name its map are being read")
            });
            let asked = selection(ui, picking, refused, typed, tool, keys, busy);
            // Whether the map last changed still fits its archive, said when the change is made.
            if let Some((said, warns)) = edits.fit.and_then(|fit| fit.said()) {
                match warns {
                    true => super::world_viewer_plain::warned(ui, &said),
                    false => {
                        ui.label(egui::RichText::new(said).color(theme::TEXT_SECONDARY));
                    }
                }
            }
            if picking.picked().is_some() && edits.refused.is_none() {
                // What saving means, said where the change is made.
                ui.label(
                    egui::RichText::new(tr!("A change made here is a step of its map's document, opened behind this screen, which Undo takes back. Saving that document into a copy of its archive writes a patched copy where the changed body fits its place, else a rebuilt archive, which the game refuses because only its maker can sign the table; Save As writes the body as a file of its own. The build's own files are never written"))
                        .color(theme::TEXT_SECONDARY),
                );
            }
            asked
        }
        None => selection_alone(ui, picking, let_go),
    };
    let open = opens
        && picking.picked().is_some()
        && ui
            .button(tr!("Open in the Map screen"))
            .on_hover_text(tr!(
                "Opens its map in the Map screen, with it selected there"
            ))
            .clicked();
    SelectionAsked { asked, open }
}

/// Do what [`selection_drawn`] was asked of what `picking` holds: a copy, its map opened in the Map screen, or the camera moved to look at it; whether the camera was moved.
pub(super) fn selection_done(
    ctx: &egui::Context,
    state: &mut AppState,
    picking: &Picking,
    asked: SelectionAsked,
) -> bool {
    if asked.open {
        state.open_world_selection_on_the_map();
    }
    if asked
        .asked
        .as_ref()
        .is_some_and(|asked| super::world_viewer_change::done(state, asked))
    {
        ctx.request_repaint();
        return false;
    }
    match asked.asked {
        Some(Asked::Copy(text, told)) => {
            ctx.copy_text(text);
            state.show_toast(told);
            false
        }
        Some(Asked::Look) => {
            let (Some(session), Some(picked)) = (state.world_session(), picking.picked()) else {
                return false;
            };
            session.set_camera(looking_at(&session.camera(), picked));
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use or_world::contract::NodeName;
    use or_world::model::{AssetKey, MapId};
    use or_world::pick::Picked;
    use or_world::streaming::Level;

    use super::*;

    fn picked() -> Picking {
        Picking::Picked(Arc::new(Picked {
            node: (1, 0),
            map: MapId(1),
            name: NodeName {
                file: "levels.rpf 0x10".to_owned(),
                place: 13,
                address: "levels.rpf 0x10 13".to_owned(),
                archetype: 7,
                archetype_name: None,
            },
            model: AssetKey(7),
            position: glam::Vec3::new(10.0, 20.0, 30.0),
            rotation: glam::Quat::IDENTITY,
            scale: glam::Vec3::ONE,
            sphere: [10.0, 20.0, 30.0, 1.0],
            level: Level::Hd,
            fade: 1.0,
            parent: None,
            distance: 5.0,
            by: or_world::pick::By::Triangles,
            twins: Vec::new(),
        }))
    }

    /// Every text the section paints for what `refused` says of what is picked.
    fn painted(refused: Option<&NoWorldEdit>, fit: Option<&crate::state::WorldFit>) -> Vec<String> {
        fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => out.push(text.galley.text().to_string()),
                egui::Shape::Vec(inner) => inner.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let (picking, keys) = (picked(), ViewKeys::default());
        let out = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
            let edits = Edits {
                refused,
                typed: &mut None,
                tool: Mode::Move,
                keys: &keys,
                fit,
                removing: false,
            };
            selection_drawn(ui, &picking, true, Some(edits), None);
        });
        let mut texts = Vec::new();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
        texts
    }

    #[test]
    fn no_tool_field_or_delete_is_offered_where_what_is_picked_has_no_record_and_the_section_says_why(
    ) {
        let _english = crate::i18n::pin("en");
        let offered = ["Move", "Turn", "Scale", "Position", "Delete"];
        let texts = painted(None, None);
        for tool in offered {
            assert!(texts.iter().any(|text| text == tool), "{tool}: {texts:?}");
        }
        // An instance of a list: its facts and its copies, the reason, and nothing that changes it.
        let why = "An instance of a list has no record of its own";
        let texts = painted(Some(&NoWorldEdit::Said(why.to_owned())), None);
        assert!(texts.iter().any(|text| text == why), "{texts:?}");
        assert!(
            texts.iter().any(|text| text == "Copy position"),
            "{texts:?}"
        );
        for tool in offered {
            assert!(!texts.iter().any(|text| text == tool), "{tool}: {texts:?}");
        }
        assert!(
            !texts
                .iter()
                .any(|text| text.contains("is a step of its map's document")),
            "the note on saving is said of what can change: {texts:?}"
        );
    }

    #[test]
    fn whether_the_changed_map_fits_its_archive_is_said_under_the_fields_when_the_change_is_made() {
        use crate::state::WorldFit;
        let _english = crate::i18n::pin("en");
        let said = |fit: &WorldFit| {
            let texts = painted(None, Some(fit));
            let found = texts.into_iter().find(|text| text.contains("changed map"));
            found.unwrap_or_default()
        };
        assert!(said(&WorldFit::Asked).starts_with("Checking whether the changed map"));
        let fits = said(&WorldFit::Patched);
        assert!(
            fits.contains("fits its place") && fits.contains("patched copy"),
            "{fits}"
        );
        let rebuilt = said(&WorldFit::Rebuilt(vec!["0x40: 12 bytes over".to_owned()]));
        assert!(
            rebuilt.contains("does not fit")
                && rebuilt.contains("rebuilt archive, which the game refuses")
                && rebuilt.contains("0x40: 12 bytes over"),
            "{rebuilt}"
        );
        assert!(said(&WorldFit::Unknown("no keys".to_owned())).contains("is not known: no keys"));
        assert_eq!(
            said(&WorldFit::Unedited),
            "",
            "nothing to save says nothing"
        );
    }
}
