use super::*;
use crate::game_shaders::engine::EngineConstants;
use crate::game_shaders::frame::Rendered;
use crate::game_shaders::synthetic::sprite_pack;
use crate::game_shaders::test_pack::{draw_into, gpu};
use crate::particles::ParticleBlendMode;
use glam::Mat4;

const SIZE: u32 = 16;

fn instance(position: [f32; 3]) -> ParticleInstance {
    ParticleInstance {
        position,
        dimensions: [0.5; 4],
        color: [1.0, 0.0, 0.0, 1.0],
        ..Default::default()
    }
}

/// A batch of the technique `technique`, aligned to the y axis so that, seen from `EYE`, its width runs along x and its height along y.
fn batch(technique: &str, instances: Vec<ParticleInstance>) -> ParticleBatch {
    let mut batch = ParticleBatch::new(
        ParticleBlendMode::Alpha,
        ParticleAlignment::World,
        instances,
    );
    batch.shader_technique = technique.into();
    batch.align_axis = [0.0, 1.0, 0.0];
    batch
}

/// The camera of the scene is nothing: a point's place on the target is its own x and y.
fn flat() -> EngineConstants {
    EngineConstants {
        view: Mat4::IDENTITY,
        projection: Mat4::IDENTITY,
        ..Default::default()
    }
}

fn at(rendered: &Rendered, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * SIZE + x) * 4) as usize;
    [
        rendered.bytes[i],
        rendered.bytes[i + 1],
        rendered.bytes[i + 2],
        rendered.bytes[i + 3],
    ]
}

#[test]
fn a_frame_number_is_a_cell_of_the_atlas_counted_along_its_rows() {
    assert_eq!(frame_cell(0.0, 1, 1, [0.0; 2]), [0.0, 1.0, 0.0, 1.0]);
    // Frame 5 of four columns by two rows: the second column of the second row
    assert_eq!(frame_cell(5.0, 2, 4, [0.0; 2]), [0.25, 0.5, 0.5, 1.0]);
    assert_eq!(frame_cell(5.7, 2, 4, [0.0; 2]), [0.25, 0.5, 0.5, 1.0]);
    assert_eq!(
        frame_cell(0.0, 1, 1, [0.5, -0.25]),
        [0.5, 1.5, -0.25, 0.75],
        "the offset moves the whole cell"
    );
}

fn setup(test: &str) -> Option<(wgpu::Device, wgpu::Queue, tempfile::TempDir, Arc<GamePack>)> {
    let (device, queue) = gpu(test)?;
    let dir = sprite_pack("RGBA", None);
    let pack = Arc::new(GamePack::open(dir.path()).unwrap());
    Some((device, queue, dir, pack))
}

#[test]
fn a_rule_variable_sets_the_constant_named_for_it_with_or_without_the_g() {
    let Some((device, queue, _dir, pack)) = setup("a_rule_variable_sets_the_constant") else {
        return;
    };
    let hash = or_io::hash::string_hash_str;
    // The pixel under the middle of a sprite, drawn with these values for the rule's variables
    let centre = |constants: Vec<(u32, [f32; 4])>| {
        let mut sprites = GameSprites::new(pack.clone(), Target::default());
        let mut batches = [batch("RGBA", vec![instance([0.2, 0.0, 0.0])])];
        batches[0].constants = constants;
        sprites.prepare(
            &device,
            &queue,
            &batches,
            &flat(),
            Vec3::new(0.2, 0.0, 10.0),
        );
        let target = Target::default();
        let rendered = draw_into(&device, &queue, &target, SIZE, &mut |pass| {
            sprites.draw(pass, &batches, &|_| true)
        });
        at(&rendered, 8, 8)
    };
    let half = [0.5, 0.0, 0.0, 0.0];
    let plain = centre(Vec::new());
    assert_eq!(plain, [255, 0, 0, 255]);

    // The synthetic pixel stage multiplies by `gSuperAlpha`, and a half of it is a quarter of the red once blended
    let without_g = centre(vec![(hash("SuperAlpha"), half)]);
    assert!(
        (60..=68).contains(&without_g[0]) && without_g[3] < 140,
        "{without_g:?}"
    );
    assert_eq!(centre(vec![(hash("gSuperAlpha"), half)]), without_g);
    // A variable no constant of the pass carries changes nothing
    assert_eq!(centre(vec![(hash("NoSuchVariable"), half)]), plain);
}
