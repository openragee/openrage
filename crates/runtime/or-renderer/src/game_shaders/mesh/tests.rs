use super::super::synthetic::{material, pack_on_disk, quad};
use super::super::test_pack::gpu;
use super::*;

/// A camera above the origin looking straight down, so a quad at height `z` is `5 - z` away.
fn overhead() -> Camera {
    Camera {
        eye: Vec3::new(0.0, 0.0, 5.0),
        target: Vec3::ZERO,
        up: Vec3::Y,
        fov_y: 60f32.to_radians(),
        near: 0.1,
        far: 50.0,
    }
}

const SIZE: u32 = 32;

fn render(
    dir: &tempfile::TempDir,
    surfaces: &[(Surface, Material)],
    test: &str,
) -> Option<Result<MeshRender, MeshError>> {
    let (device, queue) = gpu(test)?;
    let pack = GamePack::open(dir.path()).unwrap();
    Some(render_surfaces(
        &device,
        &queue,
        &pack,
        surfaces,
        &overhead(),
        SIZE,
    ))
}

fn middle(rendered: &Rendered) -> [u8; 4] {
    let at = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
    [
        rendered.bytes[at],
        rendered.bytes[at + 1],
        rendered.bytes[at + 2],
        rendered.bytes[at + 3],
    ]
}

fn near(got: [u8; 4], want: [u8; 4]) -> bool {
    got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 2)
}

fn hashed(name: &str) -> String {
    format!("0x{:08X}", or_io::hash::string_hash_str(name))
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_constant_and_a_texture_a_material_names_by_hash_are_set_and_bound() {
    let dir = pack_on_disk();
    let mut by_hash = material([0.5, 1.0, 1.0, 1.0], Some([255, 128, 0, 255]));
    by_hash.vectors[0].0 = hashed("matTint");
    let (name, image) = by_hash.textures.pop_first().expect("one texture");
    by_hash.textures.insert(hashed(&name), image);
    let surfaces = [(quad(0.0), by_hash)];
    let Some(rendered) = render(&dir, &surfaces, "a_constant_and_a_texture_by_hash") else {
        return;
    };
    let got = middle(&rendered.expect("the surface renders").rendered);
    assert!(near(got, [128, 128, 0, 255]), "{got:?}");
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_texture_that_states_the_srgb_colour_space_is_lit_as_linear() {
    let dir = pack_on_disk();
    let mut stated = material([1.0; 4], Some([188, 188, 188, 255]));
    stated
        .textures
        .values_mut()
        .for_each(|image| image.srgb = true);
    let plain = material([1.0; 4], Some([188, 188, 188, 255]));
    let mut centre = Vec::new();
    for material in [plain, stated] {
        let Some(rendered) = render(&dir, &[(quad(0.0), material)], "a_texture_that_states_srgb")
        else {
            return;
        };
        centre.push(middle(&rendered.unwrap().rendered)[0]);
    }
    assert!(centre[0].abs_diff(188) <= 2, "{centre:?}");
    assert!(centre[1].abs_diff(128) <= 2, "{centre:?}");
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn the_nearer_of_two_surfaces_shows_whichever_comes_first() {
    let dir = pack_on_disk();
    let red = material([1.0, 0.0, 0.0, 1.0], Some([255, 255, 255, 255]));
    let green = material([0.0, 1.0, 0.0, 1.0], Some([255, 255, 255, 255]));
    // Height 0 is nearer the camera at height 5 than height minus one is
    for surfaces in [
        [(quad(0.0), red.clone()), (quad(-1.0), green.clone())],
        [(quad(-1.0), green), (quad(0.0), red)],
    ] {
        let Some(rendered) = render(&dir, &surfaces, "the_nearer_of_two_surfaces") else {
            return;
        };
        let got = middle(&rendered.unwrap().rendered);
        assert!(near(got, [255, 0, 0, 255]), "{got:?}");
    }
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_surface_the_pack_cannot_draw_is_left_out_and_listed_and_the_rest_still_draw() {
    let dir = pack_on_disk();
    let mut missing = material([1.0; 4], None);
    missing.effect = "nothing".into();
    // The synthetic effect has no skinned technique
    let skinned = Surface {
        skinned: true,
        ..quad(0.0)
    };
    let surfaces = [
        (quad(0.0), missing),
        (skinned, material([1.0; 4], None)),
        (
            quad(0.0),
            material([1.0, 0.0, 0.0, 1.0], Some([255, 255, 255, 255])),
        ),
    ];
    let Some(result) = render(&dir, &surfaces, "a_surface_the_pack_cannot_draw") else {
        return;
    };
    let render = result.expect("the render itself works");
    assert_eq!(render.drawn, 1);
    assert_eq!(render.skipped.len(), 2);
    assert!(
        matches!(&render.skipped[0], (effect, MeshError::NoEffect(name)) if effect == "nothing" && name == "nothing")
    );
    assert!(
        matches!(&render.skipped[1], (effect, MeshError::NoPass(name)) if effect == "synthetic" && name == "synthetic")
    );
    assert!(near(middle(&render.rendered), [255, 0, 0, 255]));
}

/// `scene` drawn once into a fresh `SIZE`-square target of `target`, its constants written from `engine` first.
fn draw_scene(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scene: &MeshScene,
    target: &Target,
    engine: &EngineConstants,
) -> Rendered {
    let texture = |format, usage| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: SIZE,
                height: SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    let colour = texture(
        target.colour,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    );
    let depth = texture(target.depth, wgpu::TextureUsages::RENDER_ATTACHMENT);
    let far = if target.depth_compare == wgpu::CompareFunction::GreaterEqual {
        0.0
    } else {
        1.0
    };
    scene.update(queue, engine);
    let colour_view = colour.create_view(&Default::default());
    let depth_view = depth.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &colour_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(far),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        scene.record(&mut pass);
    }
    queue.submit([encoder.finish()]);
    super::super::frame::read_back(device, queue, &colour, target.colour, SIZE)
}

fn overhead_engine() -> EngineConstants {
    EngineConstants {
        view: overhead().view(),
        projection: overhead().projection(),
        ..EngineConstants::default()
    }
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_scene_draws_into_a_target_of_the_callers_format_and_depth_direction() {
    let dir = pack_on_disk();
    let Some((device, queue)) = gpu("a_scene_draws_into_a_target") else {
        return;
    };
    let pack = GamePack::open(dir.path()).unwrap();
    // Reverse depth, as a viewport has it: one at the near plane and none at the far, and the greater wins
    let target = Target {
        colour: wgpu::TextureFormat::Rgba8UnormSrgb,
        depth: wgpu::TextureFormat::Depth16Unorm,
        depth_compare: wgpu::CompareFunction::GreaterEqual,
        ..Target::default()
    };
    let engine = EngineConstants {
        projection: Mat4::perspective_infinite_reverse_rh(60f32.to_radians(), 1.0, 0.1),
        ..overhead_engine()
    };
    let white = Some([255, 255, 255, 255]);
    let half = material([0.5, 0.5, 0.5, 1.0], white);
    let green = material([0.0, 1.0, 0.0, 1.0], white);
    for surfaces in [
        [(quad(0.0), half.clone()), (quad(-1.0), green.clone())],
        [(quad(-1.0), green), (quad(0.0), half)],
    ] {
        let scene = MeshScene::prepare(&device, &queue, &pack, &target, &surfaces);
        assert_eq!((scene.drawn(), scene.skipped().len()), (2, 0));
        let got = middle(&draw_scene(&device, &queue, &scene, &target, &engine));
        // The nearer one, whose linear half the target stores as 188
        assert!(near(got, [188, 188, 188, 255]), "{got:?}");
    }
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_prepared_scene_takes_new_constants_each_frame() {
    let dir = pack_on_disk();
    let Some((device, queue)) = gpu("a_prepared_scene_takes_new_constants") else {
        return;
    };
    let pack = GamePack::open(dir.path()).unwrap();
    let mut sunlit = material([1.0; 4], None);
    sunlit.effect = "sunlit".into();
    let target = Target::default();
    let scene = MeshScene::prepare(&device, &queue, &pack, &target, &[(quad(0.0), sunlit)]);
    let mut seen = Vec::new();
    for sun in [Vec3::X, -Vec3::X, Vec3::X] {
        let engine = EngineConstants {
            sun_direction: sun,
            ..overhead_engine()
        };
        seen.push(middle(&draw_scene(&device, &queue, &scene, &target, &engine))[0]);
    }
    // The x component of the way the light travels, from minus one to one, as a colour channel
    assert!(seen[0].abs_diff(0) <= 2, "{seen:?}");
    assert!(seen[1].abs_diff(255) <= 2, "{seen:?}");
    assert_eq!(seen[0], seen[2]);
}

fn blended(tint: [f32; 4]) -> Material {
    Material {
        coverage: Coverage::Blended,
        ..material(tint, Some([255; 4]))
    }
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_blended_surface_is_drawn_over_what_is_opaque_whichever_comes_first() {
    let dir = pack_on_disk();
    let opaque = || (quad(-1.0), material([0.0, 0.0, 1.0, 1.0], Some([255; 4])));
    // Half red, nearer the camera than the blue square it covers, listed before it and after it
    for surfaces in [
        [(quad(0.0), blended([1.0, 0.0, 0.0, 0.5])), opaque()],
        [opaque(), (quad(0.0), blended([1.0, 0.0, 0.0, 0.5]))],
    ] {
        let Some(rendered) = render(&dir, &surfaces, "a_blended_surface_is_drawn_over") else {
            return;
        };
        let got = middle(&rendered.unwrap().rendered);
        assert!(near(got, [128, 0, 128, got[3]]), "{got:?}");
    }
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_blended_surface_does_not_hide_one_behind_it() {
    let dir = pack_on_disk();
    // Half red nearer, then half green behind it: both show, which a depth write by the first would stop
    let surfaces = [
        (quad(0.0), blended([1.0, 0.0, 0.0, 0.5])),
        (quad(-1.0), blended([0.0, 1.0, 0.0, 0.5])),
    ];
    let Some(rendered) = render(&dir, &surfaces, "a_blended_surface_does_not_hide") else {
        return;
    };
    let got = middle(&rendered.unwrap().rendered);
    assert!(near(got, [64, 128, 0, got[3]]), "{got:?}");
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_scene_made_again_builds_none_of_the_pipelines_it_has_built() {
    let dir = pack_on_disk();
    let Some((device, queue)) = gpu("a_scene_made_again_builds_none") else {
        return;
    };
    let pack = GamePack::open(dir.path()).unwrap();
    let target = Target::default();
    let mut cache = PipelineCache::new();
    assert!(cache.is_empty());
    let mut sunlit = material([1.0; 4], None);
    sunlit.effect = "sunlit".into();
    let surfaces = [
        (quad(0.0), material([1.0; 4], None)),
        (quad(0.0), material([0.5; 4], None)),
        (quad(0.0), sunlit),
    ];
    let first = MeshScene::prepare_with(&mut cache, &device, &queue, &pack, &target, &surfaces);
    assert_eq!(first.drawn(), 3);
    assert_eq!(cache.len(), 2, "one for each effect, whatever the surfaces");
    let again =
        MeshScene::prepare_with(&mut cache, &device, &queue, &pack, &target, &surfaces[..1]);
    assert_eq!(again.drawn(), 1);
    assert_eq!(cache.len(), 2, "the second scene built nothing");
    // A pair that will not build is remembered as well, and a surface of it is left out each time
    let mut missing = material([1.0; 4], None);
    missing.effect = "nothing".into();
    let scene = MeshScene::prepare_with(
        &mut cache,
        &device,
        &queue,
        &pack,
        &target,
        &[(quad(0.0), missing)],
    );
    assert_eq!(scene.drawn(), 0);
    // The drawn scenes are real: each draws what a scene made with no cache does
    let engine = overhead_engine();
    let a = middle(&draw_scene(&device, &queue, &again, &target, &engine));
    let b = middle(&draw_scene(
        &device,
        &queue,
        &MeshScene::prepare(&device, &queue, &pack, &target, &surfaces[..1]),
        &target,
        &engine,
    ));
    assert_eq!(a, b);
}

/// The synthetic pack with the effect `synthetic` declaring half a tint and `sunlit` declaring a sun straight up.
fn pack_with_defaults() -> tempfile::TempDir {
    crate::game_shaders::synthetic::pack_builder()
        // Two words more than the variable has room for, which are cut
        .default_of(
            "synthetic",
            "matTint",
            &[0.5f32, 1.0, 1.0, 1.0, 7.0, 7.0].map(f32::to_bits),
        )
        .default_of(
            "sunlit",
            "gDirectionalLight",
            &[0.0f32, 0.0, 1.0, 0.0].map(f32::to_bits),
        )
        .write()
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_constant_nothing_sets_holds_what_the_effect_declares_and_a_material_sets_over_it() {
    let dir = pack_with_defaults();
    let white = Some([255u8; 4]);
    let bare = Material {
        vectors: Vec::new(),
        ..material([0.0; 4], white)
    };
    let Some(rendered) = render(&dir, &[(quad(0.0), bare)], "a_constant_nothing_sets") else {
        return;
    };
    let got = middle(&rendered.unwrap().rendered);
    // The declared tint scales white to half red, and is no black
    assert!(near(got, [128, 255, 255, 255]), "{got:?}");
    let set = material([0.0, 0.0, 1.0, 1.0], white);
    let got = middle(
        &render(&dir, &[(quad(0.0), set)], "a_constant_nothing_sets")
            .unwrap()
            .unwrap()
            .rendered,
    );
    assert!(
        near(got, [0, 0, 255, 255]),
        "the material's value wins: {got:?}"
    );
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn what_the_engine_sets_wins_over_what_the_effect_declares() {
    let dir = pack_with_defaults();
    let mut sunlit = material([1.0; 4], None);
    sunlit.effect = "sunlit".into();
    let Some(rendered) = render(&dir, &[(quad(0.0), sunlit)], "what_the_engine_sets_wins") else {
        return;
    };
    let got = middle(&rendered.unwrap().rendered);
    let sun = overhead().light_direction();
    let want = (-sun.x * 0.5 + 0.5) * 255.0;
    // The declared sun is straight up, whose x is nought and so mid-grey; the engine's is not
    assert!((f32::from(got[0]) - want).abs() <= 2.5, "{got:?} {sun:?}");
    assert!(
        (f32::from(got[0]) - 127.5).abs() > 3.0,
        "not the declared one: {got:?}"
    );
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn what_the_engine_sets_wins_over_what_a_drawable_carries_for_it() {
    let dir = pack_with_defaults();
    let mut sunlit = material([1.0; 4], None);
    sunlit.effect = "sunlit".into();
    // The drawable's own value for the sun is straight up, which is not what the camera's light is
    sunlit
        .vectors
        .push(("gDirectionalLight".into(), vec![[0.0, 0.0, 1.0, 0.0]]));
    let Some(rendered) = render(
        &dir,
        &[(quad(0.0), sunlit)],
        "what_the_engine_sets_wins_over",
    ) else {
        return;
    };
    let got = middle(&rendered.unwrap().rendered);
    let sun = overhead().light_direction();
    let want = (-sun.x * 0.5 + 0.5) * 255.0;
    assert!((f32::from(got[0]) - want).abs() <= 2.5, "{got:?} {sun:?}");
    assert!(
        (f32::from(got[0]) - 127.5).abs() > 3.0,
        "not the drawable's: {got:?}"
    );
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_texture_has_levels_below_its_first_and_the_coarsest_is_its_average() {
    let dir = pack_on_disk();
    // A checkerboard of single texels, sixty-four a side
    let mut checker = Vec::new();
    for y in 0..64u32 {
        for x in 0..64u32 {
            let on = (x + y) % 2 == 0;
            checker.extend([if on { 255 } else { 0 }; 3]);
            checker.push(255);
        }
    }
    let mut surface = material([1.0; 4], None);
    surface.effect = "coarse".into();
    surface.textures.insert(
        "DiffuseSampler".into(),
        Image {
            width: 64,
            height: 64,
            rgba: checker,
            srgb: false,
        },
    );
    let Some(rendered) = render(&dir, &[(quad(0.0), surface)], "a_texture_has_levels") else {
        return;
    };
    let rendered = rendered.expect("the surface renders").rendered;
    let row = (SIZE / 2 * SIZE * 4) as usize;
    for x in 12..20usize {
        let red = rendered.bytes[row + x * 4];
        assert!(
            red.abs_diff(128) <= 2,
            "pixel {x} reads {red}, a texel of the first level and not the average of all"
        );
    }
}

#[test]
fn the_technique_a_draw_is_noted_under_is_the_one_whose_pass_it_takes() {
    let dir = pack_on_disk();
    let pack = GamePack::open(dir.path()).expect("the pack opens");
    let effect = |name: &str| {
        (pack.manifest().effects.iter())
            .find(|e| e.name == name)
            .expect("the effect")
    };
    for name in ["synthetic", "sunlit", "water_test"] {
        let effect = effect(name);
        let (technique, pass) =
            select_technique_at(effect, Route::Forward, false, Coverage::Opaque, 0)
                .expect("a pass");
        // Each synthetic effect has one technique of one pass
        assert!(std::ptr::eq(technique, &effect.techniques[0]), "{name}");
        assert!(std::ptr::eq(pass, &technique.passes[0]), "{name}");
        assert_eq!(
            select_pass_at(effect, Route::Forward, false, Coverage::Opaque, 0),
            Some(pass)
        );
    }
    // No route takes a technique the effect lacks
    let none = select_technique_at(
        effect("synthetic"),
        Route::GBuffer,
        false,
        Coverage::Opaque,
        0,
    );
    assert!(none.is_none());
}

/// The technique of `effect` in the pack at `dir`, which has one.
fn only_technique(dir: &tempfile::TempDir, effect: &str) -> String {
    let pack = GamePack::open(dir.path()).expect("the pack opens");
    let effect = (pack.manifest().effects.iter())
        .find(|e| e.name == effect)
        .expect("the effect");
    assert_eq!(effect.techniques.len(), 1);
    effect.techniques[0].name.clone()
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn the_record_of_a_frame_names_the_effect_and_the_technique_each_surface_was_drawn_by() {
    use crate::recorder::{recording, DrawRecord, PassKind};
    let dir = pack_on_disk();
    let of = |effect: &str| Material {
        effect: effect.into(),
        ..material([1.0; 4], Some([255; 4]))
    };
    let effects = ["sunlit", "synthetic", "water_test", "synthetic"];
    let surfaces: Vec<(Surface, Material)> = (effects.iter().enumerate())
        .map(|(at, effect)| (quad(-(at as f32)), of(effect)))
        .collect();
    let test = "the_record_of_a_frame_names_the_effect_and_the_technique";
    let (rendered, record) = recording(|| render(&dir, &surfaces, test));
    let Some(rendered) = rendered else {
        return;
    };
    assert_eq!(rendered.expect("the surfaces render").drawn, effects.len());

    let [pass] = &record.passes[..] else {
        panic!("one pass was begun, not {:?}", record.passes);
    };
    assert_eq!(pass.label, super::super::frame::FRAME_PASS);
    assert_eq!(pass.kind, PassKind::Render);
    let expected: Vec<DrawRecord> = (effects.iter())
        .map(|effect| DrawRecord {
            effect: effect.to_string(),
            technique: only_technique(&dir, effect),
            instances: 1,
        })
        .collect();
    assert_eq!(pass.draws, expected);
    // The synthetic effects do not all draw by one technique, so a name is not noted by chance
    assert_ne!(expected[1].technique, expected[2].technique);

    // A frame drawn outside a recording notes nothing, and the next recording starts empty
    render(&dir, &surfaces, test);
    assert!(recording(|| ()).1.passes.is_empty());
}

mod stated {
    use or_io::gta5::shaders::render_state as rs;
    use or_io::gta5::shaders::spirv_pack::ShaderStageKind;

    use super::super::super::frame::Frame;
    use super::super::super::states::Taken;
    use super::super::super::synthetic::pack_builder;
    use super::super::scene::PipelineCache;
    use super::*;

    /// The synthetic pack with an effect `stating`, which draws as `synthetic` does by a pass that sets `states`.
    fn pack_stating(states: &[(u32, u32)]) -> tempfile::TempDir {
        pack_builder()
            .effect_stating(
                "stating",
                "lightweight0_draw",
                &[
                    (ShaderStageKind::Vertex, "vs"),
                    (ShaderStageKind::Pixel, "ps"),
                ],
                states,
            )
            .write()
    }

    fn tinted(effect: &str, tint: [f32; 4]) -> Material {
        Material {
            effect: effect.into(),
            ..material(tint, Some([255; 4]))
        }
    }

    /// The middle pixel of `surfaces` drawn with the pack at `dir`, its pipelines taking `taken` of what their passes state.
    fn middle_taking(
        gpu: &(wgpu::Device, wgpu::Queue),
        dir: &tempfile::TempDir,
        surfaces: &[(Surface, Material)],
        taken: Taken,
    ) -> [u8; 4] {
        let (device, queue) = gpu;
        let pack = GamePack::open(dir.path()).expect("the pack opens");
        let camera = overhead();
        let engine = EngineConstants {
            view: camera.view(),
            projection: camera.projection(),
            sun_direction: camera.light_direction(),
            ..EngineConstants::default()
        };
        let frame = Frame::new(device, SIZE);
        let scene = MeshScene::prepare_with(
            &mut PipelineCache::taking(taken),
            device,
            queue,
            &pack,
            &Target::default(),
            surfaces,
        );
        assert_eq!(scene.drawn(), surfaces.len(), "{:?}", scene.skipped());
        scene.update(queue, &engine);
        frame.render(device, queue, |pass| scene.record(pass));
        middle(&frame.read_back(device, queue))
    }

    /// What a case is called, the states its pass sets, what the scene takes of them, and the middle pixel that shows it taken.
    type Case = (&'static str, &'static [(u32, u32)], Taken, [u8; 4]);

    const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
    const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];

    #[cfg_attr(
        not(feature = "gpu-tests"),
        ignore = "needs a GPU adapter: acquisition can hang, not just fail"
    )]
    #[test]
    fn the_face_a_pass_says_it_culls_is_culled_only_where_the_scene_takes_it() {
        let Some(gpu) = gpu("the_face_a_pass_says_it_culls_is_culled") else {
            return;
        };
        let surfaces = [(quad(0.0), tinted("stating", RED))];
        let cull = Taken {
            cull: true,
            ..Taken::NONE
        };
        let shown = |value: u32, taken: Taken| {
            let dir = pack_stating(&[(rs::CULLMODE, value)]);
            middle_taking(&gpu, &dir, &surfaces, taken)[0] > 128
        };
        // Culling neither face shows the quad, and of the two faces it shows one
        assert!(shown(1, cull));
        assert_ne!(shown(2, cull), shown(3, cull));
        // Left to the scene, which culls nothing of this effect, what the pass states changes nothing
        assert!(shown(2, Taken::NONE) && shown(3, Taken::NONE));
    }

    #[cfg_attr(
        not(feature = "gpu-tests"),
        ignore = "needs a GPU adapter: acquisition can hang, not just fail"
    )]
    #[test]
    fn what_a_pass_says_of_depth_blending_and_the_channels_it_writes_is_taken_state_by_state() {
        let Some(gpu) = gpu("what_a_pass_says_of_depth_blending_and_the_channels") else {
            return;
        };
        // The nearer quad is drawn first by the stating pass, and the farther after it by the plain one
        let pair = |tint| {
            [
                (quad(0.0), tinted("stating", tint)),
                (quad(-1.0), tinted("synthetic", GREEN)),
            ]
        };
        let cases: [Case; 4] = [
            (
                "a pass that writes no depth is drawn over by what lies behind it",
                &[(rs::ZWRITEENABLE, 0)],
                Taken {
                    depth_write: true,
                    ..Taken::NONE
                },
                [0, 255, 0, 255],
            ),
            (
                "a pass that writes red alone leaves the other channels as they were",
                &[(rs::COLORWRITEENABLE, 1), (rs::ZWRITEENABLE, 1)],
                Taken {
                    write_mask: true,
                    ..Taken::NONE
                },
                [255, 0, 0, 0],
            ),
            (
                "a pass that passes no depth test draws nothing",
                &[(rs::ZFUNC, 1)],
                Taken {
                    depth_compare: true,
                    ..Taken::NONE
                },
                [0, 255, 0, 255],
            ),
            (
                "a pass that adds is added to what is there",
                &[
                    (rs::ALPHABLENDENABLE, 1),
                    (rs::SRCBLEND, 2),
                    (rs::DESTBLEND, 2),
                ],
                Taken {
                    blend: true,
                    ..Taken::NONE
                },
                [255, 255, 0, 255],
            ),
        ];
        for (what, states, taken, want) in cases {
            let dir = pack_stating(states);
            let surfaces = pair(RED);
            // The adding pass is drawn last, over the green one
            let surfaces: Vec<_> = if taken.blend {
                surfaces.into_iter().rev().collect()
            } else {
                surfaces.to_vec()
            };
            let hand_set = middle_taking(&gpu, &dir, &surfaces, Taken::NONE);
            assert!(near(hand_set, [255, 0, 0, 255]), "{what}: {hand_set:?}");
            let stated = middle_taking(&gpu, &dir, &surfaces, taken);
            assert!(near(stated, want), "{what}: {stated:?}");
        }
    }
}
