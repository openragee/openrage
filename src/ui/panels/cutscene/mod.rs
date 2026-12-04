//! A GTA V cutscene in the Document panel: a bar that plays it over its metadata view, and while it
//! plays the viewport through its camera, its timeline and its cast.

mod timeline;

use std::sync::Arc;

use or_renderer::ShadingMode;

use crate::render::viewport::CameraInputs;
use crate::render::RenderBridge;
use crate::state::cutscene::{is_cutscene, Reading};
use crate::state::{AppState, DocumentId};
use crate::ui::panels;
use crate::ui::theme;
use crate::ui::timeline::TimelineState;

/// What the view keeps between frames besides the session.
#[derive(Default)]
struct View {
    /// Whether the metadata view is shown in place of the playing cutscene.
    metadata: bool,
    timeline: TimelineState,
    /// The rows built for the cutscene shown, by its document.
    rows: Option<(DocumentId, Arc<timeline::CutsceneTimeline>)>,
    /// The scene and pose last written to the viewport.
    written: Option<(u64, u64)>,
}

impl crate::ui::panel_state::PanelState for View {
    const KEY: &'static str = "cutscene_view";
}

/// Whether the active document is a cutscene, which [`draw_document`] draws.
pub fn is_cut(state: &AppState) -> bool {
    state
        .active_document()
        .is_some_and(|d| is_cutscene(&d.payload))
}

/// The active cutscene document: the bar that plays it, then the cutscene playing or its metadata view.
pub fn draw_document(ui: &mut egui::Ui, state: &mut AppState, bridge: Option<&mut RenderBridge>) {
    let Some(doc) = state.active_document().map(|d| d.id) else {
        return;
    };
    let playing = state.cutscene().is_some_and(|s| s.document == doc);
    let metadata = state.panels.get_or_default_mut::<View>().metadata;
    ui.horizontal(|ui| {
        if !playing {
            if ui.button(tr!("Play cutscene")).clicked() {
                if let Err(why) = state.play_cutscene(doc) {
                    state
                        .toasts
                        .error(tr!("The cutscene does not play: {why}", why = why));
                }
                state.panels.get_or_default_mut::<View>().metadata = false;
            }
            ui.label(
                egui::RichText::new(tr!(
                    "Plays its cast, its camera and its cuts, read from the active install"
                ))
                .small()
                .color(theme::TEXT_SECONDARY),
            );
            return;
        }
        let label = match metadata {
            true => tr!("Show the cutscene"),
            false => tr!("Show the metadata"),
        };
        if ui.button(label).clicked() {
            state.panels.get_or_default_mut::<View>().metadata = !metadata;
        }
        if ui.button(tr!("Stop the cutscene")).clicked() {
            state.stop_cutscene();
        }
    });
    let playing = state.cutscene().is_some_and(|s| s.document == doc);
    if !playing || metadata {
        panels::meta_editor::draw(ui, state);
        return;
    }
    draw_playing(ui, state, bridge, doc);
}

fn draw_playing(
    ui: &mut egui::Ui,
    state: &mut AppState,
    bridge: Option<&mut RenderBridge>,
    doc: DocumentId,
) {
    let dt = ui.input(|i| i.stable_dt).min(0.1);
    state.step_cutscene(dt);
    let busy =
        (state.cutscene()).is_some_and(|s| s.transport.playing || s.reading != Reading::Done);
    if busy {
        ui.ctx().request_repaint();
    }

    let full = ui.available_rect_before_wrap();
    ui.allocate_rect(full, egui::Sense::hover());
    let side_width = (full.width() * 0.26).clamp(170.0, 300.0);
    let side = egui::Rect::from_min_max(egui::pos2(full.max.x - side_width, full.min.y), full.max);
    let main = egui::Rect::from_min_max(full.min, egui::pos2(side.min.x - 6.0, full.max.y));
    let timeline_height = (main.height() * 0.34).clamp(120.0, 280.0);
    let view = egui::Rect::from_min_max(
        main.min,
        egui::pos2(main.max.x, main.max.y - timeline_height),
    );
    let below = egui::Rect::from_min_max(egui::pos2(main.min.x, view.max.y + 4.0), main.max);

    draw_view(
        &mut ui.new_child(egui::UiBuilder::new().max_rect(view)),
        state,
        bridge,
        doc,
    );
    draw_timeline(
        &mut ui.new_child(egui::UiBuilder::new().max_rect(below)),
        state,
        doc,
    );
    draw_cast(
        &mut ui.new_child(egui::UiBuilder::new().max_rect(side)),
        state,
    );
}

fn draw_view(
    ui: &mut egui::Ui,
    state: &mut AppState,
    bridge: Option<&mut RenderBridge>,
    doc: DocumentId,
) {
    let rect = ui.available_rect_before_wrap();
    let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
    let Some(bridge) = bridge else {
        ui.painter().rect_filled(rect, 0.0, theme::BG_L2);
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            tr!("Viewport (renderer not initialized)"),
            egui::FontId::default(),
            theme::TEXT_SECONDARY.get(),
        );
        return;
    };
    let ppp = ui.ctx().pixels_per_point();
    bridge.set_desired_size(
        (rect.width() * ppp).round() as u32,
        (rect.height() * ppp).round() as u32,
    );
    // The cast is drawn by the viewport's own plain modes: the game's passes are prepared for one document's drawables.
    if matches!(bridge.mode(), ShadingMode::Shaded | ShadingMode::Wireframe) {
        bridge.set_mode(ShadingMode::Material);
    }
    bridge.refresh_lines(state);
    let mut written = state.panels.get_or_default_mut::<View>().written;
    match state.cutscene().and_then(|s| Some((s.scene.as_ref()?, s))) {
        Some((scene, session)) => {
            bridge.draw_cutscene(scene, &session.posed, session.pose_revision, &mut written);
        }
        None => bridge.refresh_dressed_as(None, None),
    }
    state.panels.get_or_default_mut::<View>().written = written;

    let mut inputs = CameraInputs::default();
    if response.dragged_by(egui::PointerButton::Middle)
        || (response.dragged_by(egui::PointerButton::Primary) && ui.input(|i| i.modifiers.shift))
    {
        inputs.pan = response.drag_delta();
    } else if response.dragged_by(egui::PointerButton::Primary) {
        inputs.orbit = response.drag_delta();
    }
    if response.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta);
        if scroll.y != 0.0 {
            inputs.zoom = (scroll.y / 80.0).clamp(-2.0, 2.0);
        }
    }
    let moved =
        inputs.orbit != egui::Vec2::ZERO || inputs.pan != egui::Vec2::ZERO || inputs.zoom != 0.0;
    // Moving the view takes it off the cutscene's camera.
    if moved {
        if let Some(session) = state.cutscene_mut() {
            session.cutscene_camera = false;
        }
    }
    let through = (state.cutscene())
        .filter(|s| s.cutscene_camera)
        .and_then(|s| s.camera.clone());
    match through {
        Some(camera) => state.set_document_camera(doc, camera),
        None => bridge.push_inputs(inputs),
    }

    match bridge.texture_id() {
        Some(texture) => {
            ui.painter().image(
                texture,
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        None => {
            ui.painter().rect_filled(rect, 0.0, theme::BG_L2);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                tr!("Initializing viewport…"),
                egui::FontId::default(),
                theme::TEXT_SECONDARY.get(),
            );
        }
    }
    ui.painter().rect_stroke(
        rect,
        0.0,
        egui::Stroke::new(1.0_f32, theme::BORDER),
        egui::StrokeKind::Inside,
    );
    if let Some(caption) = state.cutscene().map(caption) {
        ui.painter().text(
            rect.left_top() + egui::vec2(8.0, 8.0),
            egui::Align2::LEFT_TOP,
            caption,
            egui::FontId::proportional(12.0),
            theme::TEXT_PRIMARY.get(),
        );
    }
}

/// What the corner of the view says: where the playhead is, and what is still being read.
fn caption(session: &crate::state::cutscene::Session) -> String {
    let frame = &session.frame;
    let mut text = tr!(
        "{time} s · section {section} of {sections}",
        time = format!("{:.2}", frame.time),
        section = frame.section + 1,
        sections = session.sections.len()
    );
    let cuts = session.cut.camera_cuts();
    if let Some(cut) = frame.camera_cut.and_then(|at| cuts.get(at)) {
        text.push_str(" · ");
        text.push_str(&tr!("cut {name}", name = cut.name));
    }
    if let Reading::Busy(what) = &session.reading {
        text.push('\n');
        text.push_str(what);
    }
    text
}

fn draw_timeline(ui: &mut egui::Ui, state: &mut AppState, doc: DocumentId) {
    let Some(cut) = state.cutscene().map(|s| Arc::clone(&s.cut)) else {
        return;
    };
    let view = state.panels.get_or_default_mut::<View>();
    let rows = match &view.rows {
        Some((shown, rows)) if *shown == doc && Arc::ptr_eq(&rows.cut, &cut) => Arc::clone(rows),
        _ => {
            let rows = Arc::new(timeline::CutsceneTimeline::of(cut));
            view.rows = Some((doc, Arc::clone(&rows)));
            rows
        }
    };
    view.timeline.ensure_subject(doc.raw());
    let mut timeline = std::mem::take(&mut view.timeline);
    let Some(session) = state.cutscene_mut() else {
        return;
    };
    let output = crate::ui::timeline::draw(ui, &*rows, &mut session.transport, &mut timeline);
    if let Some(time) = output.seek_to {
        session.transport.seek(time);
    }
    state.panels.get_or_default_mut::<View>().timeline = timeline;
}

fn draw_cast(ui: &mut egui::Ui, state: &mut AppState) {
    let Some(session) = state.cutscene_mut() else {
        return;
    };
    ui.add_enabled_ui(session.cut.camera().is_some(), |ui| {
        ui.checkbox(&mut session.cutscene_camera, tr!("Cutscene camera"))
            .on_hover_text(tr!(
                "Seen through the cutscene's own camera; untick it, or drag the view, to move freely"
            ));
    });
    if let Reading::Busy(what) = &session.reading {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(egui::RichText::new(what.as_str()).small());
        });
    }
    ui.separator();
    ui.label(egui::RichText::new(tr!("Cast")).strong());
    let cast: Vec<(i32, String, String)> = session
        .cut
        .cast()
        .map(|o| (o.id, o.display_name(), o.kind.label().to_string()))
        .collect();
    egui::ScrollArea::vertical()
        .id_salt("cutscene_cast")
        .show(ui, |ui| {
            for (id, name, kind) in cast {
                let mut shown = !session.hidden.contains(&id);
                let row = ui.checkbox(&mut shown, format!("{name} ({kind})"));
                let detail = match (session.cast.get(&id), session.missing.get(&id)) {
                    (Some(model), _) => model.file.clone(),
                    (None, Some(why)) => why.clone(),
                    (None, None) => tr!("not read yet").to_string(),
                };
                row.on_hover_text(detail);
                if session.missing.contains_key(&id) {
                    ui.label(
                        egui::RichText::new(tr!("no model"))
                            .small()
                            .color(theme::WARNING),
                    );
                }
                match shown {
                    true => session.hidden.remove(&id),
                    false => session.hidden.insert(id),
                };
            }
            if !session.notes.is_empty() {
                ui.separator();
                for note in &session.notes {
                    ui.label(
                        egui::RichText::new(note.as_str())
                            .small()
                            .color(theme::WARNING),
                    );
                }
            }
            ui.separator();
            ui.label(
                egui::RichText::new(tr!(
                    "Lights, sound, subtitles and the world around the scene are not drawn yet"
                ))
                .small()
                .color(theme::TEXT_SECONDARY),
            );
        });
}
