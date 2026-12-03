//! A drag of a selected row onto a folder moves every row selected, as one step, and a drag never
//! opens a rename.

use egui::PointerButton::Primary;

use super::a_right_click_or_a_drag_selects_its_row::frame_with;
use super::copy_cut_and_paste::names_under;
use super::nested_archives_survive_a_save::errors;
use super::the_files_view_in_the_centre::{accessible, browsing, find, leaf_of, node};
use super::undo_from_files_acts_on_what_files_shows::ctrl_z;
use crate::state::panel_ids as ids;
use crate::state::AppState;
use crate::ui::panels::hierarchy::{ui_state, RENAME_TRIGGER_DELAY};

/// A frame at `time` with `events`.
fn at(time: f64, events: Vec<egui::Event>) -> egui::RawInput {
    egui::RawInput {
        time: Some(time),
        events,
        ..Default::default()
    }
}

fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

/// A press on `from`, a move past egui's drag threshold, and a release over `to`.
fn drag_onto(ctx: &egui::Context, state: &mut AppState, from: egui::Pos2, to: egui::Pos2) {
    for events in [
        vec![egui::Event::PointerMoved(from), button(from, true)],
        vec![egui::Event::PointerMoved(from + egui::vec2(12.0, 0.0))],
        vec![egui::Event::PointerMoved(to)],
        vec![button(to, false)],
    ] {
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        frame_with(ctx, state, input);
    }
}

/// ⚠ A folder and two files, and the row dragged is neither the first selected nor the focus, so
/// neither the row dragged alone nor the focus alone is what moves.
#[test]
fn three_rows_selected_and_one_dragged_onto_a_folder_all_move_and_undo_together() {
    for panel in [ids::FILES, ids::DOCUMENT] {
        let (mut state, doc) = browsing();
        let root = node(&state, doc, "");
        let [textures, big, notes] =
            ["textures", "big.bin", "notes.txt"].map(|n| node(&state, doc, n));
        state
            .selection
            .select(doc, crate::state::SelectionKey::ArchiveNode(textures));
        state
            .selection
            .toggle(doc, crate::state::SelectionKey::ArchiveNode(big));
        state
            .selection
            .toggle(doc, crate::state::SelectionKey::ArchiveNode(notes));
        let ctx = accessible();
        frame_with(&ctx, &mut state, egui::RawInput::default());
        let shown = frame_with(&ctx, &mut state, egui::RawInput::default());
        let area = leaf_of(&state, panel);

        drag_onto(
            &ctx,
            &mut state,
            find(&shown, area, "big.bin"),
            find(&shown, area, "props"),
        );
        let props = node(&state, doc, "props");
        assert_eq!(
            names_under(&state, doc, props),
            ["big.bin", "chair.ydr", "lamp.ydr", "notes.txt", "textures"],
            "the drag in {panel} moved: {:?}",
            errors(&state)
        );

        ctrl_z(&mut state, &ctx);
        assert_eq!(
            names_under(&state, doc, root),
            ["big.bin", "notes.txt", "props", "textures"],
            "one Ctrl+Z after the drag in {panel} left rows in props"
        );
    }
}

/// ⚠ The second click comes a second after the first, as a slow click does, and the drag holds
/// the row past the pause after which that click's rename opens.
#[test]
fn a_row_slow_clicked_and_then_dragged_opens_no_name_editor() {
    let (mut state, _) = browsing();
    let ctx = accessible();
    frame_with(&ctx, &mut state, egui::RawInput::default());
    let shown = frame_with(&ctx, &mut state, egui::RawInput::default());
    let notes = find(&shown, leaf_of(&state, ids::FILES), "notes.txt");
    let moved = |by: f32| egui::Event::PointerMoved(notes + egui::vec2(by, 0.0));

    for time in [1.0, 2.0] {
        frame_with(
            &ctx,
            &mut state,
            at(time, vec![moved(0.0), button(notes, true)]),
        );
        frame_with(
            &ctx,
            &mut state,
            at(time + 0.05, vec![button(notes, false)]),
        );
    }
    assert!(
        ui_state(&mut state).pending_rename.is_some(),
        "the second click scheduled no rename, so this is not a slow click"
    );
    let due = 2.05 + RENAME_TRIGGER_DELAY;
    frame_with(&ctx, &mut state, at(2.1, vec![button(notes, true)]));
    frame_with(&ctx, &mut state, at(2.15, vec![moved(12.0)]));
    frame_with(&ctx, &mut state, at(due + 0.1, vec![moved(40.0)]));
    assert!(
        ui_state(&mut state).renaming.is_none(),
        "the name editor opened in the middle of the drag"
    );

    let end = notes + egui::vec2(40.0, 0.0);
    frame_with(&ctx, &mut state, at(due + 0.2, vec![button(end, false)]));
    frame_with(&ctx, &mut state, at(due + 1.0, Vec::new()));
    assert!(
        ui_state(&mut state).renaming.is_none(),
        "the name editor opened once the drag ended"
    );
}
