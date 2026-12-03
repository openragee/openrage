use glam::{Mat4, Vec3};
use or_world::model::{Element, ElementFormat, Semantic, VertexLayout};

use super::*;
use crate::game_shaders::frame::Rendered;
use crate::game_shaders::pipeline::Target;
use crate::game_shaders::store::{Sizes, Store};
use crate::game_shaders::synthetic::pack_on_disk;
use crate::game_shaders::test_pack::{draw_into, gpu, real_pack, variable};

/// The variables GTA V's profile says the game sets for a draw.
fn per_draw() -> Vec<PerDraw> {
    let listed = or_world_gta5::profile::PER_DRAW.iter();
    listed.map(|set| (set.name, set.of_view)).collect()
}

fn layout_of(name: &str, variables: &[&str]) -> ConstantBuffer {
    ConstantBuffer {
        name: name.into(),
        size: 64 * variables.len() as u32,
        variables: (variables.iter().enumerate())
            .map(|(at, name)| variable(name, 64 * at as u32, 64))
            .collect(),
    }
}

#[test]
fn a_draw_writes_an_entitys_scalars_stipple_interior_flag_tint_row_and_scale_over_the_frames() {
    // The buffer of the frame's and the entity's scalars as the game's programs declare it, in the places they read; and one of a tinted tree's.
    let scalars = ConstantBuffer {
        name: "misc_globals".into(),
        size: 224,
        variables: vec![
            variable("globalFade", 0, 16),
            variable("globalScreenSize", 16, 16),
            variable("globalScalars", 192, 16),
            variable("globalScalars2", 208, 16),
        ],
    };
    let of_a_tree = ConstantBuffer {
        name: "locals".into(),
        size: 32,
        variables: vec![
            variable("tintPaletteSelector", 0, 8),
            variable("_globalEntityScale", 16, 16),
        ],
    };
    let per_draw = per_draw();
    let entity = Entity {
        scalars: [1.0, 0.2, 0.5, 1.0],
        fade: [1.0, 0.0, 0.0, 1.0],
        interior: 1.0,
        tint: [0.375, 0.0],
        scale: [2.0, 3.0, 0.5, 1.0 / 3.0],
        ..Entity::at(Mat4::IDENTITY)
    };
    let seen = View::of(&EngineConstants::default());
    let floats = |bytes: &[u8]| -> Vec<f32> {
        let words = bytes.as_chunks::<4>().0.iter();
        words.map(|word| f32::from_le_bytes(*word)).collect()
    };
    // The frame's values lie in the buffer: every word its own number, so that what a draw leaves is told from what it writes.
    let frame: Vec<f32> = (0..56).map(|word| 100.0 + word as f32).collect();
    let mut run: Vec<u8> = frame.iter().flat_map(|word| word.to_le_bytes()).collect();
    write_entity(&mut run, &draw_writes(&scalars, &per_draw), &entity, &seen);
    let wrote = floats(&run);
    assert_eq!(wrote[0..4], entity.fade);
    assert_eq!(wrote[48..52], entity.scalars);
    // Of the second scalars the third alone is the entity's: the timer, the balance of day and night and the rim's scale stay the frame's.
    assert_eq!(wrote[52..56], [frame[52], frame[53], 1.0, frame[55]]);
    assert_eq!(wrote[4..48], frame[4..48], "the rest is the frame's");
    let mut run = vec![0u8; 32];
    write_entity(
        &mut run,
        &draw_writes(&of_a_tree, &per_draw),
        &entity,
        &seen,
    );
    let wrote = floats(&run);
    assert_eq!(wrote[0..2], entity.tint);
    assert_eq!(wrote[4..8], entity.scale);
    // A variable the profile does not list is no draw's, whatever this knows how to write.
    let unlisted: Vec<PerDraw> = (per_draw.iter().copied())
        .filter(|(name, _)| *name != "globalFade")
        .collect();
    let writes = draw_writes(&scalars, &unlisted);
    assert!(writes.iter().all(|(what, ..)| *what != Written::Fade));
}

#[test]
fn a_buffer_is_of_the_class_of_the_most_frequent_thing_written_to_it() {
    let per_draw = per_draw();
    let class = |variables: &[&str]| class_of(&layout_of("b", variables), &per_draw);
    // The matrices' buffer holds products with the view, though the view's own inverse beside them is of the frame.
    assert_eq!(
        class(&["gWorld", "gWorldView", "gWorldViewProj", "gViewInverse"]),
        Class::PerDraw { of_view: true }
    );
    // The entity's scalars are the same whatever looks at it, and one of them makes its buffer a draw's among twenty of the frame.
    assert_eq!(
        class(&["globalScreenSize", "globalScalars", "globalScalars3"]),
        Class::PerDraw { of_view: false }
    );
    assert_eq!(class(&["gBoneMtx"]), Class::PerDraw { of_view: false });
    assert_eq!(
        class(&["matWheelWorld", "matWheelWorldViewProj"]),
        Class::PerDraw { of_view: true }
    );
    assert_eq!(
        class(&["gDirectionalLight", "gReflectionTweaks"]),
        Class::PerFrame
    );
    assert_eq!(class(&["matMaterialColorScale", "bumpiness"]), Class::Still);
    // With no variable said to be a draw's, the matrices' buffer is the frame's: the list is what makes it a draw's.
    let none = class_of(&layout_of("b", &["gWorld", "gWorldViewProj"]), &[]);
    assert_eq!(none, Class::PerFrame);
}

/// What a deliberate fault does, so that the check below is seen to fail.
#[derive(Clone, Copy, PartialEq)]
enum Fault {
    /// Every draw is given the offsets of the first entity's.
    FirstEntity,
    /// The second view is given the first view's copies.
    FirstView,
}

const SIZE: u32 = 96;

/// Where each entity stands, the two scalars the game would set for its draw, and the tint of its material.
const ENTITIES: [(Vec3, [f32; 2], f32); 3] = [
    (Vec3::new(1.0, 0.0, 0.0), [0.25, 0.5], 1.0),
    (Vec3::new(3.0, 1.0, 0.0), [0.5, 0.25], 0.5),
    (Vec3::new(5.0, -1.0, 0.0), [0.75, 1.0], 1.0),
];

/// The two views of the frame: one from above, and one from above turned a quarter about the way it looks, further off.
fn views() -> [EngineConstants; 2] {
    let over = Vec3::new(3.0, 0.0, 0.0);
    let seen = |up: Vec3, half: f32| EngineConstants {
        view: Mat4::look_at_rh(over + Vec3::Z * 5.0, over, up),
        projection: Mat4::orthographic_rh(-half, half, -half, half, 0.1, 10.0),
        ..EngineConstants::default()
    };
    [seen(Vec3::Y, 3.0), seen(Vec3::X, 4.0)]
}

/// The two views drawn in one frame of the feed: a square for each entity, each by its own material, one draw an entity a view.
fn drawn(fault: Option<Fault>, arenas: Option<[u64; 3]>) -> Option<([Rendered; 2], Wrote)> {
    let (device, queue) = gpu("an_entity_is_drawn_as_the_game_draws_it")?;
    let dir = pack_on_disk();
    let pack = GamePack::open(dir.path()).expect("the pack opens");
    let effect = (pack.manifest().effects.iter())
        .find(|effect| effect.name == "placed")
        .expect("the effect");
    let technique = &effect.techniques[0];
    let asked = Asked {
        effect,
        technique,
        pass: &technique.passes[0],
    };
    let layout = VertexLayout {
        stride: 12,
        elements: vec![Element {
            semantic: Semantic::Position,
            format: ElementFormat::F32x3,
            offset: 0,
        }],
    };
    let corners = [[-0.4f32, -0.4], [0.4, -0.4], [0.4, 0.4], [-0.4, 0.4]];
    let vertices: Vec<u8> = (corners.iter())
        .flat_map(|c| [c[0], c[1], 0.0])
        .flat_map(f32::to_le_bytes)
        .collect();
    let sizes = Sizes {
        page: (1 << 16, 1 << 16),
        most_buffer: 1 << 28,
    };
    let mut store = Store::default();
    let stored = store
        .put_bytes(
            &device,
            &queue,
            &sizes,
            &layout,
            &vertices,
            &[0, 1, 2, 0, 2, 3],
        )
        .expect("the square is stored");
    let target = Target::default();
    let per_draw = per_draw();
    let pass = build(
        &device,
        &pack,
        asked,
        &layout,
        (&target, &DrawState::default()),
        &per_draw,
    )
    .expect("the pass builds");
    // The matrices and the scalars are a draw's; the light is the frame's and the tint the material's.
    let classes: Vec<(&str, Class)> = (pass.constants.iter())
        .map(|constant| (constant.name.as_str(), constant.class))
        .collect();
    assert_eq!(
        classes,
        [
            ("rage_matrices", Class::PerDraw { of_view: true }),
            ("misc_globals", Class::PerDraw { of_view: false }),
            ("lighting_globals", Class::PerFrame),
            ("megashader_locals", Class::Still),
        ]
    );
    let mut feed = match arenas {
        Some(arenas) => Feed::sized(&device, &per_draw, arenas),
        None => Feed::new(&device, &per_draw),
    };
    let tint = or_io::hash::string_hash_str("matTint");
    let tints: Vec<Vec<(u32, Vec<f32>)>> = (ENTITIES.iter())
        .map(|(_, _, by)| vec![(tint, vec![*by, 1.0, 1.0, 1.0])])
        .collect();
    let given = |at: usize| Given {
        effect,
        parameters: &tints[at],
        textures: &[],
        frame: &[],
        buffers: &[],
    };
    let mut bound: Vec<Bound> = (0..ENTITIES.len())
        .map(|at| feed.bind(&device, &queue, &pass, &given(at)))
        .collect();
    feed.begin(views().iter().map(View::of).collect());
    let mut offsets: [Vec<Vec<u32>>; 2] = Default::default();
    for (at, (place, scalars, _)) in ENTITIES.iter().enumerate() {
        feed.entity();
        let entity = Entity {
            scalars: [scalars[0], scalars[1], 1.0, 1.0],
            ..Entity::at(Mat4::from_translation(*place))
        };
        for view in 0..2u32 {
            let read = match fault {
                Some(Fault::FirstView) => 0,
                _ => view,
            };
            let mut set = Vec::new();
            feed.offsets(&bound[at], read, &entity, &mut set);
            offsets[view as usize].push(set);
        }
    }
    let (_, wrote) = feed.end(&device, &queue);
    for (at, held) in bound.iter_mut().enumerate() {
        if feed.is_stale(held) {
            *held = feed.bind(&device, &queue, &pass, &given(at));
        }
    }
    assert!(bound.iter().all(|bound| !feed.is_stale(bound)));
    let (vertex_buffer, index_buffer) = store.buffers(&stored).expect("its page");
    let rendered = [0, 1].map(|view: usize| {
        draw_into(&device, &queue, &target, SIZE, &mut |frame| {
            frame.set_pipeline(&pass.built.pipeline);
            frame.set_vertex_buffer(0, vertex_buffer.slice(..));
            frame.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            for (at, set) in offsets[view].iter().enumerate() {
                let set = match fault {
                    Some(Fault::FirstEntity) => &offsets[view][0],
                    _ => set,
                };
                bind_groups(frame, &bound[at], set);
                let first = stored.place.first_index;
                frame.draw_indexed(
                    first..first + stored.place.indices,
                    stored.place.base_vertex as i32,
                    0..1,
                );
            }
        })
    });
    Some((rendered, wrote))
}

/// How many entities are drawn where their own matrix puts them in each of the two views, in the colour their own scalars, their material's tint and the frame's light give.
fn right(rendered: &[Rendered; 2]) -> [usize; 2] {
    let views = views();
    [0, 1].map(|view: usize| {
        let seen = &views[view];
        let right = ENTITIES.iter().filter(|(place, scalars, tint)| {
            let clip = (seen.projection * seen.view).project_point3(*place);
            let x = ((clip.x * 0.5 + 0.5) * SIZE as f32) as usize;
            let y = ((0.5 - clip.y * 0.5) * SIZE as f32) as usize;
            let at = 4 * (y * SIZE as usize + x);
            let pixel = &rendered[view].bytes[at..at + 4];
            let byte = |number: f32| (number.clamp(0.0, 1.0) * 255.0).round() as i32;
            // The light's fourth number is one, as the engine's values with no day have it.
            let wanted = [
                byte(scalars[0] * tint),
                byte(scalars[1]),
                byte(place.x * 0.125),
                255,
            ];
            // A pixel's middle is a part of a pixel off the square's, along the world's X.
            (pixel.iter().zip(wanted)).all(|(got, wanted)| (i32::from(*got) - wanted).abs() <= 3)
        });
        right.count()
    })
}

#[test]
fn entities_of_one_mesh_land_at_their_own_place_with_their_own_scalar_in_two_views_at_once() {
    let Some((rendered, wrote)) = drawn(None, None) else {
        return;
    };
    assert_eq!(right(&rendered), [ENTITIES.len(); 2]);
    // The matrices are written for each entity in each view, and the scalars once an entity, whatever looks at it.
    assert_eq!(wrote.copies, ENTITIES.len() * (2 + 1));
    assert!(wrote.draw_bytes >= ENTITIES.len() * (2 * 192 + 208));
}

#[test]
fn arenas_that_outgrow_their_buffers_as_materials_are_bound_and_as_a_frame_is_written_draw_the_same(
) {
    // One run of each arena's first size: the second material's tint, and the second copy written for a draw, are past it.
    let Some((rendered, wrote)) = drawn(None, Some([256, 256, 256])) else {
        return;
    };
    assert_eq!(right(&rendered), [ENTITIES.len(); 2]);
    assert!(wrote.draw_bytes > 256);
}

#[test]
fn a_draw_given_the_first_entitys_offsets_or_the_first_views_matrices_is_seen_to_be_wrong() {
    let Some((rendered, _)) = drawn(Some(Fault::FirstEntity), None) else {
        return;
    };
    // Every square lands on the first entity's place with the first entity's scalars: the first alone is right.
    assert!(right(&rendered).iter().all(|right| *right < ENTITIES.len()));
    let Some((rendered, _)) = drawn(Some(Fault::FirstView), None) else {
        return;
    };
    let right = right(&rendered);
    assert_eq!(right[0], ENTITIES.len(), "the first view is its own");
    assert!(
        right[1] < ENTITIES.len(),
        "the second is drawn as the first"
    );
}

#[test]
fn no_pair_of_the_packs_world_techniques_sets_more_buffers_for_a_draw_than_a_layout_takes() {
    use or_io::gta5::shaders::spirv_pack::BindingClass;
    const WHAT: &str = "no_pair_of_the_packs_world_techniques_sets_more_buffers_for_a_draw";
    let Some(pack) = real_pack(WHAT) else {
        return;
    };
    let manifest = pack.manifest();
    let per_draw = per_draw();
    // The most constant buffers a pair binds, and the most of them written for a draw.
    let (mut most, mut most_set) = (0, 0);
    let names = [true, false].map(crate::game_shaders::gta5::world_techniques);
    for effect in &manifest.effects {
        let techniques = (effect.techniques.iter())
            .filter(|technique| names.iter().flatten().any(|name| *name == technique.name));
        for pass in techniques.flat_map(|technique| &technique.passes) {
            let (mut bound, mut set) = (0, 0);
            for program in pass
                .stages
                .values()
                .filter_map(|key| manifest.programs.get(key))
            {
                let layouts = manifest.constant_buffers_of(program);
                let buffers = (program.reflection.bindings.iter())
                    .filter(|binding| binding.class == BindingClass::Cbv);
                for binding in buffers {
                    bound += 1;
                    let layout = layouts.iter().find(|layout| layout.name == binding.name);
                    let class = layout.map(|layout| class_of(layout, &per_draw));
                    set += usize::from(matches!(class, Some(Class::PerDraw { .. })));
                }
            }
            (most, most_set) = (most.max(bound), most_set.max(set));
        }
    }
    println!("a pair binds {most} constant buffers at most, {most_set} of them written for a draw");
    let takes = wgpu::Limits::default().max_dynamic_uniform_buffers_per_pipeline_layout as usize;
    assert!(most_set > 0 && most_set <= takes, "{most_set} of {takes}");
    // Which is why the others are not bound at an offset a draw sets.
    assert!(most > takes, "{most} of {takes}");
}
