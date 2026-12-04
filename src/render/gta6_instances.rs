//! The surfaces of a GTA VI geometry whose mesh stage places its instances by records: one surface
//! an instance, since a lowered mesh stage draws its meshlets as the draw's instances.

use or_gta6_shaders::rdna_bind::instances::InstanceRecord as Gta6InstanceRecord;
use or_gta6_shaders::rdna_bind::instances::IDENTITY as GTA6_IN_PLACE;
use or_gta6_shaders::rdna_bind::shading::Feed as Filled;
use or_gta6_shaders::shading_pass::Gta6ShadingPass;
use or_renderer::game_shaders::meshlets::{Feed, MeshletSurface};

/// The records a binding of them holds: one instance's, repeated, so that a stage reads that
/// instance's record at any number it picks one by below this.
const RECORDS: usize = 256;

/// Where the model view places the one instance of a model opened alone.
pub(crate) const IN_PLACE: [[f32; 12]; 1] = [GTA6_IN_PLACE];

/// The bytes of a binding of records for the instance placed by `placement`, a row-major 3x4 matrix.
pub(crate) fn records(placement: [f32; 12]) -> Vec<u8> {
    Gta6InstanceRecord::at_rest(placement)
        .bytes()
        .repeat(RECORDS)
}

/// `surface`, drawn by `pass`, once for each of `placements` where a stage reads records of
/// instances, and as it is where none does.
pub(crate) fn placed(
    pass: &Gta6ShadingPass,
    surface: MeshletSurface,
    placements: &[[f32; 12]],
) -> Vec<MeshletSurface> {
    let fed: Vec<_> = (pass.mesh.feeds.iter().chain(&pass.pixel.feeds))
        .filter(|fed| fed.feed == Filled::InstanceRecords)
        .collect();
    if fed.is_empty() {
        return vec![surface];
    }
    (placements.iter())
        .map(|placement| {
            let mut surface = surface.clone();
            for fed in &fed {
                let bytes = super::gta6_meshlets::headed(fed.header, &records(*placement));
                surface
                    .feeds
                    .insert((fed.group, fed.binding), Feed::Bytes(bytes));
            }
            surface
        })
        .collect()
}
