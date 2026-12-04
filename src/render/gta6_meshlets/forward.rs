//! A GTA VI surface drawn by a forward pass, for the renderer: how its pass is laid over the lit
//! frame, and where it stands.

use or_gta6_shaders::rdna_bind::forward::Blend;
use or_gta6_shaders::rdna_bind::forward::Faces;
use or_gta6_shaders::rdna_bind::forward::Factor;
use or_io::gta6::headerless::Geometry;
use or_renderer::game_shaders::meshlets::Forward;

fn factor(factor: Factor) -> wgpu::BlendFactor {
    match factor {
        Factor::Zero => wgpu::BlendFactor::Zero,
        Factor::One => wgpu::BlendFactor::One,
        Factor::OneMinusSourceAlpha => wgpu::BlendFactor::OneMinusSrcAlpha,
        Factor::SecondColour => wgpu::BlendFactor::Src1,
        Factor::SecondAlpha => wgpu::BlendFactor::Src1Alpha,
    }
}

/// The faces a pass that draws `faces` culls, the front being those whose corners run counter-clockwise.
fn culled(faces: Faces) -> wgpu::Face {
    match faces {
        Faces::Front => wgpu::Face::Back,
        Faces::Back => wgpu::Face::Front,
    }
}

/// `blend` as the renderer lays a surface of `geometry` on by it.
pub(super) fn forward_of(blend: &Blend, geometry: &Geometry) -> Forward {
    let summed = |[source, destination]: [Factor; 2]| wgpu::BlendComponent {
        src_factor: factor(source),
        dst_factor: factor(destination),
        operation: wgpu::BlendOperation::Add,
    };
    Forward {
        blend: wgpu::BlendState {
            color: summed(blend.colour),
            alpha: summed(blend.alpha),
        },
        writes: wgpu::ColorWrites::from_bits_truncate(u32::from(blend.writes)),
        cull: Some(culled(blend.faces)),
        centre: centre_of(geometry),
    }
}

/// The middle of the box `geometry`'s positions fill; the origin where none reads.
fn centre_of(geometry: &Geometry) -> glam::Vec3 {
    let positions = geometry.positions.as_deref().unwrap_or_default();
    let corners = positions.iter().fold(None, |corners, at| {
        let at = glam::Vec3::from(*at);
        Some(
            corners.map_or((at, at), |(least, most): (glam::Vec3, glam::Vec3)| {
                (least.min(at), most.max(at))
            }),
        )
    });
    corners.map_or(glam::Vec3::ZERO, |(least, most)| (least + most) / 2.0)
}
