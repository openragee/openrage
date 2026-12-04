# Shaded world plan

How every Shaded frame, the World screens first, comes to be drawn by the game's own compiled shader programs fed as the game feeds them, what hand-written render code is deleted for it, and the rows of R74 that do it.

## The rule

The owner's rule of 2026-11-30 ([the record](Project_Context.md#a-shaded-frame-is-drawn-by-the-games-own-programs-fed-as-the-game-feeds-them-2026-11-30)): in Shaded mode OpenRage writes no render or shader code for anything the game's own compiled programs already do. It translates those programs with its own pipeline, runs them, and feeds them the data they read, as far as possible the way the game fills it. The World screen is a Shaded screen, so it is bound by the rule.

The owner's further words of that day, which this plan is built on:

- **The World switches modes as a drawable's viewport does**: Wireframe, Solid, Material and Shaded, the first three drawn by OpenRage's own shaders.
- **The game's programs are fed, not altered.** What they compute and where they read it from stay the game's; OpenRage fills their buffers and builds overlays on top. The bake's mechanical translation, which changes nothing a program computes, is the only rewriting.
- **GTA VI's hand-written world shading is deleted now**, and the GTA VI world draws in Material until its own programs run.

Four words carry the rule through this document:

- **A game program** is a vertex, pixel, mesh or compute stage translated from the user's install by `or-shader-front` and `or-shader-tool`, or for GTA VI by `or-gta6-shaders`, and run through `crates/runtime/or-renderer/src/game_shaders/`.
- **The host** is what moves data and schedules work and decides no pixel's colour: device pages, the texture pool, culling, occlusion, budgets, the order of draws, render targets, the order of passes.
- **The feed** is every value a game program reads: constants by name, textures by sampler name, vertex streams by semantic, the buffers the game sets for a draw.
- **An overlay** is what the editor draws that no game draws: the grid, lines, the manipulator, the mark of a pick, the layers. Overlays draw after the game's frame and stay OpenRage's own.

## What the tree holds against it

Three read-only inventories were taken on 2026-11-30 at `ca212792`, an independent review of this plan the same day, and a census of the Legacy install's effect files (375 effects, 14,876 passes, the main shader folder, 2026-11-30 at `9a7c3f8b`). The private half of the first, how the game fills each input, is in the local [feed notes](../extra/World_Frame_Inputs_As_The_Game_Feeds_Them.md).

- **The GTA V World screen ran no game program**, until [R74e](#the-gta-v-worlds-g-buffer-and-shadows-by-the-games-programs-r74e) drew the Legacy world by them in Shaded. Its bridge, `src/render/viewport/world_plain.rs`, draws in the plain mode chosen for the world, Material at first, and every pixel comes from OpenRage's own plain shader under the viewport's lights. The invented sun, sky, water colour, glow and exposure the inventories found there are deleted (R74a).
- **The GTA VI World screen runs no GTA VI program.** It draws in the plain modes by the stages `PLAIN_SHADER` in `crates/runtime/or-renderer/src/plain.rs` has for a world. What the inventories found there is deleted (R74a): surfaces drawn by hand-written G-buffer, cast, glow and blended stages into targets encoded for GTA V Legacy and lit by GTA V Legacy's lighting programs, with hand-written water, far stand-ins, terrain shadow, sky table, stars and post chain.
- **A pack that fails falls back in silence.**
- **A lint that walks files of one extension cannot hold the rule**: every hand-written program but one is a string inside a Rust file. `crates/runtime/or-renderer/tests/shader_ledger.rs` finds a module by the call that makes it.
- **The game draws a world entity with one draw.** Its G-buffer technique has no instanced variant in any effect. The techniques named instanced replicate one object across several views, and their geometry stage only passes a triangle through and names its viewport; each has an ordinary twin that needs no such stage. Only the grass and batch effects draw many objects of a world with one draw, and they are plain vertex and pixel programs, as the particles' own are (the census).
- **The seam the rule needs is one pass of `render_deferred`.** It fills four targets and one depth with a scene's surfaces drawn by game programs, and at `ca212792` the world's instances, drawn by the hand-written shader, filled the same targets in the same pass. It draws one drawable and no world until a world's entities enter it by the game's programs.

By class, at `ca212792` the renderer and the two bridges held about 8,500 lines of hand-written shading and pass code, 1,900 lines of host code that serves only a hand-written program, 7,900 lines of arithmetic on the CPU of which about 4,600 feed only hand-written programs, and 15,000 lines of host mechanics that stay (the first inventory, 2026-11-30; the splits inside a file are estimates).

## The shape

One Shaded path draws a drawable in the viewport and a world: a store that holds a model's vertex bytes as its file lays them, materials bound as the effect declares them, each entity drawn as the game draws it with the game's own buffers filled for that draw, passes chosen and stated by the pack, and one feed. Nothing in it decides a colour, and nothing in it edits a program.

### One store, a model as its file lays it

The core's `Mesh` already carries the game's vertex bytes with their layout. The store uploads those bytes and the indices into pages shared by every mesh of one layout, which `crates/runtime/or-renderer/src/game_shaders/geometry/store/pages.rs` allocates, and gives a pipeline a vertex layout made by matching the file's elements to the program's inputs by semantic, each in the device's own format for what the file holds. An element the device has no format for is converted at upload, that element alone, and counted. No vertex is expanded to floats and no index is expanded to a vertex.

This replaces the world's packed vertex of three attributes, which drops the vertex colours that carry ambient, tint, emissive and wind, and it is what the viewport's scene moves to from `surface_vertices`, which writes a vertex for every index, all in floats.

### A material as the effect declares it

A stage of a game program has one set that holds its constant buffers, samplers and textures side by side, and one constant buffer mixes values of three kinds: the effect's defaults and the material's parameters, the engine's values of the frame, and the values the game sets for a draw. The plan follows that shape and does not pretend a simpler one.

- A material keeps what the file states: every parameter and every sampler of its instance data, by name. The GTA V adapter hands it over in the model's title record, which the renderer's GTA V module reads, as GTA VI's is read today.
- `Filler` in `crates/runtime/or-renderer/src/game_shaders/core/constants.rs` fills a buffer by name in its three layers, as it does for one drawable.
- Each constant buffer of a program is of one class, by the most frequent thing written to it: per draw, per frame, or still. A buffer of a class is a run of one shared device buffer bound at an offset, so a material's group is made once and the offsets move.
- Textures come from the streaming pool by sampler name, and a sampler's state from the effect, as `declared_states` already reads it.

### An entity is drawn as the game draws it

The game sets a few buffers before each draw of an entity: its matrices, which include the products with the view, and its alpha, ambient scales, fade stipple, interior flag and tint row. A skinned entity's bones are one more such buffer.

OpenRage does the same. For each entity in each view of the frame (the camera, each cascade, later each face of the reflection map) the host writes a copy of the per-draw buffers into a frame buffer and issues one indexed draw at their offsets. The program is the one the game runs and reads what it reads in the game. There is no rewrite of a module, no record of OpenRage's own, and no second way to draw.

- **What depends on the view** (decided 2026-11-30, on the census of that day). Of the buffers the game sets for a draw, only the matrices' holds products with the view. The bones, the entity's scalars and the tint selector are the same whatever looks at the entity, so they are written once an entity a frame and shared by the camera's view and each cascade's; a view writes a copy of the matrices alone.
- **Shadows** take the ordinary cascade technique once a cascade. The game's shortcut of one draw into several viewports needs a geometry stage the graphics library lacks, and draws the same picture.
- **Grass and batches** take the game's own instanced programs, fed their instance buffers in the game's layout: the one place the game draws many objects with a draw.
- **The cost is draws**, as it is the game's. The host's culling, level of detail and distance budget are the lever, never a cheaper shader. If a measured city view is still too slow, re-pointing a program's reads to a buffer of instances is a decision put to the owner then, with the measure; it is not built here.

### Passes by what the pack states

A pass's blend, depth, cull, stencil and write masks are stated by the effect and parsed already (`GrcEffectPass` carries its render states); the pack's manifest drops them and the renderer sets them by hand. The manifest carries them, and a pipeline is built from them. The technique a draw takes is the game's by rule: the group of its row in the G-buffer, the forced group of a fading entity, the tint and alpha-clip variants, each material's own caster in the cascades, the forward groups for blended rows.

**Where a pass states nothing** (decided 2026-11-30, on the census of that day). 11,705 of the 14,876 passes set no render state (`or-shader-tool census`, 2026-11-30 at `9a7c3f8b`), so a draw's state has two sources: the pack where a pass states it, and for the rest a table of defaults a pass that the game's profile states. What a scene still sets by hand, the stencil, the blend, the depth comparison and the depth a pass of the G-buffer writes, is taken from those two in R74e, where the picture is expected to change and its shots are compared.

The pack is cached under the game and the install it was baked from, where today one folder serves the machine.

### The frame is a list, stated by the game's profile

`render_deferred` is GTA V Legacy's frame written as one function. The frame becomes what [the render profile](Unified_World_Plan.md#the-render-profile) describes: named targets and a list of steps of a few kinds, stated as data by the adapter of each game. That restatement comes last, drawn from two frames that run, GTA V's and GTA VI's, and is held to a record of the calls a frame makes at run time.

### One feed

A frame's values come from one place for the viewport and the world: the adapter states the day, weather and place, and the renderer's existing feeders turn the game's own files into registers. `WorldLook::frame` takes a `Feed` it never writes to and returns nothing. The day of a GTA V world is the path `src/render/viewport/day.rs` runs for one drawable, given the session's hour, weather and camera.

### When a program cannot run

Nothing hand-written stands in for a game program inside a Shaded frame.

- **A material whose program refuses** is drawn by the game's own default effect, fed the maps that material states, marked on the screen while it is in view, and listed in the panel with the reason. Where even that cannot be done it is not drawn, and is listed.
- **A pass that cannot be fed yet** is left out and listed, never imitated.
- **A frame with no pack, or a device that cannot build it**, is not Shaded: the screen draws in Material, says so, says why, and offers the bake.

### The other modes are one plain shader

Wireframe, Solid, Material and the channel views are drawn by one small shader for a drawable and for a world alike, with the key light the viewport has and one colour map. It has no sky, no exposure, no water look and no glow.

### Overlays

The mark of a pick, the shift of a drag, lines and the egui manipulator and layers draw after the frame, by OpenRage's own code. A pick is marked in that overlay pass, never by a multiplier inside a surface's shading.

### The ledger that holds the rule

One test replaces the lint that read one extension. It finds every shader module the renderer and the app make from OpenRage's own source text, wherever the text lives, and holds each to a ledger entry of one of five kinds: an overlay; another mode; a host utility that decides no colour (a copy, a mip, a mask); the studio a model stands in when it is viewed alone, which no game draws (its ground, the share of empty pixels its meter is told); or a debt, which names the game program that replaces it and the row that deletes it. A module in no entry fails the test, and the list of debts is pinned, so adding one fails.

## What is deleted, what stays, what is reused

### Deleted

| What | Where | Row |
|---|---|---|
| The GTA V world's invented look: sun, ambient, exposure, the tint that stands for ambient, gradient sky, sun disc, far-light sprites, level water of one colour, glow by lists of names | `src/render/viewport/world_plain.rs`, the renderer's plain sky, the look of `crates/domain/or-world-gta5/src/streaming/install.rs`, the sky module of `or-world-gta5`, the glow lists of `crates/domain/or-world-gta5/src/archetypes/models.rs`, the sky's and the frame's facts of `crates/domain/or-world/src/model.rs` | R74a |
| GTA VI's hand port: the families, G-buffer, cast, glow and blended stages of `WORLD_SHADER`, its water, far stand-ins and their bake, terrain shadow, sky table, stars and discs, temporal pass, meter, grade, bloom, sharpen, room masks, lamps, and the arithmetic that feeds only them | `crates/runtime/or-renderer/src/world/`; the viewport's post chain with its shaders and maths, and its meter; the sky table, the stars and discs, the grade and the room masks of `crates/runtime/or-renderer/src/game_shaders/`; the app's world material bridge; the feeders of `src/state/gta6/world/gta6_world/worldview/` nothing else reads | R74a |
| GTA VI's day turned into GTA V's variables, and the GTA VI world's use of a GTA V pack | `frame_keyframe` of `crates/io/or-io/src/gta6/timecycle/mod.rs`, the eight-shell fit of the light law of `or-world-gta6` | R74a |
| The pick's multiplier inside surface shading | the instance record's picked flag and the tint the world's program multiplied by | R74a |
| Code no frame reaches | the renderer's stencil module, the unused arithmetic of the world's light maths | R74a |
| The world's packed vertex and the viewport's expanded buffers | the world's vertex of three attributes in `crates/runtime/or-renderer/src/world/pipelines.rs`, the buffers of `crates/runtime/or-renderer/src/game_shaders/geometry/mesh/scene.rs` | R74c |
| The viewport's two plain shaders as two | `crates/runtime/or-renderer/src/viewport.rs`, what R74a left of the world's | R74c |
| The viewport's fallback of Shaded to the Material shader | `crates/runtime/or-renderer/src/viewport.rs` | R74e |
| Render state set by hand where the pack states it | `crates/runtime/or-renderer/src/game_shaders/geometry/mesh/scene.rs` and its neighbours | R74b |
| `render_deferred` as a function | `crates/runtime/or-renderer/src/viewport/game_frame.rs` | R74l |
| The hand-written resolve of a GTA VI model, already deleted on `agent/gta6-frame-light` | `crates/runtime/or-renderer/src/game_shaders/geometry/meshlets/resolve.rs` | when that branch lands |

After R74a no hand-written program shades a world, in any mode but the plain ones. What R74a deletes of GTA VI is a picture people use today; its reference shots are kept in the pull request as the record of what the game's programs must reach.

### Kept as host

Pages and their allocator, the texture pool with its sizing and eviction, budgets and the upload slice, culling, the occlusion raster, level-of-detail choice and layout, readiness, the order of draws in `crates/runtime/or-renderer/src/world.rs`, the cascade fit of `crates/runtime/or-renderer/src/world/shadow.rs` (its constants corrected in R74f), targets, and every reader of a game file. The two bridges, `src/render/viewport/world.rs` and the host half of `src/render/viewport/world_plain.rs`, become one.

### Reused, not rewritten

| Need | What already does it |
|---|---|
| Constants by name, in layers | `Filler`, `crates/runtime/or-renderer/src/game_shaders/core/constants.rs` |
| Engine registers, the day's light, fog, tone | `crates/runtime/or-renderer/src/game_shaders/core/engine.rs`, `crates/runtime/or-renderer/src/game_shaders/lighting.rs`, `crates/runtime/or-renderer/src/game_shaders/post/tone.rs` |
| A pipeline from a pass, its layouts and what each group holds | `PassPipeline` and `vertex_streams` in `crates/runtime/or-renderer/src/game_shaders/core/pipeline.rs` |
| A sampler's declared state | `declared_states` in `crates/runtime/or-renderer/src/game_shaders/geometry/mesh/scene.rs` |
| Many records through a game program | the light volumes, distant lights and coronas of `game_shaders` |
| Shadow receive, occlusion, deferred lighting, dome, fog volumes, bloom, resolve, antialiasing | the modules of `game_shaders` that run for one drawable |
| The timecycle, visual settings, water quads, light attributes, LOD lights | `crates/io/or-io/src/gta5/data/`, `crates/io/or-io/src/gta5/drawable.rs`, `crates/title/or-title/src/install/timecycle.rs` |
| GTA VI's lighting, exposure, tone, occlusion and shadow resolve by its own programs | the branch `agent/gta6-frame-light` |
| Frames with no window | `just shots`, `just self-check` |

## Feeding GTA V as the game does

Each line is an input a game program reads, what fills it today, and the row that feeds it. The formulas, tables and constants are in the [feed notes](../extra/World_Frame_Inputs_As_The_Game_Feeds_Them.md); this document names the registers and files only.

| Input | Today | Fed from | Row |
|---|---|---|---|
| `gWorld` and its products with the view, per draw | the entity's, for a world (R74d); identity, once, for one drawable | the entity's matrix and the view of the pass, in the draw's own buffer | R74d |
| Bones of a skinned entity | at rest, in the draw's own buffer, for a world (R74d); the viewport's one palette for one drawable | the draw's own buffer | R74d |
| Vertex colours and every other stream | white, dropped | the file's bytes, by the store | R74c |
| Stencil material id | the one a pass states, and nought, for a world (R74e); three ids for one drawable | the id of each kind of entity | R74e |
| Sky dome, stars and moon | run for one drawable | nothing to add: the shared frame draws them once the world is in it | R74e |
| Emissive | not drawn for a world | nothing to add: the game's programs write it in the G-buffer | R74e |
| `globalScalars`: alpha, artificial and natural ambient, emissive scale | the entity's two bytes over 255 where its archetype asks for it, for a world (R74f); ones for an entity that asks the cycle, for the emissive scale, and for one drawable | the entity's two ambient bytes, its fade, with the value that means "ask the cycle" | R74f |
| `globalFade` | the stipple of the entity's alpha, by the technique that clips, for a world (R74f); no cross-fade of drawable levels; ones for one drawable | the stipple the game picks by alpha, and the forced alpha-clip group for a fading entity; the inverse mask for a cross-fade of drawable levels | R74f |
| Interior flag, per draw | one for an entity an interior places, for a world (R74f) | the entity's place in an interior | R74f |
| Tint palette and its selector | the palette read and the row of the entity's tint value over its height, for a world (R74f) | the entity's tint value, the drawable's palette, vertex colour | R74f |
| Time | the game's clock, for a world (R74f); a constant for one drawable | `or_transport`'s clock | R74f |
| The cycle's keyframe | one weather, no region, no modifier | two weathers by the weather file's timer, the region at the camera, the modifiers | R74f |
| Wetness, wind | the wetness the weather file's rain gives (R74f); the wind read and fed to nothing | the weather file, read typed | R74f |
| Dynamic bake and its settings, level-of-detail fade distances | the visual settings' (R74f) | visual settings | R74f |
| Directional pass registers beyond direction and colour | the kind, the row of a light with no cone and the time, for a world (R74f); the falloff, the water's level and the fades unset | type, radius, water level, time, fades | R74f |
| Cascades | one tile for a drawable; four for the world, with the game's split, first scale, fade, softness and slope, and casters from out of sight (R74f); the bias constant the host's, no fog-shadow row | the game's split blend, bias rows, dither row and softness, the fog-shadow row | R74f |
| Model lights | each light a streamed model carries, on its entities, with its hours, the turn over the last minute of an hour, its cutoff and the cycle's falloff multiplier, by the game's point, spot and capsule passes (R74g); its flags, its flashing and its shadow unread, and the lights an archetype's own file gives it | each light attribute of a streamed model, with hours, fades and flags | R74g |
| LOD lights | deferred volumes by the same passes with the game's unpack constants, the ranges by category, and none where a streamed light of its number stands or by day (R74g) | deferred volumes with the game's unpack constants, ranges by category, the match against a streamed light | R74g |
| Distant light sprites, coronas | the glow of a model's light through the corona pass, by the cycle's sprite size and brightness and the settings' two scales (R74g); the sprites not fed, since no rule read states what the game writes into that pass's registers from its settings, and no glow of a far light, which states no size | GTA V's lists and settings, through the passes that exist | R74g |
| Cloud hats | the hat list and the keyframes read typed (R74h); no hat drawn | the hat list and keyframes, through their own effect | R74h |
| Fog | laid over a world's depth by the post effect's own pass, after the water and before the sky (R74h); the rays of the sun through it not drawn | the depth pass between water and sky | R74h |
| Reflection map | sky only, made on the CPU | the sky first, then the world's far levels | R74h |
| Water | the quads with their corner bytes drawn by the water effect's one-pass technique, fed the tuning file, the weather's ripples, the cycle and the install's maps (R74i); calm, with no fog pass of its own and no picture drawn for its reflection | the quads with their corner bytes through the water technique, the tuning file, the fog and refraction passes before it | R74i |
| River and pool registers | the flow registers and the time set for a world's frame, and a river, a pool and a fountain drawn by them with the sea (R74i); a river's foam not drawn | the flow registers and time | R74i |
| Tree wind | the four winds, the clamp, the shift of phase and the height over the water the game sets for a draw of a tree, from the weather's least wind (R74j); no gust, no walk of its direction | the registers the game sets for a draw of a tree, and vertex colours | R74j |
| Grass batches | one draw of every instance of a list by the game's grass program, its buffer filled with every byte of an instance (R74j); the game's cull, thinning and shrinking by a compute pass not run | the game's instanced grass programs, their instance buffers filled with every byte of an instance | R74j |
| Blended rows | the forward technique for no light, the farthest first, for a world (R74k); the plain shader's blend in the other modes | the forward technique groups, in the game's row order | R74k |
| Decals | the masks each pass states, over the G-buffer's surfaces, for a world (R74k); three kinds for one drawable | the write masks each pass states | R74k |
| Exposure | measured from a world's lit frame by the post effect's own passes, the curve and the steps among them (R74k); the luminance assumed for one drawable | the lit frame measured through the post effect's own chain, then the curve and adaptation | R74k |
| Bloom, composite, antialiasing | a world's frame mapped by the composite pass, with the bloom, the vignette and the gamma (R74k); the far blur, the sun's rays and the lens fed nought; a simple resolve for one drawable | the full composite pass | R74k |

⚠ Four of the game's rules are in no note and no file OpenRage reads: the sun's and moon's path with the choice between them, the blend of two weathers with a region, the order of modifiers, and the mapping of the fog and sky variables onto registers. The tree's own statement of them is the only one, so a frame can be right by every check here and still differ from the game. The tests of R74f hold the code to the notes, not to the game. Only a capture of the running game's constants settles the four ([ruling 4](#asked-of-the-owner)); until then each is listed in the panel's notes as unverified.

Two things the game computes on the CPU, not in a program, are stated as limits and not imitated in a shader: the water's height and ripple simulations, so water is calm at first, and procedural grass.

What stays out of reach: the tessellated variants bind hull and domain stages the graphics library lacks, and each has an ordinary twin that is drawn in its place; the bokeh blur and one radar effect bind a geometry stage that does real work, and are left out and listed (the census).

## The other titles

### GTA V Enhanced

No bake has translated an Enhanced program: the front end for its container exists and `crates/io/or-io/src/gta5/shaders/sga.rs` reads no technique or pass structure. Until [R74m](#gta-v-enhanced-r74m) an Enhanced install's world is not Shaded and says so. An Enhanced install also ships Gen8 resources; the programs are the install's, the layout is the file's.

### GTA VI

GTA VI's frame is a different frame: its own targets with a class of lighting for each pixel, placement and per-draw data in structured buffers, textures by number through a table, lighting that reads screen textures written by other passes, light in physical units. Feeding an entity is native there: the game's programs read each instance's placement from buffers the host fills, with no stage in the way. Its programs translate almost whole and almost none bind, because they stop at buffers the game fills ([what the graphics library cannot run](Unified_World_Plan.md#what-the-graphics-library-cannot-run)), so the work is feed.

The branch `agent/gta6-frame-light` (read on 2026-11-30 at `253e6afc`, not on `main`) already lights, meters, exposes and tones one GTA VI model by the game's own programs, takes each pixel's occlusion and resolves the sun's shadow by the game's compute programs, and deletes the hand-written resolve. Its steps are bound to the model's scene, to the kinds of material one model writes found by a read-back, to one shadow tile and to the sun alone; and the light from all around is hand-written there, an input the game gathers by its own programs, which is a debt in the ledger. Three rows follow from it: the steps lifted into a frame both the viewport and the world own ([R74n](#gta-vis-frame-lifted-out-of-the-models-scene-r74n)), surfaces ([R74o](#gta-vis-surfaces-by-its-own-programs-r74o)), and what a world adds ([R74p](#gta-vis-world-lit-by-its-own-programs-r74p)).

Until then the GTA VI world draws in Material.

### Red Dead Redemption 2 and a new title

A title's adapter states a render profile and a feed; the host, the store and the ledger are written once. No row here builds RDR2's.

## The order of work

GTA V Legacy is first and whole, because its programs build today and its frame exists for one drawable. Each row ends on a check that was seen to fail. [Shaded_World_Technical_Plan.md](Shaded_World_Technical_Plan.md) says how each is built: its modules, types, algorithms and tests.

| Row | What | Stands on |
|---|---|---|
| R74a | The rule held by a ledger, and the hand-written world shading deleted | nothing |
| R74b | A pack, its census, its states, and a record of the calls a frame makes | nothing |
| R74c | One store: a model as its file lays it | R74a, R74b |
| R74d | An entity drawn as the game draws it | R74c |
| R74e | The GTA V world's G-buffer and shadows by the game's programs | R74d |
| R74f | The day and each entity fed as the game feeds them | R74e |
| R74g | Lights | R74e |
| R74h | Clouds, fog and the reflection map | R74e |
| R74i | Water | R74h |
| R74j | Trees and grass | R74f |
| R74k | Forward surfaces and the post chain | R74f |
| R74l | The frame as a list a profile states | R74g to R74k, R74n |
| R74m | GTA V Enhanced | R74l |
| R74n | GTA VI's frame lifted out of the model's scene | the frame-light branch on `main` |
| R74o | GTA VI's surfaces by its own programs | R74c, R74n |
| R74p | GTA VI's world lit by its own programs | R74o |
| R74q | The ledger closes | R74m, R74p |

R74a and R74b run side by side. R74n stands on no GTA V row and starts as soon as its branch lands. R74f to R74k each own one feeder, but each adds a step to the one frame function, so they are built in lanes side by side and landed one at a time.

### The rule held by a ledger, and the hand-written world shading deleted (R74a)

- **Builds.** [The ledger](#the-ledger-that-holds-the-rule). The mode switch on both World screens: Wireframe, Solid, Material, and Shaded offered where a pack is read and refused with its reason where none is. What is left of the world's shader is its plain stages. The pick's mark and the drag's shift as an overlay pass.
- **Deletes.** The first five lines of [deleted](#deleted): the GTA V world's invented look and GTA VI's hand port, with the tests that pin them. Both worlds keep their host and draw in Material with the viewport's key light. `WorldLook` keeps its `Feed` and loses its facts, and the fake title, the kit and the tests of `or-world` that state them change with it. The reference shots of both worlds are taken again and described as Material; GTA VI's last Shaded shots go in the pull request.
- **Check.** A module added with no entry fails the ledger, and so does a new debt: both are seen failing. Each world's shots script draws the instances it drew before, by its dump. A Wireframe and a Material frame of one drawable are unchanged.
- **Must not touch.** The Shaded viewport of one drawable, of either game; the host.

### A pack, its census, its states, and a record of the calls a frame makes (R74b)

- **Builds.** A pack baked from the Legacy install on the owner's Mac and found by the tests that need one, with a recipe that bakes it, so those tests run somewhere. The census verb, which answers the questions [the technical plan](Shaded_World_Technical_Plan.md#the-census) lists. The manifest carrying each pass's render states, with `PACK_VERSION` raised. The cache keyed by game and install. A recorder that notes, at run time, each pass a frame begins and each draw with its effect and technique, which a test or a shot reads.
- **Deletes.** The one pack folder for the machine; render state set by hand where the manifest now states it, each behind a frame that does not change.
- **Check.** The recorder's list for one drawable in Shaded names the effects and techniques its materials state. A hand-set state replaced by the manifest's leaves the frame as it was, and a state deliberately flipped in the manifest changes it. A translated module staged in a commit fails the hook.
- **Measured** (2026-11-30, [the pipeline's design](Shader_Pipeline_Design.md#what-the-effects-state)). Metal's compiler takes 4,783 of the 4,829 programs naga writes for it, of 4,970 translated. A pass does not state all its state: 11,705 of the 14,876 passes state none, so most of a draw's state is the engine's own and no file's, and where a pass does state one it often differs from what the scene sets by hand, in the stencil, the blend and the depth comparison. Only the face a pass culls agrees everywhere and was taken from the manifest; the rest is a change of a frame and is left to the rows that draw by the pack.

### One store: a model as its file lays it (R74c)

- **Builds.** [The store](#one-store-a-model-as-its-file-lays-it); a material as every parameter and sampler by name, in the model's title record; the texture pool taking every map a material binds, its budget measured again over the city; [one plain shader](#the-other-modes-are-one-plain-shader) over the store; one bridge for both worlds' host. The renderer gains its edges to `or-world` and `or-world-gta5`, which point down.
- **Deletes.** The world's packed vertex; the scene's expanded buffers; the two plain shaders as two; the second bridge.
- **Check.** A drawable in Shaded draws the same frame from the store as from the expanded buffers, target by target. Over the Legacy install at the fixed cameras of R71d, every mesh drawn has each stream its effect's programs read, or is listed with the stream it lacks, and each element converted is counted with its format. A vertex colour written into a synthetic model reaches a program that outputs it.
- **Measured** (the census, 2026-11-30). 2 effects of 375 ask one vertex input as an integer and as a float, neither a material of a model; 110 more ask one at two widths, which one buffer serves.
- **As built** (2026-12-01). The store, the material, the one plain program and the pool that takes every map are built; the scene's expanded buffers and the second bridge are not gone. [The roadmap](Roadmap.md#r74c-one-store-with-a-model-as-its-file-lays-it) says where it stands and [the crate reference](../reference/Crate_Reference.md#what-the-store-holds-and-what-it-measured) what was measured: over the Legacy install, the meshes that lack a stream lack a tangent their effect's program declares, and the device holds every map of a view.

### An entity drawn as the game draws it (R74d)

- **Builds.** [The draw](#an-entity-is-drawn-as-the-game-draws-it): the per-draw buffers of a program written for each entity in each view and bound at their offsets, bones among them; draws ordered so that pipeline, then material, then page change least.
- **Check.** On a synthetic pack whose programs read their constants as the game's do: entities of one mesh land where their matrices put them, each with its own per-draw scalar in the pixel stage, in two views at once; seen failing with the offset left at the first entity's. On the baked pack: a fixed view of the city is drawn and its draws, bytes written and frame time are recorded on the owner's machine.
- **Not known.** How many draws a city view asks for after culling, and what they cost. This figure decides whether the reach of a Shaded view must be shorter than a Material one's.
- **As built** (2026-12-01). Built for a world. Only the buffers written for a draw are bound at an offset a draw sets, since a pair binds more constant buffers than a device's layout takes such bindings; the others lie at an offset their group is made with. At the six fixed cameras a frame issues 584 to 2,838 draws in the camera's view and 392 to 1,942 in the four cascades, and writes 179 kB to 548 kB for them; [the roadmap](Roadmap.md#r74d-an-entity-drawn-as-the-game-draws-it) says where it stands and [the crate reference](../reference/Crate_Reference.md#an-entity-drawn-as-the-game-draws-it-and-a-world-in-the-frame) holds the figures. The reach of a Shaded view was left as Material's.

### The GTA V world's G-buffer and shadows by the game's programs (R74e)

- **Builds.** The world's entities drawn into the G-buffer by each material's own technique, in the game's order of rows; cutout and tinted variants; the cascades cast by each material's own caster, once a cascade; the stencil id of each kind of entity; the day by the path one drawable takes. The viewport's drawable is drawn through the same store and the same draw, and keeps its own shadow of one tile, which is the studio's. [Refusals](#when-a-program-cannot-run). The World screen opens a GTA V Legacy install in Shaded, baking on first open with its progress shown.
- **Deletes.** The viewport's fallback of Shaded to Material; the scene's own draw.
- **Check.** A drawable in the viewport and the same drawable placed alone in the world fill the same G-buffer, compared before shadow and light. Over the Legacy install at the fixed cameras, the recorder names each material's effect and technique, and each refusal has its reason, with the counts recorded. A frame with the pack withheld is Material and says so. Before and after shots of the city are in the pull request.
- **Not known.** How many pipelines a city view asks for and what building them costs. They are built on a worker and a model waits for its own; a frame never blocks on the shader compiler.
- **As built** (2026-12-01). Built for the Legacy world: the G-buffer and the cascades by each material's own techniques, the states a pass states over a table the profile states, refusals by the default effect, the day by one drawable's path, and the pill. The six fixed cameras ask for 87 pipelines, which the workers built in 33.0 s in all the first time and in 1.0 s once the driver held them. The viewport's drawable was not moved to the same rule and draw, and its fallback to Material stays; an entity, not its model, waits for its pipelines; and the World screen opens in Material and offers Shaded, where this row said it opens in Shaded, so that no mode is switched under a person ([the roadmap](Roadmap.md#r74e-the-gta-v-world-g-buffer-and-shadows-by-the-programs-of-the-game)).

### The day and each entity fed as the game feeds them (R74f)

- **Builds.** The rows of [the feed table](#feeding-gta-v-as-the-game-does) marked R74f.
- **Deletes.** The fixed values each replaces.
- **Check.** One test a register: a synthetic entity with a stated byte, tint or fade yields the register the notes give, computed and not transcribed; these hold the code to the notes. A model inside its fade band covers the share of pixels its stipple states. The panel prints the list of unverified rules.
- **As built** (2026-12-01). Built for the Legacy world: the per-draw scalars from the entity's ambient bytes, the stipple with the technique that clips, the tint row with the palette read, the interior flag, the clock, the weather file read typed with the wetness it gives, the visual settings' fade bands and bake ends, the cascades' split, scale, fade, softness and slope, and casters from out of sight. Not built: the keyframe of two weathers with a region and modifiers, since a session holds one weather and no file read states where a region or a modifier applies; the ambient scales of an entity that asks the time cycle for them; and of the sun's rows the falloff, the water's level and the fades. The first Shaded shots' cast was none of the feed: the frame was shown one decoding too dark, and is now handed to egui as the bytes it holds. [The roadmap](Roadmap.md#r74f-the-day-and-each-entity-fed-as-the-game-feeds-them) says where it stands.

### Lights (R74g)

- **Builds.** Each light attribute of a streamed model as a deferred volume, with hours, the fade before a change, fade bytes and flags; LOD lights as volumes with the game's constants and ranges, dropped where a streamed light matches; distant sprites and coronas through the passes that exist, with GTA V's settings.
- **Check.** A synthetic lamp lights a wall inside its radius and not outside, at the hours its bits state. Over the install by night, the recorder shows no light drawn both as a LOD light and as a streamed one. Night shots of one junction, before and after.
- **As built** (2026-12-01). Built for the Legacy world but for the far sprites: the lights of streamed models and the far lights of the maps are drawn as volumes by the game's own point, spot and capsule passes after the sun, and the glows of the models' lights by its corona pass after what blends. [The roadmap](Roadmap.md#r74g-the-lights-of-the-gta-v-world) says where it stands and what is listed as not fed.

### Clouds, fog and the reflection map (R74h)

- **Builds.** Readers for the cloud hat list and its keyframes, and the hats through their effect; the depth fog pass in its place in the order; the reflection map drawn from the sky, then from the world's far levels.
- **Check.** The recorder shows the fog pass between water and sky, and each cloud hat a weather names drawn or listed. A reflective surface shows a far building once the map holds the world.
- **Not known.** The mapping of sky and fog variables; whether the hats' effect builds.
- **As built** (2026-12-01). The depth fog, with [R74i](Roadmap.md#r74i-water-by-the-water-effect): the pass of the post effect that reads the fog's registers is run over a world's depth in its place. The hat list and its keyframes are read typed and no hat is drawn; the reflection map is not begun, and the programs that would fill it are found in the pack. [The roadmap](Roadmap.md#r74h-clouds-fog-and-the-reflection-map) says where it stands.

### Water (R74i)

- **Builds.** The water quads, with their corner bytes, as meshes drawn by the water effect's technique; a typed reader of the tuning file; the fog pass and the composite that build the refraction target; the river and pool registers.
- **Check.** The recorder shows the sea drawn by the water effect. A river's flow register follows the clock.
- **Not known.** How calming and wave quads enter the simulation; the planar reflection phase, listed as not drawn until it is built.
- **As built** (2026-12-01). The sea and the lakes are drawn by the pass the game takes where its water covers little of the picture, which needs neither the fog pass of the water nor the picture drawn for its reflection: it reads the frame behind a sheet, how far that lies, the fog map and the map of the sky. The tuning file is read typed. A river, a pool and a fountain are drawn with the sea by the technique the game takes for them where no fog pass of the water runs first; a river's foam is not, and the game's two-pass water is not built; [the roadmap](Roadmap.md#r74i-water-by-the-water-effect) says where it stands.

### Trees and grass (R74j)

- **Builds.** The tree effects' wind registers from the weather's wind; grass batches through the game's instanced grass programs, their instance buffers filled in the game's layout.
- **Check.** A synthetic tree's vertex with a wind weight moves with the clock, and one with none stays. The recorder shows a grass batch at a fixed camera drawn by the grass effect with the count of its instances.
- **Not known.** The wind's tunable values; the layout of the two instance buffers, which the programs' reflection states the sizes of and not the meaning.
- **As built** (2026-12-01). Built for the Legacy world but for the game's compute cull of a grass list. The register this row named is not the one the game feeds a tree: its programs bend a vertex over the water by four winds the game sets for a draw, and those are fed from the weather's least wind. A grass list is one draw of every instance by the game's grass program, from a buffer of the file's own 16 bytes an instance. [The roadmap](Roadmap.md#r74j-trees-and-grass) says where it stands and what it leaves.

### Forward surfaces and the post chain (R74k)

- **Builds.** Blended, glass and decal rows by the game's forward technique groups in its order, with each pass's write masks; exposure measured through the post effect's chain with the curve and adaptation; the full composite pass.
- **Check.** The recorder shows a window drawn by the glass effect after the lit frame, and the wall behind shows through it. Exposure settles on a bright and on a dark view at different values, and holds still once settled.
- **Not known.** The rule that picks between the forward groups by the number of lights.
- **As built** (2026-12-01). Built for the Legacy world: decals over the G-buffer with each pass's masks, what blends over the lit frame by the forward technique for no light, a parent that gives way to its children once they are whole, an exposure measured from the lit frame by the post effect's own passes, and the frame mapped by the game's composite pass. [The roadmap](Roadmap.md#r74k-forward-surfaces-and-the-post-chain) says where it stands and what it leaves.

### The frame as a list a profile states (R74l)

- **Builds.** The profile in the contract and in the fake title; GTA V Legacy's frame and GTA VI's restated as targets and steps.
- **Deletes.** `render_deferred`; the source-reading frame test, replaced by one held to the recorder.
- **Check.** The recorder's list for a frame drawn from the profile equals the function's, for a drawable and for the GTA V world, before the function is deleted.

### GTA V Enhanced (R74m)

- **Builds.** A reader of the technique and pass structure of Enhanced's container; a bake over the Rust front end into a pack of the same manifest; Enhanced's profile.
- **Check.** The share of Enhanced's programs that lower, and that each backend takes, is recorded. Over the Enhanced install the world draws in Shaded through its own programs, and what does not is listed.
- **Not known.** Everything measured: no Enhanced program has been translated.

### GTA VI's frame lifted out of the model's scene (R74n)

- **Builds.** The lighting, occlusion, shadow-resolve, exposure and tone steps of the frame-light branch as a frame that takes targets, a depth and a view, owned by the model's scene today and by a world later; the kinds of material built ahead, with no read-back in the frame.
- **Check.** The reference models' shots before and after the lift are the same pictures. The ledger holds the hand-written light from all around as a debt naming the game's gather programs.
- **Not known.** Whether every step is free of the model's own state; the branch still moves.

### GTA VI's surfaces by its own programs (R74o)

- **Builds.** GTA VI's opaque and alpha-clip mesh passes over the store's entities, with the world-matrix buffer and the object, draw and instance records filled by the host; materials through the game's material buffer and its table of textures; the buffer fitting Metal needs.
- **Check.** A model drawn alone in the viewport and placed alone in the world fill the same targets. Each material of a map is drawn by its own program or listed with its reason, on Metal among the backends.
- **Not known.** The contents of the three records; how a fade reaches an opaque program; the engine's default states; the terrain's virtual texture, without which the four-layer terrain is listed as not drawn; what the lowered mesh programs cost over a world.

### GTA VI's world lit by its own programs (R74p)

- **Builds.** On the lifted frame: every kind of material a world writes; local lights in the game's lights buffer; four cascades in the cascade constants; then the sky's, clouds', fog's, water's and post chain's own programs, each as its inputs are named. The GTA VI world opens in Shaded.
- **Check.** The recorder's list for a GTA VI frame names no GTA V effect. Each pass not yet fed is listed in the panel. Shots beside the last hand-written ones that R74a kept.
- **Not known.** Most of it: bindings known by hash alone, unnamed offsets of the frame record, the gather programs behind the light from all around, the temporal program. This row is split when R74o closes.

### The ledger closes (R74q)

- **Builds.** The documents brought to the tree: [Viewport_Shading_Modes.md](../features/Viewport_Shading_Modes.md), the two World viewer documents, the crate reference.
- **Deletes.** The debt kind from the ledger's code.
- **Check.** The ledger holds overlays, other modes, host utilities and the studio only.

## Risks

- **Draws.** A city view drawn one draw an entity a view may be too slow at the reach Material has. R74d measures it before R74e stands on it; the answers are the host's (culling, level of detail, a shorter reach in Shaded), and beyond them a decision for the owner.
- **Memory and compile time.** Every map of every material, and a pipeline for each effect, technique and layout, are more than the world loads today; R74c and R74e each measure.
- **The picture gets worse before it gets better.** After R74a both worlds are plain Material, GTA VI's for a long while. That is the rule's price, ruled by the owner, and is said on the screen.
- **Right by every check and still not the game.** The four unverified rules; a capture settles them.
- **GTA VI stalls on what only the game fills.** R74p lists each binding it cannot name; a pass left out is the outcome the rule prefers to an imitation.
- **Other lanes.** The frame-light branch is being worked on now; R74a to R74k do not touch its files, and R74n waits for it to land.

## Rulings

### Given by the owner on 2026-11-30

- The World switches between Wireframe, Solid, Material and Shaded as a drawable's viewport does, the first three drawn by OpenRage's own shaders.
- GTA VI's hand-written world shading is deleted now, and no mode stands in for it.
- The game's programs are fed and not altered: an entity is drawn with the game's ordinary technique and its own buffers, one draw an entity.

### Asked of the owner

Each has a default the rows take until answered.

1. **Overlays stay OpenRage's own code**, drawn after the game's frame. Default: yes.
2. **A material whose program refuses** is drawn by the game's default effect, marked on the screen and listed. Default: yes; the alternative is not to draw it.
3. **A pass that cannot be fed yet is left out and listed**, never imitated: no clouds until the hats run, calm water. Default: yes.
4. **A capture of the running game** (its constants at a few hours and weathers, from a Windows machine) would settle the four unverified rules. Default: none is asked for, and the rules stay listed as unverified.
5. **The hand-written light from all around** of the frame-light branch is a debt, kept until the game's gather programs run, because a model lit with none of it is black where the sun does not reach. Default: kept as a debt; the alternative is to leave that light out.
6. **R71e, R71f, R71g and R71h** are restated by R74's rows and closed as replaced. Default: yes.

## Sources

- The three inventories of 2026-11-30 at `ca212792`, read-only; their private half is the local [feed notes](../extra/World_Frame_Inputs_As_The_Game_Feeds_Them.md).
- The independent review of this plan and the census of the Legacy install's effect files, both of 2026-11-30.
- [Unified_World_Plan.md](Unified_World_Plan.md) for the core, the adapters and the render profile; [Shader_Pipeline_Design.md](Shader_Pipeline_Design.md) for the translation pipeline and its measures.
