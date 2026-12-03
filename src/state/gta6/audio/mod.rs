pub(crate) mod gta6_audio_links;
pub(crate) mod gta6_dialogue;
pub(crate) mod gta6_text;

/// Per-instance audio caches owned by [`crate::state::gta6::session::Gta6Session`].
#[derive(Clone, Default)]
pub(crate) struct AudioSession {
    dialogue: gta6_dialogue::DialogueCache,
    pool_names: gta6_audio_links::PoolNamesCache,
}
