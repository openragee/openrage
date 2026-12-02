//! What a test has the Shaded frame take of the render states its passes state, in place of what a frame is drawn with.

use super::ViewportRenderer;
use crate::game_shaders::mesh::PipelineCache;
use crate::game_shaders::states::Taken;

impl ViewportRenderer {
    /// Have the deferred scenes prepared from now on take `taken` of what their passes state.
    ///
    /// ⚠ What builds the pipelines again, such as a pack read anew, puts back what a frame is drawn with.
    pub fn take_states(&mut self, taken: Taken) {
        self.deferred_pipelines = (
            PipelineCache::taking(taken),
            PipelineCache::taking(taken),
            PipelineCache::taking(taken),
            PipelineCache::taking(taken),
        );
    }
}
