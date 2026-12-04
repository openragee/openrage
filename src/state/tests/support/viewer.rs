//! Models staged for the panels around the viewer, and the rows of the Outline.

use crate::state::prefs::Prefs;
use crate::state::{AppState, DocPayload, DocumentId};
use crate::ui::theme;
use or_io::codec::texture::GrcTextureFormat;
use or_io::decl::{Gen8, Gen9, Open};
use or_io::gta5::particle::PtxEventEmitter;
use or_io::gta5::{
    gen8, gen9, DrawableTarget, FragDrawable, GrmShaderGroup, GtaFragType, PgDictionary, PtxFxList,
    RmcDrawable,
};
use or_particle_model::list;

/// The code the fixture's one model is keyed by.
pub(crate) const MODEL: u32 = 0x5EED_0002;

/// What a target needs a fixture to say that its other half need not.
pub(crate) trait Fixture: DrawableTarget + Clone + 'static {
    fn texture(name: &str) -> Self::Texture;
    fn particles(list: PtxFxList<Self>) -> DocPayload;
    fn fragment(fragment: GtaFragType<Self>) -> DocPayload;
}

impl Fixture for Gen8 {
    fn texture(name: &str) -> gen8::GrcTexture {
        gen8::GrcTexture {
            name: name.to_string(),
            width: 16,
            height: 8,
            format: GrcTextureFormat::DXT5.to_raw_format(),
            ..Default::default()
        }
    }

    fn particles(list: PtxFxList<Self>) -> DocPayload {
        DocPayload::Resource(or_io::Asset::Particles(list))
    }

    fn fragment(fragment: GtaFragType<Self>) -> DocPayload {
        DocPayload::Resource(or_io::Asset::Fragment(fragment))
    }
}

impl Fixture for Gen9 {
    fn texture(name: &str) -> gen9::GrcTextureG9 {
        gen9::GrcTextureG9 {
            name: name.to_string(),
            width: 16,
            height: 8,
            format: Open::new(gen9::PixelFormat::Bc3UnormSrgb),
            ..Default::default()
        }
    }

    fn particles(list: PtxFxList<Self>) -> DocPayload {
        DocPayload::Resource(or_io::Asset::ParticlesGen9(list))
    }

    fn fragment(fragment: GtaFragType<Self>) -> DocPayload {
        DocPayload::Resource(or_io::Asset::FragmentGen9(fragment))
    }
}

/// A dictionary holding the one texture `name`.
fn dictionary_of<T: Fixture>(name: &str) -> PgDictionary<T::Texture> {
    PgDictionary {
        codes: vec![or_io::hash::string_hash_str(name)],
        entries: vec![Some(Box::new(T::texture(name)))],
        ..Default::default()
    }
}

/// A drawable carrying the texture `texture` in its shader group's dictionary.
// The struct update the lint asks for does not compile: both types hold private fields.
#[allow(clippy::field_reassign_with_default)]
fn drawable_with<T: Fixture>(texture: &str) -> RmcDrawable<T> {
    let mut group = GrmShaderGroup::<T>::default();
    group.texture_dictionary = Some(Box::new(dictionary_of::<T>(texture)));
    let mut drawable = RmcDrawable::<T>::default();
    drawable.shader_group = Some(Box::new(group));
    drawable
}

/// An effect firing an emitter rule and a particle rule, a texture of its own and a model carrying another.
pub(crate) fn a_list<T: Fixture>() -> PtxFxList<T> {
    let mut fx = PtxFxList::<T>::default();
    assert!(list::add_effect(&mut fx, "fx"));
    assert!(list::add_emitter_rule(&mut fx, "em"));
    assert!(list::add_particle_rule(&mut fx, "pt"));
    if let Some(effect) = list::effect_rules_mut(&mut fx).next() {
        effect.timeline.events.push(Some(Box::new(PtxEventEmitter {
            emitter_rule_name: "em".into(),
            particle_rule_name: "pt".into(),
            ..Default::default()
        })));
    }
    fx.texture_dict = Some(Box::new(dictionary_of::<T>("spark")));
    fx.model_dict = Some(Box::new(PgDictionary {
        codes: vec![MODEL],
        entries: vec![Some(Box::new(drawable_with::<T>("smoke")))],
        ..Default::default()
    }));
    fx
}

/// A fragment whose common drawable carries the texture `smoke`.
// The struct update the lint asks for does not compile: both types hold private fields.
#[allow(clippy::field_reassign_with_default)]
pub(crate) fn a_fragment<T: Fixture>() -> GtaFragType<T> {
    let mut common = FragDrawable::<T>::default();
    common.base = drawable_with::<T>("smoke");
    let mut fragment = GtaFragType::<T>::default();
    fragment.base.common_drawable = Some(Box::new(common));
    fragment
}

/// Whether the Outline, drawn too short to show every row unscrolled, shows a row labelled `label`
/// once it has settled.
pub(crate) fn the_outline_shows(state: &mut AppState, label: &str) -> bool {
    the_outline_settles_with(state, |screen, output| {
        let update = output.platform_output.accesskit_update?;
        Some(update.nodes.iter().any(|(_, node)| {
            let centre = node
                .bounds()
                .map(|b| egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32));
            node.label().is_some_and(|text| text.contains(label))
                && centre.is_some_and(|at| screen.contains(at))
        }))
    })
}

/// Whether the Outline, settled as above, shows a row labelled `label` in the colour of a selected
/// row; egui does not tell a screen reader which row of a list is selected.
pub(crate) fn the_outline_selects(state: &mut AppState, label: &str) -> bool {
    // The palette it compares with is the process's: a theme test must not flip it between the draw and the read
    let _serial = crate::ui::theme::serial();
    /// The colour of the last section of the text `shape` paints that holds `label`, which is the
    /// row's label after its icon, where the text is on the screen.
    fn colour_of(shape: &egui::Shape, label: &str, screen: egui::Rect) -> Option<egui::Color32> {
        match shape {
            egui::Shape::Vec(shapes) => shapes
                .iter()
                .find_map(|shape| colour_of(shape, label, screen)),
            egui::Shape::Text(text)
                if text.galley.text().contains(label) && screen.contains(text.pos) =>
            {
                text.galley.job.sections.last().map(|s| s.format.color)
            }
            _ => None,
        }
    }
    the_outline_settles_with(state, |screen, output| {
        let colour = (output.shapes.iter()).find_map(|c| colour_of(&c.shape, label, screen));
        Some(colour == Some(theme::ACCENT_TEXT.get()))
    })
}

/// Draws the Outline for forty frames on a screen too short to show every row unscrolled, and
/// answers what `judge` said of the last frame it judged.
fn the_outline_settles_with(
    state: &mut AppState,
    mut judge: impl FnMut(egui::Rect, egui::FullOutput) -> Option<bool>,
) -> bool {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 70.0));
    let mut shown = false;
    for frame in 0..40 {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(f64::from(frame) / 30.0),
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| {
            crate::ui::panels::hierarchy::draw_outline(ui, state)
        });
        if let Some(judged) = judge(screen, output) {
            shown = judged;
        }
    }
    shown
}

pub(crate) fn opened(path: &std::path::Path, asset: or_io::Asset) -> (AppState, DocumentId) {
    let mut state = AppState::from_prefs(Prefs::default());
    let doc = state.insert_document(path.to_path_buf(), DocPayload::Resource(asset), None, None);
    (state, doc)
}

/// Whether the viewport's row of controls, drawn at the default window size, shows `text`.
pub(crate) fn the_row_shows(state: &mut AppState, text: &str) -> bool {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    (the_row(&ctx, state, Vec::new()).iter()).any(|(shown, _)| shown.contains(text))
}

/// One frame of the viewport's row of controls at the default window size, given `events`: what
/// it shows, and where.
fn the_row(
    ctx: &egui::Context,
    state: &mut AppState,
    events: Vec<egui::Event>,
) -> Vec<(String, egui::Pos2)> {
    let rect = egui::Rect::from_min_size(egui::pos2(300.0, 40.0), egui::vec2(800.0, 500.0));
    let input = egui::RawInput {
        events,
        ..Default::default()
    };
    let output = ctx.run_ui(input, |ui| {
        crate::ui::panels::viewport::drawable_row::draw(ui, rect, rect.top() + 36.0, state)
    });
    let nodes = output.platform_output.accesskit_update.map(|u| u.nodes);
    (nodes.unwrap_or_default().iter())
        .filter_map(|(_, node)| {
            let shown = node.value().or(node.label())?;
            let b = node.bounds()?;
            let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
            Some((shown.to_string(), at))
        })
        .collect()
}

/// Click the control the viewport's row labels `label`, as a pointer does; whether there is one.
pub(crate) fn click_in_the_row(state: &mut AppState, label: &str) -> bool {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let shown = the_row(&ctx, state, Vec::new());
    let Some(at) = (shown.into_iter()).find_map(|(text, at)| text.contains(label).then_some(at))
    else {
        return false;
    };
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    the_row(
        &ctx,
        state,
        vec![egui::Event::PointerMoved(at), press(true)],
    );
    the_row(&ctx, state, vec![press(false)]);
    true
}

/// How many rows of the Outline, drawn on a screen tall enough to show every one, are labelled `label`.
pub(crate) fn the_outline_rows_labelled(state: &mut AppState, label: &str) -> usize {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 4000.0));
    let mut rows = 0;
    for frame in 0..6 {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(f64::from(frame) / 30.0),
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| {
            crate::ui::panels::hierarchy::draw_outline(ui, state)
        });
        let nodes = output.platform_output.accesskit_update.map(|u| u.nodes);
        rows = (nodes.into_iter().flatten())
            .filter(|(_, node)| node.label().is_some_and(|text| text.contains(label)))
            .count();
    }
    rows
}
