# GTA V World Viewer

The World screen flies a free camera through the world of a GTA V install, Legacy or Enhanced, as
its maps stream in, drawn by the renderer's plain pass. It reads the install and writes nothing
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
Shift faster, and the wheel sets the speed. The corner says what is still loading.

## Selecting a thing

A click in the view that is no drag selects the entity drawn under it, and the view draws it in
a warm tint so that it is told from the rest. **Escape**, with the pointer over the view, lets
it go; so does a click on the sky or on anything the world does not draw, and the panel then
says that nothing stands under the click. One thing is selected at a time.

The **Selection** section of the panel says what it is: its archetype by name where the install
holds a model file called by it, and by its hash; its position, rotation and scale; its level of
detail; its map file by the path inside the install's archives, and its place among that file's
entities; and, for a thing a far model stands for, that far model with its own file and place.
⚠ Where a second entity places the same model at the same place, the section says so with that
entity's address, and both are tinted, since nothing on screen tells them apart. A pack's copy of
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
yet is not drawn, and is not selected. ⚠ An instance of a grass list has no address: a click that
meets a blade selects nothing, the ground under the blade included, and the panel says why.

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
| Delete | takes the object out of its map, with each far model that stood for it alone; a far model that still stands for another object stays and counts one fewer |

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
| Duplicate, or Ctrl+D in the view | puts a copy of the selected object one metre along X from it, turned and scaled as it is |

- **Where it stands.** An added object stands where the middle of the view meets what the world
  draws; where it meets nothing, on the ground under the point ten metres ahead of the camera;
  and where the world answers no ground there, at that point
  (`a_probe_that_meets_nothing_drawn_comes_to_the_ground_under_the_point_ahead_else_to_that_point`,
  on the fake title, whose ground is a plane). It stands upright at the model's
  own size.
- **It is selected at once**, with the manipulator on it, and is then moved, turned, scaled,
  copied and deleted as any object is.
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

⚠ **With a metadata schema snapshot installed, Undo of a deletion in the map of added objects is
refused**, with the reason, and nothing is changed. The record the step puts back is laid out by
the snapshot's class of an entity, and a map file made from nothing is laid out by the narrower
class this tree declares, which cannot hold every member of it, so the map would no longer save.
The store takes the step back
(`the_inverse_of_a_deletion_in_the_projects_own_map_with_a_schema_snapshot_installed_is_refused_whole`),
and so does the Map screen's Undo when the World screen is what shows the map
(`with_a_schema_snapshot_installed_a_put_back_that_would_not_save_is_refused_whole_and_the_project_still_saves`).
With no snapshot installed the object is put back
(`an_object_taken_out_of_the_projects_own_map_is_put_back_by_the_inverse_and_written`). The app
installs a snapshot at the first metadata document it opens. Whether another step that puts a
record back is refused the same way was not measured: a Redo of the first add into the map it
emptied was seen to go through.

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
view, drawn over the frame in colours of its own, so that it shows at any hour: red, green and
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
- The keys are read by where they sit on the keyboard, while the view was clicked or the pointer
  is over it and no field holds the keyboard, and the Tool row of the Selection section chooses
  the same
  (`a_digit_typed_into_a_field_while_the_pointer_is_over_the_view_chooses_no_tool`).
- **A drag whose release the view did not see is given up**: where another screen was drawn when
  the button came up, nothing is applied and the next pointer carries nothing.

⚠ The keys 2, 3 and 4 are read by the view and are no rows of the command table yet: Settings
does not list them and they cannot be bound again. ⚠ Nothing snaps: there is no grid, no step of
a turn and no drop to the ground. ⚠ A twin a second map file places is not drawn with the drag,
and stays where it stood after it ([moving and deleting a thing](#moving-and-deleting-a-thing)).

## The panel

The panel beside the view shows the sections the opened world states, by its capabilities and its
title's options, and none of GTA VI's own:

| Section | What it does | Shown when |
|---|---|---|
| What stands in the way | the index being read with its progress, or why the world did not open | the world is not open |
| Hour | the hour of the day: a map placed for some hours streams inside them, a model its type file states hours for is drawn inside them, the sun stands where the hour puts it, in the south at noon, and the sky, the far lights and what glows by night follow it | the world is open |
| Go to | puts the camera at `X Y Z` in metres, keeping where it looks, or at a pasted camera line; the camera's own line is shown below to copy | the world is open |
| Selection | what a click selected, with its buttons, or why nothing is selected ([selecting a thing](#selecting-a-thing)); where the world states an edit store, the fields that move it and the button that deletes it ([moving and deleting a thing](#moving-and-deleting-a-thing)), and the Add field and Duplicate ([adding and copying a thing](#adding-and-copying-a-thing)) | the world names what a pick meets |
| Options | the title's choices at open: for GTA V the DLC pack the mount stops at, by the name `dlclist.xml` gives it, and the map as the story or as multiplayer has it, the story's where none is chosen. **Open the world with these** opens it again | the title states an option |
| Streaming | instances in view and draws, models and textures on the device with their megabytes, what is waited for, and how many things placed with no model named and how many instance lists of the maps loaded are not laid out (prop lists, and a grass list that did not read) | the world is open |
| Weather | the weather the world is looked at under, by the game's own word for it, or its number where a map names a weather no word is known for: a map placed for some weathers streams under them alone. A world opens on a clear day | the world states a weather gate |
| Could not be read | each reason a map, a model or a texture gave nothing, with how many | something was not read |

A world opened with other options is another world: it has an index of its own, read from the
install the first time.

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
titles (`or_worlds`), streams and selects with the world core's `Driver` on a thread of its own,
and reads maps, models and textures in the core's reader pools. A frame takes what arrived, puts
it on the device, and lays out the instances of the last selection the camera sees.

- **Models** go to the device from the game's own vertex bytes by their layout: position, normal
  and the first texture coordinate. A mesh that states no normal takes the facing of its
  triangles.
- **Textures** are asked smaller the farther what they draw stands, and read again larger as the
  camera nears. ⚠ No texture of GTA V states its colour space, so a map bound as a surface's
  colour is read as sRGB, as the game's programs read a diffuse map.
- **A texture's format.** DXT1, DXT3, DXT5, the one and two channel blocks, BC7 and plain RGBA go
  to the device as they are; coverage alone (A8) goes as black under that coverage, which is what
  a sampler reads of it.
- **A surface** is one colour map and a bucket: opaque, cut out where the game's draw bucket says,
  or blended.
- **The light** is one sun and the sky. The sun's way is the hour's, and at noon it stands about a
  third of a right angle south of overhead, so that a wall is lit as the ground is; a face turned
  from it takes the look's ambient light. The frame is then exposed under a shoulder, because the
  game's colour maps are dark and made for a sun several times a surface's colour: asphalt and
  roofs seen from height read as day, and white does not clip. By night the sun lights nothing
  and the ambient light keeps a floor, so that a shape is told from the sky.
- **The sky** runs from the colour of its horizon to that of its zenith, with the sun's disc where
  the sun stands by day. The colours are the install's own: the time cycle file of the weather
  chosen, read at the hour, each colour squared and times its intensity as the file states it and
  bent under white. ⚠ The game's sun rises at 6 h and sets at 20 h and this screen's at 6 h and
  18 h, so the cycle is read at the hour of the game's day at which its sun stands alike: noon
  here reads the game's 13 h, and 18 h its 20 h. ⚠ The horizon is the mean of the file's east and
  west, so the sky is the same all the way round; there is no cloud, no star and no moon. An
  install that holds no cycle of the weather takes a plain sky by the height of the sun.
- **A far light** of a map that streams is drawn as a round point added over the frame, behind
  whatever stands nearer: its colour by its intensity as its file states them, in the hours the
  file lights it. It is drawn no smaller than a little over a pixel and dimmer the farther it
  stands. ⚠ It lights no surface, and what the game makes of the intensity byte is not measured.
- **A surface that glows** is drawn at its own colour whatever the sun and the hour's tint: a
  material whose shader is one of the game's emissive ones, by the name its file states. One of
  the shaders that glow by night alone is lit as any surface by day and glows once the sun is
  under the horizon. ⚠ It gives no light to what stands beside it.
- **Grass** is laid out from a map's grass lists: each list draws all its instances while the
  camera is within the list's distance of the middle of its box, grown by half the box's diagonal,
  each instance where the file's three shares of the box put it, in the file's colour, at a size
  between the two numbers of the list's scale range by the instance's scale byte. ⚠ How the game
  reads the scale byte, the ground normal and the shade byte of an instance is not measured: an
  instance stands upright and unturned. A list whose archetype no model draws is counted with the
  lists not laid out.
- **Water** is the level's water file, `water.xml`: each rectangle at its height, and the half of
  one where the file cuts it, as one flat surface of one colour. A rectangle the file hides or
  leaves out is not drawn.

## Checking it without a window

`just shots` draws it: `game legacy FOLDER` or `game enhanced FOLDER` makes the install the active
one, `workspace World` shows the screen, and the `world` steps `camera`, `hour`, `clean`, `settle`
and `dump` act on it ([screenshots](../guides/Development_Workflow.md#screenshots)). `world
converge` is a settle here, and the other `world` steps are GTA VI's alone and refuse. A dump is
JSON: what is waited for, what was drawn, the bytes on the device, what a frame took, every
reason something was not read with its count, and what is selected with its address. A script's
own `click X Y` at a place of the view selects as a person's click does, and `key Escape` lets go.

`scripts/shots/gta5_world.shots` flies six fixed cameras of an install the environment names at
noon (a street, the city from height, open country, the coast, low over the sea and over a lake),
and shoots and dumps each; its head says how it is run. It judges nothing: the shots are looked
at. A dump also names the weather, the sheets of water and what is not drawn.
`scripts/shots/gta5_world_hours.shots` shoots the city from height and the street at noon, at
17.5 h and at midnight, then a lake and a field; a dump says how many far lights the camera sees
of how many are held, and how many draws show their own colour unlit.
`scripts/shots/gta5_world_pick.shots` stands at the street camera with the panel open, clicks two
places of the view, and shoots and dumps each selection. `world shift DX DY DZ` moves what is
selected by that many metres and `world delete` deletes it, both in the project a `project FILE`
step opened; `key z ctrl` is Undo. `world add NAME` adds the first model the Add field lists for that text where the middle of
the view meets the world, and `world duplicate` copies what is selected; a `world settle` after
either draws the frames that place and select it. `world tool move`, `turn` or `scale` chooses the manipulator's
tool, and `world pull AXIS PIXELS` drags the arrow of the axis `x`, `y` or `z` that many pixels along
itself with the pointer, as a person does. `scripts/shots/gta5_world_manipulator.shots` selects the same prop,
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

- **The game's own look.** No shader of the game runs: no shadow, cloud, star, moon, fog, tint
  palette or normal map. The sun and the ambient light are the plain day's of `WorldLook::frame`;
  the install's time cycle gives the colours of the sky alone, and the weather chosen changes
  what streams and the sky and nothing of the light.
- **Water as the game draws it.** The surface is flat, opaque and of one colour: no wave, no
  reflection, no depth, no foam at a shore, and a river that is a mesh of a map is drawn as that
  mesh. A pack's own water file (an island's) is not read.
- **Lights and occluders.** A far light is a point on the frame and lights no surface; the lights
  a model carries (a street lamp's own) are not read; nothing culls by a map's occluders.
- **Prop lists and stand-ins.** A map's prop lists are not laid out, and a thing placed whose
  model nothing names draws nothing; the panel counts both. Grass does not bend, is not thinned
  with distance, and is not placed where the game scatters it at run time over a surface.
- **Interiors as rooms.** An interior's entities stream in within its distance and draw whole; no
  room or portal hides any.
- **Textures of other formats.** A texture stored any other way (luminance alone, a wider or a
  floating format) is not read, and its surface is drawn grey; the panel counts them.
- **Editing beyond a move, a turn, a scale, a deletion, an add and a copy.** No arrow key nudges,
  the manipulator snaps to nothing, an added object is not dropped to the ground it hangs over,
  and an object of an interior is refused. No outline, no selection of several things, and no
  selection of an instance of a grass list or of a prop list. ⚠ The tint multiplies a surface's colour, so it shows little on a dark surface.
- **Maps a script asks for.** A map held back until a script asks is not streamed and cannot be
  asked for from the screen ([what streams](#what-streams)).
- **Light by night.** A night frame is lit by its far lights, by what glows and by the floor of
  the ambient light: no lamp lights the street under it, and no window lights a wall.
- **A memory budget of its own.** Models and textures are let go by the budgets the GTA VI world
  uses, the longest unused first.
