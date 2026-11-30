# Shaded world technical plan

The engineering of [Shaded_World_Plan.md](Shaded_World_Plan.md): the modules, types, algorithms and tests each row of R74 builds, written against the code as it stands on 2026-11-30.

That plan owns the rule, what is deleted and why, and the rulings. This one owns how. A name in a code block is a proposal; a name in backticks exists in the tree. Where a statement about the game's programs has not been checked against a baked pack it says so, because no pack exists on the machine this was written on.

## The pieces and where they live

Six pieces, each in the layer that already holds its neighbours. No dependency edge is added.

| Piece | Crate | New module | Stands on |
|---|---|---|---|
| The pack's states and its census | `or-io`, `or-shader-tool` | fields of the manifest in `crates/io/or-io/src/gta5/shaders/spirv_pack.rs`; a census verb beside `bake-pack` | `GrcEffectPass` |
| The store | `or-renderer` | a store module under `crates/runtime/or-renderer/src/game_shaders/` | `surface_vertices`, the pages of `src/render/viewport/world_pages.rs` moved down into the renderer |
| The record of a draw | `or-renderer` | a lowering beside `crates/runtime/or-renderer/src/game_shaders/link.rs`, and a record buffer | `match_interpolation`, `position_w_as_direct3d` |
| The batches | `or-renderer` | the `World` of `crates/runtime/or-renderer/src/world.rs`, its key changed | `WorldMesh`, `WorldInstance`, `WorldDraw` |
| The frame's steps | `or-renderer` | the instance step added to `crates/runtime/or-renderer/src/viewport/game_frame.rs` | `render_deferred`, `PassPipeline` |
| The feed and the profile | `or-world`, `or-world-gta5` | a profile module in each | `WorldLook`, `Feed` |

## The pack (R74b)

### A pack on this machine

Before anything else: build `or-shader-tool` with its translator on the Mac, bake a pack from the Legacy install, and open it with `GamePack::open`. Record how many programs translate, how many naga reads, and how many Metal's compiler takes. Every later check that names a game program needs this pack, and the slow-tier fixture is this bake run once into scratch and found through an environment variable, as the tests that need a pack are found today.

### What the manifest gains

`Pass` holds its stages and nothing else. It gains what the effect states, and `PACK_VERSION` rises so an old pack is baked again:

```rust
pub struct Pass {
    pub stages: BTreeMap<ShaderStageKind, String>,
    /// The states the effect sets for this pass, as it states them; empty where it sets none.
    pub states: Vec<RenderState>,
}
pub struct RenderState { pub state: u32, pub value: u32 }

pub struct Effect {
    // as today, and:
    /// The state of each sampler the effect declares, by the sampler's name.
    pub samplers: BTreeMap<String, Vec<RenderState>>,
}
```

The states stay the engine's numbers in the manifest. One function in the renderer turns a list of them into the `DrawState` a pipeline is built from today, plus a blend, so the hand-set constants of the scene (`SUN_BLEND`, the stencil faces) are replaced one by one, each behind a test that the frame is unchanged. A pass that states nothing takes the bucket's default, which is a table in the profile.

### The census

A verb of the tool that reads a pack and prints, for every effect: its techniques by name; for each program, the constant-buffer variables it marks used, by stage; and the stages each pass binds. Three questions it must answer before R74d is designed further:

1. Which variables that the game sets per draw are read in the pixel stage, and in which effects. This decides how much of the lowering's second half is needed.
2. Whether a per-draw variable is ever read through an index that is not a constant. Such a read cannot be re-pointed.
3. Which effects have no technique free of geometry, hull and domain stages. Those materials refuse.

### The cache

The cache folder gains two levels: the game, and a fingerprint of the install's executable, which `src/state/game_pack.rs` already takes. A pack of the old place is ignored, not migrated.

## The store (R74c)

### What a model carries

The core's model drops the `Surface` of one colour. A mesh carries what `crates/runtime/or-renderer/src/game_shaders/mesh.rs` calls a `Surface` and a `Material`: every stream the file has, decoded, and every parameter and texture by name. Those types move from the renderer to where both the adapter and the renderer can see them; the adapter fills them with the decode the viewport's extract already does, so one decode serves the viewport and the world.

```rust
pub struct MeshData {
    pub streams: Streams,            // positions, normals, colours 0-1, texcoords, tangents, weights, indices
    pub indices: Vec<u32>,
    pub effect: u32,                 // the shader's name hash
    pub bucket: u8,                  // the file's draw bucket byte, unmapped
    pub parameters: Vec<(u32, Vec<f32>)>,
    pub textures: Vec<(u32, TextureAsk)>,   // by sampler name hash
}
```

### Packing and pages

For an effect, the layout is the union of the vertex inputs of every technique the profile draws it with, by semantic and index. `vertex_streams` gives the attributes of one program; the union assigns each semantic one offset. A pipeline of any of those techniques takes the subset it reads by `shader_location`, at the union's offsets and stride.

`surface_vertices` packs to that layout unchanged, and its output goes into a page with its indices kept:

```rust
pub struct Store { pages: HashMap<LayoutKey, Pages>, /* ... */ }
pub struct Stored { page: u32, vertices: Range<u32>, indices: Range<u32>, base_vertex: i32 }
impl Store {
    pub fn put(&mut self, device, queue, layout: &Layout, data: &MeshData) -> Result<Stored, StoreError>;
    pub fn free(&mut self, stored: Stored);
}
```

`Pages` is the allocator of `src/render/viewport/world_pages.rs`, moved into the renderer because the viewport's scene uses it too. A layout key is the sorted list of semantic, index, format and offset.

### A material on the device

```rust
pub struct MaterialSlot { constants: u32 /* offset into the shared buffer */, textures: wgpu::BindGroup, effect: u32 }
```

The material's constant buffers are filled by `Filler` in the three layers it has today (the effect's defaults, the engine's values, the material's parameters) and written into one buffer for all materials, each at an aligned offset. The bind group layout entry for that buffer sets `has_dynamic_offset`, which `Resource::layout_entry` takes as a new argument. Textures come from the streaming pool of `src/render/viewport/world_textures.rs` by sampler name; a map not yet on the device binds the pool's grey, and the model waits as `src/render/viewport/world_ready.rs` makes it wait today.

### The plain shader

One module with the three other modes, instanced, reading position, normal and the first texture coordinate at the union layout's offsets, so it needs one pipeline a layout and no second copy of a mesh. It replaces `MESH_SHADER` and the forward stages of `WORLD_SHADER`.

## The record of a draw (R74d)

### What the game's modules look like

Stated from the pipeline's design and not yet from a pack on this machine: the translator emits a constant buffer as a uniform holding an array of four-component vectors, one a register, and a variable's read is an access of that array at the register its reflection gives. `Variable` in the manifest gives each variable's offset and size, so a variable's registers are known without reading the module.

### The slow way

Each per-draw constant buffer (the matrices' buffer, and the buffer that holds the per-draw scalars; the census names them) is bound with a dynamic offset. For a batch, the host writes one copy of each for every instance into a frame buffer and issues one indexed draw an instance with its two offsets. Nothing in a module changes. This is the reference frame.

### The lowering

Input: a module, its stage, and a list the profile states:

```rust
pub struct PerDraw { pub buffer: &'static str, pub variable: &'static str }   // by reflection name
```

From the manifest the host derives, once a pack, the record's layout: each per-draw variable's registers in order, giving a record of a fixed count of vectors.

```rust
pub struct RecordLayout { pub rows: u32, pub at: BTreeMap<(String /*buffer*/, u32 /*register*/), u32 /*row*/> }
pub fn lower_per_draw(module: &mut naga::Module, stage: Stage, layout: &RecordLayout) -> Result<Lowered, Refusal>;
```

The pass, over naga's arenas:

1. Add a read-only storage global: an array of records, a record an array of `rows` vectors.
2. Add a private global holding the draw's index.
3. In the vertex stage, give the entry point the instance index as an input if it has none, and store it to the private global first. In the pixel stage, add a flat integer input at a location the pair does not use and store that; in the vertex stage add the matching output. `match_interpolation` already rewrites the interface of a pair and is the model for this edit.
4. Walk every function's expressions. An access whose base is a per-draw buffer and whose index is a constant register the layout maps is replaced by an access of the storage global at the draw's index and the mapped row. An access of such a buffer at an index that is not a constant refuses the module.
5. Validate the module. A module that does not validate refuses.

A refusal is data: the program keeps the slow way, and the count and reason are reported. The lowered pair is cached under the pair's keys and the layout.

The record buffer is written once a frame for all visible instances, in batch order, so a batch is one indexed draw over a range of instances, with the first instance as its base.

### Its tests

- Default tier, on the synthetic pack: a vertex stage that reads the world matrix and a pixel stage that reads a per-draw scalar. Two instances of one batch land at their own places with their own scalar. The test is seen failing three ways: with the index left at nought, with the flat value not handed across, and with the register map shifted by one.
- Slow tier, on the baked pack: for a fixed city view, the lowered frame and the slow frame are compared target by target before lighting, where a difference is a wrong register and not a lighting effect.

## Batches and the instance step (R74e)

### The key

`World` batches by `WorldBucket` and `WorldMaterial` today, and each bucket has a hand-written pipeline. The key becomes what a game's draw is decided by:

```rust
struct BatchKey { step: StepId, pair: PairId, state: StateId, layout: LayoutId, stencil: u8, material: u32, page: u32 }
```

`pair` is the vertex and pixel programs of the pass the profile's technique rule picks for this material in this step; `state` is the pipeline state from the pass's states. Batches sort by this key, so pipeline, then material, then page change least often. `WorldInstance` keeps its matrix and gains the per-draw values the record needs; `WorldDraw` and the culling, level-of-detail choice and layout above it do not change.

### The technique rule

A function of the profile, data in and a name out, so it is tested without a device:

```rust
fn technique(step: Step, bucket: u8, entity: EntityFlags, material: &MaterialFacts) -> Option<&'static str>
```

For GTA V Legacy it returns the G-buffer group for an opaque row, the alpha-clip group for a cutout or a fading entity, the tint variants where the drawable has a palette, the caster group in the cascade step, and the forward groups for blended rows. `select_pass_at` in `crates/runtime/or-renderer/src/game_shaders/mesh.rs` already makes this choice for one drawable and is what the function is lifted from, so the viewport and the world choose by one rule.

### In the frame

`render_deferred` calls the scene's G-buffer recording and then the world's hand-written one in one pass. Both become one call that records the batches of the G-buffer step; the same for the cascade cast and the blended pass. The viewport's drawable is submitted as one instance at identity through the same store, except a skinned or vehicle surface, which keeps the scene's own draw with its bone palette.

Pipelines are built on a worker, keyed by pair, state, layout and target formats, and a batch whose pipeline is not ready is not drawn that frame and its model waits, so the frame never blocks on the shader compiler. The count of pipelines a city view asks for and the time to build them are recorded.

### Refusals

When no pass can be picked or built for a material, its batch is re-keyed to the default effect's pass with the maps it states bound to that effect's samplers by name, and the reason is kept in a list the panel reads. If the default effect cannot be built either, the batch is dropped and listed.

## The feed (R74f to R74k)

### One path for the day

The world session hands the bridge an hour, a weather pair with its blend, and the camera's place. The bridge calls what `src/render/viewport/day.rs` calls for one drawable, which loads the cycle through `or_title` and gives the renderer a day; the early return for a world in that file goes. `WorldLook::frame` writes nothing invented: its `Feed` carries only values no file states for a frame, by name, into the same map `EngineConstants::values` fills.

### Per-draw values

Computed on the CPU where the instance is laid out, in the adapter, as plain numbers the host copies into the record:

```rust
pub struct DrawValues { pub alpha: f32, pub natural: f32, pub artificial: f32, pub emissive: f32,
                        pub fade: [f32; 4], pub interior: f32, pub tint_row: f32 }
```

Each field has one function with one test that computes the expected value from the rule in the feed notes: the two ambient bytes with the value that asks the cycle, the fade's alpha from distance and the visual settings, the stipple from the alpha, the tint row from the entity's tint value and the palette's height.

### One feeder a row

Each of R74f to R74k adds values to the map or a step to the frame, and each owns one module, so they run in parallel lanes:

| Row | Module it owns | What it adds |
|---|---|---|
| R74f | the engine constants, the cycle's reader, the cascade fit | time, the two-weather keyframe, wetness, bake settings, the directional pass's registers, the cascades' constants |
| R74g | the light modules of `game_shaders`, the adapter's light reader | volumes from light attributes and LOD lights, sprites and coronas with GTA V's settings |
| R74h | the dome and fog modules | cloud hats, the depth fog step, the reflection map from the world |
| R74i | the water module | water quads as meshes through the store, the tuning file, the fog and refraction steps |
| R74j | the adapter's grass reader, the wind values | wind registers, grass batches as instances |
| R74k | the bloom, tone and resolve modules | the forward rows, measured exposure, the composite |

## The frame as data (R74l)

Only after GTA V Legacy's frame is whole is it restated. A step is one of the kinds [the render profile](Unified_World_Plan.md#the-render-profile) names; the instance step above is the kind that draws batches. The list is checked call by call against `crates/runtime/or-renderer/tests/the_frame_as_targets_and_passes.rs` before the function is deleted. This is last for GTA V on purpose: an abstraction drawn from one working frame and one arriving frame (GTA VI's, from the frame-light branch) is better than one guessed first.

## GTA VI (R74n, R74o)

- **The steps exist.** The branch `agent/gta6-frame-light` has a compute step and a whole-target step for the game's programs, the binder that feeds the lighting by name hash, and the game's own exposure, tone, occlusion and shadow-resolve programs. They are bound to the model's scene.
- **The lift.** Move the frame's steps out of the model's scene into a frame object that takes targets, a depth and a view; the model's scene and the world each own one. No picture of a model may change, which a before-and-after shot of the reference models holds.
- **Surfaces.** The store holds GTA VI's vertex and meshlet blocks as storage buffers, which the model viewport's pass already reads. The record of a draw is native here: the game's own world-matrix buffer and its object, draw and instance records, filled by the host for each instance, with no lowering.
- **What the world adds to the lighting.** More kinds of material than the five a model writes, built up front and not from a read-back; local lights in the lights buffer; four real cascades in the cascade constants.

## The ledger test (R74a)

A test in the renderer that walks its sources and the app's for every place a shader module is made from text, by the call and not by a file extension, and takes the name of the constant or file that holds the text.

```rust
enum Kind { Overlay, OtherMode, HostUtility, Studio, Debt { replaced_by: &'static str, row: &'static str } }
const LEDGER: &[(&str /*where*/, &str /*what*/, Kind)] = &[ /* every module of today */ ];
```

It fails when a module has no entry, when an entry names nothing that exists, and when the set of debts is not exactly the pinned set. Each of the three is seen failing when it is written. A row that deletes a hand-written program removes its entry in the same commit.

## What each row leaves measurable

| Row | Figure it records | Where it is said |
|---|---|---|
| R74b | programs translated, read by naga, taken by Metal; effects with no buildable technique | the pipeline's design document |
| R74c | models with every stream their programs read; device memory of a city view with every map | the crate reference |
| R74d | share of programs lowered; frame time of each way over a fixed view | the crate reference |
| R74e | pipelines a city view asks for and their build time; materials drawn by their own effect, by the default, and not drawn | the GTA V world viewer's document |

## Not verified

- How the translator lays a constant buffer in a module, and so the exact form of the access the lowering replaces: read from the design document, not from a module.
- Whether per-draw variables are read in the pixel stage, and whether any is read through a computed index.
- Whether `or-shader-tool` builds with its translator on macOS today, and how long a bake takes.
- Whether the union of an effect's technique inputs is always consistent, the same semantic never asked in two formats.
