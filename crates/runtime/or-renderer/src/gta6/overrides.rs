//! Per-draw GTA VI rendering overrides owned by the host's bridge.
//!
//! Headless photography (`src/photo/gta6.rs`, `src/photo/gta6_shaded.rs`) configures per-model
//! vehicle paint/finishes, beside parts (wheels or ped kit garments), ped pose, strand hair,
//! skin-tone preset, and studio lighting through this struct instead of mutating process-global
//! statics.

use std::collections::HashMap;
use std::sync::Arc;

use glam::Mat4;
use or_io::gta6::headerless::Resource;

use crate::game_shaders::meshlets::HairVertex;

use super::paint::{Finish, Finished, Painted};
use super::ped_pose::PedPose;

/// A part as read, with the matrix that takes its vertices to the weapon's frame.
pub struct Part {
    pub place: Mat4,
    pub resource: Resource,
}

/// Explicit per-draw overrides for GTA VI Shaded and Material rendering, owned by the host's bridge.
#[derive(Default)]
pub struct Gta6DrawOverrides {
    /// Skin tone preset hash worn by the active ped kit (`0` for the engine fallback preset).
    pub skin_preset: u32,
    /// Active ped's strand hair ribbon vertices, if any.
    pub hair: Option<Arc<Vec<HairVertex>>>,
    /// Active ped pose applied to skinned GTA VI meshlet surfaces, or `None` for bind pose.
    pub ped_pose: Option<Arc<PedPose>>,
    /// Per-model surface-id linear paint colours (`model_name -> colours`), where a run gave them.
    pub paint: Option<Painted>,
    /// Per-model surface-id paint finishes (`model_name -> finishes`), where a run gave them.
    pub finish: Option<Finished>,
    /// Parts drawn beside the active document's own drawable (vehicle wheels or ped kit parts).
    pub beside: Option<Arc<Vec<Part>>>,
    /// Whether camera framing includes [`Self::beside`] with the document's drawable (ped kits).
    pub framed_whole: bool,
    /// Whether GTA VI models are lit as in a studio (headless Shaded photography).
    pub studio: bool,
}

impl Gta6DrawOverrides {
    /// Parts drawn beside the active document's own drawable, if any.
    pub fn beside(&self) -> Option<&[Part]> {
        self.beside.as_deref().map(Vec::as_slice)
    }

    /// Parts drawn beside the active document's own drawable when framed together with it.
    pub fn framed_beside(&self) -> Option<&[Part]> {
        self.beside().filter(|_| self.framed_whole)
    }

    /// Set the per-model surface-id paint colours.
    pub fn set_paint(&mut self, colours: HashMap<String, Vec<[u8; 3]>>) {
        let colours = colours.into_iter().map(|(name, ids)| (name, Arc::new(ids)));
        self.paint = Some(colours.collect());
    }

    /// Set the per-model surface-id paint finishes.
    pub fn set_finish(&mut self, finishes: HashMap<String, Vec<Option<Finish>>>) {
        let finishes = finishes
            .into_iter()
            .map(|(name, ids)| (name, Arc::new(ids)));
        self.finish = Some(finishes.collect());
    }

    /// Set the parts drawn beside the active document's drawable, or clear them.
    pub fn set_beside(&mut self, parts: Option<Vec<Part>>) {
        self.beside = parts.map(Arc::new);
    }

    /// Clear every override back to its default rest state.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_clear_resets_every_field_and_framed_beside_respects_flag() {
        let mut overrides = Gta6DrawOverrides::default();
        assert_eq!(overrides.skin_preset, 0);
        assert!(overrides.beside().is_none());
        assert!(overrides.framed_beside().is_none());

        overrides.skin_preset = 0x31D7_BC23;
        overrides.studio = true;
        overrides.set_paint(HashMap::from([("car".to_string(), vec![[1, 2, 3]])]));
        overrides.set_finish(HashMap::from([("car".to_string(), vec![Some([9; 9])])]));
        overrides.set_beside(Some(Vec::new()));
        assert!(overrides.beside().is_some());
        assert!(overrides.framed_beside().is_none());

        overrides.framed_whole = true;
        assert!(overrides.framed_beside().is_some());

        overrides.clear();
        assert_eq!(overrides.skin_preset, 0);
        assert!(!overrides.studio);
        assert!(!overrides.framed_whole);
        assert!(overrides.paint.is_none());
        assert!(overrides.finish.is_none());
        assert!(overrides.beside().is_none());
        assert!(overrides.hair.is_none());
        assert!(overrides.ped_pose.is_none());
    }
}
