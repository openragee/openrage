//! Context menus drawn through real frames and found by name.

use crate::state::{AppState, DocPayload, DocumentId, RpfNodeId};
use crate::ui::panels::registry::ids;
use egui::accesskit::{NodeId, Role};

/// A widget one frame drew, as AccessKit describes it.
#[derive(Debug, Clone)]
pub(crate) struct Drawn {
    pub(crate) id: NodeId,
    pub(crate) role: Role,
    pub(crate) label: String,
    pub(crate) disabled: bool,
    pub(crate) centre: egui::Pos2,
}

pub(crate) type Draw = fn(&mut egui::Ui, &mut AppState);

pub(crate) fn shell(ui: &mut egui::Ui, state: &mut AppState) {
    crate::ui::panels::document_tabs::draw(ui, state);
    crate::ui::dock::draw(ui, state, None);
}

pub(crate) fn frame(
    ctx: &egui::Context,
    state: &mut AppState,
    events: Vec<egui::Event>,
    draw: Draw,
) -> Vec<Drawn> {
    state.poll_expansions();
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1600.0, 900.0),
        )),
        events,
        ..Default::default()
    };
    let output = ctx.run_ui(input, |ui| draw(ui, state));
    let Some(update) = output.platform_output.accesskit_update else {
        return Vec::new();
    };
    (update.nodes.iter())
        .filter_map(|(id, node)| {
            let b = node.bounds()?;
            Some(Drawn {
                id: *id,
                role: node.role(),
                label: node.label().or_else(|| node.value())?.to_string(),
                disabled: node.is_disabled(),
                centre: egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32),
            })
        })
        .collect()
}

/// Draws until a widget labelled `label` is inside `area`, and says where it is.
pub(crate) fn find(
    ctx: &egui::Context,
    state: &mut AppState,
    draw: Draw,
    area: Area,
    label: &str,
) -> egui::Pos2 {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let rect = area(state);
        let shown = frame(ctx, state, Vec::new(), draw);
        // ⚠ The lowest: a breadcrumb or the preview pane above it names the row too.
        let found = (shown.iter())
            .filter(|d| named(&d.label, label) && rect.contains(d.centre))
            .max_by(|a, b| a.centre.y.total_cmp(&b.centre.y));
        if let Some(found) = found {
            return found.centre;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "nothing labelled {label} was drawn in {rect:?}: {:?}",
            shown.iter().map(|d| &d.label).collect::<Vec<_>>()
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Where a menu is opened: a panel's leaf, or the whole screen.
pub(crate) type Area = fn(&AppState) -> egui::Rect;

pub(crate) fn leaf(state: &AppState, panel: &str) -> egui::Rect {
    (state.workspace_docks.peek(state.active_workspace))
        .and_then(|dock| {
            dock.iter_all_nodes().find_map(|(_, node)| match node {
                egui_dock::Node::Leaf(leaf) if leaf.tabs.iter().any(|t| t.id() == panel) => {
                    Some(leaf.rect)
                }
                _ => None,
            })
        })
        .unwrap_or(egui::Rect::NOTHING)
}

pub(crate) fn in_files(state: &AppState) -> egui::Rect {
    leaf(state, ids::FILES)
}

/// Whether a widget's text is `label`, behind the glyph a row's icon puts first.
fn named(text: &str, label: &str) -> bool {
    text.trim_start_matches(|c: char| ('\u{e000}'..='\u{f8ff}').contains(&c) || c == ' ') == label
}

pub(crate) fn node(state: &AppState, doc: DocumentId, path: &str) -> RpfNodeId {
    let Some(DocPayload::Rpf(rpf)) = state.document(doc).map(|d| &d.payload) else {
        panic!("the folder is open");
    };
    match crate::state::navigation::resolve_path(&rpf.session, path) {
        crate::state::navigation::Resolved::Found(id) => id,
        other => panic!("{path}: {other:?}"),
    }
}
