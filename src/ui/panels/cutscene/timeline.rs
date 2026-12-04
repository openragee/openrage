//! A cutscene's timeline: its sections, its camera cuts, then a row per cast member spanning the
//! times it is loaded.

use std::sync::Arc;

use or_anim::cutscene::{event, Cutscene, EventArgs};
use or_transport::TimeRange;

use crate::ui::theme;
use crate::ui::timeline::{ChannelRow, RowEvents, RowId, RowKind, SpanEvent, TimelineSource};

const KIND_SECTIONS: u8 = 0;
const KIND_CUTS: u8 = 1;
const KIND_CAST: u8 = 2;

struct Span {
    range: TimeRange,
    label: String,
}

/// The rows of one cutscene, built once when it is first shown.
pub(super) struct CutsceneTimeline {
    pub cut: Arc<Cutscene>,
    rows: Vec<ChannelRow>,
    spans: Vec<Vec<Span>>,
    summary: String,
}

/// Each span from one start to the next, the last to `end`.
fn between(starts: &[(f32, String)], end: f32) -> Vec<Span> {
    starts
        .iter()
        .enumerate()
        .map(|(at, (start, label))| Span {
            range: TimeRange::new(*start, starts.get(at + 1).map_or(end, |next| next.0)),
            label: label.clone(),
        })
        .collect()
}

/// The spans `id` is loaded through, every load and unload event played in order.
fn loaded_spans(cut: &Cutscene, id: i32) -> Vec<Span> {
    let names = |args: &EventArgs| match args {
        EventArgs::ObjectIds(ids) => ids.contains(&id),
        EventArgs::ObjectId(of) => *of == id,
        _ => false,
    };
    let any_load = cut.events.iter().any(|e| e.id == event::LOAD_MODELS);
    let mut from = (!any_load).then_some(0.0);
    let mut spans = Vec::new();
    for e in &cut.events {
        match e.id {
            event::LOAD_MODELS if names(&e.args) && from.is_none() => from = Some(e.time),
            event::UNLOAD_MODELS if names(&e.args) => {
                if let Some(start) = from.take() {
                    spans.push(TimeRange::new(start, e.time));
                }
            }
            _ => {}
        }
    }
    if let Some(start) = from {
        spans.push(TimeRange::new(start, cut.duration));
    }
    spans
        .into_iter()
        .map(|range| Span {
            range,
            label: String::new(),
        })
        .collect()
}

impl CutsceneTimeline {
    pub(super) fn of(cut: Arc<Cutscene>) -> Self {
        let sections: Vec<(f32, String)> = (cut.sections().into_iter().enumerate())
            .map(|(at, start)| (start, tr!("Section {n}", n = at + 1)))
            .collect();
        let cuts: Vec<(f32, String)> = (cut.camera_cuts().into_iter())
            .map(|c| (c.time, c.name))
            .collect();
        let mut rows = vec![
            ChannelRow::group(RowId::new(KIND_SECTIONS, 0, 0), tr!("Sections"))
                .with_kind(RowKind::Track),
            ChannelRow::group(RowId::new(KIND_CUTS, 0, 0), tr!("Camera cuts"))
                .with_kind(RowKind::Track),
        ];
        let mut spans = vec![
            between(&sections, cut.duration),
            between(&cuts, cut.duration),
        ];
        for (at, object) in cut.cast().enumerate() {
            let id = RowId::new(KIND_CAST, u32::try_from(at).unwrap_or(u32::MAX), 0);
            let label = format!("{} ({})", object.display_name(), object.kind.label());
            rows.push(ChannelRow::group(id, label).with_kind(RowKind::Track));
            spans.push(loaded_spans(&cut, object.id));
        }
        let summary = format!(
            "{} · {}",
            tr_n!("{count} section", "{count} sections", sections.len()),
            tr_n!("{count} camera cut", "{count} camera cuts", cuts.len())
        );
        Self {
            cut,
            rows,
            spans,
            summary,
        }
    }
}

impl TimelineSource for CutsceneTimeline {
    fn bounds(&self) -> TimeRange {
        TimeRange::from_duration(self.cut.duration.max(0.1))
    }

    fn rows(&self) -> &[ChannelRow] {
        &self.rows
    }

    fn row_events(&self, row: usize, view: TimeRange, out: &mut RowEvents) {
        out.clear();
        let shown = (self.spans.get(row).into_iter().flatten())
            .enumerate()
            .filter(|(_, s)| s.range.end >= view.start && s.range.start <= view.end);
        for (at, s) in shown {
            // Neighbouring sections and shots alternate, so where one ends shows.
            let colour = match at % 2 {
                0 => theme::ACCENT.get(),
                _ => theme::INFO.get(),
            };
            out.spans.push(SpanEvent {
                range: s.range,
                colour,
                label: (!s.label.is_empty()).then(|| s.label.clone()),
            });
        }
    }

    fn read_only_reason(&self) -> Option<&str> {
        Some(tr!("a cutscene's events edit in its metadata view"))
    }

    fn frame_rate(&self) -> Option<f32> {
        Some(or_anim::cutscene::FPS)
    }

    fn summary(&self) -> String {
        self.summary.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use or_anim::cutscene::{CutEvent, CutObject, ObjectKind};

    #[test]
    fn a_cast_members_row_spans_the_times_it_is_loaded() {
        let at = |time, id, ids: Vec<i32>| CutEvent {
            time,
            id,
            object: 0,
            args: EventArgs::ObjectIds(ids),
        };
        let cut = Cutscene {
            duration: 10.0,
            objects: vec![CutObject {
                id: 4,
                kind: ObjectKind::Prop,
                name: String::new(),
                name_hash: 0,
                model: None,
                anim_base: None,
            }],
            events: vec![
                at(1.0, event::LOAD_MODELS, vec![4]),
                at(3.0, event::UNLOAD_MODELS, vec![4]),
                at(5.0, event::LOAD_MODELS, vec![2, 4]),
            ],
            ..Cutscene::default()
        };
        let spans: Vec<(f32, f32)> = loaded_spans(&cut, 4)
            .iter()
            .map(|s| (s.range.start, s.range.end))
            .collect();
        assert_eq!(spans, [(1.0, 3.0), (5.0, 10.0)]);
    }
}
