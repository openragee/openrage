//! Browsing gets the centre: the Files view of the folder selected in Files,
//! with its columns, its pictures, its keys and its menu.
//!
//! ⚠ **These draw the real dock and read what the frames wrote**: the rows the
//! view listed, the selection, the rename editor, the prompts. A paint check
//! would pass with every key and menu disconnected.

mod keys;

use crate::state::files_view::inner_of_address;
use crate::state::panel_ids as ids;
use crate::state::{AppState, DocPayload, DocumentId, DocumentKind, Prefs, RpfNodeId};
use crate::ui::panels::hierarchy::{ui_state, FilesViewUi};

const SCREEN: egui::Vec2 = egui::vec2(1600.0, 900.0);

/// One frame of the dock and the floating windows, with `modifiers` held.
pub(in crate::state) fn run(
    ctx: &egui::Context,
    state: &mut AppState,
    events: Vec<egui::Event>,
    modifiers: egui::Modifiers,
) -> egui::FullOutput {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN)),
        events,
        modifiers,
        ..Default::default()
    };
    ctx.run_ui(input, |ui| {
        crate::ui::dock::draw(ui, state, None);
        crate::ui::panels::file_prompts::draw(ui.ctx(), state);
    })
}

/// Every labelled widget a frame laid out, and its centre.
pub(in crate::state) fn labels(output: &egui::FullOutput) -> Vec<(String, egui::Pos2)> {
    let Some(update) = &output.platform_output.accesskit_update else {
        return Vec::new();
    };
    update
        .nodes
        .iter()
        .filter_map(|(_, node)| {
            let text = node.label().or_else(|| node.value())?;
            let b = node.bounds()?;
            let centre = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
            Some((text.to_string(), centre))
        })
        .collect()
}

pub(in crate::state) fn frame(
    ctx: &egui::Context,
    state: &mut AppState,
    events: Vec<egui::Event>,
) -> Vec<(String, egui::Pos2)> {
    labels(&run(ctx, state, events, egui::Modifiers::NONE))
}

/// Where the workspace on screen last laid out the leaf holding `panel`.
pub(in crate::state) fn leaf_of(state: &AppState, panel: &str) -> egui::Rect {
    state
        .workspace_docks
        .peek(state.active_workspace)
        .and_then(|dock| {
            dock.iter_all_nodes().find_map(|(_, node)| match node {
                egui_dock::Node::Leaf(leaf) if leaf.tabs.iter().any(|t| t.id() == panel) => {
                    Some(leaf.rect)
                }
                _ => None,
            })
        })
        .unwrap_or_else(|| panic!("{:?} has no {panel}", state.active_workspace))
}

/// An empty spot in the listing, below its rows and left of the preview pane.
pub(in crate::state) fn in_the_listing(state: &AppState) -> egui::Pos2 {
    let centre = leaf_of(state, ids::DOCUMENT);
    egui::pos2(centre.left() + 120.0, centre.bottom() - 70.0)
}

/// An archive in Browse: `props` holding two drawables, `textures` an empty
/// folder, and two files beside them.
pub(in crate::state) fn browsing() -> (AppState, DocumentId) {
    let mut state = AppState::from_prefs(Prefs::default());
    let doc = state.new_empty_document(DocumentKind::Rpf);
    let Some(DocPayload::Rpf(rpf)) = state.document_mut(doc).map(|d| &mut d.payload) else {
        panic!("an empty archive document holds an archive");
    };
    let root = rpf.session.root_id();
    let props = rpf.session.add_folder(root, "props").expect("a folder");
    for (name, size) in [("lamp.ydr", 300), ("chair.ydr", 100)] {
        rpf.session
            .add_file_copy(props, name, vec![0; size])
            .expect("a drawable");
    }
    rpf.session.add_folder(root, "textures").expect("a folder");
    rpf.session
        .add_file_copy(root, "notes.txt", b"a note".to_vec())
        .expect("a text file");
    rpf.session
        .add_file_copy(root, "big.bin", vec![7; 5000])
        .expect("a binary file");
    state.set_active_document(doc);
    // The default view and order, whatever the preferences held.
    state.prefs.explorer = Default::default();
    (state, doc)
}

pub(in crate::state) fn node(state: &AppState, doc: DocumentId, path: &str) -> RpfNodeId {
    let Some(DocPayload::Rpf(rpf)) = state.document(doc).map(|d| &d.payload) else {
        panic!("the archive is open");
    };
    match crate::state::navigation::resolve_path(&rpf.session, path) {
        crate::state::navigation::Resolved::Found(id) => id,
        other => panic!("{path}: {other:?}"),
    }
}

fn name_of(state: &AppState, doc: DocumentId, id: RpfNodeId) -> String {
    match state.document(doc).map(|d| &d.payload) {
        Some(DocPayload::Rpf(rpf)) => rpf.session.node(id).map(|n| n.name.clone()),
        _ => None,
    }
    .unwrap_or_default()
}

/// The names the Files view listed last frame, in order.
pub(in crate::state) fn listed(state: &AppState, doc: DocumentId) -> Vec<String> {
    state
        .panels
        .get::<FilesViewUi>()
        .map(|view| {
            view.listed
                .iter()
                .map(|&id| name_of(state, doc, id))
                .collect()
        })
        .unwrap_or_default()
}

fn button(at: egui::Pos2, button: egui::PointerButton, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: at,
        button,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

pub(in crate::state) fn click_with(
    ctx: &egui::Context,
    state: &mut AppState,
    at: egui::Pos2,
    which: egui::PointerButton,
) {
    frame(
        ctx,
        state,
        vec![egui::Event::PointerMoved(at), button(at, which, true)],
    );
    frame(ctx, state, vec![button(at, which, false)]);
}

pub(in crate::state) fn click(ctx: &egui::Context, state: &mut AppState, at: egui::Pos2) {
    click_with(ctx, state, at, egui::PointerButton::Primary);
}

/// What the submenu `opener` of the open menu `menu` offers, once a click on its row has opened it.
pub(in crate::state) fn submenu(
    ctx: &egui::Context,
    state: &mut AppState,
    menu: &[(String, egui::Pos2)],
    opener: &str,
) -> Vec<(String, egui::Pos2)> {
    let arrow = egui::containers::menu::SubMenuButton::RIGHT_ARROW;
    let at = (menu.iter())
        .find(|(text, _)| text.trim_end_matches(arrow).trim_end() == opener)
        .map(|(_, at)| *at)
        .unwrap_or_else(|| panic!("no `{opener}` to open in {menu:?}"));
    click(ctx, state, at);
    frame(ctx, state, Vec::new())
}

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

/// The centre of the first widget labelled `label`, after any icon glyphs, inside `area`.
pub(in crate::state) fn find(
    shown: &[(String, egui::Pos2)],
    area: egui::Rect,
    label: &str,
) -> egui::Pos2 {
    shown
        .iter()
        .find(|(text, at)| labelled(text, label) && area.contains(*at))
        .map(|(_, at)| *at)
        .unwrap_or_else(|| panic!("no `{label}` in {area:?}: {shown:?}"))
}

/// Whether a widget's text is `label`, behind the glyphs a row's icon puts first.
fn labelled(text: &str, label: &str) -> bool {
    text.trim_start_matches(|c: char| ('\u{e000}'..='\u{f8ff}').contains(&c)) == label
}

pub(in crate::state) fn settled(
    ctx: &egui::Context,
    state: &mut AppState,
) -> Vec<(String, egui::Pos2)> {
    frame(ctx, state, Vec::new());
    frame(ctx, state, Vec::new())
}

pub(in crate::state) fn accessible() -> egui::Context {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx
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
