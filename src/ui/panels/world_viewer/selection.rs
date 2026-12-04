//! The Selection section of the World screen for a panel with sections of its own: the one
//! section `world_viewer_plain` draws, and what it asked for done once that panel holds nothing
//! of the session.

use glam::Vec3;
use or_world::contract::NodeName;
use or_world::gizmo::Mode;
use or_world::pick::Picked;
use or_world::streaming::Level;

use super::change::{turn_of, Typed};
use super::plain::{looking_at, selection, selection_alone, Asked, ViewKeys};
use crate::state::workbench::NoWorldEdit;
use crate::state::world_session::Picking;
use crate::state::AppState;
use crate::ui::theme;

/// A position as a vector literal, to three decimals; as three numbers where a coordinate is not finite.
pub fn position_text(at: Vec3) -> String {
    if !at.is_finite() {
        return format!("{:.3}, {:.3}, {:.3}", at.x, at.y, at.z);
    }
    let number = |value: f32| {
        let written = format!("{value:.3}");
        match written.strip_prefix('-') {
            Some(digits) if digits.bytes().all(|b| matches!(b, b'0' | b'.')) => digits.to_string(),
            _ => written,
        }
    };
    let [x, y, z] = at.to_array().map(number);
    format!("vector3({x}, {y}, {z})")
}

/// A level of detail by the name the game's own depth has.
fn level_name(level: Level) -> &'static str {
    match level {
        Level::Hd => "HD",
        Level::Lod => "LOD",
        Level::Slod1 => "SLOD1",
        Level::Slod2 => "SLOD2",
        Level::Slod3 => "SLOD3",
        Level::OrphanHd => "ORPHANHD",
        Level::Slod4 => "SLOD4",
    }
}

/// An archetype by its name where the title knows one, and by its hash.
fn archetype_text(name: &NodeName) -> String {
    let hash = match u32::try_from(name.archetype) {
        Ok(hash) => format!("0x{hash:08X}"),
        Err(_) => format!("0x{:016X}", name.archetype),
    };
    match &name.archetype_name {
        Some(word) => format!("{word} ({hash})"),
        None => hash,
    }
}

/// What the Selection section says of `picked`, a line each.
pub fn selection_lines(picked: &Picked) -> Vec<String> {
    // ⚠ Rounded before it is written, and nought added: a number just under nought is not written as a nought with a minus.
    let number = |n: f32| format!("{:.3}", (n * 1000.0).round() / 1000.0 + 0.0);
    let (at, scale) = (picked.position, picked.scale);
    // ⚠ The angles the Turn fields take: a line that read the rotation another way would say other numbers than a person types.
    let [x, y, z] = turn_of(picked.rotation);
    let degrees = |degrees: f32| format!("{:.2}", (degrees * 100.0).round() / 100.0 + 0.0);
    let mut lines = vec![
        tr!(
            "Archetype: {archetype}",
            archetype = archetype_text(&picked.name)
        ),
        tr!(
            "Position: {x}, {y}, {z}",
            x = number(at.x),
            y = number(at.y),
            z = number(at.z)
        ),
        tr!(
            "Rotation about X, Y and Z: {x}°, {y}°, {z}°",
            x = degrees(x),
            y = degrees(y),
            z = degrees(z)
        ),
        tr!(
            "Scale: {x}, {y}, {z}",
            x = number(scale.x),
            y = number(scale.y),
            z = number(scale.z)
        ),
        tr!("Level of detail: {level}", level = level_name(picked.level)),
        tr!("Map file: {file}", file = picked.name.file),
        tr!(
            "Entity {place} of what the file places",
            place = picked.name.place
        ),
    ];
    if let Some((_, Some(parent))) = &picked.parent {
        lines.push(tr!(
            "Its far model: {archetype}, entity {place} of {file}",
            archetype = archetype_text(parent),
            place = parent.place,
            file = parent.file
        ));
    }
    for twin in &picked.twins {
        lines.push(tr!(
            "Placed here a second time: {address}",
            address = twin.address
        ));
    }
    lines
}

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
            super::plain::warned(ui, why);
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
                    true => super::plain::warned(ui, &said),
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
        .is_some_and(|asked| super::change::done(state, asked))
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
            by: or_world::pick::HitSource::Triangles,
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
}
