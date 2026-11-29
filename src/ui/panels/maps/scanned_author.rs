//! The scanned Map screen's edits of what the map holds: the commands that add and take out an
//! entity or an archetype, Duplicate of the entities marked, a new entity of an archetype named,
//! and the form for an archetype authored from the GTA VI drawable open.

use std::collections::BTreeSet;

use or_maps::Name;

use crate::state::workbench::PickKind;
use crate::state::AppState;
use crate::ui::accessible_name::named;
use crate::ui::commands::Action;
use crate::ui::theme;

/// The completions a new entity's archetype lists at most.
const MOST_COMPLETIONS: usize = 8;

/// The buttons of the commands that add and take out an entity or an archetype, and Duplicate.
pub(super) fn buttons(ui: &mut egui::Ui, state: &mut AppState) {
    ui.horizontal_wrapped(|ui| {
        for action in [
            Action::AddEntity,
            Action::RemoveEntity,
            Action::AddArchetype,
            Action::RemoveArchetype,
        ] {
            super::action_button(ui, state, action, false);
        }
        duplicate_button(ui, state);
    });
    new_entity(ui, state);
}

/// The key the entities marked on the map at `source` of `count` entities are kept under; a map
/// whose count an edit changed keeps none.
fn marked_id(source: &str, count: usize) -> egui::Id {
    egui::Id::new(("gta6_map_marked", source, count))
}

/// The entities marked for Duplicate on the map at `source` of `count` entities.
pub(super) fn marked(ctx: &egui::Context, source: &str, count: usize) -> BTreeSet<usize> {
    ctx.data(|d| d.get_temp(marked_id(source, count)))
        .unwrap_or_default()
}

pub(super) fn set_marked(ctx: &egui::Context, source: &str, count: usize, marks: BTreeSet<usize>) {
    ctx.data_mut(|d| d.insert_temp(marked_id(source, count), marks));
}

/// The scanned map shown as its marks are kept: its path and its count of entities.
pub(super) fn marks_key(state: &AppState) -> Option<(String, usize)> {
    let scanned = state.scanned_map()?;
    let count = scanned.data().map_or(0, |m| m.entities.len());
    Some((scanned.path.display().to_string(), count))
}

/// The entities marked on the scanned map shown, none where no scanned map is shown.
pub(super) fn shown_marks(ctx: &egui::Context, key: Option<&(String, usize)>) -> BTreeSet<usize> {
    key.map(|(source, count)| marked(ctx, source, *count))
        .unwrap_or_default()
}

/// Flips the mark of entity `index` where Ctrl is held and it is one of the map's under `key`;
/// true when it did, and the click picks nothing.
pub(super) fn marked_by_click(
    ctx: &egui::Context,
    key: Option<&(String, usize)>,
    index: Option<usize>,
    ctrl: bool,
) -> bool {
    let (Some((source, count)), Some(index), true) = (key, index, ctrl) else {
        return false;
    };
    if index >= *count {
        return false;
    }
    let mut marks = marked(ctx, source, *count);
    if !marks.remove(&index) {
        marks.insert(index);
    }
    set_marked(ctx, source, *count, marks);
    true
}

/// The entities of `points` (each its index and where it stands on the plan) inside the
/// rectangle from `a` to `b`, of the map's first `count`.
fn inside(
    a: glam::Vec2,
    b: glam::Vec2,
    points: impl IntoIterator<Item = (usize, glam::Vec2)>,
    count: usize,
) -> Vec<usize> {
    let (lo, hi) = (a.min(b), a.max(b));
    (points.into_iter())
        .filter(|(k, p)| *k < count && p.cmpge(lo).all() && p.cmple(hi).all())
        .map(|(k, _)| k)
        .collect()
}

/// Marks every entity of `points` inside the rectangle from `a` to `b` on the map under `key`.
pub(super) fn mark_inside(
    ctx: &egui::Context,
    key: &(String, usize),
    a: glam::Vec2,
    b: glam::Vec2,
    points: impl IntoIterator<Item = (usize, glam::Vec2)>,
) {
    let (source, count) = key;
    let mut marks = marked(ctx, source, *count);
    marks.extend(inside(a, b, points, *count));
    set_marked(ctx, source, *count, marks);
}

/// Clears the marks of the map under `key` where Escape was pressed this frame.
pub(super) fn clear_on_escape(ctx: &egui::Context, key: &(String, usize)) {
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        set_marked(ctx, &key.0, key.1, BTreeSet::new());
    }
}

/// The entities Duplicate copies: those marked and the one selected.
fn selection(marks: BTreeSet<usize>, selected: Option<usize>, count: usize) -> Vec<usize> {
    let mut all = marks;
    all.extend(selected);
    all.into_iter().filter(|k| *k < count).collect()
}

fn duplicate_button(ui: &mut egui::Ui, state: &mut AppState) {
    let Some(scanned) = state.scanned_map() else {
        return;
    };
    let source = scanned.path.display().to_string();
    let count = scanned.data().map_or(0, |m| m.entities.len());
    let selected = match state.workbench.maps.selected.as_ref().map(|p| p.kind) {
        Some(PickKind::Entity(k)) => Some(k),
        _ => None,
    };
    let from = selection(marked(ui.ctx(), &source, count), selected, count);
    let label = tr_n!(
        "Duplicate {count} entity",
        "Duplicate {count} entities",
        from.len()
    );
    let button = ui.add_enabled(!from.is_empty(), egui::Button::new(label.as_str()));
    let hover = tr_n!(
        "Copy the entity selected a grid step east of it, a metre where the grid is off, as one job; Ctrl and a click in the list, the plan or the scene marks more, Shift and a drag on the plan marks a rectangle, Escape clears the marks",
        "Copy the {count} entities selected and marked, each a grid step east of its source, a metre where the grid is off, as one job; Escape clears the marks",
        from.len()
    );
    if named(button, &label).on_hover_text(hover).clicked() {
        set_marked(ui.ctx(), &source, count, BTreeSet::new());
        state.duplicate_scanned_entities(from);
    }
}

/// What the new entity's form holds between frames: the text typed, and the completions of it.
#[derive(Debug, Clone, Default)]
struct Typed {
    text: String,
    /// The text the completions are of, and each as (its name, its text for people).
    of: String,
    completions: Vec<(u32, String)>,
}

/// The archetypes of `choices` whose text for people or 32-bit name holds `typed`, at most `most`.
fn completions(typed: &str, choices: &[(u32, String)], most: usize) -> Vec<(u32, String)> {
    let typed = typed.trim().to_lowercase();
    if typed.is_empty() {
        return Vec::new();
    }
    // An archetype no name resolves is shown by its hash, so only its hex digits are matched.
    (choices.iter())
        .filter(|(name, text)| {
            let (text, hex) = (text.to_lowercase(), format!("{name:08x}"));
            let named = text.strip_prefix("hash_") != Some(hex.as_str());
            (named && text.contains(&typed)) || format!("0x{hex}").contains(&typed)
        })
        .take(most)
        .cloned()
        .collect()
}

/// The form for a new entity of an archetype named, placed where the view is looking.
fn new_entity(ui: &mut egui::Ui, state: &mut AppState) {
    let id = egui::Id::new("gta6_new_entity");
    let mut asked = None;
    egui::CollapsingHeader::new(tr!("New entity of an archetype"))
        .id_salt(id)
        .show(ui, |ui| {
            let mut typed = ui.data_mut(|d| d.get_temp::<Typed>(id)).unwrap_or_default();
            let hint = tr!("Archetype name, or its 0x name");
            let field = egui::TextEdit::singleline(&mut typed.text).hint_text(hint);
            named(ui.add(field), hint);
            if typed.of != typed.text {
                // ponytail: every known archetype named again as the text changes; cache the
                // names if a scan's thousands of archetypes make typing slow.
                let choices: Vec<(u32, String)> = (state.new_entity_choices().into_iter())
                    .map(|(_, name)| (name, super::scanned::shown(state, &Name::of(name))))
                    .collect();
                typed.completions = completions(&typed.text, &choices, MOST_COMPLETIONS);
                typed.of = typed.text.clone();
            }
            for (name, text) in &typed.completions {
                let place = tr!("Place {name}", name = text);
                if named(ui.button(&place), &place).clicked() {
                    asked = Some(format!("{name:#010X}"));
                }
            }
            if !typed.text.trim().is_empty() {
                let place = tr!("Place \"{text}\"", text = typed.text.trim());
                let hover = tr!("Places an orphan of the archetype of this name where the view is looking, made from the record of an entity of that archetype, else of the first HD one, its stream distance the archetype's. Undo takes it back");
                if named(ui.button(&place), &place).on_hover_text(hover).clicked() {
                    asked = Some(typed.text.trim().to_string());
                }
            }
            ui.data_mut(|d| d.insert_temp(id, typed));
        });
    if let Some(typed) = asked {
        state.new_scanned_entity(&typed);
    }
}

/// What the form holds between frames, as typed.
#[derive(Debug, Clone)]
struct Form {
    name: String,
    lod_dist: String,
    guid: String,
    flags: String,
}

/// A number typed in decimal, or in hexadecimal after `0x`.
fn number(text: &str) -> Option<u64> {
    let text = text.trim();
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// The values typed, once each is a number of its kind: the name, `lodDist`, `guid` and the flags.
fn asked(form: &Form) -> Option<(String, f32, u64, u32)> {
    let lod_dist =
        (form.lod_dist.trim().parse::<f32>().ok()).filter(|v| v.is_finite() && *v >= 0.0)?;
    let flags = number(&form.flags).and_then(|f| u32::try_from(f).ok())?;
    Some((form.name.clone(), lod_dist, number(&form.guid)?, flags))
}

/// The form, where the entity selected has its archetype in an open map types body; what it asks
/// once Add is clicked.
pub(super) fn draw(ui: &mut egui::Ui, state: &AppState) -> Option<(String, f32, u64, u32)> {
    state.scanned_archetype_target()?;
    let id = egui::Id::new("gta6_archetype_from_a_drawable");
    let mut wanted = None;
    egui::CollapsingHeader::new(tr!("New archetype from a drawable"))
        .id_salt(id)
        .show(ui, |ui| {
            let Some((drawable, _, _)) = state.open_gta6_drawable() else {
                let open = tr!("No GTA VI drawable is open to make an archetype of.");
                ui.label(egui::RichText::new(open).color(theme::TEXT_SECONDARY));
                return;
            };
            let mut form = (ui.data_mut(|d| d.get_temp::<Form>(id))).unwrap_or(Form {
                name: drawable,
                lod_dist: "100".to_string(),
                guid: "0".to_string(),
                flags: "0".to_string(),
            });
            for (label, text) in [
                (tr!("Name"), &mut form.name),
                ("lodDist", &mut form.lod_dist),
                ("guid", &mut form.guid),
                ("flags", &mut form.flags),
            ] {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(label).color(theme::TEXT_SECONDARY));
                    named(ui.text_edit_singleline(text), label);
                });
            }
            match asked(&form) {
                Some(values) => {
                    let add = tr!("Add the archetype");
                    let hover = tr!("Declares in the map types body of this entity's archetype an archetype of the drawable open, its names from the text, its box the drawable's, a seed to check, and its sphere the box's. Undo takes it back");
                    if named(ui.button(add), add).on_hover_text(hover).clicked() {
                        wanted = Some(values);
                    }
                }
                None => {
                    let numbers = tr!("lodDist, guid and flags take numbers");
                    ui.label(egui::RichText::new(numbers).color(theme::TEXT_SECONDARY));
                }
            }
            ui.data_mut(|d| d.insert_temp(id, form));
        });
    wanted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(lod_dist: &str, guid: &str, flags: &str) -> Form {
        Form {
            name: "prop_bench".to_string(),
            lod_dist: lod_dist.to_string(),
            guid: guid.to_string(),
            flags: flags.to_string(),
        }
    }

    #[test]
    fn a_completion_holds_the_text_typed_in_its_name_or_its_hash_and_duplicate_takes_each_once() {
        let choices = [
            (0xAAAA_0001, "prop_bench_01".to_string()),
            (0xBBBB_0002, "prop_bin".to_string()),
            (0xCCCC_0003, "tree_oak".to_string()),
        ];
        let names = |typed: &str, most| -> Vec<u32> {
            completions(typed, &choices, most)
                .into_iter()
                .map(|(n, _)| n)
                .collect()
        };
        assert_eq!(names(" PROP_B", 8), [0xAAAA_0001, 0xBBBB_0002]);
        assert_eq!(names("prop", 1), [0xAAAA_0001], "at most the number asked");
        assert_eq!(names("cccc", 8), [0xCCCC_0003], "by its 32-bit name");
        assert!(names("  ", 8).is_empty());
        let unnamed = [(0xB820_A777, "hash_B820A777".to_string())];
        let found = |typed: &str| completions(typed, &unnamed, 8).len();
        assert_eq!(
            found("has"),
            0,
            "the shown prefix of an unnamed archetype is not its name"
        );
        assert_eq!(found("b820"), 1, "its hex digits are");

        let marks = BTreeSet::from([3, 1, 9]);
        assert_eq!(selection(marks.clone(), Some(1), 5), [1, 3]);
        assert_eq!(selection(marks, Some(4), 5), [1, 3, 4]);
        assert!(selection(BTreeSet::new(), None, 5).is_empty());
    }

    /// A map of five entities, as its marks are kept.
    fn key() -> (String, usize) {
        ("a map".to_string(), 5)
    }

    #[test]
    fn a_ctrl_click_on_the_plan_toggles_the_mark_the_list_shows() {
        let ctx = egui::Context::default();
        let key = key();
        let shown = || marked(&ctx, &key.0, key.1);
        assert!(
            !marked_by_click(&ctx, Some(&key), Some(3), false),
            "a click alone picks"
        );
        assert!(shown().is_empty());
        assert!(marked_by_click(&ctx, Some(&key), Some(3), true));
        assert_eq!(shown(), BTreeSet::from([3]));
        assert_eq!(
            shown_marks(&ctx, Some(&key)),
            BTreeSet::from([3]),
            "the scene reads it too"
        );
        assert!(marked_by_click(&ctx, Some(&key), Some(3), true));
        assert!(shown().is_empty(), "a second Ctrl and a click unmarks");
        assert!(
            !marked_by_click(&ctx, Some(&key), Some(5), true),
            "a list, past the entities"
        );
        assert!(
            !marked_by_click(&ctx, Some(&key), None, true),
            "nothing under the pointer"
        );
        assert!(
            !marked_by_click(&ctx, None, Some(1), true),
            "no scanned map shown"
        );
        assert!(shown().is_empty());
    }

    #[test]
    fn a_rectangle_marks_exactly_the_entities_inside_it() {
        let ctx = egui::Context::default();
        let key = key();
        let v = glam::Vec2::new;
        let points = [
            (0, v(1.0, 1.0)),
            (1, v(5.0, 5.0)),
            (2, v(2.0, 3.0)),
            (3, v(-1.0, 2.0)),
            (4, v(3.0, 3.0)),
            (7, v(2.0, 2.0)),
        ];
        // Dragged from its top right to its bottom left; a point on its edge is inside.
        mark_inside(&ctx, &key, v(3.0, 3.0), v(0.0, 0.0), points);
        assert_eq!(marked(&ctx, &key.0, key.1), BTreeSet::from([0, 2, 4]));
        mark_inside(&ctx, &key, v(4.0, 4.0), v(6.0, 6.0), points);
        assert_eq!(
            marked(&ctx, &key.0, key.1),
            BTreeSet::from([0, 1, 2, 4]),
            "a second rectangle adds to the marks"
        );
    }

    #[test]
    fn escape_clears_the_marks() {
        let ctx = egui::Context::default();
        let key = key();
        set_marked(&ctx, &key.0, key.1, BTreeSet::from([1, 2]));
        let frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| clear_on_escape(ui.ctx(), &key));
        };
        frame(Vec::new());
        assert_eq!(marked(&ctx, &key.0, key.1), BTreeSet::from([1, 2]));
        frame(vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert!(marked(&ctx, &key.0, key.1).is_empty());
    }

    #[test]
    fn the_form_asks_once_each_field_holds_a_number_of_its_kind() {
        let want: Option<(String, f32, u64, u32)> =
            Some(("prop_bench".to_string(), 120.5, 0xAB, 32));
        assert_eq!(asked(&form(" 120.5", "0xAB", "32")), want);
        assert_eq!(asked(&form("-1", "1", "0")), None, "a distance below 0");
        assert_eq!(asked(&form("NaN", "1", "0")), None);
        assert_eq!(asked(&form("1", "x", "0")), None);
        assert_eq!(
            asked(&form("1", "1", "0x100000000")),
            None,
            "flags past 32 bits"
        );
    }
}
