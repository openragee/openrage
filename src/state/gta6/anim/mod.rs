pub(crate) mod gta6_anim_edit;
pub(crate) mod gta6_anim_in_audio_save;
pub(crate) mod gta6_anim_keys;
pub(crate) mod gta6_anim_play;
pub(crate) mod gta6_bone_edit;
pub(crate) mod gta6_clip_finding;
pub(crate) mod gta6_entry_skeletons;
pub(crate) mod gta6_expression_edit;
pub(crate) mod gta6_face;
pub(crate) mod gta6_filter_edit;
pub(crate) mod gta6_filter_entries;
pub(crate) mod gta6_set_finding;

/// Per-instance animation caches owned by [`crate::state::gta6::session::Gta6Session`].
#[derive(Clone, Default)]
pub(crate) struct AnimSession {
    clips: gta6_clip_finding::ClipsCache,
    entry_skeletons: gta6_entry_skeletons::EntrySkeletonsCache,
    sets: gta6_set_finding::SetsCache,
    face: gta6_face::FaceCache,
}
