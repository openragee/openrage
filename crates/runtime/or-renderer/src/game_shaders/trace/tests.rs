use std::sync::Arc;

use or_io::gta6::accel::{candidates, walk_lane, Hit, Outcome, Ray, Triangle, Walk};

use super::pass::{bindings_of, refused_by, WalkBindings};
use super::*;

fn triangle(corners: [[f32; 3]; 3], primitive: u32) -> Triangle {
    Triangle {
        corners,
        geometry: 0,
        primitive,
        opaque: true,
    }
}

/// A unit square of two triangles that share an edge, at height `z`.
fn square(z: f32) -> [Triangle; 2] {
    [
        triangle([[0.0, 0.0, z], [1.0, 0.0, z], [0.0, 1.0, z]], 0),
        triangle([[1.0, 0.0, z], [1.0, 1.0, z], [0.0, 1.0, z]], 1),
    ]
}

fn walked(arena: &SceneArena, ray: &Ray) -> Outcome {
    walk_lane(
        arena.words(),
        arena.top.base,
        ray,
        &Walk::default(),
        &mut |_: &Hit| true,
    )
}

fn down_at(x: f32, y: f32, from: f32) -> Ray {
    Ray {
        origin: [x, y, from],
        direction: [0.0, 0.0, -1.0],
        t_min: 0.0,
        t_max: 4.0,
    }
}

#[test]
fn the_arena_of_a_two_triangle_model_answers_the_reference_query() {
    let model = square(0.0);
    let arena = SceneArena::build(&model).unwrap();
    let words = arena.words();
    let mut leaves = Vec::new();
    for (x, y) in [(0.25, 0.25), (0.75, 0.75)] {
        let ray = down_at(x, y, 1.0);
        let hit = walked(&arena, &ray).hit.expect("a ray onto the square");
        assert!((hit.t - 1.0).abs() < 1e-6);
        let met = candidates(words, arena.top.base, &ray, 0xFF);
        assert_eq!(met.len(), 1, "one triangle under {x}, {y}");
        assert_eq!((met[0].leaf, met[0].instance), (hit.leaf, hit.instance));
        leaves.push(hit.leaf);
    }
    assert_ne!(leaves[0], leaves[1], "each half is its own triangle");
    let beside = down_at(1.5, 0.5, 1.0);
    assert_eq!(walked(&arena, &beside).hit, None);
    assert!(candidates(words, arena.top.base, &beside, 0xFF).is_empty());
}

#[test]
fn an_arena_refit_to_a_pose_answers_as_one_built_of_the_posed_triangles() {
    let mut arena = SceneArena::build(&square(0.0)).unwrap();
    let raised = square(1.0);
    let ray = Ray {
        origin: [0.25, 0.25, 0.5],
        direction: [0.0, 0.0, 1.0],
        t_min: 0.0,
        t_max: 2.0,
    };
    assert_eq!(
        walked(&arena, &ray).hit,
        None,
        "the square lies behind the ray as built"
    );
    let ranges = arena.refit(&raised).unwrap();
    let length = arena.words().len() as u32 * 4;
    assert!(
        ranges.iter().all(|r| r.start < r.end && r.end <= length),
        "{ranges:?}"
    );
    let refit = walked(&arena, &ray).hit.expect("the raised square");
    let built = walked(&SceneArena::build(&raised).unwrap(), &ray)
        .hit
        .unwrap();
    assert_eq!(refit.t.to_bits(), built.t.to_bits());
    assert!(
        arena.refit(&raised[..1]).is_err(),
        "a pose that lacks a triangle"
    );
}

fn walk_of(given: &[&str], shared_dwords: u32) -> WalkModule {
    WalkModule {
        module: Arc::new(naga::Module::default()),
        given: given.iter().map(|word| (*word).to_owned()).collect(),
        left: 5,
        threads: [32, 1, 1],
        shared_dwords,
        bound: 0xFFFF,
        unbounded: 0,
    }
}

fn wgsl(source: &str) -> naga::Module {
    naga::front::wgsl::parse_str(source).expect("the WGSL parses")
}

const BOUND: &str = "@group(0) @binding(0) var<storage, read> arena: array<u32>;
    @group(0) @binding(1) var<storage, read> registers_given: array<u32>;
    @group(0) @binding(2) var<storage, read_write> registers_left: array<u32>;";

#[test]
fn a_walk_is_bound_by_what_the_pass_fills_and_refused_where_it_binds_more() {
    let entry =
        "@compute @workgroup_size(32) fn main(@builtin(global_invocation_id) id: vec3<u32>) {
        registers_left[id.x] = arena[registers_given[id.x]];
    }";
    let module = wgsl(&format!("{BOUND}\n{entry}"));
    assert_eq!(
        bindings_of(&module),
        Ok(WalkBindings {
            arena: 0,
            given: 1,
            left: 2,
            structures: None,
        })
    );
    assert_eq!(pass::walk_entry(&module), Some("main"));
    let more = wgsl(&format!(
        "{BOUND}\n@group(0) @binding(3) var<storage, read> table: array<u32>;\n{entry}"
    ));
    let why = bindings_of(&more).unwrap_err().to_string();
    assert!(why.contains("table"), "{why}");
}

#[test]
fn a_device_without_what_the_walk_needs_keeps_the_shadow_map_and_says_why() {
    let given = ["zero"; 24];
    let walk = walk_of(&given, 2048);
    assert_eq!(refused_by(&wgpu::Limits::default(), &walk, 1 << 20), None);
    let no_compute = refused_by(&wgpu::Limits::downlevel_webgl2_defaults(), &walk, 1 << 20);
    assert!(no_compute.is_some_and(|why| why.contains("compute")));
    let crowded = refused_by(&wgpu::Limits::default(), &walk_of(&given, 1 << 20), 1 << 20);
    assert!(
        crowded.is_some_and(|why| why.contains("shares")),
        "the group's memory"
    );
    let large = refused_by(&wgpu::Limits::default(), &walk, 1 << 40);
    assert!(large.is_some_and(|why| why.contains("arena")));
}
