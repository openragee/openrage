//! Encapsulated queries and controls on [`Dressed`] used by the Wardrobe preview and drop handlers.

use glam::Mat4;
use or_renderer::ShadingMode;
use or_wardrobe::dress::BaseEdit;
use or_wardrobe::{Component, Ped};

use super::scene::{Counts, DressedScene};
use super::{Dressed, ViewMode, NO_GAME};
use crate::render::debug_channel::DebugChannel;

impl Dressed {
    /// Wear variation `index` of garment `id`.
    pub fn set_variation(&mut self, id: String, index: usize) {
        self.variation.insert(id, index);
    }

    /// Record the variation tile currently targeted by an OS file drop.
    pub fn set_drop_tile(&mut self, tile: (String, usize)) {
        self.drop_tile = Some(tile);
    }

    /// The variation tile currently targeted by an OS file drop, if any.
    pub fn drop_tile(&self) -> Option<(&str, usize)> {
        self.drop_tile
            .as_ref()
            .map(|(garment, variation)| (garment.as_str(), *variation))
    }

    /// Take and clear the variation tile targeted by an OS file drop.
    pub fn take_drop_tile(&mut self) -> Option<(String, usize)> {
        self.drop_tile.take()
    }

    /// Whether `ped`'s skeleton is available for bones display or motion.
    pub fn has_skeleton(&self, ped: Ped) -> bool {
        self.skeleton(ped).is_some()
    }

    /// Whether `ped`'s head bone position is known for first-person view.
    pub fn has_head(&self, ped: Ped) -> bool {
        self.eyes(ped).is_some()
    }

    /// Whether the first-person head camera is active.
    pub fn is_first_person(&self) -> bool {
        self.first_person
    }

    /// Exit the first-person head camera back to the orbit view.
    pub fn leave_first_person(&mut self) {
        self.first_person = false;
    }

    /// Whether a clip is active or currently being read for playback.
    pub fn is_playing_clip(&self) -> bool {
        self.motion.is_some() || self.is_animating()
    }

    /// Whether background work (file reads or catalogue capture) wants periodic repaints.
    pub fn needs_poll_repaint(&self) -> bool {
        self.is_reading() || self.is_cataloguing()
    }

    /// Triangle and vertex counts currently drawn, when non-empty.
    pub fn drawn_counts(&self) -> Option<Counts> {
        self.scene()
            .map(DressedScene::drawn)
            .filter(|d| d.triangles > 0)
    }

    /// `(resolved, clip_tags)` bone drive counts of the active clip, if one is playing.
    pub fn motion_drive_counts(&self) -> Option<(usize, usize)> {
        self.motion
            .as_ref()
            .map(|m| (m.report.resolved, m.report.clip_tags()))
    }

    /// The active clip's skinning revision and bone matrices, if one is playing.
    pub fn pose_skin(&self) -> Option<(u64, &[Mat4])> {
        self.motion.as_ref().map(|m| (m.revision(), m.skin()))
    }

    /// The renderer shading mode and optional debug channel for the current view mode.
    pub fn shading_and_channel(&self) -> (ShadingMode, Option<DebugChannel>) {
        (self.view.shading(), self.view.channel())
    }

    /// Whether the preview is currently in the game-shaded view mode.
    pub fn is_shaded(&self) -> bool {
        self.view == ViewMode::Shaded
    }

    /// Switch the preview to the plain textured Material view mode.
    pub fn switch_to_material(&mut self) {
        self.view = ViewMode::Material;
    }

    /// Select `ped` as the preview ped and ask the camera to frame it.
    pub fn select_ped(&mut self, ped: Ped) {
        self.ped = Some(ped);
        self.frame_again();
    }

    /// Show the ped without the pack (the A of A/B).
    pub fn show_original(&mut self) {
        (self.original, self.previous) = (true, false);
    }

    /// Show the ped wearing the current pack (the B of A/B).
    pub fn show_current_pack(&mut self) {
        (self.original, self.previous) = (false, false);
    }

    /// Whether garment `id` is currently in the outfit.
    pub fn is_in_outfit(&self, id: &str) -> bool {
        self.outfit.iter().any(|g| g == id)
    }

    /// Toggle garment `id` in the outfit and enable wearing the outfit together.
    pub fn toggle_and_wear_outfit(&mut self, id: &str) {
        self.toggle_in_outfit(id);
        self.outfit_on = true;
    }

    /// The override applied to base component `slot`, if any.
    pub fn base_edit(&self, slot: Component) -> Option<BaseEdit> {
        self.base_edits.get(&slot).copied()
    }

    /// Set or clear the override for base component `slot`.
    pub fn set_base_edit(&mut self, slot: Component, edit: Option<BaseEdit>) {
        match edit {
            Some(value) => {
                self.base_edits.insert(slot, value);
            }
            None => {
                self.base_edits.remove(&slot);
            }
        }
    }

    /// Whether any base component of the ped has an override.
    pub fn has_base_edits(&self) -> bool {
        !self.base_edits.is_empty()
    }

    /// Restore all base components of the ped to the game's defaults.
    pub fn reset_base_edits(&mut self) {
        self.base_edits.clear();
    }

    /// The alternate-variation set driving garment `id`, if any: `(set_name, alt_index, overridden)`.
    pub fn driven_for_garment(&self, id: &str) -> Option<(String, usize, bool)> {
        let target = or_wardrobe::alternate::Asset::garment(id);
        self.driven
            .iter()
            .find(|d| d.target == target)
            .map(|d| (d.name.clone(), usize::from(d.alt), d.overridden))
    }

    /// The manual alternate model index chosen for garment `id`, if any.
    pub fn chosen_alternate(&self, id: &str) -> Option<usize> {
        self.alternate.get(id).copied()
    }

    /// Clear any manual alternate override for garment `id` so active sets apply.
    pub fn clear_alternate(&mut self, id: &str) {
        self.alternate.remove(id);
    }

    /// Set the alternate model index for garment `id`; index 0 clears the entry when no set drives it.
    pub fn set_alternate(&mut self, id: String, index: usize, has_driven: bool) {
        match (index, has_driven) {
            (0, false) => {
                self.alternate.remove(&id);
            }
            (n, _) => {
                self.alternate.insert(id, n);
            }
        }
    }

    /// Up to `max` preview notes (excluding the missing-game banner), plus any clip note and overflow count.
    pub fn visible_notes(&self, max: usize) -> (Vec<String>, usize) {
        let no_game = crate::i18n::tr(NO_GAME);
        let mut lines: Vec<String> = self
            .notes
            .iter()
            .filter(|note| note.as_str() != no_game)
            .take(max)
            .cloned()
            .collect();
        let more = self
            .notes
            .iter()
            .filter(|note| note.as_str() != no_game)
            .count()
            .saturating_sub(max);
        lines.extend(self.clip_note.clone());
        (lines, more)
    }
}
