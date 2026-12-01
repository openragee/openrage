use or_io::gta5::shaders::render_state as rs;

use super::*;

fn states(pairs: &[(u32, u32)]) -> Vec<RenderState> {
    (pairs.iter())
        .map(|(state, value)| RenderState {
            state: *state,
            value: *value,
        })
        .collect()
}

#[test]
fn a_pass_that_states_nothing_leaves_every_block_to_whoever_draws() {
    let stated = Stated::of(&[]);
    assert_eq!(stated, Stated::default());
    let draw = DrawState {
        cull_mode: Some(wgpu::Face::Front),
        depth_write: Some(false),
        ..DrawState::default()
    };
    let target = Target {
        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
        ..Target::default()
    };
    let all = Taken {
        cull: true,
        depth_write: true,
        depth_compare: true,
        blend: true,
        write_mask: true,
        stencil: true,
    };
    let (drawn, into) = stated.over(all, &draw, &target);
    assert_eq!(drawn.cull_mode, draw.cull_mode);
    assert_eq!(drawn.depth_write, draw.depth_write);
    assert_eq!(into, target);
    // A state that is of no block makes none
    assert_eq!(
        Stated::of(&states(&[(rs::ALPHAREF, 100)])),
        Stated::default()
    );
}

#[test]
fn a_block_one_state_sets_is_whole_with_the_rest_at_the_engines_defaults() {
    let culled = |value| Stated::of(&states(&[(rs::CULLMODE, value)])).rasterizer;
    assert_eq!(culled(1), Some(Rasterizer { cull_mode: None }));
    assert_eq!(
        culled(2).map(|r| r.cull_mode),
        Some(Some(wgpu::Face::Front))
    );
    assert_eq!(culled(3).map(|r| r.cull_mode), Some(Some(wgpu::Face::Back)));
    // A bias alone makes the block, which culls back faces by default
    let biased = Stated::of(&states(&[(rs::DEPTHBIAS, 0)]));
    assert_eq!(
        biased.rasterizer,
        Some(Rasterizer {
            cull_mode: Some(wgpu::Face::Back)
        })
    );
    assert_eq!((biased.depth_stencil, biased.blend), (None, None));

    let depth = Stated::of(&states(&[(rs::ZWRITEENABLE, 0)]))
        .depth_stencil
        .expect("the block");
    assert!(depth.depth_test && !depth.depth_write);
    assert_eq!(depth.depth_compare, None);
    assert_eq!(depth.stencil, wgpu::StencilState::default());

    let masked = Stated::of(&states(&[(rs::COLORWRITEENABLE, 0b0111)]))
        .blend
        .expect("the block");
    assert_eq!(masked.blend, None, "blending is off by default");
    assert_eq!(masked.write_mask, wgpu::ColorWrites::COLOR);
    assert_eq!(masked.rest, [wgpu::ColorWrites::ALL; 3], "unnamed");
}

#[test]
fn a_pass_of_several_targets_blends_each_as_the_first_and_writes_the_channels_each_mask_names() {
    use wgpu::ColorWrites as W;
    // A decal's pass: blended by its alpha, the albedo's colour, nothing of the normal, two channels of the third and one of the fourth.
    let decal = states(&[
        (rs::ALPHABLENDENABLE, 1),
        (rs::SRCBLEND, 5),
        (rs::DESTBLEND, 6),
        (rs::COLORWRITEENABLE, 7),
        (rs::COLORWRITEENABLE1, 0),
        (rs::COLORWRITEENABLE2, 3),
        (rs::COLORWRITEENABLE3, 4),
    ]);
    let masks = [W::COLOR, W::empty(), W::RED | W::GREEN, W::BLUE];
    let blend = Stated::of(&decal).blend.expect("the block");
    assert_eq!(blend.write_masks(), masks);
    // A step that states no blend leaves a pass's own; one the pass states nothing over gives its own.
    let step = states(&[(rs::ZENABLE, 1), (rs::ZWRITEENABLE, 0)]);
    let (draw, target) = (DrawState::default(), Target::default());
    let (drawn, into, _) = stated_over(&step, &decal, &draw, &target);
    assert_eq!(drawn.every_target, Some(masks));
    assert_eq!(drawn.depth_write, Some(false));
    assert!(into.blend.is_some());
    let (drawn, into, _) = stated_over(&decal, &[], &draw, &target);
    assert_eq!(drawn.every_target, Some(masks));
    assert!(into.blend.is_some());
    // Neither states a blend: the targets are as the pipeline has them.
    let (drawn, _, _) = stated_over(&step, &[], &draw, &target);
    assert_eq!(drawn.every_target, None);
}

#[test]
fn a_blend_and_a_stencil_are_read_field_by_field() {
    let alpha = Stated::of(&states(&[
        (rs::ALPHABLENDENABLE, 1),
        (rs::SRCBLEND, 5),
        (rs::DESTBLEND, 6),
        // Not read while the alpha does not blend apart
        (rs::SRCBLENDALPHA, 1),
    ]))
    .blend
    .expect("the block");
    let over = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::SrcAlpha,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    };
    assert_eq!(
        alpha.blend,
        Some(wgpu::BlendState {
            color: over,
            alpha: over
        })
    );
    assert_eq!(alpha.write_mask, wgpu::ColorWrites::ALL);

    let apart = Stated::of(&states(&[
        (rs::ALPHABLENDENABLE, 1),
        (rs::SRCBLEND, 2),
        (rs::DESTBLEND, 2),
        (rs::BLENDOP, 5),
        (rs::SEPARATEALPHABLENDENABLE, 1),
        (rs::SRCBLENDALPHA, 1),
        (rs::DESTBLENDALPHA, 2),
    ]))
    .blend
    .and_then(|b| b.blend)
    .expect("it blends");
    assert_eq!(apart.color.operation, wgpu::BlendOperation::Max);
    assert_eq!(
        (apart.alpha.src_factor, apart.alpha.dst_factor),
        (wgpu::BlendFactor::Zero, wgpu::BlendFactor::One)
    );

    let stencil = Stated::of(&states(&[
        (rs::STENCILENABLE, 1),
        (rs::STENCILPASS, 3),
        (rs::STENCILFUNC, 8),
        (rs::STENCILREF, 3),
        (rs::STENCILWRITEMASK, 7),
        (rs::ZFUNC, 7),
    ]))
    .depth_stencil
    .expect("the block");
    assert_eq!(
        stencil.stencil.front.pass_op,
        wgpu::StencilOperation::Replace
    );
    assert_eq!(stencil.stencil.front.fail_op, wgpu::StencilOperation::Keep);
    assert_eq!(stencil.stencil.back, stencil.stencil.front);
    assert_eq!(
        (stencil.stencil.read_mask, stencil.stencil.write_mask),
        (0xff, 7)
    );
    assert_eq!(stencil.stencil_reference, Some(3));
    assert_eq!(
        stencil.depth_compare,
        Some(wgpu::CompareFunction::GreaterEqual)
    );
}

#[test]
fn only_what_is_taken_replaces_what_the_caller_set_and_a_value_unknown_is_listed() {
    let list = states(&[
        (rs::CULLMODE, 1),
        (rs::ZWRITEENABLE, 0),
        (rs::ZFUNC, 99),
        (rs::ALPHABLENDENABLE, 1),
        (rs::SRCBLEND, 5),
        (rs::DESTBLEND, 6),
    ]);
    let stated = Stated::of(&list);
    assert_eq!(
        stated.unread,
        states(&[(rs::ZFUNC, 99)]),
        "a comparison of no known number"
    );
    let draw = DrawState {
        cull_mode: Some(wgpu::Face::Back),
        ..DrawState::default()
    };
    let target = Target::default();

    let (kept, into) = drawn_as(&list, Taken::NONE, &draw, &target);
    assert_eq!(kept.cull_mode, Some(wgpu::Face::Back));
    assert_eq!((kept.depth_write, into.blend), (None, None));

    let cull_only = Taken {
        cull: true,
        ..Taken::NONE
    };
    let (culled, into) = drawn_as(&list, cull_only, &draw, &target);
    assert_eq!(culled.cull_mode, None);
    assert_eq!((culled.depth_write, into.blend), (None, None));

    let rest = Taken {
        depth_write: true,
        depth_compare: true,
        blend: true,
        ..Taken::NONE
    };
    let (drawn, into) = drawn_as(&list, rest, &draw, &target);
    assert_eq!(drawn.cull_mode, Some(wgpu::Face::Back));
    assert_eq!(drawn.depth_write, Some(false));
    assert_eq!(into.depth_compare, target.depth_compare, "unknown, so kept");
    assert_eq!(
        into.blend,
        Some(wgpu::BlendState::ALPHA_BLENDING).map(|b| {
            wgpu::BlendState {
                alpha: b.color,
                ..b
            }
        })
    );
}
