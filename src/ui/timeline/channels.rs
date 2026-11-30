use std::collections::BTreeSet;

use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Ui};

use super::provider::{ChannelRow, RowId, RowKind};
use crate::ui::theme;

pub const ROW_HEIGHT: f32 = 18.0;

pub const CHANNEL_WIDTH: f32 = 190.0;

const INDENT: f32 = 12.0;

#[derive(Debug, Clone, Default)]
pub struct RowStates {
    hidden: BTreeSet<RowId>,
    muted: BTreeSet<RowId>,
    locked: BTreeSet<RowId>,
    expanded: BTreeSet<RowId>,
    solo: Option<RowId>,
}

impl RowStates {
    pub fn is_hidden(&self, id: RowId) -> bool {
        if let Some(solo) = self.solo {
            return solo != id;
        }
        self.hidden.contains(&id)
    }

    pub fn is_muted(&self, id: RowId) -> bool {
        if let Some(solo) = self.solo {
            return solo != id;
        }
        self.muted.contains(&id)
    }

    pub fn is_locked(&self, id: RowId) -> bool {
        self.locked.contains(&id)
    }

    pub fn is_expanded(&self, id: RowId) -> bool {
        self.expanded.contains(&id)
    }

    pub fn toggle_hidden(&mut self, id: RowId) {
        toggle(&mut self.hidden, id);
    }

    pub fn toggle_muted(&mut self, id: RowId) {
        toggle(&mut self.muted, id);
    }

    pub fn toggle_locked(&mut self, id: RowId) {
        toggle(&mut self.locked, id);
    }

    pub fn toggle_expanded(&mut self, id: RowId) {
        toggle(&mut self.expanded, id);
    }

    pub fn toggle_solo(&mut self, id: RowId) {
        self.solo = if self.solo == Some(id) {
            None
        } else {
            Some(id)
        };
    }

    pub fn reset(&mut self) {
        self.hidden.clear();
        self.muted.clear();
        self.locked.clear();
        self.expanded.clear();
        self.solo = None;
    }
}

fn toggle(set: &mut BTreeSet<RowId>, id: RowId) {
    if !set.remove(&id) {
        set.insert(id);
    }
}

#[derive(Debug, Clone)]
pub struct ChannelFilter {
    pub search: String,
    pub invert: bool,
    pub only_animated: bool,
    pub only_selected: bool,
}

impl Default for ChannelFilter {
    fn default() -> Self {
        Self {
            search: String::new(),
            invert: false,
            only_animated: true,
            only_selected: false,
        }
    }
}

impl ChannelFilter {
    pub fn accepts(&self, row: &ChannelRow, selected: &BTreeSet<RowId>) -> bool {
        if self.only_animated && !row.animated {
            return false;
        }
        if self.only_selected && !selected.is_empty() && !selected.contains(&row.id) {
            return false;
        }
        self.matches_search(&row.label)
    }

    pub fn matches_search(&self, label: &str) -> bool {
        let needle = self.search.trim();
        if needle.is_empty() {
            return true;
        }
        let haystack = label.to_ascii_lowercase();
        let matched = needle
            .split_whitespace()
            .all(|term| haystack.contains(&term.to_ascii_lowercase()));
        matched != self.invert
    }
}

pub fn visible_rows(
    rows: &[ChannelRow],
    filter: &ChannelFilter,
    states: &RowStates,
    selected: &BTreeSet<RowId>,
) -> Vec<usize> {
    let mut out = Vec::new();
    let mut collapsed_below: Option<u8> = None;

    for (index, row) in rows.iter().enumerate() {
        if let Some(depth) = collapsed_below {
            if row.depth > depth {
                continue;
            }
            collapsed_below = None;
        }
        if row.expandable && !states.is_expanded(row.id) {
            collapsed_below = Some(row.depth);
        }
        if filter.accepts(row, selected) {
            out.push(index);
        }
    }
    out
}

pub fn visible_range(
    visible_count: usize,
    scroll_y: f32,
    viewport_height: f32,
) -> std::ops::Range<usize> {
    if visible_count == 0 || viewport_height <= 0.0 {
        return 0..0;
    }
    let first = ((scroll_y / ROW_HEIGHT).floor() as isize - 1).max(0) as usize;
    let count = (viewport_height / ROW_HEIGHT).ceil() as usize + 2;
    let end = (first + count).min(visible_count);
    first.min(end)..end
}

pub fn total_height(count: usize) -> f32 {
    count as f32 * ROW_HEIGHT
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RowAction {
    Clicked(RowId),
    ToggledExpanded(RowId),
    ToggledHidden(RowId),
    ToggledMuted(RowId),
    ToggledLocked(RowId),
    ToggledSolo(RowId),
}

pub fn draw_filter_bar(
    ui: &mut Ui,
    filter: &mut ChannelFilter,
    row_count: usize,
    total: usize,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("🔎");
        let response = ui.add(
            egui::TextEdit::singleline(&mut filter.search)
                .hint_text(tr!("Filter channels…"))
                .desired_width(120.0),
        );
        changed |= response.changed();

        if ui
            .selectable_label(filter.invert, "≠")
            .on_hover_text(tr!("Invert the filter"))
            .clicked()
        {
            filter.invert = !filter.invert;
            changed = true;
        }
        if ui
            .selectable_label(filter.only_animated, "◆")
            .on_hover_text(tr!("Only channels with animation"))
            .clicked()
        {
            filter.only_animated = !filter.only_animated;
            changed = true;
        }
        if ui
            .selectable_label(filter.only_selected, "⊙")
            .on_hover_text(tr!("Only the current selection"))
            .clicked()
        {
            filter.only_selected = !filter.only_selected;
            changed = true;
        }

        if row_count != total {
            ui.label(
                egui::RichText::new(format!("{row_count}/{total}"))
                    .small()
                    .color(theme::TEXT_SECONDARY),
            );
        } else {
            ui.label(
                egui::RichText::new(format!("{total} channels"))
                    .small()
                    .color(theme::TEXT_SECONDARY),
            );
        }
    });
    changed
}

/// A click target the row paints itself, which AccessKit describes as a button called `name`.
fn button(ui: &mut Ui, rect: Rect, name: &str) -> egui::Response {
    let response = ui.allocate_rect(rect, Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, name));
    response
}

pub fn draw_row_label(
    ui: &mut Ui,
    rect: Rect,
    row: &ChannelRow,
    states: &RowStates,
    is_selected: bool,
) -> Option<RowAction> {
    let painter = ui.painter().clone();
    if is_selected {
        painter.rect_filled(rect, 0.0, theme::SELECTION_BG);
    } else if row.depth == 0 {
        painter.rect_filled(rect, 0.0, theme::BG_L2);
    }

    let mut action = None;
    let mut x = rect.min.x + 2.0 + row.depth as f32 * INDENT;

    if row.expandable {
        let glyph_rect =
            Rect::from_min_size(egui::pos2(x, rect.min.y), egui::vec2(12.0, rect.height()));
        let expanded = states.is_expanded(row.id);
        painter.text(
            glyph_rect.center(),
            Align2::CENTER_CENTER,
            if expanded { "▾" } else { "▸" },
            FontId::proportional(theme::SMALL_TEXT),
            theme::TEXT_SECONDARY.get(),
        );
        let name = format!(
            "{} {}",
            if expanded {
                tr!("Collapse")
            } else {
                tr!("Expand")
            },
            row.label
        );
        if button(ui, glyph_rect, &name).clicked() {
            action = Some(RowAction::ToggledExpanded(row.id));
        }
        x += 12.0;
    } else {
        x += 12.0;
    }

    // ⚠ A hidden or muted channel's label cannot be dimmed and stay legible, so a line through it says so.
    let dimmed = states.is_hidden(row.id) || states.is_muted(row.id);
    let colour = if row.kind == RowKind::Group && !dimmed {
        theme::TEXT_PRIMARY.get()
    } else {
        theme::TEXT_SECONDARY.get()
    };
    let font = if row.kind == RowKind::Group {
        FontId::proportional(11.0)
    } else {
        FontId::monospace(10.0)
    };

    const TOGGLES: f32 = 42.0;
    let label_width = (rect.max.x - TOGGLES - x).max(0.0);
    let label_rect = Rect::from_min_size(
        egui::pos2(x, rect.min.y),
        egui::vec2(label_width, rect.height()),
    );
    let galley = label_galley(&painter, &row.label, font, colour, label_width);
    let drawn = Align2::LEFT_CENTER.anchor_size(
        egui::pos2(label_rect.min.x, label_rect.center().y),
        galley.size(),
    );
    let label_end = drawn.max.x;
    painter.galley(drawn.min, galley, colour);
    if dimmed {
        painter.line_segment(
            [drawn.left_center(), drawn.right_center()],
            Stroke::new(1.0_f32, colour),
        );
    }

    if let Some(badge) = &row.badge {
        let badge_x = label_end + 6.0;
        if badge_x < label_rect.max.x {
            // ⚠ The badge's colour tells the encodings apart and is a pastel that does not read on every panel; its
            // text is that colour moved until it does, and it is clipped so that it never runs under the toggles.
            painter.with_clip_rect(label_rect).text(
                egui::pos2(badge_x, label_rect.center().y),
                Align2::LEFT_CENTER,
                &badge.text,
                FontId::monospace(theme::SMALL_TEXT),
                theme::legible(badge.colour, theme::AA),
            );
        }
    }

    let label_response = button(ui, label_rect, &row.label);
    if label_response.clicked() {
        action = Some(RowAction::Clicked(row.id));
    }
    if let Some(badge) = &row.badge {
        label_response.on_hover_text(&badge.tooltip);
    }

    let mut toggle_x = rect.max.x - TOGGLES;
    for (glyph, active, kind, verb, tooltip) in [
        (
            "👁",
            states.is_hidden(row.id),
            0u8,
            tr!("Hide"),
            tr!("Hide (ctrl-click to solo)"),
        ),
        ("🔇", states.is_muted(row.id), 1, tr!("Mute"), tr!("Mute")),
        ("🔒", states.is_locked(row.id), 2, tr!("Lock"), tr!("Lock")),
    ] {
        let glyph_rect = Rect::from_min_size(
            egui::pos2(toggle_x, rect.min.y),
            egui::vec2(14.0, rect.height()),
        );
        // A toggle that is on has a box round it, so that colour is not all that says so.
        if active {
            let plate = glyph_rect.shrink2(egui::vec2(0.0, 2.0));
            painter.rect_filled(plate, 3.0, theme::SELECTION_BG);
            painter.rect_stroke(
                plate,
                3.0,
                Stroke::new(1.0_f32, theme::ACCENT_TEXT),
                egui::StrokeKind::Inside,
            );
        }
        painter.text(
            glyph_rect.center(),
            Align2::CENTER_CENTER,
            glyph,
            FontId::proportional(theme::SMALL_TEXT),
            if active {
                theme::ACCENT_TEXT.get()
            } else {
                theme::TEXT_SECONDARY.get()
            },
        );
        let response = button(ui, glyph_rect, &format!("{verb} {}", row.label));
        if response.clicked() {
            let ctrl = ui.input(|i| i.modifiers.command || i.modifiers.ctrl);
            action = Some(match (kind, ctrl) {
                (0, true) => RowAction::ToggledSolo(row.id),
                (0, false) => RowAction::ToggledHidden(row.id),
                (1, _) => RowAction::ToggledMuted(row.id),
                _ => RowAction::ToggledLocked(row.id),
            });
        }
        response.on_hover_text(tooltip);
        toggle_x += 14.0;
    }

    action
}

pub fn apply_action(states: &mut RowStates, action: RowAction) {
    match action {
        RowAction::ToggledExpanded(id) => states.toggle_expanded(id),
        RowAction::ToggledHidden(id) => states.toggle_hidden(id),
        RowAction::ToggledMuted(id) => states.toggle_muted(id),
        RowAction::ToggledLocked(id) => states.toggle_locked(id),
        RowAction::ToggledSolo(id) => states.toggle_solo(id),
        RowAction::Clicked(_) => {}
    }
}

/// `text` laid out in `font` on one row, cut with an ellipsis where it passes `width`.
// ⚠ Measured with the font it is painted in: a fixed width per character undercounts a
// monospace font, and the label then runs under the toggles.
fn label_galley(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    colour: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_owned(),
        egui::TextFormat::simple(font, colour),
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    painter.layout_job(job)
}

pub fn event_colour(row: &ChannelRow, states: &RowStates) -> Color32 {
    let colour = theme::graphic(row.colour);
    if states.is_muted(row.id) || states.is_hidden(row.id) {
        colour.gamma_multiply(0.3)
    } else {
        colour
    }
}
