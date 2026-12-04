//! The GTA VI cutscenes panel: the install's cutscenes, searchable by name, and one played on the
//! shared timeline in the World view, the camera following its shots or left free, each cast member
//! marked where its clip puts it.

use std::collections::HashSet;
use std::sync::Arc;

use glam::Vec3;
use or_io::gta6::cutscene::EntityKind;
use or_transport::{TimeRange, Transport};

use crate::state::gta6::cutscene::{self as model, Frame, Listing, Loading, Placement, Played};
use crate::state::AppState;
use crate::ui::panel_registry::PanelId;
use crate::ui::theme;
use crate::ui::timeline::{
    self, ChannelRow, RowEvents, RowId, RowKind, SpanEvent, TimelineSource, TimelineState,
};

/// The panel's id in the registry.
pub const ID: PanelId = "gta6_cutscenes";
/// The most the list of cutscenes takes of the panel's height.
const LIST_HEIGHT: f32 = 180.0;
/// The most the timeline takes of the panel's height.
const TIMELINE_HEIGHT: f32 = 220.0;
const KIND_SHOTS: u8 = 0;
const KIND_CAST: u8 = 1;
/// A cast member's mark on the World view, in points.
const MARK_RADIUS: f32 = 5.0;

/// What the panel holds between frames.
#[derive(Default)]
struct CutscenesView {
    listing: Listing,
    loading: Loading,
    filter: String,
    selected: Option<String>,
    transport: Transport,
    rows: TimelineState,
    /// Whether the World view's camera follows the cutscene's shots.
    follow: bool,
    hidden: HashSet<u32>,
    placement: Placement,
    /// The cutscene the placement was last set for.
    placed_for: Option<String>,
    built: Option<(Arc<Played>, Arc<CutsceneTimeline>)>,
    /// What the World view marks: each cast member's place and label, as last laid out.
    marks: Vec<(Vec3, String)>,
}

impl crate::ui::panel_state::PanelState for CutscenesView {
    const KEY: &'static str = "gta6_cutscenes";
}

/// The rows of one cutscene: its shots, then a row per cast member with the clips it plays.
struct CutsceneTimeline {
    rows: Vec<ChannelRow>,
    spans: Vec<Vec<(TimeRange, String)>>,
    bounds: TimeRange,
    summary: String,
}

fn hash_label(hash: u32) -> String {
    format!("hash_{hash:08X}")
}

impl CutsceneTimeline {
    fn of(played: &Played) -> Self {
        let laid = &played.cutscene;
        let label = |id: u32| {
            played
                .scene
                .entity(id)
                .map_or_else(|| hash_label(id), |e| e.label.clone())
        };
        let shots_row = ChannelRow::group(RowId::new(KIND_SHOTS, 0, 0), tr!("Camera shots"));
        let mut rows = vec![shots_row.with_kind(RowKind::Track)];
        let shots = (laid.shots.iter().enumerate())
            .map(|(k, s)| {
                let camera = s
                    .camera
                    .map_or_else(String::new, |c| format!(" {}", label(c)));
                (
                    TimeRange::new(s.start, s.end.max(s.start)),
                    format!("{}{camera}", k + 1),
                )
            })
            .collect();
        let mut spans = vec![shots];
        let cast = played.scene.entities.iter().filter(|e| e.kind.is_cast());
        for (k, entity) in cast.enumerate() {
            let id = RowId::new(KIND_CAST, u32::try_from(k).unwrap_or(u32::MAX), 0);
            rows.push(ChannelRow::group(id, entity.label.clone()).with_kind(RowKind::Track));
            let own = (laid.tracks.iter())
                .filter(|t| t.entity == entity.id)
                .map(|t| {
                    (
                        TimeRange::new(t.play.start, t.play.end.max(t.play.start)),
                        label(t.play.clip.clip),
                    )
                });
            spans.push(own.collect());
        }
        let summary = format!(
            "{} · {}",
            tr_n!("{count} shot", "{count} shots", laid.shots.len()),
            tr_n!("{count} clip", "{count} clips", laid.tracks.len())
        );
        Self {
            rows,
            spans,
            bounds: TimeRange::new(0.0, laid.duration.max(1.0)),
            summary,
        }
    }
}

impl TimelineSource for CutsceneTimeline {
    fn bounds(&self) -> TimeRange {
        self.bounds
    }

    fn rows(&self) -> &[ChannelRow] {
        &self.rows
    }

    fn row_events(&self, row: usize, view: TimeRange, out: &mut RowEvents) {
        out.clear();
        let shown = (self.spans.get(row).into_iter().flatten())
            .enumerate()
            .filter(|(_, (range, _))| range.end >= view.start && range.start <= view.end);
        for (k, (range, label)) in shown {
            // Alternate shades show where one shot cuts to the next.
            let colour = match row == 0 && k % 2 == 1 {
                true => theme::SUCCESS.get(),
                false => theme::ACCENT.get(),
            };
            out.spans.push(SpanEvent {
                range: *range,
                colour,
                label: Some(label.clone()),
            });
        }
    }

    fn read_only_reason(&self) -> Option<&str> {
        Some(tr!("a cutscene plays as its scene file states it"))
    }

    fn summary(&self) -> String {
        self.summary.clone()
    }
}

fn kind_label(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Ped => tr!("Character"),
        EntityKind::Object => tr!("Prop"),
        EntityKind::Vehicle => tr!("Vehicle"),
        EntityKind::Camera => tr!("Camera"),
        EntityKind::Light => tr!("Light"),
        EntityKind::Other => tr!("Other"),
    }
}

/// Draw the panel: with no GTA VI folder set, what to do about it.
pub fn draw(ui: &mut egui::Ui, state: &mut AppState) {
    let Some(root) = crate::state::gta_vi::install(&state.prefs).map(|(_, root)| root.clone())
    else {
        theme::empty_message(
            ui,
            tr!("Set the GTA VI folder in Settings ▸ Games to list its cutscenes"),
        );
        return;
    };
    let rpf9 = state.gta6.rpf9.clone();
    let view = state.panels.get_or_default_mut::<CutscenesView>();
    let rows = match view.listing.of(&root, &rpf9) {
        None => {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new());
                ui.label(tr!("Listing the cutscenes of the GTA VI install…"));
            });
            ui.ctx().request_repaint();
            return;
        }
        Some(Err(why)) => {
            let why = tr!("The cutscenes are not listed: {why}", why = why);
            ui.label(egui::RichText::new(why).color(theme::WARNING));
            return;
        }
        Some(Ok(rows)) if rows.is_empty() => {
            theme::empty_message(
                ui,
                tr!("No cutscene was found: the story packs' cinematic folders are not named"),
            );
            return;
        }
        Some(Ok(rows)) => rows,
    };
    ui.add(
        egui::TextEdit::singleline(&mut view.filter)
            .hint_text(tr!("Search cutscenes by name"))
            .desired_width(f32::INFINITY),
    );
    let wanted = view.filter.to_ascii_lowercase();
    let shown: Vec<_> = (rows.iter())
        .filter(|r| wanted.is_empty() || r.name.to_ascii_lowercase().contains(&wanted))
        .collect();
    ui.label(
        egui::RichText::new(tr!(
            "{shown} of {all} cutscenes",
            shown = shown.len(),
            all = rows.len()
        ))
        .small()
        .color(theme::TEXT_SECONDARY),
    );
    let line = ui.text_style_height(&egui::TextStyle::Body);
    egui::ScrollArea::vertical()
        .id_salt("gta6_cutscene_list")
        .max_height(LIST_HEIGHT)
        .show_rows(ui, line, shown.len(), |ui, range| {
            for row in &shown[range] {
                let picked = view.selected.as_deref() == Some(row.name.as_str());
                if ui
                    .selectable_label(picked, row.name.as_str())
                    .on_hover_text(row.group.as_str())
                    .clicked()
                    && !picked
                {
                    view.selected = Some(row.name.clone());
                    view.transport = Transport::default();
                }
            }
        });
    ui.separator();
    let Some(row) = view
        .selected
        .as_deref()
        .and_then(|n| rows.iter().find(|r| r.name == n))
    else {
        theme::empty_message(ui, tr!("Pick a cutscene to play it in the World view"));
        return;
    };
    let played = match view.loading.of(row, &rows, &rpf9) {
        None => {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new());
                ui.label(tr!("Reading the cutscene and the clips it plays…"));
            });
            ui.ctx().request_repaint();
            return;
        }
        Some(Err(why)) => {
            let why = tr!("The cutscene is not read: {why}", why = why);
            ui.label(egui::RichText::new(why).color(theme::WARNING));
            return;
        }
        Some(Ok(played)) => played,
    };
    draw_played(ui, state, &played);
}

/// The controls, cast and timeline of the cutscene read.
fn draw_played(ui: &mut egui::Ui, state: &mut AppState, played: &Arc<Played>) {
    let camera_now = crate::state::gta6_world::worldview::viewer(&state.gta6.world)
        .camera
        .clone();
    let view = state.panels.get_or_default_mut::<CutscenesView>();
    // A cutscene first shown is set down where the World view's camera stands.
    if view.placed_for.as_deref() != Some(played.row.name.as_str()) {
        view.placed_for = Some(played.row.name.clone());
        view.placement = Placement {
            origin: camera_now.position,
            heading: 0.0,
        };
    }
    let laid = &played.cutscene;
    ui.label(tr!(
        "{name}: {seconds} s, play list {playlist} of {playlists}",
        name = played.row.name,
        seconds = format!("{:.1}", laid.duration),
        playlist = played.playlist + 1,
        playlists = played.scene.playlists.len()
    ));
    if !played.missing.is_empty() {
        let why = tr_n!(
            "{count} clip dictionary was not read, so what it moves stays still: {why}",
            "{count} clip dictionaries were not read, so what they move stays still: {why}",
            played.missing.len(),
            why = played.missing.join("; ")
        );
        ui.label(egui::RichText::new(why).small().color(theme::WARNING));
    }
    if !laid.unresolved.is_empty() {
        let names: Vec<String> = laid.unresolved.iter().map(|h| hash_label(*h)).collect();
        let why = tr!(
            "Scenes its sections play and that were not found: {names}",
            names = names.join(", ")
        );
        ui.label(egui::RichText::new(why).small().color(theme::WARNING));
    }
    ui.horizontal(|ui| {
        ui.radio_value(&mut view.follow, true, tr!("Cutscene camera"));
        ui.radio_value(&mut view.follow, false, tr!("Free camera"));
    });
    ui.horizontal(|ui| {
        ui.label(tr!("Scene origin"));
        for axis in 0..3 {
            ui.add(egui::DragValue::new(&mut view.placement.origin[axis]).speed(0.1));
        }
        ui.label(tr!("Heading"));
        ui.add(
            egui::DragValue::new(&mut view.placement.heading)
                .speed(1.0)
                .suffix("°"),
        );
    });
    if ui
        .button(tr!("Set the scene down where the camera stands"))
        .on_hover_text(tr!(
            "A scene states no place in the world: a mission sets it down, so the view does"
        ))
        .clicked()
    {
        view.placement = Placement {
            origin: camera_now.position,
            heading: camera_now.yaw.to_degrees(),
        };
    }

    let cached = (view.built.as_ref())
        .filter(|(p, _)| Arc::ptr_eq(p, played))
        .map(|(_, source)| Arc::clone(source));
    let source = match cached {
        Some(source) => source,
        None => {
            let source = Arc::new(CutsceneTimeline::of(played));
            view.built = Some((Arc::clone(played), Arc::clone(&source)));
            source
        }
    };
    view.rows.ensure_subject(u64::from(played.row.hash));
    let size = egui::vec2(
        ui.available_width(),
        TIMELINE_HEIGHT.min(ui.available_height() * 0.5),
    );
    let CutscenesView {
        rows, transport, ..
    } = &mut *view;
    ui.allocate_ui(size, |ui| {
        let output = timeline::draw(ui, &*source, transport, rows);
        if let Some(time) = output.seek_to {
            transport.time = transport.range.clamp(time);
        }
    });
    view.transport.tick(ui.input(|i| i.stable_dt));
    if view.transport.playing {
        ui.ctx().request_repaint();
    }
    let t = view.transport.time;
    let frame = played.frame(t, &view.placement);
    draw_shot(ui, played, &frame);
    draw_cast(ui, played, &frame, &mut view.hidden);
    let marks = (frame.cast.iter())
        .filter(|(id, _)| !view.hidden.contains(id))
        .filter_map(|(id, at)| Some((*at, played.scene.entity(*id)?.label.clone())))
        .collect();
    view.marks = marks;
    let follow = view.follow;
    if let (true, Some(camera)) = (follow, frame.camera) {
        let mut viewer = crate::state::gta6_world::worldview::viewer(&state.gta6.world);
        let forward = camera.forward;
        if forward != Vec3::ZERO {
            viewer.camera.position = camera.position;
            viewer.camera.yaw = (-forward.x).atan2(forward.y);
            viewer.camera.pitch = forward.z.clamp(-1.0, 1.0).asin();
        }
        if let Some(fov) = camera.fov {
            viewer.camera.fov_y = fov.to_radians();
        }
    }
}

/// The shot on screen, its time-cycle modifiers and the lights it switches on.
fn draw_shot(ui: &mut egui::Ui, played: &Played, frame: &Frame) {
    let Some(shot) = frame
        .shot
        .and_then(|s| Some((s, played.cutscene.shots.get(s)?)))
    else {
        ui.label(
            egui::RichText::new(tr!("This play list has no camera shot"))
                .color(theme::TEXT_SECONDARY),
        );
        return;
    };
    let (k, shot) = shot;
    let camera = shot.camera.map_or_else(
        || tr!("no camera").to_string(),
        |c| {
            played
                .scene
                .entity(c)
                .map_or_else(|| hash_label(c), |e| e.label.clone())
        },
    );
    ui.label(tr!(
        "Shot {shot} of {shots}: {camera}",
        shot = k + 1,
        shots = played.cutscene.shots.len(),
        camera = camera
    ));
    if frame.camera.is_none() {
        let why = tr!("The shot's camera clip was not read, so the camera stays where it is");
        ui.label(egui::RichText::new(why).small().color(theme::WARNING));
    }
    let modifiers: Vec<String> = shot.modifiers.iter().map(|m| hash_label(*m)).collect();
    if !modifiers.is_empty() {
        ui.label(tr!(
            "Time-cycle modifiers: {names}",
            names = modifiers.join(", ")
        ));
    }
    let lights: Vec<String> = (shot.lights.iter())
        .map(|l| {
            played
                .scene
                .entity(*l)
                .map_or_else(|| hash_label(*l), |e| e.label.clone())
        })
        .collect();
    if !lights.is_empty() {
        ui.label(tr_n!(
            "{count} light on: {names}",
            "{count} lights on: {names}",
            lights.len(),
            names = lights.join(", ")
        ));
    }
}

/// Each cast member, with what draws it and a box that hides its mark.
fn draw_cast(ui: &mut egui::Ui, played: &Played, frame: &Frame, hidden: &mut HashSet<u32>) {
    ui.label(egui::RichText::new(tr!("Cast")).strong());
    let cast = played.scene.entities.iter().filter(|e| e.kind.is_cast());
    for entity in cast {
        let model_name = played.models.get(&entity.id).map(String::as_str);
        let drawn = model::cast_member_model(entity, model_name);
        ui.horizontal(|ui| {
            let mut shown = !hidden.contains(&entity.id);
            if ui.checkbox(&mut shown, entity.label.as_str()).changed() {
                match shown {
                    true => hidden.remove(&entity.id),
                    false => hidden.insert(entity.id),
                };
            }
            let mut said = kind_label(entity.kind).to_string();
            if let Some(name) = model_name {
                said.push_str(&format!(" · {name}"));
            }
            if let Some(preset) = entity.preset {
                said.push_str(&format!(
                    " · {}",
                    tr!("preset {hash}", hash = hash_label(preset))
                ));
            }
            if let Some(tint) = entity.tint {
                said.push_str(&format!(" · {}", tr!("tint {tint}", tint = tint)));
            }
            if !frame.cast.iter().any(|(id, _)| *id == entity.id) {
                said.push_str(&format!(" · {}", tr!("not placed now")));
            }
            if drawn.is_empty() {
                said.push_str(&format!(" · {}", tr!("marked, no model drawn")));
            }
            ui.label(
                egui::RichText::new(said)
                    .small()
                    .color(theme::TEXT_SECONDARY),
            );
        });
    }
}

/// Mark each shown cast member of the cutscene being played on the World view, with its name.
pub(crate) fn paint_cast(
    painter: &egui::Painter,
    state: &AppState,
    screen: &or_world::gizmo::View,
) {
    let Some(view) = state.panels.get::<CutscenesView>() else {
        return;
    };
    for (at, label) in &view.marks {
        let Some(point) = screen.project(*at) else {
            continue;
        };
        let point = egui::pos2(point.x, point.y);
        painter.circle_filled(point, MARK_RADIUS, theme::ACCENT.get());
        painter.text(
            point + egui::vec2(MARK_RADIUS + 2.0, 0.0),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(12.0),
            theme::TEXT_PRIMARY.get(),
        );
    }
}
