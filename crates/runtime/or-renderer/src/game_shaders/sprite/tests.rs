use super::*;
use crate::game_shaders::frame::Rendered;
use crate::game_shaders::mesh::Image;
use crate::game_shaders::synthetic::sprite_pack;
use crate::game_shaders::test_pack::{draw_into, gpu};
use glam::Mat4;
use std::sync::Arc;

const SIZE: u32 = 16;

/// The camera of the scene is nothing: a point's place on the target is its own x and y.
fn flat() -> EngineConstants {
    EngineConstants {
        view: Mat4::IDENTITY,
        projection: Mat4::IDENTITY,
        ..Default::default()
    }
}

fn kind() -> EffectKind {
    EffectKind {
        technique: "RGBA".into(),
        depth_test: true,
        ..Default::default()
    }
}

/// `sprites` of `kind` drawn into a fresh target, or why they could not be.
fn render(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pack: &GamePack,
    kind: &EffectKind,
    sprites: &[Sprite],
) -> Result<Rendered, EffectError> {
    let target = Target::default();
    let mut pass =
        SpritePass::prepare(&mut EffectCache::new(), device, queue, pack, &target, kind)?;
    pass.update(device, queue, &flat(), sprites);
    Ok(draw_into(device, queue, &target, SIZE, &mut |render| {
        pass.record(render)
    }))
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

fn red(centre: Vec3, right: Vec3, up: Vec3) -> Sprite {
    Sprite::new(centre, right, up, [1.0, 0.0, 0.0, 1.0])
}

#[test]
fn a_texture_is_drawn_with_its_top_at_the_top_of_the_sprite() {
    let Some((device, queue)) = gpu("a_texture_is_drawn_with_its_top_at_the_top") else {
        return;
    };
    let dir = sprite_pack("RGBA", None);
    let pack = GamePack::open(dir.path()).unwrap();
    let mut kind = kind();
    // A red top row over a green one
    kind.texture = Some(Arc::new(Image {
        width: 1,
        height: 2,
        rgba: vec![255, 0, 0, 255, 0, 255, 0, 255],
        srgb: false,
    }));
    let sprite = Sprite::new(Vec3::ZERO, Vec3::X * 0.5, Vec3::Y * 0.5, [1.0; 4]);
    let rendered = render(&device, &queue, &pack, &kind, &[sprite]).unwrap();
    let top = at(&rendered, 8, 5);
    let bottom = at(&rendered, 8, 10);
    assert!(top[0] > 200 && top[1] < 60, "the top is red: {top:?}");
    assert!(
        bottom[1] > 200 && bottom[0] < 60,
        "the bottom is green: {bottom:?}"
    );
}

#[test]
fn a_pass_grows_to_hold_more_sprites_than_it_first_drew() {
    let Some((device, queue)) = gpu("a_pass_grows_to_hold_more_sprites") else {
        return;
    };
    let dir = sprite_pack("RGBA", None);
    let pack = GamePack::open(dir.path()).unwrap();
    let mut pass = SpritePass::prepare(
        &mut EffectCache::new(),
        &device,
        &queue,
        &pack,
        &Target::default(),
        &kind(),
    )
    .unwrap();
    let small = |x: f32, y: f32| red(Vec3::new(x, y, 0.0), Vec3::X * 0.05, Vec3::Y * 0.05);
    pass.update(&device, &queue, &flat(), &[small(0.0, 0.0)]);
    assert_eq!(pass.drawn(), 1);
    let many: Vec<Sprite> = (0..40)
        .map(|i| small(-0.9 + 0.2 * (i % 10) as f32, -0.6 + 0.4 * (i / 10) as f32))
        .collect();
    pass.update(&device, &queue, &flat(), &many);
    assert_eq!(pass.drawn(), 40);
    pass.update(&device, &queue, &flat(), &[]);
    assert_eq!(pass.drawn(), 0);
}

#[test]
fn a_technique_the_pack_lacks_and_a_stage_that_reads_the_vertex_number_are_refused_by_name() {
    let Some((device, queue)) = gpu("a_technique_the_pack_lacks") else {
        return;
    };
    let dir = sprite_pack("RGBA", None);
    let pack = GamePack::open(dir.path()).unwrap();
    let missing = EffectKind {
        technique: "RGBA_lit".into(),
        ..kind()
    };
    let error = render(&device, &queue, &pack, &missing, &[]).err().unwrap();
    assert!(matches!(error, EffectError::NoTechnique { technique, .. } if technique == "RGBA_lit"));

    let dir = sprite_pack("RGBA_proj", Some(("SV_VertexID", 11)));
    let projected = GamePack::open(dir.path()).unwrap();
    let proj = EffectKind {
        technique: "RGBA_proj".into(),
        ..kind()
    };
    let error = render(&device, &queue, &projected, &proj, &[])
        .err()
        .unwrap();
    assert!(matches!(error, EffectError::VertexNumber(name) if name == "RGBA_proj"));
}
