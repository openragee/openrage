# Shaded world plan

How every Shaded frame, the World screens first, comes to be drawn by the game's own compiled shader programs fed as the game feeds them, what hand-written render code is deleted for it, and the rows of R74 that do it.

## The rule

The owner's rule of 2026-11-30 ([the record](Project_Context.md#a-shaded-frame-is-drawn-by-the-games-own-programs-fed-as-the-game-feeds-them-2026-11-30)): in Shaded mode OpenRage writes no render or shader code for anything the game's own compiled programs already do. It translates those programs with its own pipeline, runs them, and feeds them the data they read, as far as possible the way the game fills it. The World screen opens in Shaded, so it is bound by the rule.

Four words carry the rule through this document:

- **A game program** is a vertex, pixel, mesh or compute stage translated from the user's install by `or-shader-front` and `or-shader-tool` and run through `crates/runtime/or-renderer/src/game_shaders/`.
- **The host** is what moves data and schedules work and decides no pixel's colour: device pages, the texture pool, culling, occlusion, budgets, batching, render targets, the order of passes.
- **The feed** is every value a game program reads: constants by name, textures by sampler name, vertex streams by semantic, the record of a draw.
- **An overlay** is what the editor draws that no game draws: the grid, lines, the manipulator, the mark of a pick, the layers. Overlays draw after the game's frame and stay OpenRage's own.

The owner added the same day that the World switches between Wireframe, Solid, Material and Shaded as a drawable's viewport does, the first three drawn by OpenRage's own shaders. Two readings are mine, not the owner's words, and are asked in [the rulings](#asked-of-the-owner): overlays stay hand-written; and a frame that cannot be drawn by the game's programs is not called Shaded.

## What the tree holds against it

Three read-only inventories were taken on 2026-11-30 at `ca212792`; nothing was built or run for them. Their private half, how the game fills each input, is in the local [feed notes](../extra/World_Frame_Inputs_As_The_Game_Feeds_Them.md).

- **The GTA V World screen runs no game program.** Its bridge, `src/render/viewport/world_plain.rs`, sets the mode to Material, and every pixel comes from OpenRage's own shader: one colour map a surface, an invented sun and ambient, a gradient sky, level water of one colour, far lights as sprites that light nothing, and a glow chosen by lists of shader names. The feed the game's programs need already exists for one drawable in Shaded and does not reach the world.
- **The GTA VI World screen sets Shaded and runs no GTA VI program.** Its surfaces are drawn by the hand-written `WORLD_SHADER` of `crates/runtime/or-renderer/src/world/shader.rs` into targets encoded for GTA V Legacy, and lit by GTA V Legacy's lighting programs fed GTA VI's day turned into GTA V's variables. Its water, far stand-ins, terrain shadow, sky table, stars and post chain are hand-written too.
- **A pack that fails falls back in silence**, and the panel's "lit by the game's own passes" is true of the lighting only.
- **The lint that should have stopped this reads the wrong thing.** `crates/runtime/or-renderer/tests/bake_first_lint.rs` walks files of one extension, and every hand-written program but one is a string inside a Rust file.
- **The seam the rule needs is already there.** In one pass of `render_deferred`, a scene's surfaces drawn by game programs and the world's instances drawn by the hand-written shader fill the same four targets and one depth. What is missing is on the game's side of that seam: its path draws one vertex buffer a surface with one draw and one world matrix, so it cannot place thousands of instances.

By class, the renderer and the two bridges hold about 8,500 lines of hand-written shading and pass code, 1,900 lines of host code that serves only a hand-written program, 7,900 lines of arithmetic on the CPU of which about 4,600 feed only hand-written programs, and 15,000 lines of host mechanics that stay (the same inventory, 2026-11-30 at `ca212792`; the splits inside a file are estimates).

## The shape

One Shaded path draws a drawable in the viewport and a world of instances: a store that holds a model as its file lays it, materials bound by name, a record for each draw that the game's programs read, passes chosen by what the pack states, a frame that is a declared list of steps, and one feed. Nothing in it decides a colour.

### One store, a model with every stream its programs read

A game's vertex stage reads streams by semantic: positions, normals, two colours, several texture coordinates, tangents, bone weights. The Shaded viewport already fills them: `surface_vertices` in `crates/runtime/or-renderer/src/game_shaders/mesh.rs` packs a decoded surface to the layout a program's input signature asks for, with the traps of that packing already met. The store keeps that packing and changes what surrounds it: the vertices stay indexed, they go into pages shared by every model of one layout, which `src/render/viewport/world_pages.rs` already allocates, and the layout is the union of the inputs of every technique the effect is drawn by, so one run serves the G-buffer, the cascades and the forward pass.

This replaces two things at once: the world's own packed vertex of three attributes, which drops the vertex colours that carry ambient, tint, emissive and wind; and the single-drawable path's buffer for each surface with every index expanded. Uploading a file's vertex bytes untouched, where its declaration already is that layout, is a later saving that [R74c](#one-store-a-model-with-every-stream-its-programs-read-r74c) measures and does not stand on.

### A material is its parameters and samplers by name

The world keeps of a GTA V material its shader hash, bucket and bound textures today. It keeps instead what the file states: every float parameter and every sampler of the instance data, by name. `Filler` in `crates/runtime/or-renderer/src/game_shaders/constants.rs` writes a program's constants by name in three layers and is used as it is. Each material is a slice of one shared constant buffer bound at an offset, and one group of textures taken from the streaming pool by sampler name, so draws batch by program pair and material. The offset is new: `has_dynamic_offset` is false wherever a binding is made today.

### The record of a draw

The game sets a handful of registers for each draw: the world matrix and the products derived from it, the entity's alpha and two ambient scales, the stipple of a fade, whether it stands in an interior, the row of its tint palette. A world needs them for each instance.

The record of a draw is one element of a storage buffer the host owns. A lowering over the module in memory re-points each load of a per-draw register to the element of the instance being drawn: in the vertex stage by the instance's index, and in the pixel stage by that index handed across as one flat value. The modules are already rewritten in memory this way by `match_interpolation` and `position_w_as_direct3d`, and the GTA VI binder already re-points a global's reads. Which registers are per draw is data the render profile states by name, so the lowering knows no game.

The oracle is the slow way, which is correct by construction: one draw an instance, with the game's registers written for each. Both are built, the slow way first; the lowering is trusted where its frame equals the slow way's, and a program the lowering cannot take keeps the slow way and is counted.

The stencil's material id is state of a draw call and not of an instance, so batches split by it. A skinned surface, a vehicle's wheels and paint, and anything else the viewport feeds for one drawable keep a draw of their own with their bone palette, as today: the world's maps place no skinned model, and the viewport's picture must not move.

### Passes by what the pack states

A pass's blend, depth, cull, stencil and write masks, and a sampler's filter and addressing, are stated by the effect and parsed already (`GrcEffectPass` carries its render states); the pack's manifest drops them and the renderer sets them by hand. The manifest carries them, and a pipeline is built from them. The technique a draw takes is the game's by rule: the group of its row in the G-buffer, the forced group of a fading entity, the tint and alpha-clip variants, the caster technique in the cascades, the forward groups for blended rows.

The pack is cached under the game and the install it was baked from, where today one folder serves the machine.

### The frame is a list, stated by the game's profile

`render_deferred` is GTA V Legacy's frame written as one function, with GTA VI's hand-written passes woven into it. The frame becomes what [the render profile](Unified_World_Plan.md#the-render-profile) describes: named targets and a list of steps of a few kinds, stated as data by the adapter of each game, held call by call to the list `crates/runtime/or-renderer/tests/the_frame_as_targets_and_passes.rs` keeps. A step that draws instances names a technique group and a filter over the host's batches; the host has no bucket of its own shading left to schedule.

### One feed

A frame's values come from one place for the viewport and the world: the adapter states the day, weather and place, and the renderer's existing feeders turn the game's own files into registers. `WorldLook::frame` already takes a `Feed` it never writes to; the invented `FrameFacts` and `SkyFacts` go, and that channel carries values by name. The day of a GTA V world is the path `src/render/viewport/day.rs` runs for one drawable, given the session's hour, weather and camera; the guard that skips it for a world is removed.

### When a program cannot run

Nothing hand-written stands in for a game program inside a Shaded frame.

- **A material whose program refuses** (a stage the graphics library lacks, a technique that does not build) is drawn by the game's own default effect, fed the maps that material states, and the panel lists it with the reason. Where even that cannot be done it is not drawn, and is listed.
- **A pass that cannot be fed yet** (its inputs are not understood) is left out and listed, never imitated.
- **A frame with no pack, or a device that cannot build it**, is not Shaded: the screen draws in Material mode, says so, says why, and offers the bake. No picture is labelled Shaded that a game program did not draw.

### The other modes are one plain shader

The World screen has the switch the viewport of a drawable has: Wireframe, Solid, Material and Shaded, with the channel views, changed at any time over the same streamed world (owner, 2026-11-30). Shaded is the game's programs; the others are OpenRage's own by design. They are drawn by one small shader over the same store, for a drawable and for a world alike, with the key light the viewport has: position, normal and the first texture coordinate picked from the file's declaration, one colour map. The world's copy of that arithmetic and the viewport's are one. It has no sky, no exposure, no water look and no glow.

### Overlays

The mark of a pick, the shift of a drag, lines and the egui manipulator and layers draw after the game's frame, into the resolved target against the frame's depth, by OpenRage's own code. A pick is marked by an outline or tint drawn in that overlay pass, never by a multiplier inside a surface's shading.

### The ledger that holds the rule

One test replaces the lint that read one extension. It finds every shader module the renderer and the app make from OpenRage's own source text, wherever the text lives, and holds each to a ledger entry of one of five kinds: an overlay; another mode; a host utility that decides no colour (a copy, a mip, a mask); the studio a model stands in when it is viewed alone, which no game draws (its ground, the share of empty pixels its meter is told); or a debt, which names the game program that replaces it and the row that deletes it. A module in no entry fails the test. The list of debts is pinned, so adding one fails, and each row below ends by removing its entries. GTA V's debts are gone when [R74k](#forward-surfaces-and-the-post-chain-r74k) closes; the ledger is empty of debts when [R74p](#the-ledger-closes-r74p) does.

## What is deleted, what stays, what is reused

### Deleted

| What | Where | Replaced by | Row |
|---|---|---|---|
| The GTA V world's invented look: sun, ambient, exposure, tint that stands for ambient, gradient sky, sun disc, far-light sprites, level water of one colour, glow by lists of names | `src/render/viewport/world_plain.rs`, `crates/runtime/or-renderer/src/world/plain_sky.rs`, the look of `crates/domain/or-world-gta5/src/install.rs`, `crates/domain/or-world-gta5/src/sky.rs`, the glow lists of `crates/domain/or-world-gta5/src/models.rs`, `SkyFacts` and `FrameFacts` of `crates/domain/or-world/src/model.rs` | nothing at first (Material mode), then the game's frame | R74a |
| The plain pass's exposure, sky and light setters | `crates/runtime/or-renderer/src/viewport.rs`, `crates/runtime/or-renderer/src/world.rs` | nothing | R74a |
| The pick's multiplier inside surface shading | `WORLD_SHADER`, `PICKED_TINT` | the overlay pass | R74a |
| Code no frame reaches | `crates/runtime/or-renderer/src/stencil/`, the unused arithmetic of `crates/runtime/or-renderer/src/world/light_math.rs` | nothing | R74a |
| The world's packed vertex and the viewport's expanded buffers | `crates/runtime/or-renderer/src/world/material.rs`, `crates/runtime/or-renderer/src/game_shaders/mesh/scene.rs` | the store | R74c |
| The hand-written G-buffer, cast, glow and blended stages, for GTA V | `crates/runtime/or-renderer/src/world/shader.rs`, `crates/runtime/or-renderer/src/world/pipelines.rs` | the game's techniques | R74e, R74k |
| The viewport's fallback of Shaded to the Material shader | `crates/runtime/or-renderer/src/viewport.rs` | [when a program cannot run](#when-a-program-cannot-run) | R74e |
| `render_deferred` as a function | `crates/runtime/or-renderer/src/viewport/game_frame.rs` | the profile's list | R74l |
| GTA VI's hand port: ten families, water, far stand-ins and their bake, terrain shadow, sky table, stars and discs, temporal pass, meter, grade, bloom, sharpen, room masks, lamps for blended surfaces, and the arithmetic that feeds only them | `crates/runtime/or-renderer/src/world/`, `crates/runtime/or-renderer/src/viewport/post.rs` with its shaders and maths, `crates/runtime/or-renderer/src/viewport/meter.rs`, `crates/runtime/or-renderer/src/game_shaders/sky_view.rs`, `crates/runtime/or-renderer/src/game_shaders/sky_stars.rs`, `crates/runtime/or-renderer/src/game_shaders/grade.rs`, `crates/runtime/or-renderer/src/game_shaders/room_mask.rs`, `src/render/viewport/world_material.rs`, parts of `src/state/gta6_worldview/` | GTA VI's own programs | R74n, R74o |
| GTA VI's day turned into GTA V's variables, and the borrowed pack | `frame_keyframe` of `crates/io/or-io/src/gta6/timecycle.rs`, the eight-shell fit of `crates/domain/or-world-gta6/src/lights_law.rs` | GTA VI's lighting | R74o |
| The hand-written resolve of a GTA VI model in Shaded | `crates/runtime/or-renderer/src/game_shaders/meshlets/resolve.rs` | GTA VI's lighting | R74o |

### Kept as host

Pages and their allocator, the texture pool with its sizing and eviction, budgets and the upload slice, culling, the occlusion raster, level-of-detail choice and layout, readiness, the batching of `crates/runtime/or-renderer/src/world.rs`, the cascade fit of `crates/runtime/or-renderer/src/world/shadow.rs` (its constants corrected in R74f), targets, the texture table for a title whose programs index textures by number, and every reader of a game file. The two bridges, `src/render/viewport/world.rs` and the host half of `src/render/viewport/world_plain.rs`, become one, typed on the core's model, which is what [R71c](Roadmap.md#r71c-one-world-session-one-frame-host-and-panels-by-capability) asks for.

### Reused, not rewritten

| Need | What already does it |
|---|---|
| Constants by name, in layers | `Filler`, `crates/runtime/or-renderer/src/game_shaders/constants.rs` |
| Engine registers, the day's light, fog, tone | `crates/runtime/or-renderer/src/game_shaders/engine.rs`, `crates/runtime/or-renderer/src/game_shaders/lighting.rs`, `crates/runtime/or-renderer/src/game_shaders/tone.rs` |
| A layout from a program's inputs | `crates/runtime/or-renderer/src/game_shaders/mesh.rs`, `vertex_streams` in `crates/runtime/or-renderer/src/game_shaders/pipeline.rs` |
| Rewrites of a module in memory | `crates/runtime/or-renderer/src/game_shaders/link.rs`, the budget pass of `crates/tools/or-shader-front/src/rdna_bind/` |
| Instances through a game program | the light volumes, distant lights and coronas of `game_shaders` |
| Shadow receive, occlusion, deferred lighting, dome, fog volumes, bloom, resolve, antialiasing | the modules of `game_shaders` that run for one drawable |
| The timecycle, visual settings, water quads, light attributes, LOD lights | `crates/io/or-io/src/gta5/data/`, `crates/io/or-io/src/gta5/drawable.rs`, `crates/title/or-title/src/install/timecycle.rs` |
| A frame held call by call | `crates/runtime/or-renderer/tests/the_frame_as_targets_and_passes.rs` |
| Frames with no window | `just shots`, `just self-check` |

## Feeding GTA V as the game does

Each line is an input a game program reads, what fills it today, and the row that feeds it. The formulas, tables and constants are in the [feed notes](../extra/World_Frame_Inputs_As_The_Game_Feeds_Them.md); this document names the registers and files only.

| Input | Today | Fed from | Row |
|---|---|---|---|
| `gWorld` and its products, per draw | identity, once | the instance's matrix, in the record of a draw | R74d |
| `globalScalars`: alpha, artificial and natural ambient, emissive scale | ones | the entity's two ambient bytes, its fade, with the value that means "ask the cycle" | R74f |
| `globalFade` | ones | the stipple the game picks by alpha, and the forced alpha-clip group for a fading entity; the inverse mask for a cross-fade of drawable levels | R74f |
| Interior flag, per draw | nought | the entity's place in an interior | R74f |
| Tint palette and its selector | unread | the entity's tint value, the drawable's palette, vertex colour | R74f |
| Vertex colours | white | the file's streams, packed by the store | R74c |
| Time | a constant | `or_transport`'s clock | R74f |
| The cycle's keyframe | one weather, no region, no modifier | two weathers by the weather file's timer, the region at the camera, the modifiers | R74f |
| Wetness, wind | fixed by state | the weather file, read typed | R74f |
| Dynamic bake and its settings, level-of-detail fade distances | defaults | visual settings | R74f |
| Directional pass registers beyond direction and colour | unset | type, radius, water level, time, fades | R74f |
| Cascades | one tile for a drawable; four with OpenRage's splits for the world | the game's split blend, bias rows, dither row and softness, the fog-shadow row | R74f |
| Stencil material id | three ids | the id of each kind of entity | R74e |
| Model lights | unread by the world | each light attribute of a streamed model, with hours, fades and flags | R74g |
| LOD lights | sprites | deferred volumes with the game's unpack constants, ranges by category, the match against a streamed light | R74g |
| Distant light sprites, coronas | GTA VI's feed only | GTA V's lists and settings, through the passes that exist | R74g |
| Sky dome, stars and moon | run for one drawable | nothing to add: the shared frame draws them once the world is in it | R74e |
| Cloud hats | unread | the hat list and keyframes, through their own effect | R74h |
| Fog | registers filled, no pass | the depth pass between water and sky | R74h |
| Reflection map | sky only, made on the CPU | the sky first, then the world's far levels | R74h |
| Water | level quads of one colour | the quads with their corner bytes through the water technique, the tuning file, the fog and refraction passes before it | R74i |
| River and pool registers | unset | the flow registers and time | R74i |
| Tree wind | none | the micro-movement registers and vertex colours | R74j |
| Grass batches | positions, colour, scale | the game's grass effect, with the normal and occlusion bytes and the shrinking fade | R74j |
| Blended rows | hand-written | the forward technique groups, in the game's row order | R74k |
| Decals | three kinds | the write masks each pass states | R74k |
| Emissive | a hand-written glow pass | nothing to add: the game's programs write it in the G-buffer | R74e |
| Exposure | assumed luminance | the lit frame measured through the post effect's own chain, then the curve and adaptation | R74k |
| Bloom, composite, antialiasing | bloom, a simple resolve, antialiasing | the full composite pass | R74k |

⚠ Four of the game's rules are in no note and no file OpenRage reads: the sun's and moon's path with the choice between them, the blend of two weathers with a region, the order of modifiers, and the mapping of the fog and sky variables onto registers. The tree's own statement of them (`Lighting::at` and its neighbours) is the only one, so a frame can be right by every check here and still differ from the game. Only a capture of the running game's constants settles them ([ruling 6](#asked-of-the-owner)); until then each is listed in the panel's notes as unverified.

Two things the game computes on the CPU, not in a program, are stated as limits and not imitated in a shader: the water's height and ripple simulations, so water is calm at first, and procedural grass.

## The other titles

### GTA V Enhanced

No bake has translated an Enhanced program: the front end for its container exists and `crates/io/or-io/src/gta5/shaders/sga.rs` reads no technique or pass structure. Until [R74m](#gta-v-enhanced-r74m) an Enhanced install's world is not Shaded and says so. An Enhanced install also ships Gen8 resources; the programs are the install's, the layout is the file's.

### GTA VI

GTA VI's own frame is a different frame: six targets with a class of lighting for each pixel, placement and per-draw data in structured buffers, textures by number through a table, lighting that reads screen textures written by other passes, light in physical units. Its programs translate almost whole and almost none bind, because they stop at buffers the game fills ([what the graphics library cannot run](Unified_World_Plan.md#what-the-graphics-library-cannot-run)). So the work is feed, in two rows: surfaces by its own mesh programs over the host's instances ([R74n](#gta-vis-surfaces-by-its-own-programs-r74n)), which the model viewport already does for one model, then its lighting, sky, water and post by its own programs ([R74o](#gta-vis-lighting-sky-water-and-post-by-its-own-programs-r74o)).

Until then the hand port is a debt in the ledger, frozen: no line is added to it, and each piece goes when the game's program for it runs. What the screen calls it meanwhile is [ruling 3](#asked-of-the-owner).

### Red Dead Redemption 2 and a new title

A title's adapter states a render profile and a feed; the host, the store, the record of a draw and the ledger are written once. No row here builds RDR2's.

## The order of work

GTA V Legacy is first and whole, because its programs build today and its frame exists for one drawable. Each row ends on a check that was seen to fail. [Shaded_World_Technical_Plan.md](Shaded_World_Technical_Plan.md) says how each is built: its modules, types, algorithms and tests.

| Row | What | Stands on |
|---|---|---|
| R74a | The rule held by a ledger, and the invented look removed | nothing |
| R74b | The pack states its passes, and a test can have one | nothing |
| R74c | One store: a model with every stream its programs read | R74a |
| R74d | The record of a draw | R74b, R74c |
| R74e | The GTA V world's G-buffer and shadows by the game's programs | R74d |
| R74f | The day and each entity fed as the game feeds them | R74e |
| R74g | Lights | R74e |
| R74h | Clouds, fog and the reflection map | R74e |
| R74i | Water | R74h |
| R74j | Trees and grass | R74f |
| R74k | Forward surfaces and the post chain | R74f |
| R74l | The frame as a list a profile states | R74k |
| R74m | GTA V Enhanced | R74l |
| R74n | GTA VI's surfaces by its own programs | R74l |
| R74o | GTA VI's lighting, sky, water and post by its own programs | R74n |
| R74p | The ledger closes | R74m, R74o |

R74a and R74b run side by side; R74f to R74j run side by side once R74e is in, each in its own lane, since each owns one feeder and one step of the frame.

### The rule held by a ledger, and the invented look removed (R74a)

Read `crates/runtime/or-renderer/tests/bake_first_lint.rs`, `src/render/viewport/world_plain.rs`, `crates/runtime/or-renderer/src/world/plain_sky.rs` and the look in `crates/domain/or-world-gta5/src/install.rs`.

- **Builds.** [The ledger](#the-ledger-that-holds-the-rule), with every module of today entered and each debt naming its row. The mode switch on both World screens, with Shaded offered where a pack is read and refused with its reason where none is. The pick's mark and the drag's shift as an overlay pass. The World screens' statement of their mode: GTA V says Material and why; the panel's line about the game's passes says which passes.
- **Deletes.** Everything in the first four lines of [deleted](#deleted). The GTA V world keeps its host and draws in Material mode with the viewport's key light, with no sky, water look, glow, exposure or tint of the day. `WorldLook` keeps its `Feed` and loses its facts, and the fake title, the kit and the tests of `or-world` that state them change with it. The tests that pin the invented look go with it, and the reference shots of the GTA V world are taken again and described as Material.
- **Check.** A module added with no entry fails the ledger, and so does a new debt: both are seen failing. The GTA V shots script draws the city in Material with the same instances as before, by its dump. A wireframe frame and a Material frame of one drawable are unchanged.
- **Must not touch.** GTA VI's picture; the Shaded viewport of one drawable; the host half of the bridge.

### The pack states its passes, and a test can have one (R74b)

Read [Shader_Pipeline_Design.md](Shader_Pipeline_Design.md), `crates/io/or-io/src/gta5/shaders/`, `crates/tools/or-shader-tool/` and `src/state/game_pack.rs`.

- **Builds.** First, a pack baked from the Legacy install on the owner's Mac, where none exists and the helper's translator has not been built: every check of a game program below needs one, so this is the row's first step and the plan's first risk. Then the manifest carries each pass's render states and each sampler's state, and `PACK_VERSION` rises. A census over a baked pack of which stages read which per-draw registers, which techniques each effect has, and which passes need a stage the graphics library lacks. The cache keyed by game and install. A slow-tier fixture that bakes a pack from an install once into scratch, so the tests that need a pack run somewhere; and the synthetic effects pack of `crates/runtime/or-renderer/src/game_shaders/synthetic.rs` extended with a per-draw register read in both stages, for the default tier.
- **Deletes.** The one pack folder for the machine; render state set by hand where the manifest now states it.
- **Check.** One drawable in Shaded draws the same frame from states read off the manifest as from the hand-set ones, before those are removed. A translated module staged in a commit fails the hook.
- **Must not touch.** The helper's protocol.
- **Not known.** Whether the helper builds and bakes on macOS; what share of the baked programs Metal's compiler takes, which decides how many materials refuse there. Whether every pass states all its state or leans on the engine's defaults for a bucket; the census says.

### One store: a model with every stream its programs read (R74c)

Read `src/render/viewport/world_pages.rs`, `crates/runtime/or-renderer/src/game_shaders/mesh.rs` with its scene, and `crates/domain/or-world-gta5/src/models.rs`.

- **Builds.** [The store](#one-store-a-model-with-every-stream-its-programs-read): indexed vertices packed by the union of an effect's inputs, in pages by layout, and a material as every parameter and sampler by name. The texture pool takes every map a material binds, where it takes the colour map alone today, with its budget measured again over the city. The core's model carries them in place of the `Surface` of one colour. [The plain shader](#the-other-modes-are-one-plain-shader) over the store, for the viewport and the world. One bridge for both worlds' host.
- **Deletes.** The world's packed vertex; the scene's expanded buffers; the world's and the viewport's two copies of the plain arithmetic; the second bridge.
- **Check.** A drawable in Shaded draws the same frame from the store as from the expanded buffers. Over each install, at the fixed cameras of R71d, every geometry drawn has each stream its effect's programs read, or is listed with the stream it lacks; and the share whose file bytes already are the layout is recorded, which says whether uploading them untouched is worth building. A vertex colour written into a synthetic model reaches a program that outputs it.
- **Must not touch.** What a file reads as.

### The record of a draw (R74d)

Read `crates/runtime/or-renderer/src/game_shaders/link.rs`, `crates/runtime/or-renderer/src/game_shaders/pipeline.rs`, `crates/runtime/or-renderer/src/game_shaders/bindings.rs`, and the budget pass of `crates/tools/or-shader-front/src/rdna_bind/`.

- **Builds.** The slow way first: one draw an instance with the registers written for each, through offsets into one buffer. Then [the lowering](#the-record-of-a-draw), with the per-draw registers named by the profile. Batching by program pair, state, declaration, stencil id and material.
- **Check.** On the synthetic pack, in the default tier: instances of one mesh land where their matrices put them, and a per-draw value read in the pixel stage differs between two instances of one batch; the test is seen failing with the flat value withheld. On a baked pack: the lowered frame equals the slow frame for a fixed view of the city, and the share of programs the lowering takes is recorded with each refusal's reason. Both ways are timed over that view on the owner's machine.
- **Not known.** The share the lowering takes, and the cost of either way. If the lowering takes too few programs to matter, the slow way with its draws sorted is what ships and the row says so.

### The GTA V world's G-buffer and shadows by the game's programs (R74e)

Read `crates/runtime/or-renderer/src/viewport/game_frame.rs`, `crates/runtime/or-renderer/src/world.rs` and the feed notes' rows on technique groups, rows and stencil ids.

- **Builds.** The world's instances drawn into the G-buffer by each material's own technique, in the game's order of rows; cutout and tinted variants; the cascades cast by the game's caster technique over four tiles; the stencil id of each kind of entity; the day by the path one drawable takes. The viewport's drawable becomes a world of one instance, so one call fills the G-buffer. [Refusals](#when-a-program-cannot-run) through the default effect, listed in the panel. The World screen opens a GTA V Legacy install in Shaded, baking on first open with its progress shown.
- **Deletes.** For GTA V, the hand-written G-buffer, cast and glow stages; the viewport's fallback of Shaded to Material.
- **Check.** A drawable in Shaded and the same drawable placed alone in the world at the same hour draw the same frame. Over the Legacy install at the fixed cameras, each material drawn names its effect and technique, and each refusal its reason, with the counts recorded. A frame with the pack withheld is Material and says so. Before and after shots of the city are in the pull request.
- **Must not touch.** GTA VI's frame, which keeps its debts.
- **Not known.** How many pipelines a city view asks for and what building them costs. They are built on a worker and a model waits for its own, as it waits for its maps today; a frame never blocks on the shader compiler.

### The day and each entity fed as the game feeds them (R74f)

Read the feed notes' tables of globals and per-instance data, `crates/runtime/or-renderer/src/game_shaders/engine.rs`, `crates/runtime/or-renderer/src/game_shaders/lighting.rs`, `src/render/viewport/day.rs` and `crates/io/or-io/src/gta5/data/`.

- **Builds.** The rows of [the feed table](#feeding-gta-v-as-the-game-does) marked R74f: per-draw scalars from the entity's bytes, the stipple and forced group of a fade with the game's distances and rate, the tint palette, the clock, the keyframe of two weathers with region and modifiers, a typed reader of the weather file, the visual settings the frame reads, the directional pass's registers, the cascades' constants.
- **Deletes.** The fixed values each replaces, and the host's own dither.
- **Check.** One test a register: a synthetic entity with a stated byte, tint or fade yields the register the notes give, computed and not transcribed. A model seen at a distance inside its fade band covers the share of pixels its stipple states. The list of unverified rules is printed by the panel.
- **Not known.** The four rules the [trap above](#feeding-gta-v-as-the-game-does) names.

### Lights (R74g)

Read the feed notes' table of lights and shadows, the light modules of `game_shaders`, and `crates/domain/or-world-gta5/src/beside.rs`.

- **Builds.** Each light attribute of a streamed model as a deferred volume, with hours, the fade before a change, fade bytes and flags; LOD lights as volumes with the game's constants and ranges, dropped where a streamed light matches; distant sprites and coronas through the passes that exist, with GTA V's settings.
- **Deletes.** The far-light arithmetic of the adapter that was "not measured against the game".
- **Check.** A synthetic lamp lights a wall inside its radius and not outside, at the hours its bits state. Over the install by night, a street's LOD lights and its streamed lamps are not both drawn. Night shots of one junction, before and after.

### Clouds, fog and the reflection map (R74h)

Read `crates/runtime/or-renderer/src/game_shaders/dome.rs`, `crates/runtime/or-renderer/src/game_shaders/sky.rs` and `crates/title/or-title/src/install/sky.rs`.

- **Builds.** Readers for the cloud hat list and its keyframes, and the hats through their effect; the depth fog pass in its place in the order; the reflection map drawn from the sky, then from the world's far levels.
- **Check.** A frame with the fog pass withheld differs from one with it, at a foggy weather. Each cloud hat a weather names is drawn or listed.
- **Not known.** The mapping of sky and fog variables, as above; whether the hats' effect builds without a stage the library lacks.

### Water (R74i)

Read `crates/io/or-io/src/gta5/data/water.rs`, `crates/runtime/or-renderer/src/game_shaders/water.rs` and the feed notes' water rows.

- **Builds.** The water quads, with their corner bytes, as meshes drawn by the water effect's technique; a typed reader of the tuning file; the fog pass and the composite that build the refraction target; the river and pool registers.
- **Check.** The sea at a fixed camera is drawn by the water effect, by the frame's list of calls. A river's surface moves with the clock and stands still with the clock stopped.
- **Not known.** How calming and wave quads enter the simulation; the planar reflection phase, which is listed as not drawn until it is built.

### Trees and grass (R74j)

Read `crates/domain/or-world-gta5/src/grass.rs` and the feed notes' vegetation rows.

- **Builds.** The tree effects' wind registers from the weather's wind; grass batches through the game's grass effect with every byte of an instance and its shrinking fade.
- **Check.** A synthetic tree's vertex with a nonzero wind weight moves with the clock, and one with none stays. A grass batch at a fixed camera is drawn by the grass effect or listed with the reason.
- **Not known.** The wind's tunable values; whether the grass effect's technique builds, since the game's instanced variants bind stages the library lacks. If it does not, grass is listed as not drawn in Shaded.

### Forward surfaces and the post chain (R74k)

Read the feed notes' frame order and post rows, and the bloom, resolve, tone and antialias modules of `game_shaders`.

- **Builds.** Blended, glass and decal rows by the game's forward technique groups in its order, with each pass's write masks; exposure measured through the post effect's chain with the curve and adaptation; the full composite pass.
- **Deletes.** For GTA V, the hand-written blended stage; the assumed luminance. GTA V has no debt left in the ledger.
- **Check.** A window over a lit wall is drawn by the glass effect and the wall shows through it. Exposure settles on a bright and on a dark view at different values, and holds still once settled. The ledger's GTA V column is empty.
- **Not known.** The rule that picks between the forward groups by the number of lights.

### The frame as a list a profile states (R74l)

Read [the render profile](Unified_World_Plan.md#the-render-profile) and `crates/runtime/or-renderer/tests/the_frame_as_targets_and_passes.rs`.

- **Builds.** The profile in the contract and in the fake title; GTA V Legacy's frame restated as targets and steps, with the passes no kind states as named passes under their own ledger.
- **Deletes.** `render_deferred`.
- **Check.** The frame drawn from the list equals the function's frame, for a drawable and for the GTA V world, before the function is deleted. The fake title's two-step profile draws, and its one refusing material is listed.

### GTA V Enhanced (R74m)

Read [Shader_Definition_Database.md](../features/Shader_Definition_Database.md) and `crates/tools/or-shader-front/src/dxil/`.

- **Builds.** A reader of the technique and pass structure of Enhanced's container; a bake over the Rust front end into a pack of the same manifest; Enhanced's profile, stating where its registers and targets differ from Legacy's.
- **Check.** The share of Enhanced's programs that lower, and that each backend takes, is recorded. Over the Enhanced install the world draws in Shaded through its own programs, and what does not is listed.
- **Not known.** Everything measured: no Enhanced program has been translated.

### GTA VI's surfaces by its own programs (R74n)

Read [what a build's programs come to](../features/GTA_VI_Xbox_Build.md#what-a-builds-programs-come-to), `crates/runtime/or-renderer/src/game_shaders/meshlets.rs` and `src/render/gta6_meshlets.rs`.

- **Builds.** GTA VI's profile: its targets; its opaque and alpha-clip mesh passes over the host's instances, with the world-matrix buffer and the object, draw and instance records filled; materials through the game's material buffer and its table of textures; the buffer fitting Metal needs.
- **Deletes.** The families of `WORLD_SHADER` and the mapping onto them, one by one as every supported backend draws each material that used it; the far stand-ins' hand-written program where the game's imposter program runs.
- **Check.** A model drawn alone in Shaded and placed alone in the world fill the same targets. Each material of a map is drawn by its own program or listed with its reason, on Metal among the backends.
- **Not known.** The contents of the three records; how a fade reaches an opaque program; the engine's default states; the terrain's virtual texture, without which the four-layer terrain is listed as not drawn.

### GTA VI's lighting, sky, water and post by its own programs (R74o)

Read the feed notes' GTA VI tables and `crates/runtime/or-renderer/src/game_shaders/meshlets/resolve.rs`.

- **Builds.** The frame record and the per-context record; the lighting programs by class of pixel, with the screen textures they read written by the game's own writers, the rays-off ones where there are two; the sky's, clouds', fog's, water's, exposure's and post chain's own programs, each as its inputs are named.
- **Deletes.** Each piece of the hand port as its program runs; GTA VI's day as GTA V's variables; the borrowed pack; the hand-written resolve of a model.
- **Check.** A frame's list of calls names no GTA V effect. Each pass not yet fed is listed in the panel. Reference shots before and after each piece.
- **What it starts from.** The branch `agent/gta6-frame-light` (read on 2026-11-30 at `5c0ff833`, not on `main`) already lights, meters, exposes and tones one GTA VI model by the game's own programs, takes each pixel's occlusion by the game's compute program, and deletes the hand-written resolve. Its steps are bound to the model's scene and to five kinds of material, with the sun alone as a light, and the light from all around is the editor's own input. The first part of this row lifts those steps out of the model's scene into a frame both the viewport and the world own, with no change of a model's picture; the world then adds the kinds, lights and shadow it needs.
- **Not known.** Most of it: the bindings known by hash alone, the unnamed offsets of the frame record, the split and bias of the cascades, the temporal program, which is in neither container read so far. This row is a programme of its own and is split when R74n closes.

### The ledger closes (R74p)

- **Builds.** The documents brought to the tree: [Viewport_Shading_Modes.md](../features/Viewport_Shading_Modes.md), the two World viewer documents, the crate reference.
- **Deletes.** The debt kind from the ledger's code, so a debt cannot be entered again.
- **Check.** The ledger holds overlays, other modes, host utilities and the studio only.

## Risks

- **No pack has been baked on the Mac the work is done on.** If the helper does not build there, nothing Shaded can be checked on it; R74b finds out before any other row leans on it.
- **Memory and compile time.** Every map of every material, and a pipeline for each effect, technique and layout, are more than the world loads today; R74c and R74e each measure before the next row stands on them.
- **The lowering takes too few programs.** The slow way ships and the cost is in draws; R74d measures before anything stands on it.
- **A view of the city is too slow in Shaded.** The game's programs sample many maps a pixel and the game culls harder than the host. R74e records the frame's cost, and the answer is the host's (culling, level of detail, budget), never a cheaper shader.
- **The picture gets worse before it gets better.** After R74a the GTA V world is plainer than today, with no sky, until R74e puts it in the game's frame, where the dome, the occlusion, the lighting, the bloom and the resolve that run for one drawable run for it too. That is the rule's price and is said on the screen.
- **Right by every check and still not the game.** The four unverified rules; a capture settles them.
- **GTA VI stalls on what only the game fills.** R74o lists each binding it cannot name; a pass left out is the outcome the rule prefers to an imitation.
- **Other lanes.** The GTA VI model viewport is being worked on now; R74a to R74k do not touch its files, and R74o is scheduled with that session.

## Rulings

### Asked of the owner

Each has a default the rows take until answered.

1. **Overlays stay OpenRage's own code**, drawn after the game's frame. Default: yes.
2. **The other modes are outside the rule.** Answered on 2026-11-30: the World switches between Wireframe, Solid, Material and Shaded as a drawable's viewport does, and the first three are OpenRage's own shaders. What is left to confirm is that they are one plain shader with a key light and nothing else. Default: yes.
3. **GTA VI's hand port until its own programs run.** Either it is deleted now and GTA VI's world draws in Material until R74n and R74o land, or it stays frozen under a name that is not Shaded (the default: "Preview", with a line saying what draws it), goes piece by piece, and the screen opens in it.
4. **A material whose program refuses** is drawn by the game's default effect and listed. Default: yes; the alternative is not to draw it.
5. **A pass that cannot be fed yet is left out and listed**, never imitated: no clouds until the hats run, calm water. Default: yes.
6. **A capture of the running game** (its constants at a few hours and weathers, from a Windows machine) would settle the four unverified rules. Default: none is asked for, and the rules stay listed as unverified.
7. **The model viewport's hand-written resolve for a GTA VI model** is a debt under the same rule, removed in R74o. Default: yes, and nothing is added to it meanwhile.
8. **R71e, R71f, R71g and R71h** are restated by R74's rows and closed as replaced. Default: yes.

## Sources

- The three inventories of 2026-11-30 at `ca212792`, read-only; their private half is the local [feed notes](../extra/World_Frame_Inputs_As_The_Game_Feeds_Them.md).
- [Unified_World_Plan.md](Unified_World_Plan.md) for the core, the adapters and the render profile; [Shader_Pipeline_Design.md](Shader_Pipeline_Design.md) for the translation pipeline and its measures.
