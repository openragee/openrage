//! Browsing gets the centre: the Files view of the folder selected in Files,
//! with its columns, its pictures, its keys and its menu.
//!
//! ⚠ **These draw the real dock and read what the frames wrote**: the rows the
//! view listed, the selection, the rename editor, the prompts. A paint check
//! would pass with every key and menu disconnected.

mod keys;

use crate::state::files_view::inner_of_address;
use crate::state::tests::support::files_view::{
    browsing, frame, in_the_listing, listed, name_of, node, run, settled,
};
use crate::state::AppState;
use crate::ui::panels::hierarchy::ui_state;

/// Press `key` with the pointer over the listing, then draw a frame for what it did.
fn key_with(ctx: &egui::Context, state: &mut AppState, key: egui::Key, modifiers: egui::Modifiers) {
    let at = in_the_listing(state);
    let event = egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    run(
        ctx,
        state,
        vec![egui::Event::PointerMoved(at), event],
        modifiers,
    );
    frame(ctx, state, Vec::new());
}

fn key(ctx: &egui::Context, state: &mut AppState, key: egui::Key) {
    key_with(ctx, state, key, egui::Modifiers::NONE);
}

#[test]
fn a_typed_address_the_roots_length_cuts_inside_a_letter_of_is_refused_not_a_panic() {
    let root = std::path::Path::new("C:/Games/GTAV");
    // The root is 13 bytes long, and the address's 13th falls inside `Ö`.
    let typed = "D:/Spiele/ÄÖ";
    assert!(typed.len() > 13 && !typed.is_char_boundary(13));
    let said = inner_of_address(Some(root), typed);
    assert!(
        said.as_ref()
            .is_err_and(|why| why.contains("is not inside")),
        "{said:?}"
    );
    assert_eq!(
        inner_of_address(Some(root), "C:/Games/GTAV/Über/Ärger"),
        Ok("Über/Ärger".to_string()),
        "a path inside whose names are not ASCII is read whole"
    );
}
