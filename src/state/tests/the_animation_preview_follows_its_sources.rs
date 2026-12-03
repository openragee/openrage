//! The Animation preview follows the sources it draws from and not the document in front of it: a
//! clip chosen while the preview is paused is posed, a mesh source's textures and level-of-detail
//! switch are its own, a source that closes leaves the list, and a Looped edit made while a clip is
//! skipped is not lost.

use std::path::PathBuf;

use or_io::decl::Gen8;
use or_io::gta5::CrClipDictionary;

use super::the_animation_preview_draws_what_its_sources_hold::{a_clip_over_the_rig, rigged, CLIP};
use crate::state::prefs::Prefs;
use crate::state::{AppState, DocPayload, DocumentId, MeshSource, SkeletonSource};

fn open(state: &mut AppState, path: &str, payload: DocPayload) -> DocumentId {
    state.insert_document(PathBuf::from(path), payload, None, None)
}

fn clips(dictionary: CrClipDictionary) -> DocPayload {
    DocPayload::Resource(or_io::Asset::Clips(dictionary))
}

fn a_rig() -> DocPayload {
    DocPayload::Resource(or_io::Asset::Drawable(rigged::<Gen8>()))
}

#[test]
fn a_mesh_source_that_closes_leaves_the_previews_list() {
    let mut state = AppState::from_prefs(Prefs::default());
    let rig = open(&mut state, "mods/rig.ydr", a_rig());
    let body = open(&mut state, "mods/body.ydr", a_rig());
    let dictionary = clips(a_clip_over_the_rig());
    let dictionary = open(&mut state, "mods/clips.ycd", dictionary);
    state.preview_scene.set_clip(dictionary, CLIP);
    state
        .preview_scene
        .pin_skeleton(Some(SkeletonSource::Drawable(rig)));
    state.preview_scene.add_mesh(MeshSource {
        document: body,
        entry: None,
    });
    state.tick_animation();
    assert_eq!(state.preview_scene.mesh_sources.len(), 1);

    state.close_document(body);
    assert!(state.document(body).is_none(), "the source is closed");
    state.tick_animation();
    assert!(
        state.preview_scene.mesh_sources.is_empty(),
        "the preview lists {:?}, which is closed",
        state.preview_scene.mesh_sources
    );
    assert_eq!(
        state.preview_scene.skeleton_source,
        Some(SkeletonSource::Drawable(rig)),
        "the skeleton source is still there"
    );
}
