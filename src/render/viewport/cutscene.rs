//! A cutscene's cast in the viewport: its scene uploaded as the dressed ped's is, each part's
//! vertices then replaced by where the cutscene poses and places them.

use or_renderer::MeshVertex;

use super::RenderBridge;
use crate::render::dressed::DressedScene;

impl RenderBridge {
    /// Draw `scene` with part `i`'s vertices `posed[i]`, written again when the scene was uploaded anew or `revision` moved since `written`.
    ///
    /// ⚠ Each part of `scene` must hold one mesh, with vertices and indices: the draws are then the parts, by index.
    pub fn draw_cutscene(
        &mut self,
        scene: &DressedScene,
        posed: &[Vec<MeshVertex>],
        revision: u64,
        written: &mut Option<(u64, u64)>,
    ) {
        let uploaded = self.dressed.key == Some(scene.key);
        self.refresh_dressed_as(Some(scene), None);
        let wanted = (scene.key, revision);
        if uploaded && *written == Some(wanted) {
            return;
        }
        *written = Some(wanted);
        for (draw, vertices) in self.doc_cache.mesh_draws.iter().zip(posed) {
            if !vertices.is_empty() {
                self.queue
                    .write_buffer(&draw.vertex_buffer, 0, bytemuck::cast_slice(vertices));
            }
        }
    }
}
