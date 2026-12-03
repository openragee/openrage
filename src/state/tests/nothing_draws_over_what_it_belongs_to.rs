//! Frames of a panel drawn with no window, for the tests that look at where a
//! panel puts what it draws: the default layout's panels, their texts and widgets.

use std::path::PathBuf;

use egui::{Rect, Vec2};
use or_io::codec::texture::GrcTextureFormat;
use or_io::gta5::{gen8, PgDictionary};

use crate::state::AppearancePrefs;
use crate::state::Workspace;
use crate::state::{
    textures, AppState, DocPayload, Document, DocumentId, Prefs, TextDocument, TextureListing,
};
use crate::ui::dock::Tab;

pub(in crate::state) fn window((width, height): (u32, u32)) -> Vec2 {
    egui::vec2(width as f32, height as f32)
}

pub(in crate::state) fn input(screen: Vec2, time: f64, events: Vec<egui::Event>) -> egui::RawInput {
    let modifiers = events
        .iter()
        .find_map(|event| match event {
            egui::Event::Key { modifiers, .. } => Some(*modifiers),
            _ => None,
        })
        .unwrap_or_default();
    egui::RawInput {
        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, screen)),
        time: Some(time),
        modifiers,
        events,
        ..Default::default()
    }
}

/// The context the editor draws with: its fonts, its spacing and its theme.
pub(in crate::state) fn app_context() -> egui::Context {
    crate::app::gpu::configured_egui_context(None, &AppearancePrefs::default())
}

/// Where the default layout of `workspace` puts `tab` on a `screen`-sized window.
fn panel(workspace: Workspace, tab: Tab, screen: Vec2) -> Rect {
    let mut state = AppState::from_prefs(Prefs::default());
    state.active_workspace = workspace;
    let ctx = app_context();
    for frame in 0..2 {
        ctx.begin_pass(input(screen, f64::from(frame), Vec::new()));
        crate::ui::draw(&ctx, &mut state, None);
        let _ = ctx.end_pass();
    }
    let dock = state.workspace_docks.get_mut(workspace);
    let found = dock
        .iter_leaves()
        .find(|(_, leaf)| leaf.tabs.contains(&tab));
    found
        .map(|(_, leaf)| leaf.viewport)
        .unwrap_or_else(|| panic!("the default {workspace:?} layout has no {tab:?}"))
}

/// The panel at the default window, and the same panel as narrow as the
/// Inspector's column, the narrowest the default layouts make, at the smallest window.
pub(in crate::state) fn default_and_narrow(workspace: Workspace, tab: Tab) -> [Rect; 2] {
    let default = panel(workspace, tab, window(crate::app::EDITOR_SIZE));
    let narrowest = panel(
        Workspace::Particle,
        Tab::DETAILS,
        window(crate::app::EDITOR_MIN_SIZE),
    );
    let narrow = Rect::from_min_size(default.min, egui::vec2(narrowest.width(), default.height()));
    [default, narrow]
}

/// Frames of one panel given `rect`, as a dock tab gives it, on a screen the size of the default window.
pub(in crate::state) struct Panel {
    pub(in crate::state) ctx: egui::Context,
    pub(in crate::state) rect: Rect,
    time: f64,
}

impl Panel {
    pub(in crate::state) fn new(rect: Rect) -> Self {
        let ctx = app_context();
        ctx.enable_accesskit();
        Self {
            ctx,
            rect,
            time: 0.0,
        }
    }

    pub(in crate::state) fn frame(
        &mut self,
        events: Vec<egui::Event>,
        mut draw: impl FnMut(&mut egui::Ui),
    ) -> egui::FullOutput {
        self.time += 1.0 / 30.0;
        let screen = window(crate::app::EDITOR_SIZE);
        let rect = self.rect;
        self.ctx.run_ui(input(screen, self.time, events), |ui| {
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                ui.set_clip_rect(rect);
                draw(ui);
            });
        })
    }
}

/// A text a frame painted: what it says, where, and the rectangle it was clipped to.
#[derive(Debug)]
pub(in crate::state) struct Painted {
    pub(in crate::state) text: String,
    pub(in crate::state) rect: Rect,
    pub(in crate::state) clip: Rect,
}

pub(in crate::state) fn painted(output: &egui::FullOutput) -> Vec<Painted> {
    fn walk(shape: &egui::Shape, clip: Rect, out: &mut Vec<Painted>) {
        match shape {
            egui::Shape::Text(text) => out.push(Painted {
                text: text.galley.text().to_string(),
                rect: text.galley.rect.translate(text.pos.to_vec2()),
                clip,
            }),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, clip, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in &output.shapes {
        walk(&clipped.shape, clipped.clip_rect, &mut out);
    }
    out
}

/// Every widget a frame drew that says something, and its rectangle.
pub(in crate::state) fn widgets(output: &egui::FullOutput) -> Vec<(String, Rect)> {
    let Some(update) = &output.platform_output.accesskit_update else {
        return Vec::new();
    };
    (update.nodes.iter())
        .filter_map(|(_, node)| {
            let text = node.label().or_else(|| node.value())?;
            let b = node.bounds()?;
            let rect = Rect::from_min_max(
                egui::pos2(b.x0 as f32, b.y0 as f32),
                egui::pos2(b.x1 as f32, b.y1 as f32),
            );
            Some((text.to_string(), rect))
        })
        .collect()
}

/// Where each area drawn over the panels sat in the last frame.
pub(in crate::state) fn areas_over_the_panels(ctx: &egui::Context) -> Vec<Rect> {
    ctx.memory(|m| {
        (m.areas().visible_layer_ids().into_iter())
            .filter(|layer| layer.order == egui::Order::Foreground)
            .filter_map(|layer| m.area_rect(layer.id))
            .collect()
    })
}

pub(in crate::state) fn within(outer: Rect, inner: Rect) -> bool {
    outer.expand(0.01).contains_rect(inner)
}

/// Forty lines, each wider than any panel, so whatever sits on one covers its text.
pub(in crate::state) fn long_lines() -> String {
    (1..=40)
        .map(|n| format!("line {n}: {}", "a word that runs on ".repeat(12)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `text` open in the editor as `C:/mods/<name>`, in the Data workspace.
pub(in crate::state) fn editing(name: &str, text: &str) -> AppState {
    let mut state = AppState::from_prefs(Prefs::default());
    state.documents.clear();
    let id: DocumentId = crate::state::DocumentId(4243);
    state.documents.push(Document::new(
        id,
        Some(PathBuf::from(format!("C:/mods/{name}"))),
        DocPayload::Text(TextDocument::decode(text.as_bytes())),
    ));
    state.active_document = Some(id);
    state.active_workspace = Workspace::Data;
    state
}

/// The editor's own lines (their numbers and their text) and every other text it painted.
pub(in crate::state) fn lines_and_the_rest(
    output: &egui::FullOutput,
    text: &str,
) -> (Vec<Painted>, Vec<Painted>) {
    painted(output)
        .into_iter()
        .partition(|p| p.text.parse::<usize>().is_ok() || text.lines().any(|line| line == p.text))
}

pub(in crate::state) fn draw_editor(
    panel: &mut Panel,
    state: &mut AppState,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    panel.frame(events, |ui| crate::ui::panels::text_editor::draw(ui, state))
}

/// A dictionary of one DXT1 texture with six mips and a long name, selected in the texture view.
pub(in crate::state) fn a_texture_on_screen() -> AppState {
    let mut dictionary = PgDictionary::default();
    // 128×128 down to 4×4 in eight-byte 4×4 blocks.
    let bytes: usize = (0..6).map(|level| ((32usize >> level).pow(2)) * 8).sum();
    dictionary.insert(gen8::GrcTexture {
        name: "prop_vehicle_generic_doorshut_n".to_string(),
        width: 128,
        height: 128,
        depth: 1,
        format: GrcTextureFormat::DXT1.to_raw_format(),
        mip_count: 6,
        backing_store: vec![0; bytes],
        ..Default::default()
    });
    let mut state = AppState::from_prefs(Prefs::default());
    state.documents.clear();
    let id: DocumentId = crate::state::DocumentId(4242);
    state.documents.push(Document::new(
        id,
        Some(PathBuf::from("C:/mods/props.ytd")),
        DocPayload::Resource(or_io::Asset::TextureDict(dictionary)),
    ));
    state.active_document = Some(id);
    state.active_workspace = Workspace::Texture;
    let payload = &state.document(id).expect("open").payload;
    let TextureListing::Textures { textures, .. } = textures::textures_in(payload, None) else {
        panic!("the dictionary lists no textures");
    };
    let selected = textures.first().map(|t| t.selection_id).expect("listed");
    state.selection.select(id, selected);
    state
}
