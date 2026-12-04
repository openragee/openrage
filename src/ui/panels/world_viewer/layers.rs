//! The layers of a world in the World screen: the section that switches them, the items painted
//! over the frame, the legend, and the item a click takes before what stands behind it.
//!
//! ⚠ The items are painted by egui over the frame's image and by no pass of the renderer: they
//! are not tested against the depth of the world, so a wall does not hide them, and the section
//! says so. With no layer on nothing is painted and nothing is asked.

use std::sync::Arc;

use glam::{Vec2, Vec3};
use or_world::gizmo::View;
use or_world::layers::{LayerId, LayerItem, LayerKind, LayerPreset, LayersAnswer, Shape};

use crate::state::world_session::layers::{LayerPick, LayerPicture, Layers};
use crate::state::world_session::WorldSession;
use crate::state::AppState;
use crate::ui::accessible_name::named;
use crate::ui::theme;

/// How near the pointer is to an item's line to take it, in pixels.
const PICK_PIXELS: f32 = 8.0;
/// The most categories the legend lists.
const LEGEND_ROWS: usize = 8;
/// The colours categories are told by, each far from its neighbours in hue.
const PALETTE: [[u8; 3]; 10] = [
    [86, 180, 233],
    [230, 159, 0],
    [0, 200, 140],
    [240, 228, 66],
    [213, 94, 0],
    [204, 121, 167],
    [120, 210, 90],
    [150, 130, 255],
    [255, 120, 120],
    [200, 200, 200],
];

/// The colour of the category `category`: the same word the same colour, in every answer.
pub fn colour_of(category: &str) -> egui::Color32 {
    let mut hash = 0x811C_9DC5u32;
    for byte in category.bytes() {
        hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    }
    let [r, g, b] = PALETTE[hash as usize % PALETTE.len()];
    egui::Color32::from_rgb(r, g, b)
}

/// What the section and the view read of a session's layers, taken once a frame.
pub(super) struct Shown {
    pub kinds: Vec<LayerKind>,
    pub presets: Vec<LayerPreset>,
    pub shown: Vec<(LayerId, f32)>,
    pub picture: Option<Arc<LayerPicture>>,
    pub picked: Option<LayerPick>,
}

impl Shown {
    /// The layers of `layers` as they stand this frame.
    pub fn of(layers: &Layers) -> Self {
        Self {
            kinds: layers.kinds.clone(),
            presets: layers.presets.clone(),
            shown: layers.shown().to_vec(),
            picture: layers.picture().cloned(),
            picked: layers.picked().cloned(),
        }
    }
}

/// What the answer `picture` holds of the layer `layer`: how many items, and how many its count left out; `None` where the answer is none of it.
pub fn counts_of(picture: &LayerPicture, layer: LayerId) -> Option<(usize, usize)> {
    let answer = picture.answer.as_ref().ok()?;
    let of = answer.layers.iter().find(|of| of.layer == layer)?;
    Some((of.items.len(), of.left_out))
}

/// The line under a layer that is on: what the last answer holds of it.
pub fn count_line(picture: Option<&LayerPicture>, layer: LayerId, radius: f32) -> String {
    match picture.and_then(|picture| counts_of(picture, layer)) {
        Some((count, 0)) => tr!(
            "Within {radius} m: {count}",
            radius = radius.round() as u32,
            count = count
        ),
        Some((count, left)) => tr!(
            "Within {radius} m: {count} nearest drawn, {left} more left out",
            radius = radius.round() as u32,
            count = count,
            left = left
        ),
        None => tr!("Being read…").to_owned(),
    }
}

/// The lines the Selection section says of a layer's item: what it is, where it stands, the file that states it and its address.
pub fn selection_lines(picked: &LayerPick, kinds: &[LayerKind]) -> Vec<String> {
    let layer = (kinds.iter().find(|kind| kind.id == picked.layer))
        .map_or_else(String::new, |kind| {
            crate::i18n::tr(kind.label.key()).to_owned()
        });
    vec![
        tr!(
            "{layer}: {category}",
            layer = layer,
            category = picked.category
        ),
        tr!("At {place}", place = super::plain::position_text(picked.at)),
        tr!("Stated by {file}", file = picked.file),
        tr!("Address: {address}", address = picked.address),
    ]
}

fn said(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).color(theme::TEXT_SECONDARY));
}

impl Shown {
    /// What the Selection section says of the item picked, where one is.
    pub fn selected(&self, ui: &mut egui::Ui) {
        let Some(picked) = &self.picked else {
            return;
        };
        ui.strong(tr!("Layer item"));
        for line in selection_lines(picked, &self.kinds) {
            ui.horizontal_wrapped(|ui| said(ui, &line));
        }
        said(ui, tr!("An item of a layer is read here and not edited"));
    }

    /// The Layers section; what is to be shown from now on, where a person changed it.
    pub fn section(&self, ui: &mut egui::Ui) -> Option<Vec<(LayerId, f32)>> {
        let mut shown = self.shown.clone();
        let radius_of = |kind: &LayerKind, shown: &[(LayerId, f32)]| {
            let on = shown.iter().find(|(layer, _)| *layer == kind.id);
            on.map_or(kind.radius as f32, |(_, radius)| *radius)
        };
        ui.strong(tr!("Layers"));
        ui.horizontal_wrapped(|ui| {
            for preset in &self.presets {
                if ui.button(crate::i18n::tr(preset.label.key())).clicked() {
                    let of = |layer: &LayerId| self.kinds.iter().find(|kind| kind.id == *layer);
                    shown = (preset.layers.iter().filter_map(of))
                        .map(|kind| (kind.id, radius_of(kind, &self.shown)))
                        .collect();
                }
            }
            if ui.button(tr!("Everything")).clicked() {
                shown = (self.kinds.iter())
                    .map(|kind| (kind.id, radius_of(kind, &self.shown)))
                    .collect();
            }
            if ui.button(tr!("None")).clicked() {
                shown.clear();
            }
        });
        for kind in &self.kinds {
            let label = crate::i18n::tr(kind.label.key());
            let mut on = shown.iter().any(|(layer, _)| *layer == kind.id);
            let mut radius = radius_of(kind, &shown);
            ui.horizontal(|ui| {
                let (was, before) = (on, radius);
                ui.checkbox(&mut on, label);
                let most = (kind.radius * 8).max(100) as f32;
                let field = ui.add_enabled(
                    on,
                    egui::DragValue::new(&mut radius)
                        .range(1.0..=most)
                        .speed(1.0)
                        .suffix(" m"),
                );
                named(
                    field,
                    &tr!(
                        "The radius {layer} is shown within, in metres",
                        layer = label
                    ),
                );
                if on != was || radius != before {
                    shown.retain(|(layer, _)| *layer != kind.id);
                    if on {
                        shown.push((kind.id, radius));
                    }
                }
            });
            if on {
                let line = count_line(self.picture.as_deref(), kind.id, radius);
                ui.horizontal_wrapped(|ui| said(ui, &line));
            }
        }
        if !shown.is_empty() {
            if let Some(Err(why)) = self.picture.as_ref().map(|picture| &picture.answer) {
                super::plain::warned(ui, &tr!("The layers did not answer: {why}", why = why));
            }
            if let Some(Ok(answer)) = self.picture.as_ref().map(|picture| &picture.answer) {
                if !answer.unread.is_empty() {
                    said(
                        ui,
                        &tr!(
                            "Files of the layers that did not read: {count}",
                            count = answer.unread.len()
                        ),
                    );
                }
                legend(ui, answer);
            }
            said(
                ui,
                tr!("Layers are drawn over the picture: a wall does not hide them. A click on an item selects it before what stands behind"),
            );
        }
        // The order a person switched them on in is not theirs to see: what is shown is kept in the title's order.
        let place = |layer: &LayerId| self.kinds.iter().position(|kind| kind.id == *layer);
        shown.sort_by_key(|(layer, _)| place(layer));
        (shown != self.shown).then_some(shown)
    }
}

/// The categories of `answer` that an item names, each with its colour, the most first.
pub fn legend_rows(answer: &LayersAnswer) -> Vec<(String, egui::Color32, usize)> {
    let mut counts = vec![0usize; answer.categories.len()];
    for item in answer.layers.iter().flat_map(|layer| &layer.items) {
        if let Some(count) = counts.get_mut(item.category as usize) {
            *count += 1;
        }
    }
    let mut rows: Vec<(String, egui::Color32, usize)> = (answer.categories.iter().zip(counts))
        .filter(|(_, count)| *count > 0)
        .map(|(category, count)| (category.clone(), colour_of(category), count))
        .collect();
    rows.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    rows
}

fn legend(ui: &mut egui::Ui, answer: &LayersAnswer) {
    let rows = legend_rows(answer);
    for (category, colour, count) in rows.iter().take(LEGEND_ROWS) {
        ui.horizontal(|ui| {
            let (swatch, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
            ui.painter()
                .rect_filled(swatch, 2.0, theme::graphic(*colour));
            said(ui, &format!("{category} ({count})"));
        });
    }
    if rows.len() > LEGEND_ROWS {
        said(
            ui,
            &tr!(
                "and {count} more categories",
                count = rows.len() - LEGEND_ROWS
            ),
        );
    }
}

/// The part of the line from `a` to `b` in front of the eye, on the screen.
fn on_screen(screen: &View, a: Vec3, b: Vec3) -> Option<[Vec2; 2]> {
    const NEAR: f32 = 1e-3;
    let (ca, cb) = (
        screen.view_proj * a.extend(1.0),
        screen.view_proj * b.extend(1.0),
    );
    if ca.w < NEAR && cb.w < NEAR {
        return None;
    }
    // An end behind the eye is brought to the plane just in front of it, along the line.
    let cut = |behind: glam::Vec4, ahead: glam::Vec4| {
        behind + (ahead - behind) * ((NEAR - behind.w) / (ahead.w - behind.w))
    };
    let (ca, cb) = match (ca.w < NEAR, cb.w < NEAR) {
        (true, _) => (cut(ca, cb), cb),
        (_, true) => (ca, cut(cb, ca)),
        _ => (ca, cb),
    };
    let pixel = |clip: glam::Vec4| {
        let ndc = Vec2::new(clip.x, clip.y) / clip.w;
        Vec2::new((ndc.x + 1.0) * 0.5, (1.0 - ndc.y) * 0.5) * screen.size + screen.origin
    };
    let (a, b) = (pixel(ca), pixel(cb));
    (a.is_finite() && b.is_finite()).then_some([a, b])
}

/// The lines and the marks of `item` on the screen: each line of its shape, and for a point its place with the end of the tick that says which way it faces.
fn drawn(
    screen: &View,
    item: &LayerItem,
    lines: &mut Vec<[Vec3; 2]>,
) -> (Vec<[Vec2; 2]>, Option<Vec2>) {
    lines.clear();
    item.shape.lines(lines);
    let mut out: Vec<[Vec2; 2]> = (lines.iter())
        .filter_map(|[a, b]| on_screen(screen, *a, *b))
        .collect();
    let Shape::Point { at, facing } = &item.shape else {
        return (out, None);
    };
    let mark = screen.project(*at);
    if let (Some(facing), Some(_)) = (facing, mark) {
        out.extend(on_screen(screen, *at, *at + *facing));
    }
    (out, mark)
}

fn within(rect: egui::Rect, [a, b]: [Vec2; 2]) -> bool {
    let line = egui::Rect::from_two_pos(egui::pos2(a.x, a.y), egui::pos2(b.x, b.y));
    rect.intersects(line)
}

/// Take the item of a layer that is shown under the pixel `at`, or let go of the one taken where none is there; whether one was taken.
pub(super) fn click(session: &mut dyn WorldSession, screen: &View, at: Vec2) -> bool {
    let Some(layers) = session.contract_session_mut().and_then(|s| s.layers()) else {
        return false;
    };
    let picked = (layers.picture()).and_then(|picture| pick(picture, &layers.kinds, screen, at));
    let taken = picked.is_some();
    layers.pick(picked);
    taken
}

/// Paint what the layers of the world `state` holds answered over the frame, and draw again while an answer is awaited.
pub(super) fn paint_over(
    ctx: &egui::Context,
    painter: &egui::Painter,
    state: &mut AppState,
    screen: &View,
    rect: egui::Rect,
) {
    let Some(layers) = state
        .world_session()
        .and_then(|session| session.contract_session_mut()?.layers())
    else {
        return;
    };
    if let Some(picture) = layers.picture() {
        paint(
            painter,
            picture,
            &layers.kinds,
            layers.picked(),
            screen,
            rect,
        );
    }
    if layers.pending() {
        ctx.request_repaint();
    }
}

/// Show the layers a person chose in the section, where they changed what is shown.
pub(super) fn show(state: &mut AppState, shown: Option<Vec<(LayerId, f32)>>) {
    let layers = state
        .world_session()
        .and_then(|session| session.contract_session_mut()?.layers());
    if let (Some(shown), Some(layers)) = (shown, layers) {
        layers.show(shown);
    }
}

/// Paint the items of `picture` over the frame `screen` shows in `rect`, the one `picked` names lit.
fn paint(
    painter: &egui::Painter,
    picture: &LayerPicture,
    kinds: &[LayerKind],
    picked: Option<&LayerPick>,
    screen: &View,
    rect: egui::Rect,
) {
    let Ok(answer) = &picture.answer else {
        return;
    };
    let colours: Vec<egui::Color32> = (answer.categories.iter())
        .map(|category| colour_of(category))
        .collect();
    let mut lines = Vec::new();
    for layer in &answer.layers {
        let word = (kinds.iter().find(|kind| kind.id == layer.layer)).map_or("", |kind| kind.word);
        for item in &layer.items {
            let colour = (colours.get(item.category as usize)).map_or(egui::Color32::WHITE, |c| *c);
            let lit = picked.is_some_and(|picked| {
                picked.layer == layer.layer && picked.address == answer.address(word, item)
            });
            let (width, colour) = match lit {
                true => (3.0, egui::Color32::WHITE),
                false => (1.0, colour),
            };
            let (segments, mark) = drawn(screen, item, &mut lines);
            for ends in segments.into_iter().filter(|ends| within(rect, *ends)) {
                let [a, b] = ends.map(|end| egui::pos2(end.x, end.y));
                painter.line_segment([a, b], egui::Stroke::new(width, colour));
            }
            if let Some(mark) = mark.filter(|mark| rect.contains(egui::pos2(mark.x, mark.y))) {
                let at = egui::pos2(mark.x, mark.y);
                // ⚠ A dark ring under each mark: a point is told from a bright road and from a dark one.
                painter.circle_filled(at, width + 3.0, egui::Color32::from_black_alpha(170));
                painter.circle_filled(at, width + 1.5, colour);
            }
        }
    }
}

fn distance_to_line(at: Vec2, [a, b]: [Vec2; 2]) -> f32 {
    let along = b - a;
    let length = along.length_squared();
    let t = match length <= f32::EPSILON {
        true => 0.0,
        false => ((at - a).dot(along) / length).clamp(0.0, 1.0),
    };
    (a + along * t).distance(at)
}

/// The item of `picture` whose line or mark is nearest the pixel `at`, within a few pixels of it; of two as near, the one nearer the place the picture was asked from.
pub fn pick(
    picture: &LayerPicture,
    kinds: &[LayerKind],
    screen: &View,
    at: Vec2,
) -> Option<LayerPick> {
    let answer = picture.answer.as_ref().ok()?;
    let mut lines = Vec::new();
    let mut best: Option<(f32, f32, LayerId, &LayerItem)> = None;
    for layer in &answer.layers {
        for item in &layer.items {
            let (segments, mark) = drawn(screen, item, &mut lines);
            let to_lines = segments.into_iter().map(|ends| distance_to_line(at, ends));
            let to_mark = mark.map(|mark| mark.distance(at));
            let Some(off) = to_lines.chain(to_mark).min_by(f32::total_cmp) else {
                continue;
            };
            let nearer = best.is_none_or(|(least, far, _, _)| (off, item.distance) < (least, far));
            if off <= PICK_PIXELS && nearer {
                best = Some((off, item.distance, layer.layer, item));
            }
        }
    }
    let (_, _, layer, item) = best?;
    let word = (kinds.iter().find(|kind| kind.id == layer)).map_or("", |kind| kind.word);
    Some(LayerPick {
        layer,
        address: answer.address(word, item),
        category: answer.category(item).to_owned(),
        file: (answer.files.get(item.file as usize))
            .cloned()
            .unwrap_or_default(),
        at: item.shape.anchor(),
    })
}
