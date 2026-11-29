//! A GTA VI motion's loop, bit 0 of its word at 0x54, set or cleared as a step of its document's
//! history, and the loop the motions of the open documents state for a clip they name.

use std::sync::Arc;

use or_io::gta6::anim::{AnimEdit, AnimResource};

use crate::state::{AppState, Change, DocPayload, DocumentId};

fn resource(payload: &mut DocPayload) -> Option<&mut Arc<AnimResource>> {
    match payload {
        DocPayload::Gta6Anim(resource) => Some(resource),
        _ => None,
    }
}

/// The loop the motions of `resources` naming clip `key` state, where one does and all agree.
pub(crate) fn stated_loop<'a>(
    resources: impl IntoIterator<Item = &'a AnimResource>,
    key: u64,
) -> Option<bool> {
    let mut stated = (resources.into_iter())
        .flat_map(|r| &r.motions)
        .filter(|m| m.clips.contains(&key))
        .map(|m| m.looped);
    let first = stated.next()?;
    stated.all(|l| l == first).then_some(first)
}

impl AppState {
    /// Sets or clears the loop of motion `motion` of document `doc` as a step of its history; a refusal is shown.
    pub(crate) fn set_gta6_motion_loop(
        &mut self,
        doc: DocumentId,
        motion: usize,
        looped: bool,
    ) -> bool {
        let edit = AnimEdit::MotionLoop { motion, looped };
        match self.replace_gta6_anim(doc, |held| or_io::gta6::anim::edit(held, &edit)) {
            Ok(before) => {
                let mut change = Change::part(String::new(), before, resource);
                if let Change::Part { key, .. } = &mut change {
                    *key = None;
                }
                let label = if looped {
                    tr!("Loop a motion")
                } else {
                    tr!("Stop looping a motion")
                };
                self.record(doc, label, change);
                self.show_info_toast(tr!("The loop is one bit of the motion's data, so its archive saves as a patched copy where each changed chunk still fits; no run of the game was made with one."));
                true
            }
            Err(e) => {
                self.show_error_toast(tr!("Cannot edit: {reason}", reason = e));
                false
            }
        }
    }

    /// The loop the motions of the open documents state for clip `key`, as [`stated_loop`] finds it.
    pub(crate) fn gta6_clip_loop(&self, key: u64) -> Option<bool> {
        let resources = (self.documents.iter()).filter_map(|d| match &d.payload {
            DocPayload::Gta6Anim(r) => Some(&**r),
            _ => None,
        });
        stated_loop(resources, key)
    }
}

#[cfg(test)]
#[path = "motion_loop_tests.rs"]
mod tests;
