//! A scanned GTA VI drawable to glTF: the scene `or-cli` builds of it, skinned to the skeleton read
//! with the body, each texture its keys resolve to in an open document carried as an image.

use std::sync::Arc;

use or_interchange::Scene;
use or_io::gta6::headerless::{Resource, Skeleton};

use crate::state::gta6_resource::{drawable_of, effect_name, texture_name};
use crate::state::textures::Texture;
use crate::state::{AppState, DocPayload, DocumentId};

/// What a GTA VI drawable's export reads, gathered when it is asked for.
#[derive(Clone)]
pub(in crate::state) struct Gta6Export {
    body: Arc<Resource>,
    /// The selection that picks a dictionary's drawable.
    chosen: Option<crate::state::SelectionKey>,
    skeleton: Option<Skeleton>,
    /// Each texture a key of the drawable resolves to, by the name the key is known by.
    textures: Vec<(String, Texture<'static>)>,
    gta6: crate::state::gta6::session::Gta6Session,
}

impl Gta6Export {
    /// The export of `doc`, a scanned GTA VI body; `None` for any other document.
    pub(in crate::state) fn of(state: &AppState, doc: DocumentId) -> Option<Self> {
        let document = state.document(doc)?;
        let DocPayload::Gta6Drawable(body) = &document.payload else {
            return None;
        };
        let chosen = state.selection.selected(doc);
        let path = document.path.as_deref();
        let skeleton = match &**body {
            Resource::Drawable(_) | Resource::DrawableWithBound(_) => {
                crate::state::rpf9_scan::scanned_skeleton(&state.gta6.rpf9, path?).ok()
            }
            // A dictionary's entry is skinned to the skeleton it holds itself, where it holds one.
            Resource::Dictionary(_) => {
                let code = chosen.and_then(crate::state::SelectionKey::dict_hash);
                code.and_then(|code| {
                    crate::state::gta6_entry_skeletons::of(&state.gta6.anim, path?, code)
                })
            }
            _ => None,
        };
        let mut textures = Vec::new();
        if let Some(d) = drawable_of(body, chosen) {
            for key in d
                .shaders
                .iter()
                .flat_map(|s| s.texture_keys.iter().flatten())
            {
                let name = texture_name(&state.gta6, *key);
                if textures.iter().any(|(n, _)| *n == name) {
                    continue;
                }
                let found = crate::state::texture_resolution::resolve(state, None, chosen, &name);
                if let Some(found) = found {
                    textures.push((name, found.texture.into_owned()));
                }
            }
        }
        Some(Self {
            body: Arc::clone(body),
            chosen,
            skeleton,
            textures,
            gta6: state.gta6.clone(),
        })
    }

    /// The scene of the drawable chosen, named `stem`; `None` where none is chosen.
    pub(in crate::state) fn scene(&self, stem: &str, every_lod: bool) -> Option<Scene> {
        let drawable = drawable_of(&self.body, self.chosen)?;
        let effect = |hash| effect_name(&self.gta6.bodies, hash);
        let texture = |key| texture_name(&self.gta6, key);
        let names = or_gta6_interchange::export::Names {
            effect: &effect,
            texture: &texture,
        };
        let mut scene = or_gta6_interchange::export::scene(
            drawable,
            self.skeleton.as_ref(),
            stem,
            every_lod,
            &names,
        );
        or_gta6_interchange::export::carry_images(&mut scene, &self.textures);
        Some(scene)
    }
}
