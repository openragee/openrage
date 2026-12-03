//! What a mod of a GTA VI install is made with: replacing whole assets, packaging and installing
//! changes, typed forms, finding and exporting files. One line per child module.
pub(crate) mod anim_replace;
pub(crate) mod audio_replace;
pub(crate) mod batch_export;
pub(crate) mod mod_package;
pub(crate) mod mod_package_changes;
pub(crate) mod mod_package_install;
pub(crate) mod model_replace;
pub(crate) mod motion_loop;
pub(crate) mod references;
pub(crate) mod text_search;
pub(crate) mod texture_replace;
pub(crate) mod typed_forms;

/// Per-instance modding caches owned by [`crate::state::gta6::session::Gta6Session`].
#[derive(Clone, Default)]
pub(crate) struct ModdingSession {
    batch_export: batch_export::SeenRpf9Cache,
    model_replace: model_replace::ModelReplaceCache,
    text_search: text_search::TextSearchCache,
}
