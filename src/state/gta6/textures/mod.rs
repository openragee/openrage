pub(crate) mod gta6_dictionary_index;
pub(crate) mod gta6_dictionary_write;
pub(crate) mod gta6_embedded_edit;
pub(crate) mod gta6_texture_index;
pub(crate) mod gta6_texture_names_file;
pub(crate) mod gta6_texture_naming;
pub(crate) mod gta6_textures;

/// Per-instance texture caches owned by [`crate::state::gta6::session::Gta6Session`].
#[derive(Clone, Default)]
pub(crate) struct TexturesSession {
    sized: gta6_textures::SizedCache,
    embedded_edit: gta6_embedded_edit::EmbeddedEditCache,
}
