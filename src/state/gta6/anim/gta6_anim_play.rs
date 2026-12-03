//! Playback state for a scanned GTA VI clip or animation played on the skeleton of a picked
//! scanned drawable or fragment, and queries for the pose the viewport draws.

use std::path::Path;
use std::sync::Arc;

use glam::Mat4;
use or_anim::gta6::Binding;
use or_anim::{BoneTransform, Pose};
use or_io::gta6::anim::{AnimAt, AnimResource, ClipPlay, RootKind};
use or_io::gta6::headerless::Skeleton;
use or_transport::Transport;

use crate::state::panel_state::PanelState;
use crate::state::{AppState, DocPayload, Document, DocumentId, DocumentKind, Workspace};

/// A drawable drawn: its document, its contents' epoch, its selection and level of detail.
pub(crate) type DrawnAt = (DocumentId, u64, Option<crate::state::SelectionKey>, usize);

pub(crate) struct Model {
    pub(crate) doc: DocumentId,
    pub(crate) name: String,
    pub(crate) read: Result<(Skeleton, or_anim::Skeleton), String>,
    /// Each animation played so far bound to the skeleton once, by its key; emptied when another
    /// clip is chosen.
    pub(crate) bound: Vec<(u32, Binding)>,
    /// The skin and world matrices of the pose last shown, empty while none is: what the drawable
    /// is skinned by and where its bones are drawn.
    pub(crate) skin: Vec<Mat4>,
    pub(crate) world: Vec<Mat4>,
    /// How often `skin` changed, which the viewport compares to know it did.
    pub(crate) revision: u64,
    /// What the geometries of the drawable drawn that do not join the skeleton say, and what it
    /// was found for.
    pub(crate) unjoined: Option<(DrawnAt, Vec<String>)>,
}

/// A GTA VI animation's pose on the model picked for it.
pub(crate) struct Posed<'a> {
    pub(crate) model: DocumentId,
    pub(crate) skeleton: &'a Skeleton,
    pub(crate) rig: &'a or_anim::Skeleton,
    pub(crate) skin: &'a [Mat4],
    pub(crate) world: &'a [Mat4],
    pub(crate) revision: u64,
}

/// What the last frame posed, or why it posed nothing.
#[derive(Default)]
pub(crate) struct Shown {
    pub(crate) why_not_posed: Option<String>,
    pub(crate) error: Option<String>,
    pub(crate) skipped: usize,
    pub(crate) bones: Vec<u16>,
}

/// The bone picked to pose, what the clip gives it at the playhead, and the pose being edited.
#[derive(Default)]
pub(crate) struct PoseLayer {
    pub(crate) bone: Option<u16>,
    pub(crate) clip: Option<BoneTransform>,
    pub(crate) held: Option<BoneTransform>,
}

impl PoseLayer {
    /// Records what the clip gives the picked bone in `pose`, then poses it as it is being edited.
    pub(crate) fn apply(&mut self, pose: &mut Pose) {
        let Some(bone) = self.bone else {
            return;
        };
        self.clip = pose.local(bone).copied();
        if let Some(held) = self.held {
            pose.set_local(bone, held);
        }
    }
}

#[derive(Default)]
pub(crate) struct PlayState {
    pub(crate) doc: Option<DocumentId>,
    pub(crate) choice: usize,
    pub(crate) model: Option<Model>,
    pub(crate) transport: Transport,
    pub(crate) shown: Shown,
    pub(crate) pose_layer: PoseLayer,
    /// The loop the open motions naming the clip played stated when the transport last took it.
    pub(crate) looped_by: Option<bool>,
}

impl PanelState for PlayState {
    const KEY: &'static str = "gta6-anim-play";
}

/// The pose an animation of an open GTA VI body holds on an open model, if one does.
pub(crate) fn gta6_posed(state: &AppState) -> Option<Posed<'_>> {
    let play = state.panels.get::<PlayState>()?;
    let model = play.model.as_ref()?;
    state.document(play.doc?)?;
    state.document(model.doc)?;
    let (skeleton, rig) = model.read.as_ref().ok()?;
    (!model.skin.is_empty()).then_some(Posed {
        model: model.doc,
        skeleton,
        rig,
        skin: &model.skin,
        world: &model.world,
        revision: model.revision,
    })
}

/// The pose the viewport draws: in the Animation workspace while the animation's tab is active,
/// elsewhere while a GTA VI drawable's is.
pub(crate) fn gta6_drawn(state: &AppState) -> Option<Posed<'_>> {
    let active = state.active_document()?;
    let shows = match state.active_workspace {
        Workspace::Animation => state
            .panels
            .get::<PlayState>()
            .is_some_and(|p| p.doc == Some(active.id)),
        _ => active.kind() == DocumentKind::Gta6Drawable,
    };
    shows.then(|| gta6_posed(state)).flatten()
}

/// The model the Animation workspace draws for the active GTA VI animation, and whether it is posed.
pub(crate) fn gta6_model_drawn(state: &AppState) -> Option<(DocumentId, bool)> {
    if state.active_workspace != Workspace::Animation {
        return None;
    }
    let active = state.active_document()?;
    let play = state.panels.get::<PlayState>()?;
    let model = play
        .model
        .as_ref()
        .filter(|_| play.doc == Some(active.id))?;
    state.document(model.doc)?;
    Some((model.doc, !model.skin.is_empty()))
}

/// Holds `pose` as the picked model's skin and world matrices, none for no pose.
pub(crate) fn publish(play: &mut PlayState, pose: Option<(Vec<Mat4>, Vec<Mat4>)>) {
    let (world, skin) = pose.unwrap_or_default();
    if let Some(model) = play.model.as_mut().filter(|m| m.skin != skin) {
        model.skin = skin;
        model.world = world;
        model.revision += 1;
    }
}

/// What a body offers to play: each clip, or each animation where it has no clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    Clip(usize),
    Animation(AnimAt),
}

/// The seconds a window from `start` to `end` lasts at `rate`; none for a rate that does not advance.
pub(crate) fn window(start: f32, end: f32, rate: f32) -> Option<f32> {
    (rate > 0.0 && rate.is_finite() && end >= start).then(|| (end - start) / rate)
}

/// How many [`Choice`]s `resource` offers.
pub(crate) fn choice_count(resource: &AnimResource) -> usize {
    if resource.clips.is_empty() {
        resource.sets.iter().map(|s| s.animations.len()).sum()
    } else {
        resource.clips.len()
    }
}

/// The `index`-th [`Choice`], the clips' order or the sets' animations one after another.
pub(crate) fn choice(resource: &AnimResource, index: usize) -> Option<Choice> {
    if !resource.clips.is_empty() {
        return (index < resource.clips.len()).then_some(Choice::Clip(index));
    }
    let mut left = index;
    for (set, s) in resource.sets.iter().enumerate() {
        if left < s.animations.len() {
            return Some(Choice::Animation(AnimAt {
                set,
                animation: left,
            }));
        }
        left -= s.animations.len();
    }
    None
}

fn animation_name(resource: &AnimResource, at: AnimAt) -> &str {
    (resource.sets.get(at.set))
        .and_then(|s| s.animations.get(at.animation))
        .map_or("", |a| a.name.as_str())
}

/// The `index`-th choice's name and its length in seconds.
pub(crate) fn choice_label(resource: &AnimResource, index: usize) -> Option<(String, f32)> {
    Some(match choice(resource, index)? {
        Choice::Animation(at) => {
            let animation = resource.sets.get(at.set)?.animations.get(at.animation)?;
            (animation.name.clone(), animation.duration)
        }
        Choice::Clip(c) => {
            let clip = &resource.clips[c];
            match &clip.play {
                ClipPlay::One {
                    animation,
                    start,
                    end,
                    rate,
                    ..
                } => (
                    format!("{} — {}", clip.name, animation_name(resource, *animation)),
                    window(*start, *end, *rate).unwrap_or(0.0),
                ),
                ClipPlay::Groups { total, .. } => (clip.name.clone(), *total),
                ClipPlay::Unresolved => (clip.name.clone(), 0.0),
            }
        }
    })
}

/// The animation sets other bodies store that `resource`, open as `doc`, names, from the open
/// documents and the searches of a scan of the same archive.
pub(crate) fn external_sets(
    state: &AppState,
    doc: Option<DocumentId>,
    resource: &AnimResource,
) -> Vec<Arc<AnimResource>> {
    if resource.external_sets.is_empty() {
        return Vec::new();
    }
    // A scanned body's path is its archive's joined with its offset: one parent, one archive.
    let archive = doc.and_then(|d| state.document(d)?.path.as_deref()?.parent());
    let mut sets: Vec<Arc<AnimResource>> = (state.documents.iter())
        .filter(|d| d.path.as_deref().and_then(Path::parent) == archive)
        .filter_map(|d| match &d.payload {
            DocPayload::Gta6Anim(r)
                if r.root == RootKind::AnimationSet && resource.external_sets.contains(&r.key) =>
            {
                Some(Arc::clone(r))
            }
            _ => None,
        })
        .collect();
    let searched = (resource.external_sets.iter())
        .filter(|key| !sets.iter().any(|s| s.key == **key))
        .filter_map(|key| {
            crate::state::gta6_set_finding::found_set(&state.gta6.anim, archive?, *key)
        })
        .collect::<Vec<_>>();
    sets.extend(searched);
    sets
}

/// Whether `doc` is a scanned body that may be a drawable or a fragment.
pub(crate) fn may_hold_a_skeleton(doc: &Document) -> bool {
    let scanned = doc
        .path
        .as_deref()
        .and_then(|p| p.file_stem()?.to_str())
        .is_some_and(|stem| stem.starts_with("0x"));
    scanned && matches!(doc.kind(), DocumentKind::Gta6Drawable | DocumentKind::Text)
}

/// The play state of `doc_id`, the choice following its Outline selection.
pub(crate) fn take(state: &mut AppState, doc_id: DocumentId, resource: &AnimResource) -> PlayState {
    let mut play = state.panels.take::<PlayState>();
    if play.doc != Some(doc_id) {
        play = PlayState {
            doc: Some(doc_id),
            ..PlayState::default()
        };
    }
    let selected = state.selection.selected(doc_id);
    if let Some(index) = selected
        .and_then(crate::state::SelectionKey::row)
        .and_then(|s| usize::try_from(s).ok())
    {
        if index < choice_count(resource) && index != play.choice {
            play.choice = index;
            play.transport.time = 0.0;
            if let Some(model) = play.model.as_mut() {
                model.bound.clear();
            }
        }
    }
    play
}
