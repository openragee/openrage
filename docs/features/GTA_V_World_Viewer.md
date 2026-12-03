# GTA V World Viewer

The World screen flies a free camera through the world of a GTA V install, Legacy or Enhanced, as
its maps stream in, drawn in the viewport's plain modes. It reads the install and writes nothing
into it. What it does not draw yet is listed at the end.

## Opening it

The World screen shows the world of the **active install**. Make a GTA V install the active one
(Settings ▸ Games, or the game switcher of the status bar), wait for its keys to be read, and
choose **World** on the rail. With no active game, or one no world is opened for, the screen shows
the GTA VI folder's world as it did ([GTA_VI_World_Viewer.md](GTA_VI_World_Viewer.md)). Making
another install the active one ends the world held and opens the other.

The first visit reads every archive of the install into an index, which takes several minutes;
the view says how far it is. The index is kept in the configuration folder under `worlds/gta5`,
one file a world, so a later visit opens at once and reads again only an archive whose size or
time changed. A folder that is no install says why it did not open, with **Settings ▸ Games…**.

The view is flown as GTA VI's is: drag to look, W A S D or Z Q S D to move, E and C up and down,
Shift faster, and the wheel sets the speed. The corner says what is still loading. [The keys](#the-keys)
says when the view takes a key and which of them are commands.

## The modes

The pills at the top right of the view are those of a drawable's viewport
([the World screens](Viewport_Shading_Modes.md#the-world-screens)): **Wireframe**, **Solid** and
**Material** draw the world, and it opens in Material. **Shaded** draws the Legacy game's world
by the game's own shaders ([Shaded](#shaded)): its pill is offered once a pack of them is read,
and until then it is disabled and its tooltip says how far the bake is. For the Enhanced game it
is disabled and says that no Enhanced program is translated yet. Wireframe is disabled on a
device that draws no triangle as lines. The mode is not kept from one run to the next, and no
mode is switched under a person: a world opened before its pack is ready stays in Material
until Shaded is clicked
(`shaded_is_offered_for_the_legacy_world_once_a_pack_is_read_and_refused_with_its_reason_until_then`,
`a_fed_frame_is_drawn_in_the_plain_mode_chosen_for_a_world_and_in_shaded_only_where_offered_with_a_pack`).

## Shaded

In Shaded the Legacy world is drawn by the game's own compiled shader programs, translated from
the install and fed, never altered
([the plan](../direction/Shaded_World_Plan.md)). No shader of OpenRage's decides a pixel of it.

**The pack.** The programs are translated once from the install into a pack kept beside
OpenRage's configuration, a pack an install. The editor bakes it by itself the first time it
opens an install with none, in the background, and the command **Bake game shaders** (**Re-bake
game shaders** once there is one) bakes it again; the menu bar and the Shaded pill's tooltip say
how far it is. `OPENRAGE_GAME_PACK` names a pack baked
elsewhere, which is read and never baked over, and `just game-pack` bakes one for the tests
([the recipe](../guides/Development_Workflow.md#the-pack-of-the-games-shaders-for-tests)).

**What is drawn.**

- **Each mesh of each entity by one draw of its own material's technique**: the G-buffer
  technique for the opaque draw buckets and the one that clips for the cutout bucket, the skinned
  twins for a skinned mesh, with every parameter and every map its file states bound by name
  and its vertices read as the file lays them
  (`a_draw_takes_the_technique_of_its_bucket_in_each_step`). Before each draw the buffers the
  game sets for a draw are written for that entity and that view
  (`entities_of_one_mesh_land_at_their_own_place_with_their_own_scalar_in_two_views_at_once`).
- **The sun's shadow** in four cascades about what the camera sees, each entity cast by its own
  material's caster and by the one that reads its map where its coverage is cut
  (`an_entity_of_a_world_shadows_another_below_it_by_its_own_caster_in_the_cascades`). The split
  runs from half a metre to 256 m at a multiplier of one, which is what the cycle gave at noon;
  the first cascade is scaled as the cycle says; the shadow is whole to half its reach and let go
  towards the last tile's edge; and its edge is as soft as the cycle says
  (`the_cascades_are_fed_the_split_the_first_scale_the_fade_and_the_softness_the_notes_give`).
  What stands out of the camera's sight and casts into a cascade's tile is cast too, so a tower
  behind the camera shades the street ahead
  (`an_entity_out_of_the_cameras_sight_is_cast_into_the_cascades_and_drawn_in_no_view_of_the_camera`).
- **Each entity with what the game sets for it** before its draw, beside its matrices
  (`an_entity_inside_its_fade_band_covers_the_share_of_pixels_its_stipple_states_and_takes_the_ambient_its_bytes_scale`,
  `a_draw_writes_an_entitys_scalars_stipple_interior_flag_tint_row_and_scale_over_the_frames`):
  - **Its ambient light.** The two bytes of its placement scale the natural and the artificial
    ambient light it takes, each over 255, where its archetype has the bit that asks for it. A
    natural byte of 255 hands both over to the time cycle at the entity's place; that rule is the
    game's code and no file's, so such an entity is drawn at one and counted in the panel.
  - **Its fade.** An entity inside the band past its distance keeps a quarter, a half or three
    quarters of its pixels, in a pattern of two by two the game picks by its alpha, and is drawn
    by the technique that clips. The band of each level is the one the install's visual settings
    state. A parent with all its children found stays whole while they fade in and gives way over
    the 20 m nearer than where they are whole, so one of the two is whole at every distance: the
    game's pattern for a half lies inside its pattern for three quarters, and two that faded at
    once would leave a pixel in four bare
    (`a_parent_stays_whole_while_its_children_fade_in_and_fades_out_once_they_are_whole`).
  - **Its tint.** A material that binds a tint palette is tinted by the row its entity's tint
    value picks, the column being the blue of each vertex's colour. A palette is stored blue
    first, uncompressed, and is read so.
  - **Its interior flag**, for an entity an interior places, and **its scale**, which a tree's
    programs take out of its matrix.
- **Decals**, laid over the surfaces of the G-buffer once every one of them is in, each by its
  own effect's technique of the G-buffer: tested against the depth the surfaces left and writing
  none, every target blended by the decal's alpha, and of each target the channels its pass's
  masks name. A dirt decal therefore changes a wall's colour and leaves its normal alone, and a
  decal of a normal alone the reverse. 34 effects of the Legacy install state the blend and the
  four masks; a material of another effect that a file puts in the decal bucket takes the masks
  GTA V's profile states for that step
  (`a_decal_over_a_wall_changes_the_targets_its_pass_writes_where_its_alpha_covers_and_no_other`).
- **What blends**, drawn over the lit frame the farthest first: glass, cables, and what glows
  and blends or is added. Each is drawn by its effect's forward technique that lights itself,
  the one for a surface no light of a model reaches, and where an effect has none by its plain
  one. It is blended as its pass states (a surface that is added states so) and, where the pass
  states nothing, by its alpha; an entity that fades is blended by its alpha there and keeps
  every pixel. Its programs are fed the cascades of the sun's shadow and their map, the map of
  what is reflected with the number of its levels, and the size of the screen
  (`a_window_is_drawn_by_its_glass_effect_after_the_lit_frame_and_the_wall_behind_shows_through_it`,
  `what_blends_is_blended_as_its_pass_states_and_by_its_entitys_alpha`,
  `what_blends_reads_the_suns_shadow_of_the_cascades_for_itself`). No glass effect of the
  Legacy pack reads a copy of the frame behind it. An opaque surface that glows needs no pass of
  its own: its program of the G-buffer writes how much
  (`a_surface_that_glows_writes_how_much_into_the_gbuffer_by_its_own_program`).
- **The lights.** Each light a model on the device carries is a light on each entity that draws
  it, where its bone stands at rest: on through the hours its bits state, turning over the last
  minute of an hour, cut off over the ten metres before the distance it states (a thousand
  metres where it states none), reaching its falloff times what the time cycle scales a light
  out of doors by, and as faded as its entity
  (`a_lamp_on_an_entity_is_lit_at_its_hours_where_its_entity_stands_and_a_far_light_of_its_number_gives_way`).
  The far lights of the maps the view stands on are lights too, their bytes read as the game
  counts them, each drawn within the range of its map's category and from seven in the evening
  to seven in the morning alone; a far light gives way to the light of a streamed model that
  has its number, so that no lamp is lit twice
  (`by_night_no_far_light_is_lit_where_a_light_of_a_streamed_model_stands_at_fixed_cameras`).
  Each is drawn by the game's own pass for a light of its shape, a point, a cone or a segment,
  in the pass that lights the frame, after the sun
  (`a_lamp_of_a_world_lights_a_wall_within_its_reach_by_the_games_own_pass_and_nothing_past_it`),
  and the glow about a model's light by the game's corona pass after what blends. A frame draws
  the nearest 1,024 lights its view can show, and the panel counts each kind.
- **The day** of the session's hour and weather from the install's timecycle, as one drawable's
  is worked out: the sun, the ambient light, the sky's dome with the sun and the moon, the fog's
  registers, the exposure and the tone, the bloom and the anti-aliasing, each by the game's own
  program (`a_worlds_day_under_a_weather_by_its_name_is_the_day_one_drawable_has_under_that_weather`).
  The **Hour** slider and the **Weather** list therefore change the light in Shaded.
- **Render state** as each pass states it, and for what a pass does not state, the states GTA V's
  profile gives the step. A terrain's and a tree's passes write their own stencil material.

**What is listed, and not imitated.** The panel's **Shaded** section says how many meshes are
drawn by their own shader, how many by the game's default shader and how many are not drawn,
with each reason, and how many shaders are still being built.

- **A material whose pass cannot be picked or built** is drawn by the game's `default` effect,
  fed its own maps and parameters by name, and listed with the reason; where even that cannot be
  built it is not drawn, and listed. **Mark what its own shader does not draw** lays a magenta
  tint over those meshes, after the frame
  (`a_material_whose_pass_cannot_be_picked_is_drawn_by_the_default_effect_and_listed_or_not_drawn_and_listed`).
- **What blends by a copy of the frame is not drawn**, and is counted. A mirror's programs read
  its own view of the world, which no pass draws: the default effect draws it, and it is listed
  with that reason.
- **What blends takes the day's fog by its own programs**, from the registers the pass over
  depth reads: a far pane of glass loses the share of itself to the fog that the wall beside it
  loses, and lost in the fog both are its colour
  (`a_far_pane_of_glass_is_fogged_as_the_wall_beside_it_is`).
- **What blends is not fed** the fog's rays or the lights of a model: its programs read nought
  for them, and `FORWARD_NOT_FED` in `crates/runtime/or-renderer/src/world/fed.rs` lists each
  variable with what is read in its place
  (`every_variable_a_forward_program_reads_of_the_engine_is_fed_or_listed`).
- **Far tree cards are left out**, in the camera's view and in the cascades. Their materials
  state an alpha reference of nought, so the technique that clips cuts only a texel of no alpha,
  and a card's small levels have none: drawn, each is a rectangle over its hill. The game cuts
  them by the coverage of a multisampled frame or, with no multisampling, by its sub-sampled
  alpha and a pass after it; the frame here has neither, so a material of a far tree effect that
  states no alpha to cut under is not drawn (`left_out` in
  `crates/domain/or-world-gta5/src/map/profile.rs`,
  `a_far_tree_card_that_states_no_alpha_to_cut_under_is_left_out_of_the_frame_and_listed`), and
  the panel counts them. The far hills are bare of trees until one of the two is built.
- **The sea and the lakes** are drawn by the game's water effect: each quad of the level's water
  file as a sheet at its height with the opacity of its corners, by the pass the game draws a flat
  sheet with in one go, after the lit frame and before the fog and the sky
  (`the_sea_of_a_world_is_drawn_by_the_water_effect_after_the_light_and_before_the_fog_and_the_sky`).
  The pass reads a copy of the lit frame behind the sheet, how far that lies, the water's fog
  map, which tints it place by place, and the map of the sky. Its registers are what the
  install's water tuning file, the ripples of its weather and the time cycle state
  (`the_registers_of_the_water_are_what_the_tuning_the_weather_and_the_cycle_state`), and its
  maps are the install's own. Sheets are culled to the view and to 6,000 m. The panel says how
  many of the sheets are drawn.
- **A river, a pool and a fountain** are meshes of a map with water shaders of their own, and are
  drawn in the pass of the sea, after its sheets, by the technique the game takes for them where
  no fog pass of the water runs first: one for a river and a fountain, another for a pool and
  shallow water (`WATER_TECHNIQUES` in `crates/domain/or-world-gta5/src/map/profile.rs`). Each reads
  the registers the sea reads, the copy of the lit frame and how far that lies, the map of the
  sky, the sun's shadow and the sea's maps that stand still, and a river the two times its flow
  map is read at, which follow the clock
  (`a_river_and_a_pool_are_drawn_by_their_own_technique_with_the_sea_and_a_river_flows_with_the_clock`).
  A river's foam reads what the fog pass of the water leaves, which no pass draws: it is not
  drawn, and is listed with that reason.
- **Stated limits of the water.** It lies calm: the game moves the water's height and its
  ripples outside its shaders, and neither is imitated, so the pass is given the ripple maps
  that stand still. It reflects the map of the sky: the picture of the world the game draws for
  its reflection is not drawn, and the pass that needs it, which the game takes where water
  covers much of the picture, is not the one run. A river's ripples are the game's moving ones:
  it is given the map that stands still. The sea past the level's quads is not drawn, nor is an
  island pack's own water.
- **Not fed to the water**: the foam and the wet the game's simulation lays, the wind on its
  ripples beyond the least its weather states, and the rays of the sun through the fog.
- **The day's fog is laid over depth** by the post effect's own pass for it, between the water
  and the sky, fed the fog registers of the day; a drawable alone in the viewport has none.
- **Not fed to the lights**, each listed in the panel: what a light's flags state (indoors or
  out, a glow alone, a plane that cuts it), its flashing, its shadow, and the lights an
  archetype's own file gives it; the glow of a far light, which states how bright it is and no
  size; and the far lights seen from afar as sprites, since no rule read states what the game
  writes into that pass's registers from its settings. No light lights what blends.
  **Unverified**: what the colour bytes of a far light count in, that a far light's reach is
  scaled as a model's is out of doors, how wide a glow is drawn for its stated size, and how the
  depth is read about it.
- **A pipeline is built on a worker**, and an entity one of whose meshes waits for its own is
  left out whole until it has come; a frame never waits for the device's shader compiler
  (`a_frame_does_not_wait_for_a_pipeline_and_an_entity_is_drawn_once_its_own_is_built`).
- **With no pack the frame is Material**, and the section says so; so is the Enhanced game's.
- **The clock.** The timer the game's programs read is a turn a second of the game's clock, and
  the light pass is told the time its water's shimmer moves by
  (`a_frame_fed_the_clock_states_the_timer_and_the_suns_rows_and_a_drawable_alone_keeps_its_own`).
  A drawable alone in the viewport is fed no clock.
- **How wet the world is** is the rain of its weather, as the install's weather file states it,
  times one and a half and at most one
  (`a_world_held_under_a_weather_is_as_wet_as_its_rain_times_one_and_a_half_at_most_one`).
- **Trees in the wind.** A tree is bent by the wind of the session's weather: the least wind the
  weather file states for it, of the 12 m/s of the game's strongest, times the time cycle's
  multiplier, handed to each tree as the four winds, the clamp and the shift of phase the game
  sets for a draw of a tree, with how far over the water each vertex stands. Not fed: gusts, the
  walk of the wind's direction and strength, and what a car or a foot stirs, which the game
  works out outside its shaders; the panel says so.
- **Grass lists.** A grass list of a map is one draw of each mesh of its model by the game's own
  instanced grass shader, every tuft read from the list's own 16 bytes an instance (its place,
  the ground's normal, its colour, scale and shade), turned and sized as the game turns and
  sizes it, and leant by the wind. The panel counts the draws and the tufts. Not fed: the game
  culls, thins and shrinks a list's tufts with distance by a compute pass that is not run, so
  every tuft of a list in range is drawn at its own size. **A stated limit**: the grass the game
  scatters over the ground at run time is not drawn.
- **Exposure and the pass that maps the frame.** A world's exposure is measured from its lit
  frame by the game's own passes (the frame taken down to a texel of its luminance, then the
  exposure by the curve of the visual settings, a step a frame towards it), and its frame is
  mapped to the screen by the game's composite pass, which adds the bloom and the vignette the
  day states. Fed nought, at which each does nothing: the blur of what lies far, the rays of the
  sun and what the lens leaves on the picture. A drawable alone in the viewport keeps the
  exposure worked out for its light.
- **Not drawn in the sky**: the cloud hats, whose list and keyframes are read and whose layers
  no pass draws yet. What a surface reflects is the sky alone.
- **Not fed yet**, and drawn with the values one model alone is given: the ambient scales of an
  entity that asks the time cycle for them, and of the sun's rows in the light pass its falloff,
  the water's level and its four fades. One weather is read with no region and no modifier: a
  session holds one weather, and the rule that picks a region at a place is not read. The panel
  says so.
- **Unverified.** Four of the game's rules are in no note and no file OpenRage reads, so the
  tree's own statement of each stands and the panel lists them in its warning colour: the path
  of the sun and the moon, the blend of two weathers with a region, the order of modifiers, and
  how the fog and sky variables are mapped onto registers. A frame can be right by every check
  here and still differ from the game in these. A fifth is listed with them: which of its
  forward techniques the game picks by the number of lights that reach a surface. Of the trees
  and the grass two more: which way each of the eight turns the tufts share runs about the
  upright, and the height of the water under a tree, taken from the level's water file where
  the game asks a map of its own.

**How the frame reaches the screen.** The game's last program writes what a screen shows,
encoded for it already. egui takes a texel of a texture it is handed for the bytes it holds, so
a frame the game's programs drew is handed to it through the view of the target that does not
decode; through the target's own view it was decoded once more, and a pixel the program wrote as
213 was seen as 170, the whole frame dark, hard and yellow
(`a_shaded_frame_of_the_games_programs_is_seen_as_the_bytes_their_last_program_wrote`,
`a_drawable_in_shaded_is_seen_as_the_bytes_the_games_last_program_wrote`). ⚠ A frame of
OpenRage's own shaders, in the other modes, is handed to egui as it always was.

⚠ The states of a step where a pass states none are OpenRage's reading and not the game's
(no face is culled, and the nearer surface wins or ties). Of what holds a caster back from
shading itself, the slope is the game's and the constant is OpenRage's, since the game's is a
share of each cascade's own depth and the tiles here share one depth.

What a city view asks of the device, by stop, is in
[the crate reference](../reference/Crate_Reference.md#an-entity-drawn-as-the-game-draws-it-and-a-world-in-the-frame).

## Selecting a thing

A click in the view that is no drag selects the entity drawn under it, and the view marks it with
a warm tint drawn over it, so that it is told from the rest. **Escape**, while the view takes the keys, lets
it go ([the keys](#the-keys)); so does a click on the sky or on anything the world does not draw,
and the panel then says that nothing stands under the click. One thing is selected at a time.

The **Selection** section of the panel says what it is: its archetype by name where the install
holds a model file called by it, and by its hash; its position, rotation and scale; its level of
detail; its map file by the path inside the install's archives, and its place among that file's
entities; and, for a thing a far model stands for, that far model with its own file and place.
⚠ Where a second entity places the same model at the same place, the section says so with that
entity's address, and both are marked, since nothing on screen tells them apart. A pack's copy of
a map is no such second entity: one copy of a map streams ([what streams](#what-streams)).

| Button | What it does |
|---|---|
| Copy position | copies the position as the Lua script form writes one, `vector3(x, y, z)` |
| Copy address | copies the map file's path, the entity's place and its guid, in the words `openrage-cli world find` prints a placement by and `maps edit-game` takes as `--map` and `--entity` |
| Go to it | moves the camera to look at it the way it looks now, far enough to see the whole of it |

An entity of an interior is named through the instance that places the interior: the address is
the instance's, then `interior entity` and its place among the interior's own. ⚠ No verb takes
that form yet.

The click is answered on the session's thread, against the triangles of the level of detail
each model is drawn at, so a click through a gap between the meshes of a model selects what
stands behind. ⚠ A triangle is met whatever its texture cuts away, so a click on the clear part
of a leaf or a fence card selects that leaf or fence. ⚠ A thing whose model is not on the device
yet is not drawn, and is not selected. An instance of a grass list has no address, so a click
passes through a blade and selects what stands behind it, which is mostly the ground under it
(`a_ray_passes_through_an_instance_the_world_names_none_for_and_meets_what_stands_behind`).

## Moving and deleting a thing

With a project open, the Selection section moves what is selected and deletes it, and a
[manipulator](#the-manipulator) in the view does the same by a drag. The change goes into the
project's maps and never into the game's files.

| Control | What it does |
|---|---|
| Tool | Move, Turn or Scale: what a drag of the manipulator changes |
| Position | three numbers, in metres. Enter, or the end of a drag on a number, stands the object there with the turn and the scales its map file states |
| Turn | three numbers, in degrees about X, Y and Z. Enter, or the end of a drag, turns it so, with the scales its map file states |
| Scale | two numbers, across (X and Y, which a map file states as one) and up, where 1 is the model's own size. Enter, or the end of a drag, scales it so, where it stands and turned as its map file states |
| Delete | takes the object out of its map, with each far model that stood for it alone; a far model that still stands for another object stays and counts one fewer. Edit ▸ Delete and its key do the same while the World view or its panel is the panel last clicked |

Several of Position, Turn and Scale typed before one Enter are applied together, as one step of
Undo that holds each of them
(`a_place_and_a_scale_typed_before_one_enter_are_one_step_of_undo_that_holds_both`).

- **The first change of a map imports it.** The game's map file becomes a source of the project's
  first maps content, which keeps the game's file as its base, and a toast names the map. The
  import is written at once and is a step of the project's History, which Undo import takes back.
- **A change is one step of Undo.** On the World screen the keys of Edit ▸ Undo and Redo reach
  the same stack as the Map screen's, also while the view holds the keyboard for the keys that
  fly, and a toast says what was moved or deleted, with how many objects a deletion took. The view draws the change at once, and what the Map screen does to the
  same map shows in the view too.
- **It is written when the project is saved.** Until then the source holds the game's file, and
  Problems says the source has unsaved changes. Once saved, `openrage-cli maps changes` lists
  that move or that deletion against the game's file.
- **A selection the map changed under is refused.** Where another entity now stands at the
  selected one's place in its file, nothing is changed and a toast asks for the object to be
  clicked again; the selection is let go when an Undo or a Redo removes what it named.

A world opened while a project is open draws the project's maps: each source of its first maps
content that cooks to a map the install loads, in place of the game's, and each that cooks to a
map of the project's own, where its entities stand ([the project's own maps](#the-projects-own-maps)).
⚠ Every source is read on the frame the world opens, which a large project will feel.

With no project open the controls are greyed, a line says a project is needed, and **New
project…** and **Open project…** start one. A project with no maps content of its own says so.

⚠ Undo of a first change puts the object back and leaves the map in the project, holding the
game's file again. ⚠ A map file that is not the copy the install loads is refused by name. ⚠ Where
two map files place the same object and both stream, a change is made to the one the Selection
names first, and the other still draws the object at its old place: at the street camera of the
shots script a palm moved ten metres up still stands where it stood, drawn by the base game's
copy of the heist pack's map, and is gone only once both are deleted
([what it does not do yet](#what-it-does-not-do-yet)). ⚠ An object
inside an interior is refused: its interior's type file places it. ⚠ What the object collides
with stays where it was, since its collision is in another file.

## Adding and copying a thing

With a project open, the Selection section adds an object of a model of the game, and copies the
one selected.

| Control | What it does |
|---|---|
| Add | a model's name, answered from the game's models as it is typed: the nearest are listed under the field, the arrows choose among them, and Enter, or a click on one, adds it. A model no file of the game names is given by its hash, as `0x` and eight digits |
| Duplicate, or its key in the view (Ctrl+D) | puts a copy of the selected object one metre along X from it, turned and scaled as it is |

- **Where it stands.** An added object stands where the middle of the view meets what the world
  draws; where it meets nothing, on the ground under the point ten metres ahead of the camera;
  and where the world answers no ground there, at that point
  (`a_probe_that_meets_nothing_drawn_comes_to_the_ground_under_the_point_ahead_else_to_that_point`,
  on the fake title, whose ground is a plane). It stands upright at the model's
  own size.
- **It is selected at once**, with the manipulator on it, and is then moved, turned, scaled,
  copied and deleted as any object is.
- **It is drawn as one the game places**: by the model its archetype names, whose textures are
  found through that archetype's texture dictionary
  (`an_added_object_is_drawn_by_the_model_its_archetype_names_as_one_the_game_places_is`). ⚠ A
  prop of dark painted metal reads near black, as the game's own of that kind do: its colour map
  is that dark (the smallest level of the bench the shots add is about an eighth of white), and
  the plain modes draw no specular light over it.
- **One step of Undo**, drawn at once and written when the project is saved, as a move is.
- **It goes into a map of the project's own**, the source called by the project file's name and
  `_added` (`city_added.metadata.src` for `city.openrage-proj`), made empty at the first add and
  used after. Where the install loads a map of that name, the name takes `_2` to `_9`. ⚠ The
  map is made on disk at the first add, as an import is, and is a step of the project's History;
  the objects in it are held until the save.
- **Its map states what the game needs to stream it.** The map is made stating objects of the
  highest detail, and after each add, copy or move in it the extents it states are grown to hold
  every object by the box and the distance the game's type file states of its model.
- **A build for a FiveM server ships it**: the map file is streamed by a resource whose manifest
  declares it a map (`an_object_added_to_the_projects_own_map_ships_in_a_build_for_a_fivem_server`,
  which builds the resource and reads the object back out of the shipped file, with no game run).

⚠ A model no type file of the game declares is refused, since the world has nothing to draw it
with, and so is an interior. ⚠ A copy is a copy of the whole record only where the selected
object's map is a source of the project and the object stands at the highest detail with no far
model: a copy of an object of a game map the project has not imported is a new object of the same
model, turn and scale, and states no distance, flag or tint of the original
(`a_copy_of_an_object_of_a_game_map_is_a_new_one_of_its_model_turn_and_scale_with_nothing_imported`).
⚠ A new object takes
one more than the largest guid of its map, so an object added after the last one was deleted
takes the deleted one's guid; nothing in the project's own map names an entity by its guid alone
(an edit holds the place, the guid and the model together, and Undo names a place;
`an_add_is_refused_outside_a_map_of_the_projects_own_and_a_guid_given_again_is_stated_once`), and
whether a game cares is not known here. ⚠ Nothing is checked against what stands there: an object can be
added inside another.

Undo of a deletion in the map of added objects puts the object back, with or without a metadata
schema snapshot installed, which the app installs at the first metadata document it opens: the
record a deletion keeps of an object built in the project is laid out as this tree declares the
class of an entity, which is how a map made from nothing lays it out, and never as a snapshot
declares it (`an_object_taken_out_of_the_projects_own_map_is_put_back_by_the_inverse_and_written`,
run in both suites, and
`with_a_schema_snapshot_installed_an_undo_puts_a_deleted_added_object_back_and_the_project_saves_it`).
A record that does hold a member the map's class lacks is refused whole and leaves the map as it
stood
(`an_inverse_whose_record_the_projects_own_map_cannot_hold_is_refused_whole_and_the_deletions_own_puts_the_object_back`).

### The project's own maps

A source of the project that cooks to a map the install does not load is a map of the project's
own. The world streams it by the extents its file states, as it streams a map of the game, and a
click names its entity by the word `project`, the source's path in the maps content, and the
entity's place and guid: `project  city_added.metadata.src  entity 0  guid 1`. Such a map can be
one the Map screen made or one that came in from a file; an entity of it is moved and deleted as
one of a game map is, with nothing imported.

⚠ A source that cooks to a map by the name of one the install loads is no map of the project's
own: it stands in that map's place, entity for entity, as the copy a first change imports does.
That is what a server does with a resource that streams a file of a game map's name
([In_Game_Acceptance.md](../guides/In_Game_Acceptance.md)); what a story pack does with one is
not stated by any document here. ⚠ An interior a map of the project's own places is not drawn.
⚠ A parent map that is itself a map of the project's own is not followed: a far model in one
does not give way to its children in another.

## The manipulator

With a project open that can take a change, the selected object carries a manipulator in the
view, drawn over the frame in colours of its own: red, green and
blue for X, Y and Z, and yellow under the pointer.

| Tool | Key | Handles | A drag |
|---|---|---|---|
| Move | 2 | three arrows along the world's axes, and three squares between them | moves it along that axis, or in that plane |
| Turn | 3 | three rings about the object's own axes | turns it about that axis |
| Scale | 4 | three arrows with a square tip along the object's own axes, and its centre | X or Y scales across, Z scales up, the centre scales both |

- **A drag that starts on a handle is the manipulator's**, and any other drag looks around as
  before. A click on a handle selects nothing else.
- **The object is drawn where the drag holds it** while the button is down, and nothing is
  changed until it is let go: letting go applies one change, which is one step of Undo, as a
  number typed in the Selection section is. A drag that ends where it began applies nothing.
- **Escape gives a drag up** with nothing applied and keeps the selection; the rest of that press
  neither drags nor looks around.
- **Each tool changes its own part.** A move keeps the turn and the scales the map file states, a
  turn keeps its place and its scales, and a scale keeps its place and its turn.
- The keys of the tools are commands, bound by where a key sits on the keyboard
  ([the keys](#the-keys)), and the Tool row of the Selection section chooses the same.
- **A drag whose release the view did not see is given up**: where another screen was drawn when
  the button came up, nothing is applied and the next pointer carries nothing.

⚠ Nothing snaps: there is no grid, no step of
a turn and no drop to the ground. ⚠ A twin a second map file places is not drawn with the drag,
and stays where it stood after it ([moving and deleting a thing](#moving-and-deleting-a-thing)).

## The keys

The view takes a key while it holds the keyboard, which a click or a drag in it gives it, or while
the pointer is over it and nothing else holds the keyboard. A field that holds the keyboard (Go
to, Add, Position, Turn, Scale) takes its own keys: a letter typed there flies no camera and
chooses no tool
(`a_letter_typed_into_the_add_field_is_the_fields_and_flies_the_camera_only_once_no_field_holds_the_keyboard`).
The wheel sets the speed whenever the pointer is over the view.

| Command | Key | Where it is listed |
|---|---|---|
| Move tool, Turn tool, Scale tool | 2, 3, 4, by where the key sits | Settings ▸ Keyboard shortcuts, under World |
| Duplicate the selected object | Ctrl+D | the same |
| Select nothing in the World view | Escape | the same |
| Delete… | Delete | Edit; it deletes the selected object while the view holds the keyboard, and while the World view or its panel is the panel last clicked |
| Undo, Redo | Ctrl+Z, and Ctrl+Shift+Z or Ctrl+Y | Edit; they reach the maps' stack on this screen |

Each is bound again in Settings as any command is, in every preset of keys, and the hints of the
panel name the key in use
(`a_tool_key_bound_again_chooses_the_tool_and_the_old_key_no_longer_does`,
`the_copy_is_a_command_on_its_key`,
`delete_of_the_edit_menu_takes_what_the_world_view_has_selected`,
`the_key_of_delete_pressed_while_the_view_holds_the_keyboard_deletes_what_is_selected`). The first
three rows are read by the view alone, so their keys do nothing on another screen. ⚠ The keys
that fly, and the Escape that gives a drag up or leaves a clean frame, are no commands and cannot
be bound again.

## The panel

The panel beside the view shows the sections the opened world states, by its capabilities and its
title's options, and none of GTA VI's own:

| Section | What it does | Shown when |
|---|---|---|
| What stands in the way | the index being read with its progress, or why the world did not open, as a sentence in the language in use with the file and what its reader said after it | the world is not open |
| Hour | the hour of the day: a map placed for some hours streams inside them, and a model its type file states hours for is drawn inside them. In a plain mode it changes what is placed and no light; in [Shaded](#shaded) it is the hour of the day the frame is lit by | the world is open |
| Go to | puts the camera at `X Y Z` in metres, keeping where it looks, or at a pasted camera line; the camera's own line is shown below to copy | the world is open |
| Selection | what a click selected, with its buttons, or why nothing is selected ([selecting a thing](#selecting-a-thing)); where the world states an edit store, the fields that move it and the button that deletes it ([moving and deleting a thing](#moving-and-deleting-a-thing)), and the Add field and Duplicate ([adding and copying a thing](#adding-and-copying-a-thing)) | the world names what a pick meets |
| Options | the title's choices at open: for GTA V the DLC pack the mount stops at, by the name `dlclist.xml` gives it, and the map as the story or as multiplayer has it, the story's where none is chosen. **Open the world with these** opens it again, with the camera where it stood and at the hour it stood at | the title states an option |
| Streaming | instances in view and draws, models and textures on the device with their megabytes, what is waited for, and how many things placed with no model named and how many instance lists of the maps loaded are not laid out (prop lists, and a grass list that did not read) | the world is open |
| Weather | the weather the world is looked at under, by the game's own word for it, or its number where a map names a weather no word is known for: a map placed for some weathers streams under them alone. A world opens on a clear day | the world states a weather gate |
| Could not be read | each reason a map, a model or a texture gave nothing, with how many | something was not read |
| Shaded | what the frame of the game's own shaders drew and left out, the switch that marks what its own shader does not draw, how many sheets of water the game's water shader drew and whether the day's fog is laid over depth, with the water's stated limits, what is fed as the game feeds it, what is not fed yet, and the rules no note or file verifies ([Shaded](#shaded)); or why the frame is Material | the world is open and Shaded is the mode chosen |
| Layers | a switch and a radius for each layer the world states, its count at the camera, the presets and the legend ([layers](#layers)) | the world is open and its title states a layer |

A world opened with other options is another world: it has an index of its own, read from the
install the first time. A world let go while its index is still read stops at the next archive
and keeps no file, and a world opened on a kept file another session still reads into waits for
that one to end, so one file is never built twice at once.

## Layers

A layer is a kind of thing the game's files state and a frame does not draw. A GTA V world states
ten, each asked within a radius of the camera that its row sets:

| Layer | An item is | Coloured by | Found by | Asked within |
|---|---|---|---|---|
| Collision | a piece of a static bound: a triangle, a sphere or a box, and the box about a capsule or a cylinder | the type of its material, the low byte of the word the bound states | the box the bound's header states | 40 m |
| Road nodes | a node of a path region | vehicle or pedestrian, by the count the region states | the cell the region's file name states | 300 m |
| Road links | the line from a node to the node its link names | its own node's kind | as the nodes | 300 m |
| Occluder boxes | a box occluder, turned as its map states | one category | the maps whose content flags state occlusion | 300 m |
| Occlude models | a triangle of an occlude model | one category | the same maps | 300 m |
| Far lights | where a far light stands | the category its map states | the maps whose content flags state where far lights stand | 1,000 m |
| Parked vehicles | a box at a generator's place, turned the way it heads | its model's name as a number, or any model | every map near | 150 m |
| Time cycle zones | a modifier's box | its name as a number | every map near | 500 m |
| Navmesh | a polygon of a navmesh | open, or disabled where no edge leads out of it or into it | the cell the mesh's file name states | 75 m |
| Map boxes | the streaming extents of a map | what its content flags say it holds | the index alone: no file is opened | 300 m |

The **Layers** section of the panel has a switch and a radius for each, the presets **Roads**,
**Collision** and **Occlusion and lights** with **Everything** and **None**, and under each layer
that is on what the last answer holds of it: how many items lie within the radius, and how many
more were left out where the answer was cut. The screen asks for the nearest items of a
layer up to a count of its own (`SCREEN_MOST`), since each is painted every frame; a smaller
radius shows what a cut left out.
A legend lists the categories in view with their colours and counts, so a colour is never the
only sign of a category.

The items are painted over the frame as lines, a point as a mark with a tick the way it faces.
⚠ They are painted by the interface and by no pass of the renderer, so they are not tested
against the depth of the world: a wall does not hide them, and the section says so. The layers
are asked on a thread of their own once a layer is on, again when the camera has moved a quarter
of the smallest radius shown; a layer switched off leaves the picture at once, and with no layer
on nothing is asked and nothing is painted
(`with_no_layer_on_nothing_is_asked_and_a_layer_switched_on_is_answered_about_the_camera`).

A click within a few pixels of an item of a layer that is shown selects the item before what
stands behind it, and the ray is not asked of the world
(`a_click_on_an_item_of_a_layer_that_is_shown_takes_the_item_and_asks_nothing_of_what_stands_behind`).
The Selection section then says its layer and category, where it stands, the file that states it
and its address: the layer's word, the file and the item's place in it, as
`road-nodes@<file>#<place>`. An item is read here and not edited.

`openrage-cli world layers <install> --at <x,y,z> [--radius <m>] [--layers <word>,<word>...]
[--json]` answers the same question from the command line for any title that states layers, with
each layer's own radius and every layer where none is given.

⚠ **What a layer rests on that no file states.** A path region and a navmesh are found by the
cell their file's name gives, and a node's place is read as quarters of a metre across and
thirty-seconds of one in height. `the_layers_of_a_real_install_at_three_places` holds all three
on each install ([measured](../reference/Crate_Reference.md#the-layers-of-a-gta-v-world)). A
parked vehicle's box has a nominal size: its map states where it stands and which way it heads.
A navmesh whose name states no cell is counted among the files not read and is not opened.

## What streams

The world is the map a game starts on, the story's, unless **Mode** says multiplayer.

- **One copy of a map.** A pack that changes a part of the map carries its own copy of that
  part's maps under names of its own, entity for entity, and a change set of the pack turns the
  base game's off as it turns its own on. The world reads those change sets: in the story the
  packs' copies are not in the game, and in multiplayer the copy of the last pack to take a part
  over is the one that streams, with the models, the type files and the collision of the base
  game it still draws with. Before 2026-11-28 every copy streamed, and about half of what a
  camera saw was drawn twice or more.
- **A model for some hours.** A type file states the hours a time archetype is drawn in, and an
  entity of one is drawn in those hours alone: the lit windows of a tower by night, and not at
  noon.
- **A map for some hours or weathers** streams inside them, by the group its manifest states.
- ⚠ **A map only a script asks for** is not streamed, and the screen has no way to ask for
  one. A new game's own script asks for some of them, and nothing the world reads says which,
  so a place that stands in the game from its first minute can be missing here.

## How it is read and drawn

Nothing is read on the thread that draws. The session opens the install through the registry of
titles (`or_world_registry`), streams and selects with the world core's `Driver` on a thread of its own,
and reads maps, models and textures in the core's reader pools. A frame takes what arrived, puts
it on the device, and lays out the instances of the last selection the camera sees.

- **Models** go to the device as the game's own vertex bytes, in pages shared by the meshes of
  one vertex layout: nothing of a vertex is decoded but its position, for a pick. The plain program
  reads the position, the normal and the first texture coordinate at the file's own offsets
  (`a_mesh_drawn_from_its_files_bytes_is_the_mesh_the_world_once_repacked`). A mesh that states no
  normal is lit by the way each of its triangles faces.
- **A model drawn into shadows alone is not drawn.** A level of a tree or a bush holds a second
  model beside the one that is seen: its leaves again under a shadow proxy shader, and a hull of
  its trunk that binds no texture. Its mask lacks the bit the seen model's has, and such a model
  is left out
  (`a_model_its_file_masks_out_of_what_a_camera_sees_is_no_mesh_of_the_level`). Before
  2026-11-29 it was drawn, and showed as white patches in bushes and on palm trunks. ⚠ What the
  bit means is measured and stated by no name: of five models of the Legacy install read by a
  probe that is not in the tree (2026-11-29, at `6d79d9431` with this change), the mask lacked
  it in 4 of the 4 models that hold a shadow proxy shader and in 0 of the 12 others. A mask of
  nought is drawn.
- **Textures** are asked smaller the farther what they draw stands, and read again larger as the
  camera nears. ⚠ No texture of GTA V states its colour space, so a map bound as a surface's
  colour is read as sRGB, as the game's programs read a diffuse map.
- **A texture's format.** DXT1, DXT3, DXT5, the one and two channel blocks, BC7 and plain RGBA go
  to the device as they are; coverage alone (A8) goes as black under that coverage, which is what
  a sampler reads of it.
- **A surface** is one colour map and a bucket: opaque, cut out where the game's draw bucket says,
  or blended. Every other map its material binds is brought to the device with it, sized and let
  go as the colour map is, for the game's own programs to sample once they draw a world; no plain
  mode samples one, and `OPENRAGE_WORLD_MAPS=colour` leaves them out
  ([what they cost](../reference/Crate_Reference.md#what-the-store-holds-and-what-it-measured)).
- **The light** of a plain mode is the viewport's: the key light, the head light and the ambient a drawable's
  surface takes in Solid and Material, over the viewport's background, at every hour
  (`a_fed_frame_leaves_the_key_light_and_the_background_the_viewport_has`). An instance is drawn
  in the tint its body states and fades between levels of detail by a dither.
- **The mark of a selection** is an overlay: the meshes of what is selected, and of a thing a
  drag holds, drawn again after the world in a flat tint and tested against the frame's depth, so
  that what hides the thing hides its mark
  (`what_is_picked_is_marked_over_the_frame_in_the_overlays_tint_and_what_hides_it_hides_its_mark`).
- **Grass** is laid out from a map's grass lists: each list draws all its instances while the
  camera is within the list's distance of the middle of its box, grown by half the box's diagonal,
  each instance where the file's three shares of the box put it, in the file's colour, at a size
  between the two numbers of the list's scale range by the instance's scale byte. ⚠ How the game
  reads the scale byte, the ground normal and the shade byte of an instance is not measured: an
  instance stands upright and unturned. A list whose archetype no model draws is counted with the
  lists not laid out.

## Checking it without a window

`just shots` draws it: `game legacy FOLDER` or `game enhanced FOLDER` makes the install the active
one, `workspace World` shows the screen, and the `world` steps `camera`, `hour`, `clean`, `settle`,
`mode` and `dump` act on it ([screenshots](../guides/Development_Workflow.md#screenshots)). `world
converge` is a settle here, and the other `world` steps are GTA VI's alone and refuse. `world mode
shaded` reads the pack and chooses Shaded as a click on its pill does, a settle after it waits
for the pipelines as well, and a dump then holds, under `shaded`, the draws of the camera's view
and of each cascade, the meshes drawn by their own effect, by the default effect and not at all
with their reasons, the pipelines asked for and built with their build time, and the bytes
written for the draws. A dump is
JSON: what is waited for, what was drawn, the bytes on the device, what a frame took, every
reason something was not read with its count, and what is selected with its address. A script's
own `click X Y` at a place of the view selects as a person's click does, and `key Escape` lets go.

`scripts/shots/gta5_world.shots` flies six fixed cameras of an install the environment names at
noon (a street, the city from height, open country, the coast, low over the sea and over a lake),
and shoots and dumps each; its head says how it is run. It judges nothing: the shots are looked
at. A dump also names the weather and what is not drawn.
`scripts/shots/gta5_world_shaded.shots` flies the same six cameras in Shaded, with the first shot
in Material before, and records each frame's passes and draws beside its dump, which says what
the frame drew of the sea, the registers it set for the water and whether the fog was laid
(`the_shaded_gta_v_script_stops_where_the_material_one_does_and_records_each_frame_it_shoots`).
`scripts/shots/gta5_world_hours.shots` shoots the city from height and the street at noon, at
17.5 h and at midnight, then a lake and a field: an hour changes what is placed, and no light.
`scripts/shots/gta5_world_layers.shots` shows the collision at the street, the road nodes and
links at a crossroads from height, and the occluders and far lights over roofs; `world layers
WORD[@RADIUS],...` shows those layers and no other, waits for the answer and prints its counts, and
`world layers none` shows none.
`scripts/shots/gta5_world_pick.shots` stands at the street camera with the panel open, clicks two
places of the view, and shoots and dumps each selection. `world shift DX DY DZ` moves what is
selected by that many metres and `world delete` deletes it, both in the project a `project FILE`
step opened; `key z ctrl` is Undo. `world add NAME` adds the first model the Add field lists for that text where the middle of
the view meets the world, and `world duplicate` copies what is selected; a `world settle` after
either draws the frames that place and select it. `world tool move`, `turn` or `scale` chooses the manipulator's
tool, and `world pull AXIS PIXELS` drags the arrow of the axis `x`, `y` or `z` that many pixels along
itself with the pointer, as a person does; with `held` after the pixels the button stays down, so a
`shot` shows the drag while it runs, and `world letgo` ends it. `scripts/shots/gta5_world_manipulator.shots` selects the same prop,
shoots the manipulator on it, pulls it along X and shoots it again, takes that back, and shoots
the rings and the scale handles. `scripts/shots/gta5_world_add.shots` adds a prop at the same
square by its name, copies it, and pulls the copy along X, with a shot and a dump of each. Run on
the Legacy install on 2026-11-29, it stood the prop on the grass the middle of the view met, the
copy one metre along X from it, and the pull moved the copy along X alone, by the three dumps.
`scripts/shots/gta5_world_edit.shots` selects a prop at the
street camera, moves it ten metres up, takes the move back, and deletes it and then the copy a
second map file places, with a shot and a dump of each; its project is a scratch folder its
head says how to make.

## What it does not do yet

- **Layers.** The items are not hidden by what stands in front of them. No layer of scenario
  points, of an interior's rooms and portals, of the levels of detail or of sound; a link whose
  far node is in a region out of reach is counted and not drawn; what is shown is not kept from
  one run to the next; and no item of a layer is edited.
- **The game's own look, in part.** The Legacy world's opaque and cutout surfaces, the sun's
  shadow, the day and the sky, its decals, what blends, its sea and its lakes are the game's own in
  [Shaded](#shaded), with its rivers and pools and its lights by night; clouds are not drawn yet, nor is an entity's ambient light fed where
  the time cycle is asked for it, and each is listed there. The Enhanced game's world has no Shaded.
- **Water.** The level's water file, `water.xml`, is drawn in [Shaded](#shaded) alone, calm and
  with the limits stated there; in the plain modes the sea and a lake show their beds. A river
  that is a mesh of a map is drawn as that mesh in the plain modes and by its water shader in Shaded. A
  pack's own water file (an island's) is not read.
- **Lights and occluders.** Lights are drawn in [Shaded](#shaded) alone, with the limits stated
  there: no far light seen from afar as a sprite, no shadow of a light, no flashing. In the plain
  modes [the Far lights layer](#layers) shows where each far light stands. Nothing culls by a
  map's occluders.
- **Prop lists and stand-ins.** A map's prop lists are not laid out, and a thing placed whose
  model nothing names draws nothing; the panel counts both. In a plain mode grass does not bend;
  in no mode is it thinned with distance, or placed where the game scatters it at run time over
  a surface.
- **Interiors as rooms.** An interior's entities stream in within its distance and draw whole; no
  room or portal hides any.
- **Textures of other formats.** A texture stored any other way (luminance alone, a wider or a
  floating format) is not read, and its surface is drawn grey; the panel counts them.
- **Editing beyond a move, a turn, a scale, a deletion, an add and a copy.** No arrow key nudges,
  the manipulator snaps to nothing, an added object is not dropped to the ground it hangs over,
  and an object of an interior is refused. No outline, no selection of several things, and no
  selection of an instance of a grass list or of a prop list.
- **Maps a script asks for.** A map held back until a script asks is not streamed and cannot be
  asked for from the screen ([what streams](#what-streams)).
- **A memory budget of its own.** Models and textures are let go by the budgets the GTA VI world
  uses, the longest unused first.
