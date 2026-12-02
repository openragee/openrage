//! What the viewport draws for the dressed ped: parts it is handed, none of them a document.
//!
//! The state reads the files into [`DressedScene`] (`crate::state::workbench::dressed::scene`)
//! and the bridge uploads what is here, so neither knows the other's types. A part is drawn at
//! the rest pose, where the stored positions of a ped component are the positions the skeleton
//! gives them, so nothing is skinned.

use or_renderer::game_shaders::mesh::{Image, Material, Surface};

pub use crate::state::workbench::dressed::scene::{
    level_name, Aux, Diffuse, DressedScene, Geometry, ScenePart, LEVELS,
};

impl Aux {
    /// The colours of the channel `channel` names, none for a mesh that lacks it or a channel these views do not show.
    pub fn of(&self, channel: crate::render::debug_channel::DebugChannel) -> Option<&[[f32; 4]]> {
        use crate::render::debug_channel::DebugChannel;
        match channel {
            DebugChannel::Colour(0) => self.colour.as_deref(),
            DebugChannel::Tangent(0) => self.tangent.as_deref(),
            _ => None,
        }
    }
}

impl DressedScene {
    /// What the game's own passes draw: each part's surfaces raised as the part is and with the texture it is worn with for their diffuse, at rest.
    pub fn shaded_surfaces(&self) -> Vec<(Surface, Material)> {
        let mut drawn = Vec::new();
        for (part, surfaces) in self.parts.iter().zip(self.shaded_parts()) {
            let Some(surfaces) = surfaces else {
                continue;
            };
            let diffuse = part.diffuse.as_ref().map(|d| {
                let mut image = Image {
                    width: d.width,
                    height: d.height,
                    rgba: d.rgba.clone(),
                    srgb: d.srgb,
                };
                tinted(&mut image, part.tint);
                image
            });
            for (surface, material) in surfaces.iter() {
                let (mut surface, mut material) = (surface.clone(), material.clone());
                for position in &mut surface.positions {
                    position[2] += part.lift;
                }
                if let Some(image) = &diffuse {
                    material
                        .textures
                        .insert("DiffuseSampler".to_string(), image.clone());
                }
                drawn.push((surface, material));
            }
        }
        drawn
    }
}

/// `image` with the light of each colour channel multiplied by `tint`, where an image that states sRGB is multiplied in linear light, as a vertex colour multiplies the texture it is drawn with; the alpha is left alone.
fn tinted(image: &mut Image, tint: [f32; 3]) {
    if tint == [1.0; 3] {
        return;
    }
    let to_linear = |byte: u8| {
        let c = f32::from(byte) / 255.0;
        if !image.srgb {
            c
        } else if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let srgb = image.srgb;
    let to_byte = |light: f32| {
        let c = light.clamp(0.0, 1.0);
        let c = if !srgb {
            c
        } else if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (c * 255.0).round() as u8
    };
    // A byte has 256 values, so each channel's result is worked out once and not for every pixel
    let table: Vec<[u8; 256]> = tint
        .iter()
        .map(|by| std::array::from_fn(|byte| to_byte(to_linear(byte as u8) * by)))
        .collect();
    for pixel in image.rgba.as_chunks_mut::<4>().0 {
        for (byte, lookup) in pixel.iter_mut().zip(&table) {
            *byte = lookup[usize::from(*byte)];
        }
    }
}

#[cfg(test)]
mod tint_tests {
    use std::sync::Arc;

    use super::*;

    fn linear(byte: u8) -> f32 {
        let c = f32::from(byte) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    #[test]
    fn a_tint_multiplies_the_light_of_a_texture_and_leaves_its_alpha_and_a_white_tint_alone() {
        let part = |tint: [f32; 3]| ScenePart {
            geometry: Arc::new(Vec::new()),
            diffuse: Some(Arc::new(Diffuse {
                id: 1,
                width: 1,
                height: 1,
                rgba: vec![200, 200, 200, 128],
                srgb: true,
            })),
            tint,
            lift: 0.0,
            garment: None,
        };
        let surfaces = vec![Some(Arc::new(vec![(
            Surface::default(),
            Material::default(),
        )]))];
        let drawn = |tint: [f32; 3]| {
            DressedScene::new(1, vec![part(tint)])
                .with_shaded(surfaces.clone())
                .shaded_surfaces()
                .remove(0)
                .1
                .textures["DiffuseSampler"]
                .rgba
                .clone()
        };
        assert_eq!(drawn([1.0; 3]), vec![200, 200, 200, 128], "white leaves it");
        let half = drawn([0.5, 1.0, 0.0]);
        assert_eq!((half[1], half[2], half[3]), (200, 0, 128));
        let ratio = linear(half[0]) / linear(200);
        assert!(
            (ratio - 0.5).abs() < 0.02,
            "half the light, not half the byte: {ratio}"
        );
    }
}
