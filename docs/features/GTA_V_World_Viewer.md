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
yet is not drawn, and is not selected. Nothing selected can be moved or deleted yet.

## The panel

The panel beside the view shows the sections the opened world states, by its capabilities and its
title's options, and none of GTA VI's own:

| Section | What it does | Shown when |
|---|---|---|
| What stands in the way | the index being read with its progress, or why the world did not open | the world is not open |
| Hour | the hour of the day: a map placed for some hours streams inside them, a model its type file states hours for is drawn inside them, and the sun stands where the hour puts it, in the south at noon | the world is open |
| Go to | puts the camera at `X Y Z` in metres, keeping where it looks, or at a pasted camera line; the camera's own line is shown below to copy | the world is open |
| Selection | what a click selected, with its buttons, or why nothing is selected ([selecting a thing](#selecting-a-thing)) | the world names what a pick meets |
| Options | the title's choices at open: for GTA V the DLC pack the mount stops at, by the name `dlclist.xml` gives it, and the map as the story or as multiplayer has it, the story's where none is chosen. **Open the world with these** opens it again | the title states an option |
| Streaming | instances in view and draws, models and textures on the device with their megabytes, what is waited for, and how many things placed with no model named and how many instance lists in range are not drawn | the world is open |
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
  roofs seen from height read as day, and white does not clip.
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
`scripts/shots/gta5_world_pick.shots` stands at the street camera with the panel open, clicks two
places of the view, and shoots and dumps each selection.

## What it does not do yet

- **The game's own look.** No shader of the game runs: no shadow, sky, cloud, fog, emissive glow,
  tint palette or normal map. The day is the plain one of `WorldLook::frame`, not the install's
  time cycle, and the weather chosen changes what streams and nothing of the light.
- **Water as the game draws it.** The surface is flat, opaque and of one colour: no wave, no
  reflection, no depth, no foam at a shore, and a river that is a mesh of a map is drawn as that
  mesh. A pack's own water file (an island's) is not read.
- **Lights and occluders.** A map's far lights and occluders are read and ride with its body, and
  nothing lights or culls by them.
- **Instance lists and stand-ins.** Grass and prop batches are not laid out, so fields and verges
  are bare, and a thing placed whose model nothing names draws nothing; the panel counts both.
- **Interiors as rooms.** An interior's entities stream in within its distance and draw whole; no
  room or portal hides any.
- **Textures of other formats.** A texture stored any other way (luminance alone, a wider or a
  floating format) is not read, and its surface is drawn grey; the panel counts them.
- **Editing.** A thing can be selected and nothing can be moved, turned or deleted: the screen
  is read only. No outline, no selection of several things, and no selection of a grass or prop
  batch, which is not laid out. ⚠ The tint multiplies a surface's colour, so it shows little on a
  dark surface.
- **Maps a script asks for.** A map held back until a script asks is not streamed and cannot be
  asked for from the screen ([what streams](#what-streams)).
- **Light by night.** Nothing glows: a night frame is close to black, lit windows included.
- **A memory budget of its own.** Models and textures are let go by the budgets the GTA VI world
  uses, the longest unused first.
