# Shaded world technical plan

The engineering of [Shaded_World_Plan.md](Shaded_World_Plan.md): the modules, types, algorithms and tests each row of R74 builds, written against the code as it stands on 2026-11-30.

That plan owns the rule, what is deleted and why, and the rulings. This one owns how. A name in a code block is a proposal; a name in backticks exists in the tree. It was revised the same day after an independent review and a census of the Legacy install's effect files, and where a statement has still not been checked it says so.

## The principle the engineering keeps

A game program is run as the bake wrote it. Nothing here rewrites a module after the bake: no read is re-pointed, no input or output is added, no arithmetic is inserted. Everything is done by filling the buffers and textures a program already binds, and by choosing which of the game's techniques to draw with.

## The pieces and where they live

| Piece | Crate | Where | Stands on |
|---|---|---|---|
| The pack's states, the census, the recorder | `or-io`, `or-shader-tool`, `or-renderer` | fields of the manifest in `crates/io/or-io/src/gta5/shaders/spirv_pack.rs`; a verb beside `bake-pack`; a recorder in the renderer | `GrcEffectPass` |
| The store | `or-renderer` | a module under `crates/runtime/or-renderer/src/game_shaders/` | the core's `Mesh`, the pages the app's bridge allocated, which are `crates/runtime/or-renderer/src/game_shaders/geometry/store/pages.rs` since R74c |
| The draw | `or-renderer` | the `World` of `crates/runtime/or-renderer/src/world.rs`, its key changed | `PassPipeline`, `Filler` |
| The frame's steps | `or-renderer` | `crates/runtime/or-renderer/src/viewport/game_frame.rs` | `render_deferred` |
| The feed and the profile | `or-world`, `or-world-gta5` | a profile module in each | `WorldLook`, `Feed` |

Two dependency edges are added, both pointing down: the renderer on `or-world` and on `or-world-gta5`, as it is on `or-world-gta6` today. The renderer does not gain an edge to `or-shader-front`.

## The ledger and the deletion (R74a)

### The ledger test

A test in the renderer that walks its sources and the app's for every place a shader module is made from text, by the call and not by a file extension, and takes the name of the constant or file that holds the text.

```rust
enum Kind { Overlay, OtherMode, HostUtility, Studio, Debt { replaced_by: &'static str, row: &'static str } }
const LEDGER: &[(&str /*where*/, &str /*what*/, Kind)] = &[ /* every module of today */ ];
```

It fails when a module has no entry, when an entry names nothing that exists, and when the set of debts is not exactly the pinned set. Each of the three is seen failing when it is written.

### What the world's shader becomes

The world's program (the stages `PLAIN_SHADER` has for a world, since R74c) loses every family, every G-buffer, cast, glow and blended stage, and its lamps, wind, interior and wetness arithmetic. What stays is one vertex stage that places an instance and the fragment stages of the plain modes, each lit by the viewport's key light: a surface with no map, a surface with its one colour map drawn opaque, cut out or blended, and a wireframe. `crates/runtime/or-renderer/src/world/pipelines.rs` keeps the forward pipelines alone, and `WorldBucket` keeps four buckets: opaque, cutout, decal, which is kept for its depth bias, and blend.

In the frame, the world's calls in `render_deferred` (its G-buffer, shadow, glow and lit draws, the water and terrain passes, the post steps a GTA VI day asked for) are removed, so that function is again GTA V's frame for one drawable and nothing else. The GTA VI bridge stops setting Shaded and stops preparing a GTA V pack.

### The mode switch

Both World panels show the viewport's mode control. Shaded is enabled when the session's title has a pack and a profile; otherwise it is disabled with the reason as its tooltip, through `tr!`. After R74a that is no title; R74e enables it for GTA V Legacy.

### The overlay for a pick

The picked entity's meshes are drawn again after the frame into the resolved target, depth-tested against the frame's depth, by a small overlay program that writes a flat tint. The instance record carries no picked flag and the world's program no tint for one; the overlay's tint is `PICK_TINT`.

## The pack (R74b)

### A pack that the tests can find

The helper builds on the owner's Mac, and `just game-pack` bakes the Legacy install's pack into a folder outside the tree, the machine's temporary folder unless one is given, and prints the line that sets `OPENRAGE_GAME_PACK`, which the tests that need a pack read as they did ([the recipe](../guides/Development_Workflow.md#the-pack-of-the-games-shaders-for-tests)). How many programs translate, how many naga reads and how many Metal's compiler takes are in [the pipeline's design](Shader_Pipeline_Design.md#what-a-bake-writes).

### The census

A verb of the tool over the effect files and the pack. What is already answered, from the census of 2026-11-30 at `9a7c3f8b` over the main shader folder (375 effects, 14,876 passes):

- The G-buffer technique has no instanced variant; the instanced names all bind a geometry stage that passes a triangle through and names a viewport; each effect that has one has the ordinary twin.
- Grass, grass batch and one batch effect read the instance id in plain vertex and pixel programs, from buffers and a constant array.
- Hull and domain stages appear only in the tessellated names.

The verb is `or-shader-tool census`, and [the pipeline's design](Shader_Pipeline_Design.md#what-the-effects-state) holds what it measured on 2026-11-30. It confirms the three points above, with two additions: the three particle effects read the instance id as the grass and the batch effects do, and 190 more effects declare it and read it in none. Its answers to what was still open:

1. Five constant buffers are per draw: the matrices', the globals that hold the entity's scalars, the bones, the effect's own buffer that holds the tint selector, and the wheel's matrices. A draw by the G-buffer technique writes 608 bytes in most effects, and a skinned one 12,848.
2. 218 effects have a skinned technique, and the bone buffer is 12,240 bytes in every program that binds one. Which of them a map places is the store's question, since the verb reads no map.
3. Two effects ask one vertex input as an integer and as a float, neither a material of a model.
4. Of the groups a world frame draws with, one effect has no alpha-clip G-buffer pass that builds, and the one effect whose plain technique is a compute program has none.

⚠ No G-buffer technique of an unskinned model is a tint variant: the two tint names of the G-buffer are skinned, in four effects, and elsewhere the tint is a variable of a per-draw buffer.

### What the manifest gains

```rust
pub struct Pass {
    pub stages: BTreeMap<ShaderStage, String>,
    /// The states the effect sets for this pass, as it states them; empty where it sets none.
    pub states: Vec<RenderState>,
}
pub struct RenderState { pub state: u32, pub value: u32 }
```

**Where a pass states nothing** (decided 2026-11-30). Most passes state no render state ([the count](Shaded_World_Plan.md#passes-by-what-the-pack-states)), so a pipeline's state is the pack's where the pass states it and, for the rest, a row of a table of defaults a pass that the profile states. The stencil, the blend, the depth comparison and the depth a G-buffer pass writes, which the scene sets by hand, are taken from those two in R74e.

The states stay the engine's numbers in the manifest, and `PACK_VERSION` rises. One function in the renderer turns a list of them into the `DrawState` and blend a pipeline is built from. Sampler states are not added: `declared_states` already reads them from the effect. Each hand-set constant of the scene is replaced behind two frames: one unchanged with the manifest's state, and one that changes when that state is flipped, so the test shows the state is read.

### The recorder

```rust
pub struct FrameRecord { pub passes: Vec<PassRecord> }
pub struct PassRecord { pub label: String, pub draws: Vec<DrawRecord> }
pub struct DrawRecord { pub effect: String, pub technique: String, pub instances: u32 }
```

Off by default; a test or a shots script turns it on for a frame and reads it. Every later check that says "the recorder shows" stands on this, and it replaces the source-reading frame test when `render_deferred` goes.

### The cache

The cache folder gains two levels: the game, and the fingerprint of the install's executable that `src/state/game_pack/mod.rs` already takes.

## The store (R74c)

### What a model carries

The core's `Mesh` already holds `layout`, `vertices` and `indices` as the file has them. It keeps them, and its `Surface` of one colour, which the plain modes draw with. The material travels in the model's `title` record, as GTA VI's does. As built, the record is `Materials` of `or_world_gta5`: its `Material` is a shader with its parameters and textures by name hash, and its `DrawnBy` says of each mesh which shader draws it, whether it is skinned, and its bones. The proposal was:

```rust
// in or-world-gta5
pub struct Gta5Material {
    pub effect: u32,                          // the shader's name hash
    pub bucket: u8,                           // the file's draw bucket byte, unmapped
    pub parameters: Vec<(u32, Vec<f32>)>,     // by name hash
    pub textures: Vec<(u32, TextureAsk)>,     // by sampler name hash
    pub skinned: bool,
}
```

No renderer type moves to a domain crate; the renderer's `Material`, which holds device textures, stays where it is and is made from this.

### Bytes and layouts

```rust
pub struct Store { pages: HashMap<LayoutKey, Pages>, /* ... */ }
pub struct Stored { page: u32, vertices: Range<u32>, indices: Range<u32>, base_vertex: i32 }
impl Store {
    pub fn put(&mut self, device, queue, mesh: &Mesh) -> Result<Stored, StoreError>;
    pub fn free(&mut self, stored: Stored);
}
```

- A page holds meshes of one file layout. The allocator is the one the app's bridge had, moved into the renderer (`crates/runtime/or-renderer/src/game_shaders/geometry/store/pages.rs`) with its budget passed in as numbers. As built, a layout's first page is a whole one halved eight times and each after it twice the one before, since every layout has pages of its own and a page is device memory whether a mesh fills it or not.
- A pipeline's vertex layout is built for a pair of file layout and program: for each input of the vertex program, the file element of that semantic and index, at the file's offset, in the device format that reads the file's encoding as the float or integer the program declares. `vertex_streams` gives the program's inputs; a new function gives the match.
- An element in an encoding the device has no format for is rewritten in place at upload to the nearest one it has, and the count is kept by format.
- A program input the file has no element for is fed from a one-vertex buffer of that semantic's default, stepped per instance, so the pipeline still builds; the mesh is listed as lacking the stream. As built, that buffer's stride is nought, which has the device read the one vertex for every vertex and every instance of a draw.
- As built, a width that differs needs nothing: the device is given the file's element as it is and fills what is missing, as the game's own device does. A vertex whose size is no multiple of four bytes is refused by the store, since the device steps a buffer by four; none of the Legacy install's meshes at the fixed cameras is such a vertex ([the measure](../reference/Crate_Reference.md#what-the-store-holds-and-what-it-measured)).

### The viewport's move

The viewport's scene builds a buffer for each surface with `surface_vertices` from a decoded surface. It was to move to the store in the same row, behind a frame compared target by target, and has not: the scene is handed a decoded surface and no file bytes, and its bones are slots of the whole scene, where the store's are a geometry's own, which the per-draw bone buffer of R74d serves. The bone slots that function bakes into vertices for the scene's own palette become what the file states, with the palette in the draw's bone buffer.

### The plain shader

One module for Wireframe, Solid, Material and the channel views, reading position, normal and the first texture coordinate from the file layout by the same match, so it needs one pipeline a layout. It replaces the viewport's own program and what R74a left of the world's. As built it is `PLAIN_SHADER` in `crates/runtime/or-renderer/src/plain.rs`: a world's stages read the file layout, and a drawable's read the vertices the viewport packs for it, as they did.

## The draw (R74d)

### Buffers by class

From the census, each constant buffer of a program has a class:

- **per draw** if the game sets any of its variables for a draw (the matrices' buffer, the buffer holding the per-draw scalars, the bones);
- **per frame** if not, and any variable is an engine value of the frame;
- **still** otherwise: effect defaults and material parameters only.

Which variables the game sets per draw is a list of names the profile states. A buffer is filled whole by `Filler` in its three layers, then, for a per-draw buffer, the draw's values are written over their variables.

```rust
pub struct DrawBuffers { arena: wgpu::Buffer, cursor: u64 }   // rewritten every frame
impl DrawBuffers { pub fn push(&mut self, queue, bytes: &[u8]) -> u32 /* aligned offset */; }
```

Still buffers live in one buffer written when a material is made; per-frame ones in one written once a frame for each material in view; per-draw ones in the arena above, one copy for each entity in each view. Every one is bound with a dynamic offset, which `Resource::layout_entry` takes as an argument, so a bind group is made once for a material in a pass and only offsets change between draws.

As built (2026-12-01, `crates/runtime/or-renderer/src/game_shaders/geometry/fed.rs`), only the per-draw buffers are bound with a dynamic offset: a pair of the Legacy pack's world techniques binds 13 constant buffers at most, a device's layout takes 8 dynamic ones, and 5 at most of a pair are per draw. A still buffer and a per-frame one lie at an offset their bind group is made with, a per-frame one in a run of its own that is written again each frame a draw binds it. A bind group is made again when the arena it binds is made again, larger.

### Views

A frame has several views: the camera, each cascade, later each face of the reflection map. The matrices' buffer holds products with the view, so an entity seen in three views has three copies of it. It is the only per-draw buffer that depends on the view (decided 2026-11-30): the bones, the per-draw scalars and the tint selector are written once an entity a frame and bound at the same offset in every view. The host culls for each view as it does today for the cascades, and writes copies only for what each view draws.

### The key and the order

```rust
struct DrawKey { step: StepId, pipeline: u32, material: u32, page: u32, depth: u32 }
```

Draws sort by this key, so the pipeline, then the material's groups, then the page's buffers change least. Each draw is: set the dynamic offsets, draw indexed with the mesh's base vertex. `WorldInstance` keeps its matrix and carries the per-draw values; `WorldDraw` and the culling, level-of-detail choice and layout above it do not change.

### Its tests

- Default tier: the synthetic pack of `crates/runtime/or-renderer/src/game_shaders/core/synthetic.rs` gains an effect whose programs read their constants the way a translated program does, as an array of vectors at registers, with the world matrix in a per-draw buffer and a scalar read in the pixel stage. Entities of one mesh, in the camera's view and a second view at once, each land at their place with their own scalar. Seen failing with every draw given the first entity's offset, and with the second view given the first view's copies.
- Slow tier, on the baked pack: a fixed city view is drawn; the draws, the bytes of the arena and the frame time are recorded.

## The world in the frame (R74e)

### The technique rule

A function of the profile, tested without a device:

```rust
fn technique(step: Step, bucket: u8, entity: EntityFlags, material: &MaterialFacts) -> Option<&'static str>
```

It is new, not a lift: `select_pass_at` in `crates/runtime/or-renderer/src/game_shaders/geometry/mesh.rs` is a preference list keyed on route, skinning and coverage, with no tint, fade or entity input. The new rule covers what that list covers, and the viewport moves to it, so one rule serves both; the old list is deleted when the viewport's frames are unchanged under the new one.

As built (2026-12-01) the rule is `technique` in `crates/domain/or-world-gta5/src/map/profile.rs`, and a world alone draws by it. The viewport keeps `select_pass_at`: under the rule a cutout of one drawable would cast by its own technique that reads its map, where it casts whole by the shared caster effect today, so its frames would not stay as they are.

For GTA V Legacy it returns the G-buffer group for an opaque row, the alpha-clip group for a cutout or a fading entity, the tint variants where the drawable has a palette, the material's own cascade caster in the cascade step (the textured one where coverage is cut), and the forward groups for blended rows. The viewport's use of one shared caster effect for every material goes with it.

### Shadows

The world keeps four cascades from `crates/runtime/or-renderer/src/world/shadow.rs`. A drawable alone in the viewport keeps its one tile fitted to it, which is the studio's shadow and not the game's rule; the frame takes one or the other by what it draws, as it does today.

### Pipelines off the frame

Pipelines are built on a worker, keyed by program pair, state, file layout and target formats. A draw whose pipeline is not ready is skipped that frame and its model waits, as it waits for its maps. The count a city view asks for and the time to build them are recorded.

### Refusals

When no pass can be picked or built for a material, its draws take the default effect's pass with the maps it states bound to that effect's samplers by name. The reason is kept in a list the panel reads, and the overlay pass outlines those entities while a switch in the panel is on.

## The feed (R74f to R74k)

### One path for the day

The world session hands the bridge an hour, a weather pair with its blend, and the camera's place. The bridge calls what `src/render/viewport/day.rs` calls for one drawable; the early return for a world in that file goes. `WorldLook::frame` writes nothing invented.

### Per-draw values

Computed on the CPU where the entity is laid out, in the adapter, as plain numbers the host writes into the per-draw buffers by variable name:

```rust
pub struct DrawValues { pub alpha: f32, pub natural: f32, pub artificial: f32, pub emissive: f32,
                        pub fade: [f32; 4], pub interior: f32, pub tint_row: f32 }
```

Each field has one function and one test that computes the expected value from the rule in the feed notes. These tests hold the code to the notes; they cannot show the notes match the game.

### One feeder a row

| Row | Module it owns | What it adds |
|---|---|---|
| R74f | the engine constants, the cycle's reader, the cascade fit | time, the two-weather keyframe, wetness, bake settings, the directional pass's registers, the cascades' constants |
| R74g | the light modules of `game_shaders`, the adapter's light reader | volumes from light attributes and LOD lights, sprites and coronas with GTA V's settings |
| R74h | the dome and fog modules | cloud hats, the depth fog step, the reflection map from the world |
| R74i | the water module | water quads as meshes through the store, the tuning file, the fog and refraction steps |
| R74j | the adapter's grass reader, the wind values | wind registers; grass batches by the game's instanced programs |
| R74k | the bloom, tone and resolve modules | the forward rows, measured exposure, the composite |

Each also adds a step to `render_deferred`, so they are built side by side and landed one at a time, each rebased on the last.

### Grass

The grass and batch programs read the instance id and take their instances from two buffers and a constant array whose sizes their reflection states. The host fills those in the game's layout from the batch records the adapter reads, and issues one instanced draw a batch. This is the only instanced draw of a GTA V frame.

## The frame as data (R74l)

After GTA V Legacy's frame is whole and GTA VI's is lifted, both are restated as targets and steps of the kinds [the render profile](Unified_World_Plan.md#the-render-profile) names. The check is the recorder's list from the function against the recorder's list from the profile, for the same scene.

## GTA VI (R74n to R74p)

- **The lift (R74n).** On the frame-light branch one struct owns the lighting passes, the view's record, the light from all around, the occlusion step, the shadow resolve and the tone steps, and is bound to a scene. It becomes a frame that is given targets, a depth and a view. The read-back that finds which kinds of material a scene's targets hold blocks a frame; the kinds are instead built ahead from the materials a session has loaded.
- **Surfaces (R74o).** The store holds GTA VI's vertex and meshlet blocks as storage buffers, as the model viewport's pass reads them. An entity's placement is the game's own world-matrix buffer and its object, draw and instance records, filled by the host for each instance: the game's programs are instanced by nature here, and nothing is rewritten.
- **A world's light (R74p).** More kinds of material; local lights in the game's lights buffer; four cascades in the cascade constants where the model's scene fills one tile; a frame relit every frame where a model's is relit when it changes.

What is not known there, and is measured before R74o is designed further: the cost of the mesh programs as they are lowered today over a world of instances, with no culling of meshlets.

## What each row leaves measurable

| Row | Figure it records | Where it is said |
|---|---|---|
| R74b | programs translated, read by naga, taken by Metal; effects with no buildable technique for a step | the pipeline's design document |
| R74c | meshes with every stream their programs read; elements converted, by format; device memory of a city view with every map | the crate reference |
| R74d | draws, arena bytes and frame time of a fixed city view | the crate reference |
| R74e | pipelines a city view asks for and their build time; materials drawn by their own effect, by the default, and not drawn | the GTA V world viewer's document |

## Not verified

- Which variables the game sets per draw beyond the ones the feed notes name, and so the full list a profile must state. A variable missing from the list is drawn with the frame's value for every entity, and no test here catches that.
- The share of baked programs Metal's compiler takes.
- Whether placed fragments select skinned techniques, and the size of their bone buffer.
- The layout of the grass programs' instance buffers.
- What a city view costs in draws: measured on 2026-12-01 ([the figures](../reference/Crate_Reference.md#an-entity-drawn-as-the-game-draws-it-and-a-world-in-the-frame)); what the device's part of a Shaded frame is made of was not split.
