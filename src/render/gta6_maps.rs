//! Where the maps a GTA VI drawable's own passes bind are read from, found as the app finds a
//! texture for a mesh; a worker of `or_renderer::gta6::maps` decodes them.

use std::sync::Arc;

use or_renderer::game_shaders::mesh::Image;

use crate::state::{AppState, DocPayload};

/// Where the first level of a map is read from.
pub(super) enum Stored {
    /// Copied out of a texture the app has read already.
    Level(super::gta6_shaded::StoredLevel),
    /// A texture of an open pack, by its index there, read by the worker that decodes it.
    Pack(Arc<crate::state::ttpf_document::TtpfDocument>, usize),
}

impl Stored {
    /// The first level decoded, in the colour space it states; `None` where it will not read or decode.
    pub(super) fn decode(&self) -> Option<Image> {
        match self {
            Self::Level(level) => level.decode(),
            Self::Pack(pack, index) => {
                let texture = pack.texture(*index).ok()?;
                or_renderer::game_shaders::drawable::first_level(&*texture)
            }
        }
    }
}

/// Where the first level of the texture of `key` is read from, found as the app finds it for a
/// mesh: in an open pack, its texture is read later on a worker, never on the frame's thread.
// ⚠ The pack is the first place the ranking finds the name in; where its read is refused the map
// is not looked for further, which a read on this thread would do.
pub(super) fn stored(
    state: &AppState,
    selection: Option<crate::state::SelectionKey>,
    key: u64,
) -> Option<Stored> {
    use crate::state::texture_resolution::probe;
    let name = crate::state::gta6_resource::texture_name(&state.gta6, key);
    let found = probe(state, None, selection, &name).found;
    let payload = found
        .and_then(|found| state.document(found.document))
        .map(|d| &d.payload);
    if let Some(DocPayload::Ttpf(pack)) = payload {
        if let Some(index) = pack.index_of(&name) {
            return Some(Stored::Pack(Arc::clone(pack), index));
        }
    }
    super::gta6_shaded::stored_level(state, selection, key).map(Stored::Level)
}
