# Cutscene playback

How OpenRage lists a game's cutscenes and plays one: its cast on their clips, its camera cut from
shot to shot, in the world viewer.

## GTA V

A GTA V cutscene, Legacy or Enhanced, plays from its `.cut` in the Document panel. The cutscene
is read from the decoded `.cut` (`crates/runtime/or-anim/src/cutscene/mod.rs`), its clips and
its cast's models are read from the active install on a worker
(`src/state/cutscene/load.rs`), and each frame poses the cast and places the camera at the
playhead (`src/state/cutscene/mod.rs`). Nothing is written to the install.

### Where a GTA V cutscene's files are

A cutscene is a `.cut` and one clip dictionary for each section of its clips, `<name>-<n>.ycd`
from `-0`, side by side in a `cuts_*.rpf` archive of the base game or of a DLC pack. The `.cut`
is a PSO metadata document whose root is `rage__cutfCutsceneFile2`. It lists its objects (peds,
props, vehicles, the camera, lights, audio, subtitles and the managers), its load events and its
playback events with their times, the scene's place in the world (`vOffset` and the heading
`fRotation`, in degrees) and its total duration.

- **A section's clip of an object** is keyed by the object's `AnimStreamingBase`, which is the
  partial hash of its name, continued by `-<n>` and finished, so the camera's clip in the first
  section is the hash of `exportcamera-0`
  (`a_clip_key_continues_the_partial_hash_of_the_objects_name`).
- **Sections** start where the `.cut`'s flags say: at its `cameraCutList` times, its
  `sectionSplitList` times or every `fSectionByTimeSliceDuration` seconds, each less the range's
  start and inside the range; an unsectioned cutscene has one section.
- **A ped, prop or vehicle** names its model by `StreamingName`, the hash of the model file's
  name. A ped is its fragment's skeleton and its drawable dictionary's components: the drawable a
  variation event names for each component, else the first of it. A vehicle is its fragment, a
  prop its drawable. Each mesh takes the diffuse texture it names from the model's own textures
  or the dictionary of its name.
- **Placement.** An object stands where its clip's mover track puts it, relative to the scene;
  its bones are posed by the same clip. The camera's clip holds its position, its rotation (whose
  Y is where it looks and whose Z is up) and its vertical field of view in degrees.

The scene is drawn relative to `vOffset`, so the viewport's grid stands under the cast. A `.cut`
read with no schema snapshot reads the same, every name being looked up as itself and as its
literal hash (`a_cut_read_without_names_reads_as_one_read_with_them`).

### Playing a GTA V cutscene

Open a `.cut` (from Files, inside its archive) and choose **Play cutscene** in the bar above its
metadata. The view then shows:

- **The viewport**, through the cutscene's camera until the view is dragged or **Cutscene camera**
  is unticked, when it is a free camera; the corner says the time, the section and the camera cut.
  The cast is drawn in Solid or Material: a Shaded or Wireframe view is switched to Material.
- **The timeline**: play, pause and scrub, a row of the sections, a row of the camera cuts by
  name, and a row for each cast member spanning the times it is loaded.
- **The cast**, each with a box that hides it and, on hover, the file it was read from or why it
  has no model. What the worker is reading shows under the camera box.

**Show the metadata** returns to the metadata view while the cutscene keeps its place, and
**Stop the cutscene** ends it. A cast member is shown while its load event has loaded it, no
hide event hides it and its clip is in the section the playhead is in
(`the_timeline_loads_hides_and_cuts_as_its_events_say`).

Clip dictionaries standing beside a `.cut` opened from disk are read before the install's. With
no install chosen, the cast and the clips the install would give are left out and the view says
so.

### GTA V from the command line

`openrage-cli cutscene list --game <install> [--json]` names every `.cut` an install mounts with
its archive. `openrage-cli cutscene info <file.cut> [--json]` prints the duration, the place, the
sections, the camera cuts and the cast with each one's model hash; where the section
dictionaries stand beside the file, it marks which of them holds each object's clip.

### What GTA V playback does not do yet

- Lights, particle effects, sound, subtitles, fades and overlays are read as objects and not
  played. The world around the scene is not drawn.
- The camera has no roll, so a rolled shot is drawn level; depth of field is not applied.
- A variation event changes a ped's components only as it stands at the start: a later change
  is not followed. Texture variations, props worn by a ped and hidden components are not applied.
- A vehicle's wheels stand where its fragment places them and do not turn.
- A compressed (compact) animation block does not decode, and its object stands at rest.
- Checked by `the_timeline_loads_hides_and_cuts_as_its_events_say`,
  `every_corpus_cutscene_decodes_and_finds_its_camera_clip` over the corpus and
  `a_cutscene_of_the_install_finds_its_clips` over an install; nothing checks the pictures yet.

## GTA VI

A GTA VI cutscene is a single-scene anim-scene body of the story packs' cinematic scene folders,
read by `crates/io/or-io/src/gta6/cutscene/mod.rs`; `crates/title/or-title/src/gta6_cutscenes.rs`
finds them in an install and the `cin@` clip dictionaries they play. Both builds, Xbox Series and
PlayStation 5, are read the same way; only the Xbox Series build was read while it was written.

**What a scene states.** Its entities (characters, props, vehicles, cameras, lights, each with the
64-bit name hash of the model entry it uses), its sections (events, side-by-side composites, or a
section of another scene) and its play lists (sections one after another). A play list is laid out
into the clip each cast member plays and the camera's shots: each camera cut is one shot, with the
camera clip, the time-cycle modifiers and the lights its child events name. A cast member's clip
spans the whole play list and plays on the scene's clock; a camera clip spans its shot and plays
from the cut. The shot on screen at a time is the last to start at or before it, so the camera cuts
hard. ⚠ A scene states no place in the world: its origin is the identity and its clips move from
it, so the view sets it down where the World camera stands, and the origin and heading can be typed.

**The GTA VI cutscenes panel.** It sits beside the World panel on the World screen. It lists the
cutscenes of the GTA VI folder Settings ▸ Games names, searchable by name, on a worker; picking one
reads its scene and every clip dictionary it plays, on a worker. Then:

- the shared timeline shows a row of camera shots and a row per cast member with its clips, and plays,
  pauses and scrubs;
- **Cutscene camera** puts the World view's camera where the shot's camera clip puts it, with its
  field of view, and the World view streams the map around it; **Free camera** leaves it to the keys;
- each cast member is drawn in the World view where its clip's mover puts it and turned as the mover
  turns, by its model, read on a worker (`src/state/gta6/cutscene/cast.rs`): a character is put
  together from the character kit its model entry names, as the Characters panel puts one together
  ([GTA_VI_Characters.md](GTA_VI_Characters.md)), and posed every frame by its clip's bone tracks,
  each part skinned to the ped skeleton by bone name; a prop or a vehicle is the drawable or fragment
  the World index holds under its model entry's word, at bind pose. A member whose model is not drawn
  is marked there with its name instead, and the cast list says why; a box hides a member;
- the panel says the shot on screen, its time-cycle modifiers and the lights it switches on, and for
  each cast member its kind, its model entry's name, a vehicle's preset and an object's tint.

**On the command line.** `openrage-cli gta6 cutscene list <install>` lists the cutscenes, `--filter`
keeps those whose name holds a text; `openrage-cli gta6 cutscene info <install> <name>` prints the
play lists, the cast, the shots and each cast member's clips, `--playlist` picks another play list,
and both take `--json`.

**What it does not do yet.**

- The cast is drawn untextured, in the World view's plain pass, at its highest level of detail, and
  only once the World index is built; a character's skin and clothes take no textures or tints.
- A character is found only where the name resolver names its model entry: a kit's id is the hash of
  its name. A vehicle's or a prop's model is found only where the World index holds it, so one kept
  outside the archives the index reads is marked; a prop's own bones and a vehicle's wheels are not
  posed by the clip.
- A character's mover and bone tracks are applied as the GTA VI animation code reads them; facial
  tracks are not played. None of the drawing was checked on screen against a build.
- A camera clip's turn is read with Y forward and Z up, and its field of view as vertical degrees:
  inferred, not checked against the game. The World camera has no roll, so a rolled shot is shown level.
- Vehicle presets, object tints, time-cycle modifiers and lights are listed, not applied to what is
  drawn; time-cycle modifier names are hashes.
- A play list is the one keyed by the scene's own name; the others are counted, not played.
- A body with a physical section is refused by name; none was seen.
- Facial clips, subtitles, audio, ped asset and shadow events are not played.

The tests: `crates/io/or-io/src/gta6/cutscene/tests.rs` (the shot schedule, clip timing and reference
sections on hand-built scenes, and a value tree named by hashes alone), the app's
`a_cast_member_is_turned_by_its_mover_then_moved_to_it`,
`a_member_is_drawn_once_read_and_placed_and_not_while_hidden` and
`each_part_joins_the_body_skeleton_through_its_own_by_bone_name`, and the install-gated
`the_build_s_cutscenes_list_and_one_lays_out_with_shots_and_a_cast` of the command line, in the slow
tier, which reads a real scene of the build.
