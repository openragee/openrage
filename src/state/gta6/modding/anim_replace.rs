//! One animation of an open GTA VI clip dictionary replaced from a glTF animation or an animation
//! of another dictionary, as `gta6 anim replace` replaces it: made on a worker from the resource
//! the document holds, and put in the document as one step of its history where it still holds it.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use or_io::gta6::anim::{AnimAt, AnimError, AnimResource, Replaced};

use crate::state::{AppState, Change, DocPayload, DocumentId};

fn resource(payload: &mut DocPayload) -> Option<&mut Arc<AnimResource>> {
    match payload {
        DocPayload::Gta6Anim(resource) => Some(resource),
        _ => None,
    }
}

/// What a worker made: the resource it was made from, and the resource replaced, what was done and
/// a line for each curve of the source skipped, or why it was refused.
type Made = (
    Arc<AnimResource>,
    Result<(AnimResource, Replaced, Vec<String>), String>,
);

/// A replacement under way on a worker, whose slot fills once it ends.
#[derive(Clone, Default)]
pub(crate) struct AnimReplacing(Arc<Mutex<Option<Made>>>);

impl AnimReplacing {
    /// Replaces animation `at` of `held` from the file `from` on a worker.
    pub(crate) fn start(
        held: Arc<AnimResource>,
        at: AnimAt,
        from: PathBuf,
        how: or_gta6_interchange::anim::AnimReplace,
    ) -> Self {
        let slot = Self::default();
        let fill = slot.clone();
        std::thread::spawn(move || {
            let made = or_gta6_interchange::anim::replace_gta6_animation(&held, at, &from, &how);
            let mut ended = fill.0.lock().unwrap_or_else(|p| p.into_inner());
            *ended = Some((held, made));
        });
        slot
    }

    /// What the worker made, once it has ended; `None` while it runs and after it is taken.
    pub(crate) fn take(&self) -> Option<Made> {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).take()
    }
}

impl AppState {
    /// Puts what a replacement made into document `doc` as one step of its history; a refusal is shown.
    // Refused where the document no longer holds the resource the replacement was made from.
    pub(crate) fn apply_gta6_anim_replace(&mut self, doc: DocumentId, (from, made): Made) -> bool {
        let refused = |state: &mut Self, why: String| {
            state.show_error_toast(tr!("Cannot replace the animation: {reason}", reason = why));
            false
        };
        let (edited, done, skipped) = match made {
            Ok(made) => made,
            Err(why) => return refused(self, why),
        };
        let length = |r: &AnimResource| (r.sections.as_deref()).map(|s| s.virtual_section.len());
        let grew = length(&from) != length(&edited);
        let made = self.replace_gta6_anim(doc, |held| {
            if !std::ptr::eq(held, &*from) {
                return Err(AnimError::Unwritten(
                    "the animation was edited while it was being replaced".into(),
                ));
            }
            Ok(edited)
        });
        let before = match made {
            Ok(before) => before,
            Err(why) => return refused(self, why),
        };
        let mut change = Change::part(String::new(), before, resource);
        if let Change::Part { key, .. } = &mut change {
            *key = None;
        }
        self.record(doc, tr!("Replace an animation"), change);
        for line in &skipped {
            tracing::info!("animation replace: {line}");
        }
        self.show_info_toast(tr!(
            "Animation replaced: {replaced} tracks given new values, {added} of them added, {kept} kept as read.",
            replaced = done.replaced.len(),
            added = done.added.len(),
            kept = done.kept.len()
        ));
        if grew {
            self.show_warning_toast(tr!("This replacement changes the length of its clip's data, so its archive will be saved rebuilt, which the game refuses because only its maker can sign the table."));
        } else {
            self.show_info_toast(tr!("Its clip's data keeps its length, so its archive saves as a patched copy where each changed chunk still fits; no run of the game was made with one."));
        }
        true
    }
}
