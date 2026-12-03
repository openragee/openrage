//! The deferred frame read as targets and passes, held to the source: every place of the renderer
//! that begins a pass or copies a texture is entered here with what draws through it, and the
//! steps of the frame `render_deferred` draws are listed in order with the kind of each, so
//! that the kinds a declared list of passes needs are counted and not estimated.
//!
//! A pass added to or taken from the source, a call that records into the frame added to, taken
//! from or moved within `render_deferred`, or a label this list names that its file no longer
//! holds, fails here until the list is read again; a step's kind, program and count are a reading
//! entered by hand.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use or_renderer::game_shaders::deferred::{
    DEPTH_STENCIL_FORMAT, GBUFFER_FORMAT, GBUFFER_TARGETS, HDR_FORMAT,
};
use or_renderer::game_shaders::shadow::MAP_FORMAT;

/// What draws through a place that begins a pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Draws {
    /// The deferred frame of `render_deferred`.
    Frame,
    /// What a viewport draws after any frame, over it: lines, models and particles.
    Over,
    /// A GTA VI model's own passes in Shaded, which are not `render_deferred`'s.
    Model,
    /// Not a frame: a texture made once, a read-back, a tool or the window's clear.
    Apart,
}

/// Each source file that begins a render pass, a compute pass or a copy between textures, with
/// how many places of each it holds.
const SITES: [(&str, Draws, [usize; 3]); 21] = [
    ("game_shaders/core/frame.rs", Draws::Apart, [3, 0, 0]),
    ("game_shaders/core/stand_in.rs", Draws::Apart, [2, 0, 0]),
    // A helper of tests, compiled for them alone.
    ("game_shaders/core/test_pack.rs", Draws::Apart, [1, 0, 0]),
    ("game_shaders/geometry/meshlets.rs", Draws::Model, [2, 0, 0]),
    // The lit frame with the forward surfaces over it, and what each lets through of it.
    (
        "game_shaders/geometry/meshlets/forward.rs",
        Draws::Model,
        [2, 0, 0],
    ),
    // The light from all around GTA VI's lighting programs read, written before they light.
    (
        "game_shaders/geometry/meshlets/frame_around.rs",
        Draws::Model,
        [1, 0, 0],
    ),
    // The copies of the normals and of the depth the game's occlusion program reads.
    (
        "game_shaders/geometry/meshlets/frame_cones.rs",
        Draws::Model,
        [1, 0, 0],
    ),
    // The editor's count of the pixels nothing covers, which the meter is told to leave out.
    (
        "game_shaders/geometry/meshlets/frame_covered.rs",
        Draws::Model,
        [0, 1, 0],
    ),
    // The tables GTA VI's lighting programs read, each baked once a device, and the compute pass
    // that counts material kinds in the colour target into 32 bins on the GPU.
    (
        "game_shaders/geometry/meshlets/frame_light.rs",
        Draws::Apart,
        [1, 1, 1],
    ),
    // The copy of the shadow's map the game's resolve of it samples, or of the traced rays'
    // mask into the mask the lighting reads.
    (
        "game_shaders/geometry/meshlets/frame_shadow.rs",
        Draws::Model,
        [1, 0, 0],
    ),
    // A step of a GTA VI frame taken by a pass or a compute program of the game's own: those
    // that take each pixel's occlusion and resolve the sun's shadow, and that meter, expose
    // and tone the lit frame.
    (
        "game_shaders/geometry/meshlets/frame_steps.rs",
        Draws::Model,
        [1, 1, 0],
    ),
    ("game_shaders/lighting/ambient.rs", Draws::Frame, [1, 0, 0]),
    ("game_shaders/lighting/dome.rs", Draws::Frame, [1, 0, 0]),
    ("game_shaders/lighting/shadow.rs", Draws::Frame, [2, 0, 0]),
    ("game_shaders/post/bloom.rs", Draws::Frame, [1, 0, 0]),
    // The passes that measure a world's lit frame, and the copy of the exposure into each texel it is read from.
    ("game_shaders/post/meter.rs", Draws::Frame, [1, 0, 1]),
    // The sun's mask of a model written by rays, a tile at a time.
    ("game_shaders/trace/pass.rs", Draws::Model, [0, 3, 1]),
    ("surface.rs", Draws::Apart, [1, 0, 0]),
    // The pass every step over the lit frame opens, then the three a viewport draws over a frame.
    ("viewport.rs", Draws::Over, [4, 0, 0]),
    ("viewport/game_frame.rs", Draws::Frame, [4, 0, 1]),
    // A world's sea over the lit frame, and the copy of the frame it reads behind itself.
    ("viewport/world_water.rs", Draws::Frame, [1, 0, 1]),
];

/// The calls counted in a file, in the order of a site's three numbers: a pass is begun on the encoder, or by the recorder's method of it, which notes it and begins it.
const CALLS: [&[&str]; 3] = [
    &[".begin_render_pass(", ".noted_render_pass("],
    &[".begin_compute_pass(", ".noted_compute_pass("],
    &[".copy_texture_to_texture("],
];

/// What a step is, as a list of passes would state it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    /// A scene's surfaces, each by the program of its own material for the pass's route.
    Surfaces,
    /// One program over the whole of its target.
    Screen,
    /// One program over a mesh the host keeps, once for each record of a list the frame wrote.
    Instances,
    /// One texture copied into another.
    Copy,
}

/// Where a step's program comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum From {
    /// The game's own program, of the pack.
    Game,
    /// No program.
    None,
}

/// How often a step is drawn in a frame that draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Times {
    Once,
    /// As many as stated.
    Fixed(usize),
    /// Once for each step of the bloom's own list, `plan` of its module.
    BloomPlan,
    /// Once for each step of the meter's own list for the frame's size, `plan` of its module, and once for the exposure.
    MeterPlan,
}

/// One step of a frame: the call of `render_deferred` that records it, the pass it is drawn in by
/// that pass's label and the file that holds the label, what it writes, its kind, its program and
/// how often.
struct Step {
    call: &'static str,
    label: &'static str,
    file: &'static str,
    writes: &'static str,
    kind: Kind,
    from: From,
    times: Times,
}

const fn step(
    call: &'static str,
    (label, file): (&'static str, &'static str),
    writes: &'static str,
    kind: Kind,
    from: From,
) -> Step {
    Step {
        call,
        label,
        file,
        writes,
        kind,
        from,
        times: Times::Once,
    }
}

const FRAME: &str = "viewport/game_frame.rs";
const WATER: &str = "viewport/world_water.rs";

/// The steps of the deferred frame in the order `render_deferred` records them.
fn steps() -> Vec<Step> {
    use Kind::*;
    vec![
        step(
            "scene.record_gbuffer",
            ("viewport-gbuffer-pass", FRAME),
            "G-buffer, depth and stencil",
            Surfaces,
            From::Game,
        ),
        // A world's entities, each by its own material's technique, one draw an entity.
        step(
            "world.record_fed_gbuffer",
            ("viewport-gbuffer-pass", FRAME),
            "G-buffer, depth and stencil",
            Surfaces,
            From::Game,
        ),
        // A world's decals over those surfaces, each by its own effect's technique of the G-buffer.
        step(
            "world.record_fed_decals",
            ("viewport-gbuffer-pass", FRAME),
            "G-buffer, depth and stencil",
            Surfaces,
            From::Game,
        ),
        // What a world casts into the four cascades, each entity by its own material's caster.
        Step {
            times: Times::Fixed(4),
            ..step(
                "world.record_fed_cascade",
                ("sun-shadow-cast", "game_shaders/lighting/shadow.rs"),
                "shadow map",
                Surfaces,
                From::Game,
            )
        },
        step(
            "scene.record_shadow",
            ("sun-shadow-cast", "game_shaders/lighting/shadow.rs"),
            "shadow map",
            Surfaces,
            From::Game,
        ),
        step(
            "passes.record_shadow_receive",
            ("sun-shadow-receive", "game_shaders/lighting/shadow.rs"),
            "G-buffer 2, alpha",
            Screen,
            From::Game,
        ),
        step(
            "passes.record_ambient",
            ("ssao-downscale", "game_shaders/lighting/ambient.rs"),
            "half depth",
            Screen,
            From::Game,
        ),
        step(
            "passes.record_ambient",
            ("ssao-process", "game_shaders/lighting/ambient.rs"),
            "half occlusion",
            Screen,
            From::Game,
        ),
        step(
            "passes.record_ambient",
            ("ssao-blur-x", "game_shaders/lighting/ambient.rs"),
            "half occlusion",
            Screen,
            From::Game,
        ),
        step(
            "passes.record_ambient",
            ("ssao-blur-y", "game_shaders/lighting/ambient.rs"),
            "half occlusion",
            Screen,
            From::Game,
        ),
        step(
            "passes.record_ambient",
            ("ssao-upscale", "game_shaders/lighting/ambient.rs"),
            "G-buffer 3, red and green",
            Screen,
            From::Game,
        ),
        step(
            "passes.record_lighting",
            ("viewport-lighting-pass", FRAME),
            "lit frame",
            Screen,
            From::Game,
        ),
        Step {
            times: Times::Fixed(3),
            ..step(
                "passes.record_lighting",
                ("viewport-lighting-pass", FRAME),
                "lit frame",
                Instances,
                From::Game,
            )
        },
        // A world's sea by the water effect's own pass, over a copy of the lit frame; then the day's fog over depth by the post effect's own pass.
        step(
            "self.record_world_sea",
            ("sea-refraction", WATER),
            "copy of the lit frame",
            Copy,
            From::None,
        ),
        step(
            "self.record_world_sea",
            ("viewport-world-sea-pass", WATER),
            "lit frame, depth and stencil",
            Surfaces,
            From::Game,
        ),
        step(
            "self.record_world_fog",
            ("viewport-depth-fog-pass", WATER),
            "lit frame",
            Screen,
            From::Game,
        ),
        step(
            "passes.record_sky_noise",
            ("sky-noise-pass", "game_shaders/lighting/dome.rs"),
            "cloud noise",
            Screen,
            From::Game,
        ),
        Step {
            times: Times::Fixed(3),
            ..step(
                "passes.record_sky",
                ("viewport-sky-pass", FRAME),
                "lit frame",
                Surfaces,
                From::Game,
            )
        },
        step(
            "scene.record_water_fog",
            ("viewport-water-fog-pass", FRAME),
            "lit frame and a sink",
            Surfaces,
            From::Game,
        ),
        Step {
            times: Times::Fixed(2),
            ..step(
                "passes.record_distant_lights",
                ("viewport-glow-pass", FRAME),
                "lit frame",
                Instances,
                From::Game,
            )
        },
        step(
            "encoder.copy_texture_to_texture",
            ("refraction", FRAME),
            "copy of the lit frame",
            Copy,
            From::None,
        ),
        step(
            "scene.record_blended",
            ("viewport-blended-pass", FRAME),
            "lit frame",
            Surfaces,
            From::Game,
        ),
        // What blends in a world, each by its own effect's forward technique, the farthest first.
        step(
            "world.record_fed_forward",
            ("viewport-blended-pass", FRAME),
            "lit frame",
            Surfaces,
            From::Game,
        ),
        Step {
            times: Times::Fixed(2),
            ..step(
                "passes.record_distant_lights",
                ("viewport-blended-pass", FRAME),
                "lit frame",
                Instances,
                From::Game,
            )
        },
        step(
            "passes.record_fog",
            ("viewport-fog-volume-pass", FRAME),
            "lit frame",
            Instances,
            From::Game,
        ),
        // A world's exposure, measured from its lit frame: the frame taken down to a texel of its luminance, then the exposure.
        Step {
            times: Times::MeterPlan,
            ..step(
                "passes.record_meter",
                ("viewport-exposure-pass", "game_shaders/post/meter.rs"),
                "exposure buffers, the exposure",
                Screen,
                From::Game,
            )
        },
        Step {
            times: Times::BloomPlan,
            ..step(
                "passes.record_bloom",
                ("bloom", "game_shaders/post/bloom.rs"),
                "bloom buffers, lit frame",
                Screen,
                From::Game,
            )
        },
        step(
            "passes.record_resolve",
            ("viewport-resolve-pass", FRAME),
            "mapped frame or screen",
            Screen,
            From::Game,
        ),
        // Where nothing was drawn: the sky's frame mapped in place of the background, else the bloom that spills there.
        step(
            "passes.record_background",
            ("viewport-resolve-pass", FRAME),
            "mapped frame or screen",
            Screen,
            From::Game,
        ),
        step(
            "passes.record_halo",
            ("viewport-resolve-pass", FRAME),
            "mapped frame or screen",
            Screen,
            From::Game,
        ),
        step(
            "passes.record_antialias",
            ("viewport-antialias-pass", FRAME),
            "screen",
            Screen,
            From::Game,
        ),
    ]
}

fn source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

/// Every `.rs` file under `dir`, but the tests'.
fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir)
        .expect("the source is read")
        .flatten()
    {
        let path = entry.path();
        if path.is_dir() {
            files(&path, out);
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs") {
            out.push(path);
        }
    }
}

/// How many of each of [`CALLS`] the code of `text` holds, its own `mod tests` left out.
fn calls(text: &str) -> [usize; 3] {
    let code = text
        .split("#[cfg(test)]\nmod tests {")
        .next()
        .unwrap_or(text);
    CALLS.map(|spelled| spelled.iter().map(|call| code.matches(call).count()).sum())
}

/// The call of `render_deferred` that opens the pass the sun's shadow is cast in.
const OPENS: &str = "passes.record_shadow_cast";

/// The calls in the body of `render_deferred` that record into the frame, in the order the source holds them, each as the last name of what it is called on and its own.
fn recorded(text: &str) -> Vec<String> {
    let body = (text.split("fn render_deferred(").nth(1)).expect("the frame's function is there");
    // The function's own closing brace is the first at a method's depth.
    let body = body.split("\n    }\n").next().unwrap_or(body);
    let name = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut calls = Vec::new();
    for (dot, _) in body.match_indices('.') {
        let after = &body[dot + 1..];
        let len = after.bytes().take_while(|b| name(*b)).count();
        let (method, rest) = after.split_at(len);
        let records = method == "record"
            || method.starts_with("record_")
            || method.starts_with("draw_")
            || method == "copy_texture_to_texture";
        if !records || !rest.starts_with('(') {
            continue;
        }
        let on = body[..dot].trim_end().trim_end_matches(')');
        let start = on.bytes().rposition(|b| !name(b)).map_or(0, |at| at + 1);
        calls.push(format!("{}.{method}", &on[start..]));
    }
    calls
}

#[test]
fn every_place_that_begins_a_pass_is_entered_with_what_draws_through_it() {
    let root = source();
    let mut found = Vec::new();
    files(&root, &mut found);
    let mut held: BTreeMap<String, [usize; 3]> = BTreeMap::new();
    for path in found {
        let text = std::fs::read_to_string(&path).expect("a source file reads");
        let counted = calls(&text);
        if counted != [0; 3] {
            let relative = path.strip_prefix(&root).expect("under the source");
            let name = relative.to_string_lossy().replace('\\', "/");
            held.insert(name, counted);
        }
    }
    let entered: BTreeMap<String, [usize; 3]> = (SITES.iter())
        .map(|(file, _, counts)| ((*file).to_string(), *counts))
        .collect();
    assert_eq!(
        held, entered,
        "the source's passes (left) are not the ones entered (right): read the pass that changed and enter it"
    );
}

#[test]
fn the_frame_is_listed_in_the_passes_the_source_labels_and_the_kinds_it_needs_are_counted() {
    let root = source();
    let steps = steps();
    let frame_files: BTreeSet<&str> = (SITES.iter())
        .filter(|(_, draws, _)| *draws == Draws::Frame)
        .map(|(file, _, _)| *file)
        .collect();
    for step in &steps {
        assert!(
            frame_files.contains(step.file),
            "{}: {} is not a file of the frame",
            step.label,
            step.file
        );
        let text = std::fs::read_to_string(root.join(step.file)).expect("a source file reads");
        assert!(
            text.contains(&format!("\"{}\"", step.label)),
            "{} no longer labels a pass {:?}",
            step.file,
            step.label
        );
    }
    // Every file of the frame is named by a step: a pass of the frame the list leaves out fails.
    let listed: BTreeSet<&str> = steps.iter().map(|s| s.file).collect();
    assert_eq!(listed, frame_files);
    // The steps are in the order the frame's function records them, and none of its calls is left out.
    let text = std::fs::read_to_string(root.join(FRAME)).expect("the frame's source reads");
    let recorded: Vec<String> = (recorded(&text).into_iter())
        .filter(|call| call != OPENS)
        .collect();
    let mut listed: Vec<&str> = steps.iter().map(|s| s.call).collect();
    listed.dedup();
    assert_eq!(
        recorded, listed,
        "what render_deferred records (left) is not what the steps list (right): read the call that changed and enter it"
    );
    // What a call is made on says whose program draws: a scene's surfaces by the game's, and a copy by none.
    for step in &steps {
        let whose = match step.call.split_once('.') {
            Some(("scene" | "world", _)) => (Kind::Surfaces, From::Game),
            Some(("encoder", _)) => (Kind::Copy, From::None),
            _ => continue,
        };
        assert_eq!((step.kind, step.from), whose, "{}", step.call);
    }

    // The targets a pass kind states are of the formats the frame is made in.
    eprintln!(
        "targets: {GBUFFER_TARGETS} of {GBUFFER_FORMAT:?} with {DEPTH_STENCIL_FORMAT:?}; the lit frame {HDR_FORMAT:?}; the shadow map {MAP_FORMAT:?}"
    );
    let mut kinds: BTreeSet<Kind> = BTreeSet::new();
    for step in &steps {
        kinds.insert(step.kind);
        eprintln!(
            "{:<26} {:<9?} {:<5?} {:?} -> {}",
            step.label, step.kind, step.from, step.times, step.writes
        );
    }
    // The frame is GTA V Legacy's, for one drawable and for a world: every program that draws in it is the game's, a world's entities among them, and four kinds of step state it.
    let of_a_world = steps.iter().filter(|s| s.call.starts_with("world."));
    assert_eq!(of_a_world.count(), 4);
    assert!(steps
        .iter()
        .all(|s| (s.kind == Kind::Copy) == (s.from == From::None)));
    assert_eq!(kinds.len(), 4, "{kinds:?}");
}
