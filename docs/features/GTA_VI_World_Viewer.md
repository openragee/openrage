# GTA VI World Viewer

The World screen flies a free camera through GTA VI's world as the game streams it, at an hour,
in a weather and in the game's modes the World panel sets. It reads the install the GTA VI folder of
Settings ▸ Games names, and writes nothing into it.

## Opening it

The rail shows **World**, a globe with a small gamepad, once a GTA VI folder is set. ⚠ While the
active install is a GTA V one, the World screen shows that install's world instead
([GTA_V_World_Viewer.md](GTA_V_World_Viewer.md)); with no active game, or with GTA VI as it, it
shows this one. It opens the
World workspace: the view the whole height of the window, and beside it the World panel, with
**Jobs** and **Log** as tabs behind it. With no folder set, both say so and offer
**Settings ▸ Games…**. While the World screen shows a GTA VI folder, the status bar names GTA VI,
and says **No game** once that folder is found to hold no world. A World arrangement saved before
the view took the whole height starts over once from this one; the other workspaces keep theirs.

The first visit builds an index of the install as a job, **GTA VI world index**, with progress and
Stop; until the index is held the view is a plain backdrop. The index is kept in the configuration
folder under `worlds/gta6`. A later start opens no archive while the install stands as it was; an
archive whose size or modification time changed is read again, and it alone, and **Build the index
again** reads them all. The first start of a build that keeps the index there deletes the one an
earlier build kept under `gta6_world` and builds it again, once, which takes seconds where the key
snapshot opens the archives' tables of contents and minutes where every byte of them is read
([the figures](../reference/Crate_Reference.md#domain-crates)); so does the
first start after an update that changes what the index holds. A folder that holds no GTA VI files fails the job, and
the view, the panel and the job list say that no GTA VI files were found in it and that the folder
to name is the one GTA VI is installed in, which holds its `.rpf` archives.

The World panel lists its sections in the order they are used:

1. What stands in the way, each with what to do about it: the index being built, with its
   progress; a build that failed, with **Settings ▸ Games…** and **Build the index again**; no key
   snapshot (the maps are then bound by their block maps, see below); and a frame lit by the plain
   pass because no shader pack is read.
2. **Time and weather**: the hour and the weather the world is drawn at.
3. **Camera**: **Go to**, the overhead map, where the camera stands in words, the interior and room
   it stands in, its position, its speed and the level-of-detail scale.
4. **Selection**: what a click of the view picked ([selecting a thing](#selecting-a-thing)).
5. **What streams**: the story pack, the shared minigames and the script-managed groups.
6. **Capture**, closed until opened.
7. **Streaming**, what is streamed in and on the device, and **Mount**, what the index holds, closed
   until opened.

The line over the view says how to fly. The corner under it says what is still loading (maps,
models, textures, maps' lights, the ground and fog under the water) and goes away once nothing is.

The hour, the weather, the modes, the level-of-detail scale and the camera's speed are kept in the
preferences and come back on the next run; the groups chosen and the camera's place do not.

## Which maps it loads

The viewer mounts the install by what its archives state (`crates/title/or-title/src/gta6_mount.rs`).
How it finds a file depends on whether a key snapshot is at hand: `gtavi_magic.dat` in the
configuration folder, or the file `OPENRAGE_GTA6_KEYS` names.

- **With a snapshot**, each top-level archive's table is deciphered, and the registration documents
  (each pack's setup, its content definitions and their change sets) and the archives they register
  are found by name. Every map body is then bound to the registered archive that holds it.
- **Without one**, the small archives are scanned for the documents in the clear, and a map is bound
  through its block, a map whose name is the registered archive's.

The World panel's **Mount** says which of the two bound the maps, and with no snapshot the top of
the panel says where to put one. A change set whose file is ciphered is not read.

Every pack states its mode: the base game, the story pack or the shared minigames. A map of the base
game streams when it is not script managed and holds something to draw. **What streams** in the
World panel switches the story pack's and the shared minigames' maps on.

A script-managed map belongs to a group of maps a script switches together. With a key snapshot, the
world-state selectors of each mode's game-shape archive pick, hour by hour, which script-managed
groups are on, as a new game shows them; without one, none is. A selector with no rule that holds
takes its default. Only the selectors of the layers the level loads count, and of the layers a
configuration they pick loads in turn: a layer only a mission, a script or a system asks for switches
nothing at rest. A rule on the player reads as a new game: no wanted level, nothing unlocked, nothing
held, no time yet spent in a configuration. Of two requests on one selector the higher priority
wins, the first made of equal ones. What a fresh game is taken to have beyond the data, the requests
its scripts make and the flags it starts with, is read from `fresh_game.json` in `worlds/gta6` of
the configuration folder when one is there, whichever GTA VI install is shown: one written beside
an index an earlier build kept under `gta6_world` is moved there at the first start, and a change
to the file works the groups out again at the next start with no archive read; a group it switches is marked inferred in the list,
and **Only what the data proves** leaves it out. The same section lists the groups,
and a group ticked there streams its maps in; from then on the hour no longer sets them, until
**The game's own groups** puts them back.

An archetype is found by its 64-bit word among every map types body of the indexed archives, and a
model by the word its drawable or fragment states, or by the one drawable dictionary that holds a
drawable under every name of a dictionary's archetypes. A time archetype draws only inside the
hours it states.

## Streaming and level of detail

`crates/domain/or-world/src/streaming.rs` holds the rules, with no file or device in them, and
`crates/domain/or-world-gta6/src/stream.rs` streams the maps and selects what draws by them, on a
thread of its own (`crates/domain/or-world-gta6/src/stream_world.rs`):

- A map is wanted while the camera is within the sphere of the box it streams by: about the box's
  middle, of the box's smallest half extent and 50 m; a box under a metre of half extent on any
  side streams in nowhere. Its level-of-detail parent maps are wanted with it. A map's body is read
  when it is wanted, on a worker.
- Every tier of map streams in at any speed, and nothing is asked for ahead of a moving camera.
- Every node draws by its own distance. An entity that stands in for the whole of its parent is
  judged by the distance to its **parent**, a list by its own box's centre, and the children of one
  parent draw as opaque as the most opaque of them.
- A parent fades out as its children fade in, taking what the most opaque of them leaves, once as
  many as it states are loaded (an entity's count rises to those loaded) and while its own distance
  leaves it whole. It is
  held whole while a child that draws has no model on the device yet, so no hole opens while models
  arrive; such a child is asked for even where its own children draw in its place. A parent fading
  out for its children keeps the pixels their dither leaves, so a cross-fade leaves none bare. A
  model something in view waits for counts as on the device only once the textures of its levels
  are there too, so no level draws grey while they arrive; its textures are asked for as its read
  ends, before a frame has room to put it on the device. A selection lists what it waits for as
  it will draw, so the frame a model is ready in draws its node and the parent it held as the next
  selection will, without waiting for that selection. A prop list of the batch levels never fades out for its children: each list under it of
  the batch LOD level leaves out the instances it stands in for, all of them where it names none.
- A node is whole within the distance it draws to and fades out over a band past it: 20 m for the
  high, orphan, first and second levels of detail, 25 m for the three farthest, 5 m for an orphan that
  draws to 20 m or less.
- A far node with no parent that arrives in view fades in over five selections. A node of the high
  level, an orphan and any node with a parent are there at once, and so is everything after the camera
  jumps more than 5 m, moves faster than 80 m/s or the scale changes.
- A distance is scaled by what the archetype is: terrain and environment draw shorter at the near
  levels, a grass list at 0.8, keeping the part of the distance inside the model's own radius whole;
  under a parent that is an entity the parent's radius is kept instead, so the children of one
  parent that state one distance draw to one distance and leave no hole where it gives way.
  A prop list is never drawn shorter than it states.
- A script-managed map that reads with nothing to draw is let go and not asked for again; a map
  wanted as the parent of another is kept whatever it holds.
- A list of instances draws by the distance to its box's centre, less each instance whose own entity
  draws; that entity fades out over its band by its own place.
  A grass list draws each of its instances within the distance the list states for one instance,
  scaled with the list, fading out towards it.
- An interior a map places draws its contents, and the entity sets its instance names, while the
  camera is near it.
- The **Level-of-detail scale** multiplies every distance, and a lens narrower than 45° draws farther.

The maps of occluders stream by a tier of their own, on workers of their own, beside the maps the
forest draws.

Streaming and selection run on a thread of the world's own, which selects again when the camera
has moved, a map came or went, a model did, or a fade is still under way. A frame reads the last
selection and never waits for one. What a selection waits for is asked for as soon as the forest
is walked, before its instances are laid out. Models and textures get as many readers each, half the
machine's threads up to twelve. What the readers answered goes on the device soonest needed first,
textures before models, for 4 ms a frame or a quarter of the last frame where that is longer, and
they read no more than 512 MiB ahead of what frames take.

## Drawing

A selection's instances stand in chunks, a map's entities or one list each, with the sphere that
holds them. A frame culls the chunks and then the instances to what the camera sees, on every
core, gives each instance the level of detail its distance draws at, and lays the instances out a
model and a level; when neither the camera, the selection nor what is on the device changed, it
does nothing.

The build decides a frame's cost before anything else does. A street of 3,100 draw calls, at rest
and in flight, is 138 ms and 568 ms a frame under `just dev`, 20 ms and 75 ms under
`just dev-fast`, and 14 ms and 59 ms in a release build (the `world perf` and `world move` steps of
a shots script, 1280 by 720, an RTX 4090, at `main` 2127cd988 with the `editor` profile of this
change): run the World screen with `just dev-fast`.

- The occluders of the occluder maps around the camera, the largest on screen first, are drawn
  into a small depth image of their own, and a chunk whose sphere they hide is not laid out.
- A model keeps every level of detail its drawable holds. Its meshes are written into shared pages
  of vertices and indices, and draws of one page go out together where the device can draw several
  at once (`crates/runtime/or-renderer/src/world.rs`).
- Where the device binds an array of textures, the materials a frame draws are bound once: their
  maps as one array and their constants as records of one buffer, which each draw's instances
  name (`crates/runtime/or-renderer/src/world/table.rs`). A street's 3,100 calls a frame at `main` 9c8c51fd1
  are about 35 with this change, and its frame at rest 7.6 ms where it was 11.4 ms, 6.8 ms for 12.4 ms from above and
  5.2 ms for 7.8 ms in the country (`world perf`, the `editor` profile, 1280 by 720, an RTX 4090,
  the same binary with `OPENRAGE_WORLD_MATERIALS=bound` and without, twice each). The array holds
  the maps of what is drawn and little more, because the device accounts for every texture of a
  group in each pass that binds it: a new material's maps are added after those held, and the
  array is made again of what is drawn alone at rest, or once it holds twice what that took. Any other device binds a group a material, as that variable asks
  for, and draws of one page and one material go out together.
- A mesh is drawn with its whole material: its family (one, two or four layers, decal, glass, grass,
  terrain LOD, emissive), each layer's colour, normal and material maps, its lookup, tint and palette
  maps and its constants, in the bucket its shader states: opaque, cut out, emissive, decal and
  blended surfaces draw in that order. A surface that only marks water for the game is not drawn.
  Metalness and roughness come from the material maps, and the two vertex colours carry the palette
  column, the layer weights, the tint and the glow.
- An emissive surface glows by its material's strength, its map and its second vertex colour, going
  to its night value by the day's own blend, at the day's exposure.
- The far stand-ins of vegetation draw as cards: one quad a stand-in, facing the camera, in the
  passes and buckets the cut-out meshes draw in and into the sun's shadow. Each species is baked
  once, from a fixed set of directions, into an atlas from the least detailed level of its own
  model, once that model and its colour maps are on the device; a species the world never draws
  near is read for its atlas alone, after everything that draws, and until it is baked its cards
  draw nothing. Which species each stand-in names is worked out at index build from the far
  stand-in lists of every map. A list of stand-ins fades out as the lists under it fade in, by the
  rules of any parent.
- A cut-out surface is cut by its colour map's first level, whatever level the screen samples, so
  that leaves and grass keep their coverage far from the camera; a far stand-in's card the same
  by its atlas.
- A grass instance is tinted by its own colour, as far as its material's grass tint and the
  vertex's second colour let it. A prop instance's own tint is the whole colour of a material of
  the region-tint effects of the far prop lists, under the vertex's first colour as far as its
  alpha in their per-vertex variant, and no part of any other material.
- A fading instance is drawn through an ordered dither, the same in every pass.
- In Shaded the instances are written into the frame the game's own lighting passes light, where a
  game shader pack is read, and the sun casts their shadow in four cascades about what the camera
  sees; with no pack they are lit by the plain pass. The World panel says which.

Models are read on workers in the game's order: what waits for them in view first, then far
levels, interiors and the rest, and the nearest first within each; textures as the models that draw ask for
them; both are put on the device under a budget a frame, and the ones drawn longest ago go once the
device holds more than its budget. A texture is read at the level the screen needs and every level
under it, from the rows of its pack those levels lie in; block-compressed rows go to the device as
they are stored. A texture none of whose rows decode is a mid grey.

## The day

The World screen is lit by GTA VI's own day, read from the install's timecycle, weather and visual
settings: the sun's and the moon's place at the panel's hour, and the weather the Weather bar names,
its cycle with its modifiers laid over it. The sun's colour, the sky's dome and the fog's colours
come from a model of the atmosphere with the install's own values; the frame is exposed by the
moment's key value over the luminance its meter reads, held to the moment's least and most, and
the tone curves are the visual settings'.

The lights around the camera are those the archetypes of its entities hold, those the entities
place themselves and the maps' level-of-detail lights where no placed light stands, each lit in the
hours it states and scaled by the day's exposure; the brightest are the frame's point and spot
lights. A level-of-detail light fades out at the reach its size class has in the visual settings.

The level's water is drawn as a blended surface over its quads, coloured by its depth over the
ground the level's height map gives and by the day's water.

## The camera

| Input | Does |
|---|---|
| Drag in the view | turns the camera where it stands |
| W A S D, or Z Q S D | forward, left, back, right |
| E or Space, C | up, down |
| Shift | four times as fast |
| Mouse wheel | multiplies the speed, from 1 to 2,000 m/s |

The keys are read while the pointer is over the view or the view holds the focus.

**Go to** lists up to eight places found in the index when it is opened: the squares of 512 m that
hold the most maps streaming at rest, densest first, one for each name. A square is named by the
place the world-state data outlines at its middle (a region such as Little Cuba, an island or a
district), else by the run of letters most of its maps' names start with (the letters before the
first digit or underscore), else by its coordinates. Choosing one puts the camera 250 m south of the middle of its maps and 80 m over the
tallest of them, looking north.

The **overhead map** under it is drawn when the index is opened: the square over the maps that
stream at rest, north up, each cell as bright as the number of maps whose middle lies in it, over
the land and the water. The land is shaded by the height the level's height map gives it, lit from
the north-west; a cell is water where a quad of the level's water stands over its ground, or, past
every quad, where its ground lies under the sea. Both are drawn once the viewer has read them. It
takes at most three tenths of the panel's height. The camera is a dot with a stroke the way it
looks. A click puts the camera 250 m south of the point
clicked and 80 m over the tallest building within 256 m of it (or the ground, where none stands),
looking north.

The lines under the map say where the camera is in words: **In** the smallest place the world-state
data outlines around it that the vocabulary names (by its label, said as words: the label of Vice
Beach is region, vice, beach, name), then the smallest map at rest under it whose
name is known, how high it is over the ground the level's height map gives, and which of the eight
points of the compass it looks to.

Names come from the vocabulary the app serves: shared bundled word candidates, the names
**Harvest names** found, and verified names in the local `gta6_names/resolved-names.tsv` cache.
The folder `OPENRAGE_GTA6_NAMES` names can supplement these with `vocabulary.txt` and name
tables; external names take priority over local names, which take priority over bundled candidates.
This vocabulary is read once on a worker. Bundled files contain plain words shared across titles;
complete recovered paths and game file extensions stay in the user's files. A place, a map, an
interior, a room or a script-managed group the vocabulary does not name is shown by its hash.

## Selecting a thing

A click in the view that is no drag selects what is drawn under it, and the view draws it in a
warm tint. The key of the command that selects nothing, **Escape** until a person binds it again,
lets it go while the view holds the keys ([the keys](#the-keys)); so does a click on the sky, on
the water or on a far stand-in's card, and the panel then says that nothing the world draws stands
under the click. One thing is selected at a time. It is the selection the GTA V World screen has
([selecting a thing](GTA_V_World_Viewer.md#selecting-a-thing)): the same pick of the world core,
the same **Selection** section in the panel and the same tint.

The section says its archetype, by name where the names harvested from the install hold its word,
and by the word; its position, rotation and scale; its level of detail; its map, as the archive
that holds the map's body and the offset of the body there; its place among what that map places;
and, where a far model stands for it, that model's own map and place.

| Button | What it does |
|---|---|
| Copy position | copies the position as `vector3(x, y, z)` |
| Copy address | copies the archive, the offset of the map's body and the place, the three words `openrage-cli rpf map-entity` takes after its verb; an archive whose path holds a space is put between quotes, so that a shell still reads three |
| Go to it | moves the camera to look at it the way it looks now, far enough to see the whole of it; a cut, as **Go to** is |
| Open in the Map screen | opens the map's body in a tab, as the list of its archive opens it, and shows the Map screen with what is selected here selected there, where an entity is moved, turned, linked and retyped |

What the place names depends on what was clicked:

- **An entity**: its own place among the map's entities, the number `rpf map-entity` takes.
- **An instance of a prop or grass list**: the list's place after the entities, which is the
  number the Map screen gives the list's box. ⚠ The instance has no number of its own: the section
  gives its position, and the tint shows which one it is.
- **What an interior draws**: the entity that places the interior. Everything the interior draws is
  tinted, and the position, rotation and scale are that entity's.

The click is answered on a thread of its own, against the triangles of each model the device
holds, so a click through a gap between the meshes of a model selects what stands behind. ⚠ A
triangle is met whatever its texture cuts away. ⚠ A model that is not on the device is not drawn,
and is not selected: a click cannot mean what a person does not see. ⚠ The level of detail tested
is the one the model's own distances give at a level-of-detail scale of 1; at another scale the
level drawn may be another. ⚠ The address holds no identifier of the entity beyond its place: the
verbs that take the address take none.

`scripts/shots/gta6_world_pick.shots` draws it: a click on a building with the panel open, the
same thing opened in the Map screen, and a click on the sky.

## Moving a thing

An entity selected in the view is moved, turned and scaled where it is selected, with the fields
and the manipulator the GTA V World screen has
([moving and deleting a thing](GTA_V_World_Viewer.md#moving-and-deleting-a-thing),
[the manipulator](GTA_V_World_Viewer.md#the-manipulator)): the same section of the panel and the
same handles painted over the frame. No project is asked for.

- **The edit lives in the map's document.** The body of the entity's map is opened as a document
  behind the screen, as **Open in the Map screen** opens it, or the one already open is used. A
  change is one step of that document's history, made by the placement the Map screen makes
  (`or_world_gta6::edit`): the entity's position, turn or scales alone, and the corners of the map's
  extents that grow to hold it. Several fields typed before one Enter are one step that holds
  each typed part. **Undo** and **Redo**, on this screen, step the document last changed here.
- **A drag is drawn while it runs.** While a handle is dragged the entity is drawn under the
  pointer: the frame lays the picked instance through the shift of the drag, with nothing changed.
  Letting go is one step of the document, and the shift stands until the map is read again and
  draws the entity there itself, so it never jumps back; **Escape** gives the drag up and changes
  nothing. ⚠ The instance is culled by where it stood: dragged out of a view its old place has
  left, it is not drawn until the drag ends.
- **The world draws the document.** Once a frame the session draws each such map as its document
  holds it, in place of the body its archive holds: the body the document writes back, read as the
  streamer reads an archive's, so an edit, an Undo, and a move made on the Map screen in a map this
  screen changed, all show at the next selection. Nothing is read again but that map, on the
  streamer's own thread, and the far model does not stand in for it meanwhile. A document closed
  gives its map back as the build has it, and a world started again, or one whose index was built
  again, is laid afresh.
- **Whether it still fits is said at once.** Under the fields the panel says, of the map last
  changed, whether a save into a copy of its archive would write a patched copy, whose table the
  game still accepts, or would need a rebuilt archive, which the game refuses, with the reason the
  save itself would give ([GTA_VI_Builds.md](GTA_VI_Builds.md#a-patched-copy)). A worker plans the
  save as File ▸ Save into a copy of the archive… plans it and writes nothing; the line reads
  *Checking…* meanwhile, and an Undo or a later change asks again. A move, a turn and a scale keep
  the body's length; whether its chunks still deflate into their places is what the plan answers.
- **Saving.** Nothing is written until the document is saved, and never into the build; Save As
  writes the body as a file of its own. The panel says so under the fields.

Refused, each with its reason:

- **An instance of a prop or grass list**, which has no record of its own, and **what an interior
  draws**, which the entity that places the interior places: the Selection section shows no tool,
  no field and no Delete for them, the manipulator is not drawn, and the section says why. What
  was clicked is known from the click itself, so nothing is read and no document is opened.
- **A pose that is not finite**, and a tree that lacks a value the placement sets: nothing of the
  tree changes.
- **A map whose document is written back as no body**, as after an edit elsewhere that left its
  tree in no shape the writer lays out: no save could hold the change, so it is refused when it
  is asked for, with what the writer said.

⚠ A map changed on the Map screen alone, never from this screen, is drawn as the build has it. ⚠
The archetype's box is known only where a map types body that states it is open or was found by
the Map screen's search; elsewhere the extents grow to hold the position alone, and a warning says
so. ⚠ The body of a map is read and written back on the UI thread at each change of it.

## Taking a thing out

**Delete**, in the Selection section, by Edit ▸ Delete and by Delete's key while the view holds the
keyboard, takes the selected entity out of its map: the removal `rpf map-entity remove` and the
Map screen make (`or_world_gta6::edit::entities`), with every index past the entity lowered in its
map and in each map that names it, its children made orphans, its parent's count of children
lowered and the entities' extents recomputed.

- **The world's index names the maps to renumber.** For each map the index states the maps its
  level-of-detail parents lie in. The maps that name the entity's map are the rows that state it,
  and the entity's own parent map is the row of that name: no scan of an archive is asked for,
  and the maps may lie in any archive of the build. ⚠ The index states the build as it was
  indexed, not a document: a map an open document links to this one since is found among the open
  documents, read as their trees stand. ⚠ A map whose body did not read when the index was built
  has no row, so that it names this map cannot be known here.
- **Only those bodies are read, on a worker.** The job list shows it with its progress and stops
  it; a body a document holds is read from the document. A body that does not read refuses the
  removal, as the index says it is renumbered. One removal runs at a time, and the button is
  greyed meanwhile.
- **One step of Undo across the maps.** Each body the removal changed is a document, opened behind
  the screen where it was not open, and takes the removal as a step of its own history; the steps
  are kept as one. Undo on this screen takes all of them back, every byte of each body, and Redo
  makes them again; an Undo asked of any one of those documents, on any screen, takes the others
  with it. ⚠ A step that is no longer the next of its document, because that map was changed
  since, stays, and a warning names the map. ⚠ A map changed or closed while the others were read
  refuses the removal: make it again. So does one opened meanwhile that holds another body than
  the worker read, and a document that cannot take its step: every document is found or opened
  and seen to take a step before any takes one, so a removal one map cannot take is made in none
  (`a_removal_one_of_its_maps_cannot_take_is_made_in_none_of_them`,
  `a_map_opened_as_another_body_while_a_removal_read_it_keeps_what_its_document_holds`).
- **The document must hold what is selected.** A click names an entity by its place in the map
  the world draws, and the world draws a document only once this screen changed it. Where the
  body the document writes holds another archetype or another position at that place, as after
  an entity taken out on the Map screen, a move, a turn, a scale and a removal are refused with
  the reason and change nothing
  (`what_is_selected_is_changed_and_taken_out_only_where_its_maps_document_holds_it_at_its_place`).
- **The world draws each of them from its document**, and nothing is selected afterwards.
- **It no longer fits.** A removal shortens the body, so the line under the fields says a rebuilt
  archive, which the game refuses.

An instance of a list and what an interior draws are refused as they are for a move. The entity
that places an interior cannot be selected as itself: a click on what it draws selects that. The
removal's own refusals are said as it says them: the one child of a far model, a far model that
still has children, and a child whose form no orphan of the build has.

## The keys

The view reads its keys as the GTA V World view does ([the keys](GTA_V_World_Viewer.md#the-keys)),
through the same code (`src/ui/panels/world_viewer_keys.rs`):

- A field that holds the keyboard takes its keys. The view reads one only while it holds the
  keyboard itself, or the pointer is over it and nothing else does, so a letter typed into a field
  of the panel does not fly the camera.
- The tools (**2**, **3** and **4**) and letting go (**Escape**) are commands of the World place,
  on the keys a person bound them to. The Escape that leaves a clean frame, or gives a drag up,
  lets nothing else go.
- **Undo**, **Redo** and **Delete** are the app's commands, run by the view while it holds the
  keyboard.
- The keys that fly (W A S D, Z Q S D, the arrows, E, Space, C and Shift) are read raw.

`scripts/shots/gta6_world_edit.shots` draws all of it: a click on a building with the manipulator
on it and the panel scrolled to its tools, the building held mid-drag up its arrow and then let
go, Undo by its key, a tower beside it taken out and put back by one Undo, and a tree of a prop
list, where no tool is offered. Run on build 1.0.2.1 on 2026-11-30, lit by a baked pack: the
moved building fitted its place, and the tower's removal renumbered five other maps of the same
archive and shortened its body by 160 bytes, which the panel said needs a rebuilt archive. ⚠ The
removal refuses an entity that is the one child of its far model, as the first building is: a far
model is never left with no child (`MapGrowError::ChildCount`).

## Time, weather and what streams

- **Hour** sets the hour of the day: what is placed for some hours draws inside them, and the world
  is lit by its day at that hour. It stops a running day, so the Time bar shows the same hour.
- **Weather** sets the weather the day is drawn in; it is the same weather the model viewport's
  Time bar sets.
- **Story pack** and **Shared minigames** stream the maps those packs add.
- **Script-managed groups** lists every group of the index with its maps; a group ticked streams in.
  The line under it says whether the groups on are the game's own at this hour or the ones chosen,
  and the field above the rows keeps those whose name holds the text typed.

## Capture

The **Capture** section of the World panel makes a frame that can be drawn again.

- **Clean frame** draws the world alone over the whole window, with no panel, line or toast over
  it. Escape brings the panels back.
- **Copy the camera** copies where the camera stands and looks as one line,
  `world camera X Y Z YAW PITCH FOV`: metres, then the yaw, the pitch and the vertical field of
  view in degrees. A yaw of zero looks along +Y and a growing yaw turns towards −X.
- The field under it takes such a line and puts the camera there on Enter.

Each of these jumps, like **Go to** and a click on the overhead map, is a cut: the exposure is taken
again at the new place rather than adapted from the old one.

A shots script reads the same line, sets the hour, waits for the world to settle (in the plain pass,
which meters no frame, without waiting for the exposure; and until the world's thread has selected on
every model it was told of) and measures
the frame against a reference image ([screenshots](../guides/Development_Workflow.md#screenshots)).

`scripts/shots/gta6_world_reference.shots` is such a script kept in the tree: a city block, an
interior, open country, the sea and a view from height, at noon, dusk and night, in the base game
and with every mode on, clear and in the rain, each stop settled and converged, then shot and
dumped. A run of it before a change is that change's reference, and
`scripts/shots/gta6_world_reference_compare.shots` holds a run after the change to it: each shot by
its mean difference and by the share of its pixels more than 16 levels apart, each dump field by
field over the fields two runs hold alike. The frames are lit by the game's passes only where
`OPENRAGE_GAME_PACK` names a baked pack. What a dump holds nothing of (the vertices, the materials, the textures, the index's rows,
the lights, the occluders and the day's values) is held by digests the suite
`the_world_reads_as_its_reference_says` takes of the install. No frame of a game and no digest of
one is kept in the tree; [the reference of the GTA VI World
screen](../guides/Development_Workflow.md#the-reference-of-the-gta-vi-world-screen) has the
commands, the bounds and what each of the three can and cannot catch.

## Limits

- A far stand-in's card is baked from its species' own model, not read from the game's own atlas,
  and its colour and normal are the bake's, not the game's.
- A cut-out surface cut by its first level sparkles as the camera moves.
- A tree's own imposter model, which the game draws as a card, is drawn as a plain mesh.
- An interior's contents come and go at their distance with no fade, and draw at every hour.
- The atmosphere scatters light once, so the sky and its light are dimmer than the game's; the
  clouds are not drawn. The exposure is metered on the moment's light, not on the frame drawn.
- A light falls off by the frame's own curve; capsule and area lights draw as points, a spot's inner
  cone is the frame's, and coronas and light volumes are not drawn. A distant light with no partner
  is not drawn.
- The water has no waves, reflection or refraction, and its colour by place (the level's fog atlas)
  is not read: one medium colours all of it by depth.
- The occluders hide whole chunks, never an entity alone.
- A blended surface casts and receives no shadow.
- A change set's conditions are not evaluated: every change set read counts.
