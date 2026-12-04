//! The Files view drawn through real frames: its rows, clicks, menus and dropped files.

use crate::platform::recycle_bin;
use crate::state::tests::support::archives::opened;
use crate::state::{
    panel_ids as ids, AppState, DocPayload, DocumentId, DocumentKind, Prefs, RpfNodeId,
};
use crate::ui::panels::hierarchy::FilesViewUi;
use std::path::{Path, PathBuf};

/// `files` written under `root/mods` and opened with Open Folder, with `root/bin` this thread's Recycle Bin.
pub(crate) fn a_folder(root: &Path, files: &[(&str, &[u8])]) -> (AppState, DocumentId) {
    let mods = root.join("mods");
    for (path, bytes) in files {
        let path = mods.join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("the folders");
        std::fs::write(&path, bytes).expect("a file");
    }
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).expect("the bin");
    recycle_bin::fake::use_bin(&bin);
    let mut state = AppState::new();
    let doc = opened(&mut state, &mods);
    (state, doc)
}

pub(crate) fn marked(state: &AppState, doc: DocumentId) -> bool {
    state.document(doc).is_some_and(|d| d.dirty)
}

/// One frame of the dock and then of what crosses the window's edge, as the app draws them.
pub(crate) fn frame_with(
    ctx: &egui::Context,
    state: &mut AppState,
    input: egui::RawInput,
) -> Vec<(String, egui::Pos2)> {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1600.0, 900.0),
        )),
        ..input
    };
    labels(&ctx.run_ui(input, |ui| {
        crate::ui::dock::draw(ui, state, None);
        crate::ui::os_drop::draw(ui.ctx(), state);
    }))
}

/// The names of the rows directly under `folder`, sorted.
pub(crate) fn names_under(state: &AppState, doc: DocumentId, folder: RpfNodeId) -> Vec<String> {
    let Some(DocPayload::Rpf(rpf)) = state.document(doc).map(|d| &d.payload) else {
        return Vec::new();
    };
    let mut names: Vec<String> = rpf
        .session
        .children_of(folder)
        .into_iter()
        .filter_map(|id| rpf.session.node(id).map(|n| n.name.clone()))
        .collect();
    names.sort();
    names
}

/// Take away what a copy wrote out for Explorer, once a test has looked at it.
pub(crate) fn forget_offered(offered: &[PathBuf]) {
    let scratch = (crate::state::config_root())
        .expect("the run's own folder, where a test's copy stages")
        .join("openrage-clipboard");
    for path in offered.iter().filter(|p| p.starts_with(&scratch)) {
        if let Some(copy) = path.parent() {
            let _ = std::fs::remove_dir_all(copy);
        }
    }
}

/// Write each of `names` under `dir/drop`; the words stand for the file, so equal words are equal bytes ([`or_source::sample::build_game_file`]).
pub(crate) fn drop_files(dir: &Path, names: &[(&str, &[u8])]) -> Vec<PathBuf> {
    names
        .iter()
        .map(|(name, body)| {
            let path = dir.join("drop").join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, or_source::sample::build_game_file(name, body)).unwrap();
            path
        })
        .collect()
}

const SCREEN: egui::Vec2 = egui::vec2(1600.0, 900.0);

/// One frame of the dock and the floating windows, with `modifiers` held.
pub(crate) fn run(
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
pub(crate) fn labels(output: &egui::FullOutput) -> Vec<(String, egui::Pos2)> {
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

pub(crate) fn frame(
    ctx: &egui::Context,
    state: &mut AppState,
    events: Vec<egui::Event>,
) -> Vec<(String, egui::Pos2)> {
    labels(&run(ctx, state, events, egui::Modifiers::NONE))
}

/// Where the workspace on screen last laid out the leaf holding `panel`.
pub(crate) fn leaf_of(state: &AppState, panel: &str) -> egui::Rect {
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
pub(crate) fn in_the_listing(state: &AppState) -> egui::Pos2 {
    let centre = leaf_of(state, ids::DOCUMENT);
    egui::pos2(centre.left() + 120.0, centre.bottom() - 70.0)
}

/// An archive in Browse: `props` holding two drawables, `textures` an empty
/// folder, and two files beside them.
pub(crate) fn browsing() -> (AppState, DocumentId) {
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

pub(crate) fn node(state: &AppState, doc: DocumentId, path: &str) -> RpfNodeId {
    let Some(DocPayload::Rpf(rpf)) = state.document(doc).map(|d| &d.payload) else {
        panic!("the archive is open");
    };
    match crate::state::navigation::resolve_path(&rpf.session, path) {
        crate::state::navigation::Resolved::Found(id) => id,
        other => panic!("{path}: {other:?}"),
    }
}

pub(crate) fn name_of(state: &AppState, doc: DocumentId, id: RpfNodeId) -> String {
    match state.document(doc).map(|d| &d.payload) {
        Some(DocPayload::Rpf(rpf)) => rpf.session.node(id).map(|n| n.name.clone()),
        _ => None,
    }
    .unwrap_or_default()
}

/// The names the Files view listed last frame, in order.
pub(crate) fn listed(state: &AppState, doc: DocumentId) -> Vec<String> {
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

pub(crate) fn click_with(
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

pub(crate) fn click(ctx: &egui::Context, state: &mut AppState, at: egui::Pos2) {
    click_with(ctx, state, at, egui::PointerButton::Primary);
}

/// What the submenu `opener` of the open menu `menu` offers, once a click on its row has opened it.
pub(crate) fn submenu(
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

/// The centre of the first widget labelled `label`, after any icon glyphs, inside `area`.
pub(crate) fn find(shown: &[(String, egui::Pos2)], area: egui::Rect, label: &str) -> egui::Pos2 {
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

pub(crate) fn settled(ctx: &egui::Context, state: &mut AppState) -> Vec<(String, egui::Pos2)> {
    frame(ctx, state, Vec::new());
    frame(ctx, state, Vec::new())
}

pub(crate) fn accessible() -> egui::Context {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx
}
