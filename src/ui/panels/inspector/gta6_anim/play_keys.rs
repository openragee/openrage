//! The Insert key and Clear key buttons over a GTA VI animation's timeline, as GTA V's clips have
//! under theirs: each keys the selected track rows at the playhead.

use or_io::gta6::anim::{AnimAt, AnimResource, Animation};

use super::super::timeline::{Playing, KIND_DOF, KIND_ID};
use super::{choice, PlayState};
use crate::state::gta6_anim_keys::{frame_at, KeyAction, KeyTarget};
use crate::state::{AppState, DocumentId};
use crate::ui::theme;
use crate::ui::timeline::{RowId, TimelineState};

/// Where `animation` is among `resource`'s sets; none for one another body stores.
pub(super) fn place(resource: &AnimResource, animation: &Animation) -> Option<AnimAt> {
    resource.sets.iter().enumerate().find_map(|(set, s)| {
        let a = s
            .animations
            .iter()
            .position(|a| std::ptr::eq(a, animation))?;
        Some(AnimAt { set, animation: a })
    })
}

/// The tracks `rows` select that `resource` stores, each at its layer's playhead: a track row's
/// DOF, and every DOF of a bone's row, as GTA V's bone row keys each of its tracks. A layer whose
/// group does not play at the playhead keys nothing.
fn targets(
    resource: &AnimResource,
    playing: &Playing,
    rows: impl IntoIterator<Item = RowId>,
) -> Vec<KeyTarget> {
    let mut out: Vec<KeyTarget> = Vec::new();
    for row in rows {
        let (kind, id, place_of_row) = (row.kind(), row.primary(), usize::from(row.secondary()));
        if kind != KIND_DOF && kind != KIND_ID {
            continue;
        }
        for layer in &playing.layers {
            let Some(time) = layer.time else {
                continue;
            };
            let dofs = (layer.animation.dofs.iter().enumerate())
                .filter(|(d, dof)| dof.id == id && (kind == KIND_ID || *d == place_of_row))
                .map(|(d, _)| d)
                .collect::<Vec<_>>();
            if dofs.is_empty() {
                continue;
            }
            let Some(animation) = place(resource, layer.animation) else {
                continue;
            };
            for dof in dofs {
                if !out.iter().any(|t| t.animation == animation && t.dof == dof) {
                    out.push(KeyTarget {
                        animation,
                        dof,
                        time,
                    });
                }
            }
        }
    }
    out
}

/// The key bar: the playhead's frame, Insert key and Clear key.
pub(super) fn draw(
    ui: &mut egui::Ui,
    state: &mut AppState,
    doc_id: DocumentId,
    resource: &AnimResource,
    play: &PlayState,
    timeline: &TimelineState,
) {
    let Some(choice) = choice(resource, play.choice) else {
        return;
    };
    let playing = Playing::new(resource, choice, &[], play.transport.time);
    let targets = targets(resource, &playing, timeline.selected_rows.iter().copied());
    let frame = targets.first().and_then(|t| {
        let at = t.animation;
        frame_at(
            resource.sets.get(at.set)?.animations.get(at.animation)?,
            t.time,
        )
    });
    ui.horizontal(|ui| {
        if let Some(frame) = frame {
            ui.label(
                egui::RichText::new(tr!("frame {frame}", frame = frame))
                    .small()
                    .monospace()
                    .color(theme::TEXT_SECONDARY),
            );
        }
        ui.add_enabled_ui(!targets.is_empty(), |ui| {
            let insert = (ui.small_button(tr!("Insert key"))).on_hover_text(tr!(
                "Set each selected track at the playhead's frame to its value at the playhead."
            ));
            if insert.clicked() {
                state.key_gta6_tracks(doc_id, &targets, KeyAction::Insert);
            }
            let clear = (ui.small_button(tr!("Clear key"))).on_hover_text(tr!(
                "Set each selected track at the playhead's frame to the value between the frames on either side, as though that frame held no key of its own."
            ));
            if clear.clicked() {
                state.key_gta6_tracks(doc_id, &targets, KeyAction::Clear);
            }
        });
        if targets.is_empty() {
            ui.label(
                egui::RichText::new(tr!("Select a track row to key it."))
                    .small()
                    .color(theme::TEXT_SECONDARY),
            );
        }
    });
}
