# Crate reference

Where each crate and each part of the app sits, what it is for, the rules
between them, and the traps each one carries.

This is the tree as it stands. GTA V's formats are declared in `or-io`, and
the design is [OR_IO_Specification.md](../direction/OR_IO_Specification.md); what is left
of the programme that built it is [R66](../direction/Roadmap.md#r66-the-or-io-crate). Building, testing, lanes and CI are
[Development_Workflow.md](../guides/Development_Workflow.md).

## Layers

A crate's directory names its layer; the members are the root `Cargo.toml`'s
list.

| Layer | Directory | Crates | Holds |
|---|---|---|---|
| foundation | `crates/foundation/` | or-job, or-test-support, or-transport, or-update | building blocks that know no file format |
| io | `crates/io/` | or-gta6-script, or-gta6-shaders, or-io, or-io-macros, or-io-verify, or-kraken, or-media | GTA V's containers, descriptions, canonical writer and `#[record]` declarations, the GTA VI script decompiler, the front ends that translate GTA VI's shader programs, and the decoders for the audio and video in them |
| title | `crates/title/` | or-title | where the bytes live: editions, archives, DLC order, the VFS |
| domain | `crates/domain/` | or-addonped, or-content, or-depends, or-editor, or-interchange, or-maps, or-particle-model, or-particles, or-plugin, or-project, or-source, or-wardrobe, or-weapons, or-world, or-world-gta5, or-world-gta6, or-world-registry | the models of what is edited |
| runtime | `crates/runtime/` | or-anim, or-gta6-interchange, or-simulation, or-renderer | what is evaluated, simulated or drawn, and GTA VI's drawables to a glTF and back, which join a skin as the viewport does |
| tools | `crates/tools/` | or-cli, or-loader, or-shader-front, or-shader-tool, xtask | programs over the lower layers, and the repository's own tasks |
| app | `src/` | openrage | the desktop editor and the `openrage-cli` binary |

Dependencies run one way: foundation → io → title → domain → runtime → app. Tools sit outside the chain, and only the app depends on them. Each crate
imports the layer it needs by name and there is no facade crate, so a
wrong-way edge shows in the diff; `cargo tree -p <crate> -e normal --depth 1`
lists the edges.

- **Placement.** Code that needs to know where a file lives goes in
  `or-title`; code that needs only the bytes goes in `or-io`. Editing
  code goes below the app when a second application would want it; the YPT
  panels do not qualify.
- **Absent edges.** `or-anim` → `or-particle-model` (the previews share the clock in
  `or-transport`);
  and any dev-dependency
  pointing up, which is why `crates/title/or-title/tests/adding_a_title.rs`
  stops one call short of `or_editor::Summary`.
- **Edges that look wrong.** None points up the chain since `or-test-support`
  dropped `or-io` (P64, #334). One tool depends on another: `or-shader-tool` on `or-shader-front`,
  the DXBC shim, behind its `native-front` feature. The app depends on `or-cli` (its
  `or_cli::run` is all of `src/cli_main.rs`; `openrage-cli photo` draws with the
  editor's renderer, so it starts the `openrage` beside it as `openrage --photo`,
  `src/photo/mod.rs`, rather than `or-cli` depending on a renderer) and on `or-shader-tool`, which
  `src/state/game_pack/mod.rs` drives so that no rendering crate depends on a
  build tool. The app depends on every domain crate, `or-wardrobe` among them: the Wardrobe
  workspace plans and edits clothing through it (`src/state/workbench/wardrobe.rs`), and it reads
  `or-content` for the kinds of content to plan, adopt and start, so that it and `openrage-cli`
  list them once. It embeds `or-editor`,
  `or-particle-model` and `or-plugin`, and shares `or-depends`, `or-interchange`,
  `or-world` and `or-project` with `openrage-cli`; it reads `or-project` for the
  keys of its project file and for the plan, the build and the clean of the
  Project workspace, where the CLI reads it for `openrage-cli project`. The app
  and `openrage-cli` both depend on `or-source`: `src/state/workbench/cook.rs`
  recooks a saved source with it, `src/state/workbench/scan/mod.rs` finds the source
  folders with it, `src/state/workbench/build_cooker.rs` and `openrage-cli project build`
  hand a build the cook (`or_source::cook::cook_source`) and what each folder cooks to
  (`or_source::cook::describe`), and `crates/tools/or-cli/src/import.rs` makes sources of game
  files with it for `openrage-cli project import`, and `src/state/workbench/imports.rs`
  makes them from the app's Import game files… and Import into project; `crates/tools/or-cli/src/source.rs` and
  `src/state/workbench/geometry.rs` put a model into a source, and `src/state/workbench/originals.rs` checks a
  source against the game with `or_title::install::read_virtual_file`.

## Foundation crates

**or-job.** `Cancel`, `Progress` and `or_job::run`, the loop both
`openrage-cli` and the editor run a bulk job through. A per-item failure is
counted and never propagated, and an interrupt is checked between items.
Progress is counters a second thread reads rather than a channel, because a
frame needs only the current numbers; a job that is no loop, such as the
editor's defragment or overlay copy, publishes its own with `Progress::reached`.
`or_job::memory` is the memory a job's workers may take: the ceiling a worker puts on itself, the most it has
held, the machine's physical memory, and how many workers that allows side by side.
Work that runs side by side is bounded here too: `or_job::workers` is the
machine's cores less two, `or_job::side_by_side` maps a slice on that many
threads and gives the results in order (the editor translates a GTA VI
drawable's effects through it), and `or_job::Pool` runs tasks handed over time
and calls back each time its last worker finds none left (the renderer builds
a GTA VI pass on one, and keeps the driver's cache at that call).

**or-test-support.** Corpus discovery (`Corpus`), target inference and the
skip ledger for every suite; never hand-roll a `read_dir` over fixtures. A query
without a target returns Gen8 files only, which matters because a Gen9 drawable
read through a Gen8 reader returns plausible zeros rather than an error.
Staging a corpus is `crates/io/or-io-verify/tests/fixtures/README.md`.

**or-transport** is the previews' shared playback clock, and in `clock` the
frame and game clock and the random source a shots run fixes, which the
renderer reads.

**or-update.** OpenRage's own releases on GitHub, the package of this system and its
checksum, and an install's files replaced with the previous ones kept as `*.old`: the editor's
updater and `openrage-cli update` both run it. Package names follow `cargo xtask dist`.

## IO crates

**or-io.** GTA V's file formats: the RSC7 and RPF7 containers, the description
and canonical writer, and the declarations `#[record]` turns into owned values
and views. [OR_IO_Specification.md](../direction/OR_IO_Specification.md) owns its design and
[module tree](../direction/OR_IO_Specification.md#module-organisation), including the
description model in `desc`
([descriptions](../direction/OR_IO_Specification.md#descriptions)).
R66c folded or-rage-core, or-rage-types,
or-pack-build, or-pack-io, or-container and all of or-format-api except `names`,
which went with that crate in P63 (#335), into its modules; comments and history still use those names. Its
`bc7-encode` feature pulls in `intel_tex_2`, the workspace's one native link,
so CI builds it in its own step, and `or-source` turns it on for itself. `or_io::dds`, `or_io::awc`, `or_io::rel` and
`or_io::gfx` are ordinary code, not declarations, each behind a feature of its
name; `gfx` keeps a Scaleform movie's tags as bytes and converts it to SWF and
back. `or_io::rel` reads and saves a `.rel` container and types its items; its
`interior` module is the one that edits them, the interiors of a game data file
and their rooms ([below](#the-interiors-of-a-game-data-rel)). The binary world tables are ordinary code behind no feature:
`or_io::height_map`, `or_io::distant_lights`, `or_io::water_map`,
`or_io::world_blanket` and `or_io::nav_precalc`, and so are the streaming cache
files, `metadata.dat` and the audio sector grid (`or_io::cache_loader`,
`or_io::social_club_metadata`, `or_io::audio_world_sectors`) and the `.mrf` move
networks (`or_io::mrf`). The level's `water.xml` is ordinary code beside the other data
files, `or_io::gta5::data::water`: `CWaterData` types its water, calming and wave quads,
keeps every other element and attribute of the document for the save, and answers the
height of the water over a point. An item that states no corner is a quad at zero, as a
stripped level's file of both installs holds one, and an item that states some of its
corners is refused (`an_item_that_states_no_corner_is_a_quad_at_zero_and_saves_as_it_came`).
The mount of each of the owner's installs lists three water files, each typed whole and
saved to the bytes it came as: the level's own, of 504 water, 542 calming and 116 wave
quads; a stripped level's, of one water quad; and the one a pack of the update adds, of 62,
252 and 140 (`every_water_file_is_typed_whole_and_saves_to_its_fixed_point` in
`crates/title/or-title/tests/the_water_file_of_an_install.rs`, each install alone,
2026-11-25).
`gta5::script::decompile`
turns a script's bytecode into C-like source over the same reader as its
disassembler.

`or_io::meta`, behind the `meta` feature, is PSO, RBM, RBF0 and XML metadata
(`.ymt`, `.meta`, `.ymap`, `.ytyp`) in one `MetaInstance` tree. A writer
encodes against the file's own type table (`binary::layout::MetaLayout`) or one
`binary::synth` derives, and RBM round-trips only its decompressed payload.
`.ymt` is three formats, so dispatch on the leading magic. XML returns through
`or_io::meta::canonical`, a fixed point from the second cycle, never equality
with the original. A clean checkout has no schema snapshot: it spells a name it
cannot resolve `hash_XXXXXXXX` and imports PSO and RBM against the type tables
documents carry (`crates/io/or-io/src/meta/README.md`). XML whose root type
neither the snapshot nor the library declares reads as the tree its elements
state (`instance::parse_schemaless`), and a binary `.srl` needs no schema
(`meta::srl`). `meta::typed` declares by hand, over a document's own type
table, the roots of the world family, of scenario regions and of the ped
variation family (`CPedVariationInfo`, `CCreatureMetaData`). The ped family's types are also
declared in code, in the PSC's dialect with the bytes no member names
(`typed::ped_types`), and held member by member, offset, size and signature to the
type tables of the 1,832 staged variation and 9 staged creature RBM documents
(`every_declared_ped_class_is_the_table_the_documents_state`), so a record built
from nothing saves with no snapshot and carries the table every shipped document
does
(`without_a_snapshot_an_array_grows_by_a_copy_and_a_record_built_here_saves`);
the family's definition wins over a snapshot's, which leaves those bytes out. A
save refuses a variation whose `numAvailTex` or `numAvailProps` is not what its
arrays hold
(`a_count_the_arrays_do_not_bear_out_is_refused_before_any_byte_is_written`).
Creature metadata in RBF, whose tags carry no types, opens through an adapter
that reads the tags into the shape the typed members read and writes the members
back into the tags they came from (`typed::ped_rbf`): an untouched save is the
file's bytes
(`every_staged_rbf_creature_opens_typed_and_saves_byte_for_byte`) and a record
built from nothing is an RBF document
(`a_creature_built_from_nothing_writes_the_bytes_a_shipped_one_holds`).
The world family's four base classes are declared in code too (`typed::world_types`: `CMapData`,
`CEntityDef`, `CMapTypes` and `CBaseArchetypeDef`, each with the members its typed record names), so
a map or a type file built from nothing saves with no snapshot, as PSO, since an RBM class carries a
signature word that nothing derives; a record built into a file that arrived is conformed to the
class that file's own table states, and to the declaration where a PSO states none
(`an_entity_built_into_a_file_states_the_members_that_file_states`). The declaration wins over a
snapshot there, so every machine writes the same members. Read out of no save, as the copy an undo
of a deletion puts back (`to_value`), a record built here of one of the four classes is laid out as
declared too where a snapshot is installed, and never as the snapshot declares it, so the file made
from nothing that held it takes it back
(`a_record_built_here_goes_out_of_a_file_made_from_nothing_and_back_whatever_the_snapshot_declares`);
with none installed it is refused there as before. A record copied from another file carries
that file's tree, and a file whose table states no class for it takes it the same way: the last
entity of a map taken out and put back, and the first of a map made from nothing
(`the_last_entity_of_a_map_is_taken_out_and_put_back_as_it_was`,
`a_map_and_a_type_file_made_from_nothing_take_their_first_record_as_a_copy`); a member the class
lacks is refused and never dropped, and an RBM file refuses by its signature
(`a_copy_put_into_an_rbm_file_that_states_no_class_for_it_is_refused_for_its_signature`). The same
holds of a copy into a file that does state its class: a member that class lacks there is refused,
where the writer would drop it and say nothing
(`a_copy_whose_member_this_files_own_class_lacks_is_refused_rather_than_dropped`, and
`every_staged_tree_holds_only_members_its_own_type_table_states` for the rule it rests on, that a
tree as it was read holds no such member), and a copy that holds a record of a class the file lacks,
an extension of an entity, is refused by that class's name
(`a_copy_that_holds_a_record_of_a_class_this_file_lacks_is_refused_by_name_and_never_by_the_schema`).
⚠ A class a table only names, for an array that holds nothing, is no class to lay a record out by
(`a_room_put_into_a_file_whose_table_only_names_its_class_is_refused_by_name`).

⚠ **An installed snapshot takes no part in laying out what a document's own type table holds.** A
typed root that leaves the layout it arrived with (an array grew or shrank, a record was built or
copied in) is laid out from three sources in this order: the families declared in code, then each
class and enum its own table states, as the table states it, then the installed snapshot, for a
class the table neither states nor names (`type_tables::layered`,
`a_documents_own_table_outranks_a_snapshot_and_a_type_it_only_names_stays_empty`). A snapshot is of
one build of the game and a class grows between builds, so a class laid out by the snapshot demands
members the document's records do not hold and drops the ones only they hold. A class the table
only names stays declared empty whatever the snapshot declares of it: the class of an array that
holds nothing is written into a synthesised table, and the snapshot's class there would make a
process that installed one write other bytes than a process with none
(`a_record_of_a_class_the_table_only_names_is_refused_by_name_though_the_snapshot_declares_it`).

Before, a process with a snapshot took the snapshot's class over the table's, which is the refusal
two lanes measured on every shape edit of an Enhanced type file
([R70h](../direction/Roadmap.md#r70h-one-vocabulary-of-world-edits),
[R70m](../direction/Roadmap.md#r70m-interiors)): a copy of an archetype was saved without the two
members the Enhanced type files state and the staged snapshot lacks; a class the snapshot declares
with more members than the file was refused in the writer's words,
`'CEntityDef' is missing field 'lodLevel'`; and a parked vehicle copied into a file whose `CCarGen`
states a member the copy lacks was refused the same way with a snapshot and with none.

What follows from the rule, each on files built by hand as PSO and as RBM:

- **A record built for a class the document states takes the document's members**, each one no
  typed record names at its empty value, and a member the record sets that the class lacks there is
  refused by name
  (`a_map_has_an_entity_taken_out_and_one_built_whatever_the_snapshot_declares_of_its_class`,
  `a_region_takes_a_point_copied_and_a_point_built_whatever_the_snapshot_declares_of_its_class`). A
  scenario region that arrived is saved this way too, so a point built in one needs no snapshot.
- **A copy of a class the document states takes the members the class has there and the copy
  lacks**: a member its record types at the value the record holds, which is the engine's `init`
  where the file it came from stated none, and any other at its empty value
  (`a_parked_vehicle_copied_between_files_takes_the_members_the_file_it_enters_states`,
  `a_copy_of_a_class_the_file_states_takes_the_members_it_lacks_and_so_does_a_record_it_holds`).
- **A member set on a copy whose own file's class lacks it is held where the class has it in the
  file the copy enters**, and is refused there in the same words as in its own file where the class
  lacks it too
  (`a_member_set_on_a_copy_is_held_where_the_file_it_enters_has_the_member_its_own_file_lacked`).
- **One missing member is refused, by its name**: one the table states with a type no value is
  built for, a run of bytes nothing counts or a type byte no reader names
  (`a_copy_that_lacks_a_member_of_a_type_no_value_is_built_for_is_refused_by_name`).
- **A member the copy holds and the class lacks is still refused, never dropped**
  (`a_parked_vehicle_that_holds_a_member_the_file_it_enters_lacks_is_refused_by_name`).
- **An interior takes a room as a copy, a room built there, a portal and an attachment, and loses
  each**, whatever the snapshot declares of its classes
  (`an_interior_takes_rooms_a_portal_and_an_attachment_whatever_the_snapshot_declares_of_its_classes`).
  Left: a room built in an interior of an install, which is held on files built by hand only.

`crates/io/or-io/tests/a_shape_edit_is_laid_out_by_what_the_document_states.rs` holds these in a
process that installed a snapshot whose classes state fewer, more and other members than the files',
and holds each save and each refusal to what the same binary writes and says as a child that
installed none (`every_shape_edit_saves_the_bytes_a_process_with_no_snapshot_saves`). ⚠ An installed
snapshot is state of the whole process, set once and never removed, and a gate runs the tests of one
binary as threads of one process: a test that installs one makes every other test of its binary a
test with a snapshot, so such a suite is a binary of its own, and its process with no snapshot is
the binary run again as a child.

⚠ **A class the families declare in code is laid out as declared, whatever a table or a snapshot
states of it.** The ped variation and creature classes are declared in
`crates/io/or-io/src/meta/typed/ped_types.rs` with the bytes of a class no member names and with its
signature word, which neither a type table read back as classes nor a snapshot carries, so the
families come first of the three sources, and every class a root of those families reaches is
declared there. A ped variation takes a drawable as a copy and one built there, in a process whose
snapshot declares a member more of the drawable's class, to the bytes a process with no snapshot
writes
(`a_ped_variation_takes_a_drawable_copied_and_one_built_whatever_the_snapshot_declares_of_its_class`).
A document whose own table states such a class with a member the declaration lacks, or without one
it has, is refused an edit that changes its shape, by the name of that member, and saves an edit
that keeps it with every member it states (`parts_from_its_declaration`,
`a_ped_variation_that_states_a_class_otherwise_than_declared_is_refused_by_the_member_and_drops_none`).
Before, the first saved every record without the member and said nothing, and the second stopped on
the writer's words. A table gives a class the name the index of names has for its hash, which with
no snapshot installed is `hash_XXXXXXXX` for every class of a variation but its root, so the two
are held together by that hash and never by the name. Where a table parts from the declaration on
two classes the refusal names the one whose name hashes lower, in every process
(`a_ped_variation_that_parts_on_two_classes_is_refused_by_the_one_whose_name_hashes_lower`), and
only a GTA V type table is held to the declaration, never an RBF's tags or a GTA VI document's
tables (`only_a_gta_v_type_table_is_judged`). No `.ymt` of either install whose table states a class
of the family states one otherwise than declared, so the refusal meets no file the game ships: 0 of
1864 on Legacy and 0 of 1877 on Enhanced, every `.ymt` counted and not a sample (the install suite
below, 2026-11-27).

On both installs, one type file in fifty takes an archetype added as a copy and removed again, one
map in fifty its last entity removed and put back and an entity built there and removed again, the
first interior of one type file in ten a room, a portal and an attachment added as copies and
removed again, and one `.ymt` in twenty, where it is a ped variation, a drawable added as a copy,
one built there, and both removed again. Each step is saved, read back equal and saved again to the same bytes, in a process that installed the
staged snapshot as the app does and in one that installed none
(`a_sample_of_an_installs_typed_files_takes_a_shape_edit_with_and_without_the_staged_snapshot`
in `crates/domain/or-world-gta5/tests/a_shape_edit_of_an_install_saves_the_same_with_and_without_a_snapshot.rs`,
slow tier, 2026-11-27):

| Install | Edit | Files edited, 2026-11-27 | With no snapshot | With the staged snapshot |
|---|---|---|---|---|
| Legacy | archetype | 56 | 56 saved | 56 saved, to the same bytes |
| Legacy | entity | 336, and 52 more with none to take | 336 removals saved; 280 put back, 56 refused | 336 removals saved, to the same bytes; 336 put back, 280 to the same bytes |
| Legacy | built entity | 296, and 92 more that hold no entity of the class built | 296 saved | 296 saved, to the same bytes |
| Legacy | interior | 47, and 230 more type files with none | 47 saved | 47 saved, to the same bytes |
| Legacy | drawable | 94, and 120 more `.ymt` that hold none | 94 saved | 94 saved, to the same bytes |
| Enhanced | archetype | 58 | 58 saved | 58 saved, to the same bytes |
| Enhanced | entity | 352, and 48 more with none to take | 352 removals saved; 291 put back, 61 refused | 352 removals saved, to the same bytes; 292 put back, 291 to the same bytes, and 60 refused |
| Enhanced | built entity | 314, and 86 more that hold no entity of the class built | 314 saved | 314 saved, to the same bytes |
| Enhanced | interior | 44, and 244 more type files with none | 44 saved | 44 saved, to the same bytes |
| Enhanced | drawable | 96, and 118 more `.ymt` that hold none | 96 saved | 96 saved, to the same bytes |

The run with the snapshot proves more than the run with none only where a file states a class
otherwise than the snapshot declares it, which the suite counts: on Enhanced 58 of the 58 sampled
type files state `CBaseArchetypeDef` and 314 of the 314 sampled maps that state `CEntityDef` state
it with another set of members than the staged snapshot's class, and on Legacy none of 56 and none
of 296 does (the same suite, 2026-11-27). The Enhanced files state two members of
`CBaseArchetypeDef` the snapshot lacks, `hash_73B8AA83` and `padding1`, and the first of them in
`CEntityDef` (a reading of the same sample, 2026-11-27). The rooms of the sampled interiors and the
drawables of the sampled ped variations state their classes as the snapshot declares them, on both
installs. With the snapshot's class laid over the table's again where a root outgrows its layout,
none of the 58 Enhanced type files and none of the 44 Enhanced interiors passes, each copy saved and
read back as another value, and 292 of the 352 Enhanced maps read back as another value once the
entity is removed; the 96 ped variations save as before, their classes being declared in code (the
same suite with that order put back, 2026-11-27). An edit taken back before the file is read again,
as an undo does it, saves the bytes of the file as read, in every file of the sample. The suite
also holds each sampled file to what `first_member_missing` rests on, that a tree as it was read
lacks no member its own table states, which
`every_staged_tree_lacks_no_member_its_own_type_table_states` holds of every staged document and
`a_file_as_read_lacks_no_member_its_own_table_states_and_a_copy_from_a_narrower_class_does` of the
files built by hand.

⚠ **Left for the owner to rule: whether a snapshot may lay out any class of a document that carries
its own table.** The refusals in the table are of one kind. A map saved without the last entity of
its class no longer states that class, the entity put back into the file as saved is a copy of a
class the file lacks, and an RBM class carries a signature nothing derives, so a process with no
snapshot refuses it. A process that installed one lays the record out by the snapshot's class
instead, as it did before this change, with a zero signature, which no shipped file carries
(`a_copy_of_a_class_an_rbm_file_neither_states_nor_names_is_laid_out_by_the_snapshot_and_refused_with_none`):
on Legacy the 56 are saved so, and on Enhanced 1 is and 60 are refused for a member the snapshot's
class lacks. Those 56 of the 1323 lines of the Legacy measure and 61 of the 1360 of the Enhanced one
are every line on which the two processes part (the same suite, 2026-11-27). The rule that closes
it is that a document with a type table is laid out with no snapshot at all, which is
`type_tables::extend` in place of `type_tables::layered`: the two processes then agree on every
line, and a developer's machine loses the saves above, which no user's machine makes. The same
question stands for a root built from nothing, which has no table at all: a class no code declares,
an interior's say, is laid out there by the snapshot and refused with none
(`an_interior_built_in_a_type_file_built_from_nothing_is_laid_out_by_the_snapshot_and_refused_with_none`).
`crates/io/or-io/src/meta/typed/interior.rs` types the four records of an interior as members of
`CMloArchetypeDef`: `CMloRoomDef`, `CMloPortalDef`, `CMloEntitySet` and `CMloTimeCycleModifier`, each
with the members the installs state for it
(`each_record_types_the_members_the_installs_state_and_no_other`) and what a file states beyond them
carried (`a_room_renamed_saves_reads_back_and_keeps_the_member_no_record_types`). No class of the
four is declared for a file that states none, so a record is added as a copy of one the file holds.
A save refuses an interior whose room or portal attaches an entity past its list, whose portal names
a room it lacks or whose entity set holds two arrays of different lengths, in the sentence
`or_world_gta5::validate::check_interior` gives
(`a_broken_interior_is_refused_at_the_save_with_the_sentence_the_check_gives`). ⚠ A record held by
value keeps the tree it arrived as whatever a text read with no schema called it, `Item` for a room
(`a_text_type_file_read_with_no_schema_saves_its_interior_as_it_came_and_takes_an_edit`).
On type files built by hand, as PSO and as RBM, each of the four records reads to the values built
and an untouched save is the file
(`each_record_of_an_interior_reads_to_the_values_built_and_saves_to_the_same_bytes`); a portal whose
rooms are swapped, an entity moved between entity sets and a room added as a copy each save and read
back equal (`a_portal_whose_rooms_are_swapped_saves_and_reads_back`,
`an_entity_moved_from_one_entity_set_to_another_saves_and_reads_back`,
`a_room_added_as_a_copy_of_one_the_file_holds_saves_and_reads_back`); a portal, an entity set, a
modifier and an entity built here take the members the file's own class states
(`each_kind_of_record_built_here_takes_the_members_the_files_own_class_states`); a room of a text
read with no schema reads back equal after an edit of a member only an interior types
(`a_text_room_edited_in_a_member_only_an_interior_types_reads_back_equal`); and each typed member
reads the slot the engine's class declares, where a schema snapshot is staged
(`every_typed_member_of_an_interiors_records_reads_the_slot_the_engine_declares_for_it`). The install
suite is `every_interior_of_an_install_reads_typed_states_the_members_typed_and_saves_to_its_fixed_point`
in `crates/domain/or-world-gta5/tests/naming_every_scenario_point.rs`: it skips without
`OPENRAGE_GAME_ROOT`, and with it set it passes on the Legacy install (541 interiors in 2,763 type
files, 424 of the type files saved to their fixed point, 0 problems) and on the Enhanced one (556
interiors in 2,876, 439 saved, 0 problems), 2026-11-25. The staged corpus holds
no map or type file, so the census of `meta_census::` judges no world root and that run is what
holds them. What an install states for a parked vehicle, an occluder or the far lights is measured
by the suite of the records of a map, below. Left in
the interior records: whether a shipped interior with no room states the room class is not measured
(the refusal above is tested on a layout a test took the class out of); a portal that has not four
corners is left to the rule `interior-broken` and is not refused at the save; and the read views of
`crates/domain/or-world-gta5/src/archetypes/map_types.rs` still read the value tree, held to the typed records by
`the_read_views_of_an_interior_read_what_the_typed_records_read`. `or-maps` still builds the first
entity of an empty map and the first archetype of an empty type file and copies neither, and where
the donor was made from nothing the record built is to the byte the copy
(`the_first_record_an_operation_builds_is_to_the_byte_the_one_a_copy_of_another_files_gives`).
`crates/io/or-io/src/meta/typed/map_records.rs` types what a map holds besides entities, as members
of `CMapData`, for the data part of
[R70o](../direction/Roadmap.md#r70o-parked-vehicles-zones-lights-and-occluders). Each record has
the members every RBM map of both installs states for it and no other
(`each_record_types_the_members_the_installs_state_and_no_other`), with the type the file's own
table states:

| Member of the map | Record | Its members |
|---|---|---|
| `car_generators` | `CCarGen`, a parked vehicle | `position` (a vector); `orientX`, `orientY` and `perpendicularLength` (floats); `carModel` and `popGroup` (hashes); `flags` (an unsigned 32-bit word, stated whole); `bodyColorRemap1` to `bodyColorRemap4` (signed 32-bit); `livery` (signed 8-bit, `-1` where a class lacks it) |
| `box_occluders` | `BoxOccluder` | `iCenterX`, `iCenterY`, `iCenterZ`, `iCosZ`, `iLength`, `iWidth`, `iHeight` and `iSinZ`, each signed 16-bit |
| `occlude_models` | `OccludeModel` | `bmin` and `bmax` (vectors); `dataSize` (unsigned 32-bit); `verts` (a run of bytes behind a bare pointer, which the table states as counted by `dataSize` and aligned to 16); `numVertsInBytes` and `numTris` (unsigned 16-bit, stated whole); `flags` (unsigned 32-bit) |
| `time_cycle_modifiers` | `CTimeCycleModifier` | `name` (a hash); `minExtents` and `maxExtents` (vectors); `percentage` and `range` (floats); `startHour` and `endHour` (unsigned 32-bit) |
| `lod_lights_soa` | `CLODLight`, the far lights of a map | eight arrays under one subscript: `direction` (of `FloatXYZ`, three floats `x`, `y` and `z`), `falloff` and `falloffExponent` (of floats), `timeAndStateFlags` and `hash` (of unsigned 32-bit words), `coneInnerAngle`, `coneOuterAngleOrCapExt` and `coronaIntensity` (of bytes) |
| `distant_lod_lights_soa` | `CDistantLODLight`, where those lights stand | two arrays under the same subscript, `position` (of `FloatXYZ`) and `RGBI` (of unsigned 32-bit words), with `numStreetLights` and `category` (unsigned 16-bit) |

⚠ The far lights are two families in two maps: a map holds `LODLightsSOA` alone and names as its
`parent` a map of its own folder that holds `DistantLODLightsSOA` alone, with as many lights, and
light `i` has its `position` and `RGBI` in the parent and its eight other members in the child. A
save refuses a family whose arrays differ in length, in the sentence `or_world_gta5::validate::check`
gives (`far_lights_whose_arrays_differ_are_refused_at_the_save_with_the_sentence_the_check_gives`),
and `save_far_lights` saves the two maps together and refuses a parent that is not the one named or
that holds another count (`a_pair_of_far_light_maps_out_of_step_is_refused_at_the_save_with_its_sentence`);
the save of one map alone cannot see the other. A save also refuses an occlude model whose
`dataSize` is not the count of its bytes, in the sentence the same check gives
(`an_occlude_model_whose_size_misses_its_bytes_is_refused_at_the_save_with_the_sentence_the_check_gives`).
Over the sources of a pack `or_maps::rules` reports what the check finds of a record under
`records-broken` and not with the LOD hierarchy
(`a_record_of_a_map_that_a_save_refuses_is_a_finding_of_its_own_rule_and_not_of_the_lod_hierarchy`),
and holds a map of far lights to the distant lights of the map it names as parent where the pack
holds both, under `far-lights-out-of-step`
(`a_map_of_far_lights_is_held_to_the_distant_lights_of_the_map_it_names_as_parent_in_the_pack`).
What a file states beyond the typed members is carried
(`a_parked_vehicle_moved_and_given_another_model_saves_reads_back_and_keeps_what_no_record_types`),
and a member a file's own class lacks reads as the engine's `init` and refuses a change
(`a_member_a_files_own_class_lacks_reads_as_the_engines_init_and_refuses_a_change`). No class of
the seven is declared for a file that states none: a record is added as a copy of one the file
holds, one built here takes the members the file's own class states
(`each_kind_of_record_built_here_takes_the_members_the_files_own_class_states`), and a map made from
nothing, whose declared `CMapData` states none of the six members, refuses one by the member's name
(`a_map_made_from_nothing_refuses_a_record_its_class_has_no_member_for`). ⚠ An RBM table states a
run of bytes that another member counts, and `type_tables::of_rbm` now states it so, where it gave
a type no layout could be made of: a map that holds an occlude model is laid out again by its own
table when it outgrows the layout it arrived with
(`an_occlude_models_bytes_are_changed_and_resized_and_a_count_that_misses_them_is_refused`).
⚠ That layout sizes a block for each run of bytes and a run is read back as its block to the block's
end, so the RBM writer (`crates/io/or-io/src/meta/binary/rbm/writer.rs`) refuses, as a layout
outgrown, a run of another length than its block: two occlude models of other lengths that change
places, or one put where another was, are laid out again and neither is written over the other
(`occlude_models_of_other_lengths_that_change_places_save_and_read_back`). Read with no schema, a
record that is an element holding nothing, `<LODLightsSOA/>` or an `<Item/>`, is a record that
states no member
(`a_text_map_whose_record_is_an_element_that_holds_nothing_opens_and_saves_as_it_came`).
On maps built by hand, as PSO and as RBM, each record reads to the values built and an untouched
save is the file (`each_record_of_a_map_reads_to_the_values_built_and_saves_to_the_same_bytes`); a
parked vehicle moved and given another model, a box occluder resized, a time cycle modifier's hours
changed and a far light changed in both families each save, read back equal and save again to the
same bytes (`a_box_occluder_resized_saves_and_reads_back`,
`a_time_cycle_modifier_whose_hours_change_saves_and_reads_back`,
`a_far_light_moved_in_both_families_saves_both_maps_and_reads_back`); and each typed member reads
the slot the engine's class declares, where a schema snapshot is staged
(`every_typed_member_of_a_maps_records_reads_the_slot_the_engine_declares_for_it`).

The install suite is
`every_map_of_an_install_reads_its_records_typed_states_the_members_typed_and_saves_to_its_fixed_point`
in `crates/domain/or-world-gta5/tests/what_a_map_holds_besides_entities.rs`, in the slow tier, and what
it judges of its census is held in the default tier on records built by hand
(`crates/domain/or-world-gta5/tests/the_census_of_a_maps_records_holds_on_records_built_by_hand.rs`,
over the module both share, `crates/domain/or-world-gta5/tests/support/map_records.rs`): it skips
without `OPENRAGE_GAME_ROOT`, and with it set it prints the census, holds the typed members to the
ones the records state, reads every map typed against the read views of `or-world`, saves every
map that holds such a record, and saves again, with the two in each other's place, each map whose
first two occlude models hold other counts of bytes. Run on 2026-11-25 it passes on both installs.
It reads 19,392 maps of the Legacy install (19,388 RBM, 4 PSO): 47,946 parked vehicles in 1,845
maps, 30,106 box occluders in 299, 3,101 occlude models in 345, 13,062 time cycle modifiers in 1,063
and 363,775 far lights in 737 pairs of maps, and each of the 4,728 maps that hold such a record
saves untouched to the bytes it was read from, with 0 problems. Of the Enhanced install it reads
19,956 maps, all RBM: 48,600 parked vehicles in 1,900 maps, 29,391 box occluders in 295, 3,062
occlude models in 341, 13,347 time cycle modifiers in 1,089 and 363,768 far lights in 743 pairs, and
each of the 4,817 maps with such a record saves to the bytes it was read from, with 0 problems.
Every RBM file of both installs states the same members. Of the maps whose first two occlude models hold other counts of bytes, 322
of 322 of the Legacy install and 318 of 318 of the Enhanced one read back what was saved with the
two in each other's place and save again to the same bytes. An occlude model's `dataSize` is the count of the bytes read behind `verts`
in every model of both installs. No map holds both families of far lights, each map that holds
`LODLightsSOA` has one parent in its folder, and no parent is named twice. The four PSO maps of the
Legacy install hold none of these records, and state older classes where they state one: two a
`CCarGen` with two members no name is known for and with neither `popGroup` nor `livery`, two an
`OccludeModel` without `flags`, and two a `LODLights` array of a `CLODLight` of another shape in
place of the two families. A map carries untyped besides: `containerLods`, of which no map of
either install holds an element;
`instancedData`, whose `GrassInstanceList` holds 88,267 batches in 515 maps of Legacy and 88,331 in
515 of Enhanced and whose `PropInstanceList` holds none; and `block`, six members about the export.
Left: a map made from nothing, and a file that holds no record of a kind, takes none, since an RBM
states no signature for a class it does not hold; `numStreetLights` is no more than the lights of
its map in every map of both installs and no save holds it to that; no bit of a word stated whole
is named; and `or_maps::changes` says that a map differs in these records and names no member.
`meta::typed::weapon` declares the weapon family, the roots `CWeaponInfoBlob`, `CWeaponComponentInfoBlob` and
`CWeaponModelInfo__InitDataList`, whose files the installs ship as XML text: its types are `typed::weapon_types`, a record keeps
the value tree it was read from so that a member no type names (a `ref` to a named item, a null pointer, a shape that differs from
file to file) arrives in a save as it came, and a save is the canonical XML
(`every_weapon_file_of_the_install_opens_saves_and_arrives_as_it_was`, install-gated). `weapon::reload` is what a build's reload
calls for a text `.meta`.
`gta5::formats::Format::open_declared` reads a declared format as its owned root
where there is one, the one dispatch that a build's reload and `openrage-cli
search --verify` share.
The snapshot's
path names its serialised shape (`SNAPSHOT_FORMAT`), because a tree with
another type model cannot decode it: a change to anything it serialises stops
`the_snapshot_format_names_every_shape` compiling until the shape is listed and
the format raised. `or_io::meta::shipped` holds the types shipped files declare
and the PSC corpus does not, and is additive: it never replaces a type the
snapshot declares, so a file naming nothing in it types exactly as without it.
Its suites are `or-io-verify`'s `meta` binary, and the layouts are the local
[Meta_Binary_Formats_Specification.md](../extra/Meta_Binary_Formats_Specification.md).

`or_io::gta6`, behind the `gta6` feature, is GTA VI's formats as ordinary code, since no source names
their fields: a name says the role a field was measured to play, and nothing there is a declaration
([GTA_VI_Builds.md](../features/GTA_VI_Builds.md) owns what is read, saved and refused).

| Module | Holds |
|---|---|
| `container::rpf::rpf9`, `rpf9_scan`, `rpf9_write`, `rpf9_grow` | the archive's clear header and the refusal of its encrypted table; the scan that finds bodies by their bytes, its kinds, families and roles, and the scan kept as bytes; a resource written as a loose file; a section grown or shrunk with every typed pointer moved |
| `gta6::headerless` | the headerless resources by role (drawable, fragment, bound, dictionary, navigation cell and octree, cloth, particle effects list and the small ones), and the writers that put an edit back in place or lay a part out anew |
| `gta6::ttpf`, with its `ttpf_write`, `ttpf_relayout`, `ttpf_slice` and `ttpf_calibrate` files | a texture pack read, saved, a texture given another shape, one slice replaced, and a pack's side of a calibration |
| `gta6::bcpack` | the console's entropy coder over BC blocks: `rans` and `tables` the entropy layer, `bc1` the BC1 rebuild through its built-in tables, `planes` the BC1, BC3, BC4 and BC5 rebuild through tables, `calibrate` those tables fitted from the user's packs, `supplied` the tables read from a file the user supplies; `Decode` counts the blocks a fitted table drew, those that speak against supplied tables and the BC1 blocks only one table stands behind, `Standing` is what the checks of a supplied file found by mode, and `Reading` is what a read may be called |
| `gta6::hash`, `gta6::names`, `gta6::texture_names`, `gta6::map_names` | the two data hashes; the vocabulary harvested from bodies, the name each model states of itself and the textures each model binds; the rules a texture's name follows from its drawable's, and the use label of a texture with no name; the rules a map's name follows from another map's |
| `gta6::anim`, `gta6::anim_scene`, `gta6::move_network` | animation resources read and written; anim scenes; a MoVE network's node outline |
| `gta6::map` and its `map_grow`, `map_links`, `map_lights`, `map_lanes` and `map_world` files | map placement and archetypes typed from a body's own class table, entities added and removed, level-of-detail and interior links, lights placed in the world, the lane graph joined, and the census, index and grid over many bodies |
| `gta6::map::index_types`, `gta6::map::lights_lod` and `gta6::map::lights_index` | three readers of a body by member hash that the World screen's index and lights are built from, each member checked against the body's own class table: the group a script-managed map is switched with, a time archetype's hours and an archetype's load flags; a map's level-of-detail lights, distant lights and reflection probes; and one `LightRow` for each light an archetype holds. `lights_lod::tests::model`, a map body made up by hand, is built outside a test under the `made-up` feature |
| `gta6::text`, `gta6::text_language` | a text table read and written; the language a table has by the order a change set registers its archive |
| `gta6::audio_data`, `audio_tables`, `audio_links`, `audio_radio`, `gta6::dialogue` | audio game data and the items a table lays out, what they link to, the radio's stations joined to their streams, and dialogue lines joined to their audio and their subtitles |
| `gta6::ui_tree` | an RBF0 document as a strict element tree |
| `gta6::ped_catalogue` | a ped catalogue's asset kits and set kits, typed from the value tree by member name |
| `gta6::mission_tables`, `gta6::script_bodies` | a script body's mission state tables, found by its block table; the script archives' opaque bodies, stated and never read |
| `gta6::save` | the three save containers: a story save as an owned value, a record read, a packed copy refused |
| `gta6::save_codec`, `gta6::save_crypto`, `gta6::save_stats` | a console story save's file `0` opened and saved through its cipher, LZ4 and tag, and file `1` restated; its stats read by key |
| `gta6::save_story` | a story save's player blocks read and edited: items and cash by place, unlocks, character flags, physique, completed content, discoveries |
| `gta6::other_bodies` | the bodies a scan names by their head |

⚠ `gta6::save` was written from a description of the layout with no save at hand, so its tests hold
it to that description and to nothing a game wrote. A member a typed reader of `gta6::map` or
`gta6::anim_scene` uses is checked against the body's own class table first, and a body that states
another layout is refused and stays the generic tree.

**or-gta6-script.** GTA VI's script bytecode decoder, lifter, IR analysis passes, decompiler,
disassembler, assembler and compiled-program patch writer: a script as readable source, from a
compiled program (`program`, `decode`, `lift`) or from a lifted listing (`listing`), through the
passes `options` names to `print` and `emit`; `compiled` is the plain instruction listing of the
same bytes ([GTA_VI_Script_Decompiler.md](../features/GTA_VI_Script_Decompiler.md)). Extracted from
`or-io` so crates that only read or write RAGE file formats do not compile the script decompiler.

**or-gta6-shaders** turns GTA VI's shader programs into naga IR, in Rust. `dxil` reads a
container that holds bitcode. `rdna` reads GTA VI's Xbox programs, which ship as native
GPU code: `decode` the instruction words (its opcode numbers are `opcodes`, generated
from Mesa's table, MIT, and listed in `LICENSE-third-party.md`), `cfg` the control-flow
graph, `sym` where each scalar register's value came from, and `to_naga` the lowering of
a pixel, vertex, mesh or compute program, which refuses by name (`NotTranslated`) what it
does not model. `rdna_bind` joins each resource of a translated module to the binding
record its package lists and to the name the effect container's table gives the register,
and refuses by name (`Unbound`) a program the renderer has nothing to give. Every test of
`rdna` assembles its input from the encodings' field layouts and none reads a game file.
`program` takes one program through the front end its payload needs, and `shading_pass` and
`frame_pass` translate, feed and link the passes the app's Shaded draws a model and lights a
frame with. The crate depends on `or-io`'s `gta6` feature; `or-cli`, `or-shader-tool` (its
`device-check` feature) and the app depend on it, and it holds no C++: the DXBC shim stays in
`or-shader-front`.

**or-io-macros** is `#[record]`: one declaration makes the owned struct, its raw
layout, its description and its view, with the layout proved at compile time.

**or-io-verify.** `publish = false`: the checks that read what `or-io` does not
ship. `testimony` is the recorded testimony and its check
([Oracle_Testimony.md](../guides/Oracle_Testimony.md)); `diff::structural` compares two
descriptions by position, never by name; `census` counts instances off their
natural alignment and what a save leaves null. The per-format gates are
`crates/io/or-io-verify/src/gates.rs`, which `declared_gates!` writes as a
format's tests. No other crate depends on this one, so `or-cli` and the app
never build `or-test-support`. The compiled readers the gates once compared
against went with `or-asset` in R66f; the checks that outlived them are the
recorded testimony and the behaviour baselines
([Oracle_Testimony.md](../guides/Oracle_Testimony.md)).

**or-kraken.** Decodes Oodle Kraken, the compressor most of RDR2's larger bodies use, through the
pure-Rust `oozextract` port of ooz, vendored in its `oozextract` directory with one fix and without its asynchronous readers. It is a crate of its own so that the port's panics end in it
(`.cargo/config.toml` compiles it with LLVM, which unwinds, where the rest of a development build is
Cranelift, which does not) and so that the port's unstated licence stays out of `or-io`, which
reaches it only through its `oodle` feature. It hands the port one 256 KiB quantum at a time, since
the port reads a stream's first eight literals only once, and refuses by name a chunk the port cannot
read.

**or-media.** Decodes audio and video behind one interface, in OpenRage's own Rust
([recorded](../direction/Project_Context.md#every-media-format-is-decoded-in-rust-inside-the-tree-2026-10-05)).
A `Source` opens from a movie's bytes (`or_media::open`) or from one stream of a parsed `.awc`
(`or_media::awc::open`), states its `MediaInfo` (codec, channels, sample rate, frame size and rate,
duration), and opens an `AudioStream` of interleaved `i16` or `f32` samples or a `VideoStream` of
RGBA frames, each seekable where its format allows. `Decoders` is the one table from `Codec` to
decoder: PCM16, RAGE ADPCM and MP3 are rows that call the decode `or-io` keeps, a codec with no row
is refused by name (`MediaError::NoDecoder`) while its info still reads, and the first row for a
codec decodes it, so a row an embedder adds with `Decoders::with` never outranks a built-in one.
Bink 1, Bink 2 and Bink audio (DCT and RDFT) are rows too, decoded by the port of FFmpeg's decoders
in `crates/io/or-media/src/bink`, and the port of NihAV's in `crates/io/or-media/src/bink2` with the
in-loop filter and the clamp of a vector that RAD's `bink2w64.dll` shows (`crates/io/or-media/src/bink2/filter.rs`), over
the container in `crates/io/or-media/src/bik.rs`:
`bik::Pictures` yields a movie's planar 4:2:0 pictures, `bik::audio_track` the sound of any one of
its tracks, and a `VideoStream` converts a picture to RGBA. XMA is a row, decoded by the port of
FFmpeg's WMA Pro decoder in `crates/io/or-media/src/xma`. GTA VI's codec 2 is a row, `crates/io/or-media/src/spectra.rs`: an inverse FFT per block, each block's missing Nyquist term restored from the overlaps, and `or_media::spectra::replaced` writes one from a WAV. The app adds no row; a Bink 2 movie's
sound is a Bink audio track and decodes through the Bink audio rows; a `KB2n` movie's DCT track has
a row of its own, `Codec::Bink2Audio`, since its blocks state a band's step in seven bits and a
span's signs after its values. A multi-channel `.awc`
stream's blocks stay `or-io`'s to de-interleave, so the table is only asked whether it decodes each
channel's codec. ⚠ **The crate's licence is the strictest of any file in it**: AGPL-3.0-only
today, for the Bink 2 port of NihAV's Rust, over the LGPL-2.1-or-later Bink 1 and XMA ports from FFmpeg n7.0, and the
Bink 2 filter is derived from a proprietary DLL, which the review before publication weighs (owner, 2026-10-06).
Each ported file opens with a header naming origin, upstream path, revision and licence, and
`LICENSE-third-party.md` lists it; `or-io` stays MIT. It depends on `or-io`'s `awc` feature
alone, and `or-io` never depends on it.

### The interiors of a game data .rel

`crates/io/or-io/src/rel/interior.rs` is the one module of `or_io::rel` that edits an item
([R70x](../direction/Roadmap.md#r70x-the-audio-of-an-interior)). Through `RelFile`, on a game data
file of `rel_type` 151: `add_interior` and `add_interior_room` take an item's typed members from
nothing, `copy_interior` copies an interior and each room it lists under new keys, `set_interior`
and `set_interior_room` write one again from its typed members, and `remove_interior` and
`remove_interior_room` take one out: an interior with the rooms only it lists, a room with its place
in every interior that lists it. A key an interior lists that the file holds as another type, or
does not hold, stays as it was when the interior goes
(`removing_an_interior_leaves_what_it_lists_that_is_not_a_room_of_the_file`), and an interior that
lists a room twice is copied with that room once
(`a_copy_of_an_interior_that_lists_a_room_twice_copies_the_room_once`). An item is under a key and
never a name, since no shipped game data file carries a name; whether an interior's key is the hash
of its archetype's name is not measured. `own_align()`, generated on every item enum of
`crates/io/or-io/src/rel/layout.rs`, is the alignment of the fields an item's own type declares.

- **The layout.** An edit lays the whole data block out again by the layout every shipped game data
  file has: four leading bytes, which are carried, then each item at the next multiple of the
  alignment of the fields its own type declares, a packed type's anywhere, with zeros between; an
  item table ordered by each key's low byte and then the key; and a hash table, ascending, that
  lists of an interior each room it names and of a room its ambient zone. A file that layout does
  not write back byte for byte is refused before anything changes, and so is one with a name table
  or of another `rel_type`
  (`a_file_an_edit_would_not_write_back_as_it_is_is_refused_untouched`), so every other item keeps
  its bytes and the words the hash and pack tables list of it.
- **What is refused**, each with a sentence and the file left as it was: a file keyed by name, one
  whose data block is shorter than its leading bytes, and one whose item table puts an item outside
  the data block, holds one key twice or holds an item of no type
  (`a_file_that_does_not_hold_together_is_refused_with_a_sentence`); a key the file holds
  (`a_key_the_file_holds_is_refused`); a room naming an interior the file does not hold; an interior
  listing a room it does not hold; a 256th room where the count is one byte and a name table offset
  past its 24 bits (`a_member_past_what_the_encoding_states_is_refused`); a copy with no key for a
  room, with a key for a room the interior does not list, with one key for two of its items
  (`a_copy_refuses_one_key_for_two_rooms`) or two keys for one room; and the removal of an interior
  or a room that a `StaticEmitter` or an `AlarmSettings` of the file names
  (`an_interior_or_a_room_another_item_names_is_not_removed`).
- **What holds it by hand.** `crates/io/or-io/tests/rel_interiors.rs`, on a file laid out by hand
  and written by `RelFile::to_bytes`: an interior and its rooms added from nothing or by copy read back
  typed and equal, the save reaches its fixed point, every other item is untouched, and removing a
  copy gives the first bytes back.
- **What the installs hold**, Legacy / Enhanced, each copy of each file counted
  (`the_interiors_of_an_install_lay_out_as_an_edit_writes_them` in
  `crates/io/or-io/tests/rel_interiors_of_an_install.rs`, slow tier, on top of `974935c9d`,
  2026-11-26). 30 of 54 / 29 of 57 game data `.rel` hold an interior, and none of the 17 / 21 older
  game data files, `rel_type` 149 and 150, holds one; they hold 640 `InteriorSettings` and 2,075
  `InteriorRoom` in each install. All 2,715 read typed and write back to their bytes, every file
  saves untouched to the bytes read, none carries a name table or a pack table entry, and an edit
  that changes nothing leaves all 30 / 29 as read. Every game data `.rel`, 54 of 54 / 57 of 57, has
  the layout above, and the hash table lists the rooms of 640 of 640 interiors and the ambient zone
  of 2,075 of 2,075 rooms and no other word of them. All 2,045 rooms an interior lists are
  `InteriorRoom` items of its own file; 8 rooms are listed by more than one interior and 42 by
  none. Besides those lists, the words of any item that equal an interior's or a room's key are a
  `StaticEmitter`'s interior and room, an `AlarmSettings`'s interior, and the room name a room
  states, and no other member of any type. A room name is the hash of the room's name in its MLO
  and names no item: it is its own item's key in 222 rooms of each install and another room's key
  in 16, and an edit does not follow it. The game data siblings a DLC ships beside its `.rel`
  files, `.dat149` to `.dat151`, are counted apart: 66 of 66 / 72 of 72 are byte for byte a `.rel`
  of the walk, and 27 in each install hold an interior.
- **An edit of every file and every interior**, same suite and day.
  `every_install_rel_with_an_interior_takes_one_more_by_copy`: 30 of 30 Legacy and 29 of 29
  Enhanced files, and 27 of 27 `.dat151` siblings in each install, take a copy of the interior of
  theirs that lists the fewest rooms, read it back with every item they held unchanged, save to a
  fixed point, and give the shipped bytes back once the copy is removed.
  `every_interior_of_an_install_is_copied_and_the_copy_removed` does the same with each interior in
  turn, in one file of each content: 640 of 640 in each install, of 30 / 29 files. 6 of them list
  no room, 14 list a room another interior lists too, and the most rooms one lists is 25; none
  lists a room twice, so that case is held on the hand-built file alone.

## Title crate

**or-title.** Where the bytes live.

| Module | Answers |
|---|---|
| `game/` | which title and edition this is: profiles, the registry, `Game`, and what its game needs beside the executable to read the `mods` overlay |
| `vfs/` | which bytes a `common:/…` path names; a GTA V mount stops at a pack of the DLC list when given `DlcCutoff::Level`, reports every listed pack with the ones left out (`MountedGame::listed`) and keeps its walk out of the folders that hold or patch them, and takes the map as story or as multiplayer from `MountOptions::mode` |
| `dlc/` | which packs exist, their override order, which of a pack's change sets apply to the map as story and as multiplayer (`mode.rs`, bounded by what the setups of two installs state: `which_groups_the_change_sets_of_an_install_belong_to`), and writing one ([Dlc_Pack_Creation.md](../features/Dlc_Pack_Creation.md)) |
| `gta6_mount.rs` | which maps a GTA VI install registers, from the registration documents a scan finds, with no table to read ([GTA_VI_World_Viewer.md](../features/GTA_VI_World_Viewer.md)) |
| `mods/` | which mods an install holds, as `mods` and `mods_` hold them and in the game folder, what each writes, and which of two mods writing one path the load order resolves to |
| `oiv.rs` | an `.oiv` package: the `assembly.xml` a build writes and reads back, and the stored zip it sits in |
| `install/` | a table fetched from an install: clip regions, the materials palette, the shader archive, the names `install::names` indexes, the vehicles its vehicle data files state (`install::vehicles`), and the file at a path the explorer writes (`virtual_file`, which reads archives as folders and goes into a nested archive) |
| `archives.rs` | stock archive names and their NG key indices |
| `natives.rs` | where the natives lists a user downloads are kept, and, behind the `download-natives` feature, the fetch of them, the crate's one use of the network |

⚠ A level cuts a pack's device, its patch layer and the walk, and nothing else:
a path written into a folder of a left-out pack (`update:/dlc_patch/<pack>/…`,
or the pack's archive under `dlcpacks:`) still opens and a glob still lists it.
`--dlc`, the older cutoff by name hash in mount order, still mounts every pack
when its name is unknown. The versions a map change set carries in an overlay
information file are not read, so the highest one is not chosen, and the title
update's own setup is not read, so its change sets have no mode.

Adding a title has [its own section](#adding-a-title).

## Domain crates

**or-addonped.** The addon ped engine, headless: ped models a person streams into the game and the
data that defines them, as content of a project, whose design is
[Project_Model_Design.md](../direction/Project_Model_Design.md#what-the-extension-and-the-second-kind-of-content-build).
`model` is `addonped.json` (each ped with a stable id, the name the game resolves it by and the files
it is made of, each with the place it lands in the resource when that is not where `layout` puts it,
the data file that defines the peds, and the waivers); `rules` is the table of rules and `check` applies
it to what `facts` read off the disk and to the names `metadata` read out of the data file; `plan` hands
all of it to a build as one `Contribution` (the streamed files, the data file with the manifest line that
registers it, each ped's name as a claimed name, the figures, and an item for each ped); `verify` reads a
built resource back against the model; and `adopt` is the recogniser (`AddonPed`) that groups an adopted
folder's `.yft` models that its `peds.meta` names and the files named for them, and `start_module`,
which makes the folder of a new module. The data file is shipped as it was written and read for one thing, the `Name` of each entry, since
no typed root declares the game's structure for a ped's data. It depends on `or-io` and `or-project` and on
no renderer or UI, and `openrage-cli addonped` validates and verifies it.

**or-content.** The kinds of content this build knows, listed once. A kind of content depends on
`or-project`, so something above them lists them: `kinds` is that list (clothing, addon peds, weapons), and the
functions here are `or_project::content`'s with it filled in (`plans`, `plans_given`, `plans_from`,
`contributions`, `recognisers`, `start_module`), which the editor and `openrage-cli` call and so cannot
disagree about. Adding a kind is a `Content` impl in its own crate and one line in `kinds`. `template::apply_template`
adds what a template file states and a project lacks, and `sharing::concerns` lists what a project folder holds that is not
the person's to send: Apply a template… and Check before sharing… of the editor and `openrage-cli project apply-template` and
`check-sharing` use them, so a window and a command line say the same.

**or-depends.** What an asset needs, resolved over a mounted install: `Resolver` turns an
archetype into the files a streamer loads, each edge with why it is in the set, `Census` counts
what a whole install resolves to, and `export` writes an asset out with what it needs.
`index::DependencyIndex` is everything a resolver needs of a mount, read once: what `openrage-cli depends`
answers from and the app's Uses and Placed by.
`rules::RULES` records per format what it states and what only the install states
(`every_classified_format_carries_a_ruling`). `audio::AudioIndex` answers which `.awc` holds a
sound: it crawls the install rather than mounting it, because Legacy keeps its wave banks in
archives the mount does not hold, and joins each container to the `.rel` items naming its waves.
The catalogue, the tables, the contents of a model, the placements and the world index it reads
are `or-world-gta5`'s since [R71n](../direction/Roadmap.md#r71n-the-gta-v-files-moved-into-the-adapter):
the edge runs from this crate to the adapter and never back, and the adapter names nothing of
this crate. ⚠ `crates/domain/or-depends/tests/the_world_index_of_a_mount.rs` stayed here though
it is the world index's suite, because one of its tests resolves an archetype through `Resolver`;
it uses the adapter's `made-up` fixtures, as the tests of the resolver and the census use
`crates/domain/or-world-gta5/src/test_fixtures/tests_support.rs`.

**or-world-gta5, what came from `or-depends`.** From here to `or-editor` the modules described are
`or-world-gta5`'s, moved with `git mv` and changed in their imports alone: `catalogue`
(`Catalogue` turns a name into a file), `placement` (`PlacementIndex` reads placement backwards),
`contents` (`ModelContents` reads what only a body says: the entries of a `.ydd`, whether a `.ydr`
carries the bound a `physicsDictionary` points at, and a `.ybn`'s header box, from the front of its
file alone, `Vfs::open_head`), `tables`, `world_index`, `world_collision`, `find`,
`model_catalogue` (which was `models`, a name the adapter already had), `vehicles` and
`world_forest`; `archetype_assets` holds the two types of the resolver the index names, `Via` and
`ArchetypeAssetIndex`. What they say of `Resolver`, `Census` and `export` is still `or-depends`'.

`world_index::WorldIndex` is the world of a mounted GTA V install by name and
by position: every map with its extents, parent and flags, every archetype with
its type file, box and level-of-detail distance, each map's bounds as
`InstallTables` and the filename convention give them, and the maps and the
carried bounds at a point, through a tree over the boxes. It reads the mount
through `WorldSource`, a root archive at a time and each file from the archive
that lists it (`MountedWorld`), which is the seam a test counts reads through.
`world_index::refresh` keeps the index in a file keyed by the install's path
and each archive's place, size and modification time, so a start after nothing
changed reads no file and a changed archive is read again alone; a file of
another version or key, or one cut short or altered, is refused and rebuilt
(`the_world_index_of_a_mount`). ⚠ The size and the time are `MountRoot::stamp`,
which `or-title` takes before it opens the archive: asked of the disk when the
index is built, they would file what an old mount read under the archive
written since. `openrage-cli world index` and `world at` run
it, and with `--level <pack>` they mount as `dlc-list --level` does and keep the
index of that level in a file of its own, as `world ground`, `find` and `select`
do: each of the four that answer from the index answers from the index of the
level it is asked at, whatever level the file it is handed was kept at
(`every_world_verb_that_reads_the_index_answers_from_the_index_of_the_level_it_is_asked_at`,
on an install of two packs built by hand). `world new-map` reads no index.
Where a mount stops is spelled two ways, which the owner rules on: `dlc-list`
takes `--level`, a pack of the list by its name, and `--dlc`, a build number or
a pack's name hash; the verbs of `world` and `maps edit-game` take `--level`
alone, `search` and `serve` take `--dlc` alone, and `maps doors --game` takes
neither and reads the index of every pack.
⚠ Every copy of a map, a type file and a bound that an archive holds is
read, and which copy wins is settled when the archives are put together: a row
kept for the copy the mount loads alone would be missing once the archive that
shadowed it changed. ⚠ A file of the folder that patches a pack
(`MountRoot::patch`, the folder of the title update its table names for the
pack's device) lies in the title update, which mounts before every pack, and is
the copy the mount opens at the pack's path: it stands in the order right after
its pack's archive, above that archive's own copy, and is named by the path it
is listed at, so what the index reads of a file's own archive is what the mount
opens at the path the index names
(`a_file_the_title_update_patches_is_named_where_the_mount_opens_it`). A
manifest in such a folder replaces the pack's by its path. An archive the mount
lists twice, as the Enhanced install's content list names one pack twice, takes
its kept rows both times (`an_archive_the_mount_lists_twice_is_kept_both_times`,
`an_archive_the_mount_lists_twice_is_kept_twice_and_a_second_build_reads_neither`).
A bound is answered at a position only where a map group or a map's name
carries it, because an archetype's own `.ybn` states its box about the model's
origin and one an interior alone carries states it about the interior's, as
such a bound of both installs does
(`a_point_answers_the_bounds_something_carries_whose_box_holds_it`,
`an_interiors_bound_whose_box_is_about_the_interior_is_answered_at_no_position_and_named_by_its_map`);
`interior_bounds_near_column` names an interior's bounds by the maps that place
it. An archive
is told from the one before it by its size and its time alone, so on a file
system that keeps times to the second one written twice within a second at one
size reads as unchanged, until `world index --fresh` reads it all again. A
root a level of DLC keeps folders out of (`MountRoot::left_out`) is given no
stamp, because its file is the same at every level: it is read at every build,
and what one level walked is never kept for another
(`a_root_a_level_keeps_folders_out_of_is_read_at_every_build_and_never_kept_for_another_level`).
With
no `--kept` the index is kept under the configuration directory, a file an
install. `maps_in_column`, `bounds_in_column` and `bounds_near_column` answer the
maps and the carried bounds over or under a point at any height, and within a
radius of it, through the same trees and with no scan of every entry
(`a_column_answers_the_maps_and_the_bounds_a_scan_of_every_entry_answers`).
`boxless_bounds_near_column` answers the carried bounds whose file states no
box, or a box no place is in, by the maps that carry them and stream there, and
by the maps a pack's copy stands in for
([what streams](#what-streams-of-a-gta-v-mount)).

`world_collision::WorldCollision` is the static collision of a mounted install,
read as a place asks for it. `stream` opens the bounds files whose box comes
within a radius of a column, each from the archive that lists it
(`Bound::archive`), builds a `BoundCollider` of each once and places it as the
file states, because a file a map group or a map's name carries is in world
space. It holds them in a `CollisionSet` under a budget of bytes
(`BoundCollider::size_in_bytes`) and drops the file asked for longest ago, never
one the question being answered asked for, so a later question reads a dropped
file again
(`the_budget_drops_the_file_asked_for_longest_ago_and_a_later_question_reads_it_again`).
`ground` answers the ground under a point and `highest_ground` the highest of a
column, each with the files held and the files that gave no collider, with why
(`Unread`); a file that does not read is opened once, and a file of the
question that is already held is never the one dropped for a file read beside it
(`a_file_of_the_column_that_is_held_is_not_dropped_for_the_file_read_beside_it`).
⚠ A file is found by the box its header states. One that states none is asked
wherever a map that carries it streams, so a file that does not read is named
and not passed over
(`a_bound_whose_file_states_no_box_is_asked_wherever_its_map_stands`); a shape
that lies outside the box its file states is still not found by a column only it
covers. `colliders` is the set itself, for a ray, a swept sphere or a box.

⚠ A bound an interior alone carries is named (`Streamed::unplaced`) and not
read: its file states its box about the interior, as an archetype's own `.ybn`
does about its model, and what puts it in the world is the entity's placement,
which nothing here reads. So it is named by the maps that stream over the column
and place the interior (`interior_bounds_near_column`), never by that box.
`place` is the seam: a caller that knows the placement hands the collider in
with its rotation, one scale and translation
(`an_interiors_collision_is_named_and_not_loaded_until_a_caller_places_it`).

`openrage-cli world ground` asks it of one position: with no height the highest
ground of the column, with one the ground from `--rise` metres above it down, no
steeper than `--slope` degrees. It says the height, the normal, the material and
the bounds file, or none, and in both cases the files it looked in, those that
did not read and those not loaded. A material is its `phMaterialMgr::Id` word,
the type in its low byte, and the name the install's own table gives that type.
`--level` and `--mode` mount as `dlc-list` does; an index at a level is kept in a
file of its own, and a mode leaves out each bounds file of an archive that no
change set it takes turns on, since the index holds no file of such an archive
([what streams](#what-streams-of-a-gta-v-mount)); the note says so and names the
change sets the mode left out
(`a_level_leaves_out_the_bounds_of_the_packs_after_it_and_the_story_those_multiplayer_alone_turns_on`).
The flags are held through the verb itself, in a child process, by
`a_level_a_mode_a_kept_file_and_a_fresh_read_are_taken_from_the_command_line`.
The install suite
(`the_ground_under_a_real_installs_road_nodes_is_within_a_step_of_them`, slow
tier) asks the ground at an install's vehicle path nodes: 4,242 of 4,404 of
the nodes asked on the owner's Legacy install and 4,237 of 4,403 on the
Enhanced one have ground within a metre (2026-11-25). ⚠ Nothing in a `.ynd`
states the scale of a node's stored integers, so the suite tests one reading
of it, four units a metre across and thirty-two in height, against four rivals
(`NODE_SCALES`), none of which puts more than 49 of 1,223 nodes on the ground.
The share of nodes it asks to be within a step is a floor set before that run.

On 2026-11-26, with the index at its third version, the install suite of the index
(`the_world_index_names_everything_a_real_install_lists`) holds on both
installs. Legacy: 117 archives and 39,088 files opened, 11,076 maps, each read
and answered at the centre of its streaming extents, 1,707 type files and
159,153 archetypes, 13,914 bounds of which 13,912 are carried, and a second
start that opened nothing. Enhanced: 134 archives and 39,380 files opened,
11,052 maps, 1,707 type files, 159,358 archetypes, 13,482 bounds of which
13,480 are carried, and a second start that opened nothing. Each map, type file
and bound the index names was read from its own archive and through the mount
at the path named, to the same bytes: 26,697 files on Legacy, 3,864 of them in
a folder that patches a pack, and 26,241 on Enhanced, 3,866 of them. ⚠ Before
the patch folders took their place in the order, the index named the pack's own
copy of 2,153 of the 11,076 maps of Legacy and 1,121 of the 11,052 of Enhanced
where the mount opens the patch's (a review's measure, 2026-11-25). ⚠ The suite
failed on Enhanced until a root the mount lists twice took its kept rows both
times: the DLC list there names the pack mp2025_01_g9ec twice, the mount lists
its `dlc.rpf` twice under one device and one container, and the second listing
found no kept rows and was read again. The ground under the road nodes
(`the_ground_under_a_real_installs_road_nodes_is_within_a_step_of_them`) holds
on both: 4,242 of 4,404 nodes asked on Legacy and 4,237 of 4,403 on Enhanced
have ground within a metre at four units a metre across and 32 up, where each
rival reading puts 49 of 1,223 or fewer there.

What the files of an install state where the index takes one reading of them is
counted by `what_the_files_of_a_real_install_state_where_the_index_takes_one_reading`
(`stated_by_the_files`, 2026-11-25 and again on 2026-11-26). The box of an
interior's bound is about the interior: each of the 626 such bounds of Legacy
and of the 629 of Enhanced has its centre nearer the origin than any place a map
puts its interior, the type file of each states a box of no size for that
interior, and the index answers none at the centre of its box; one a map's stem
carried too would be answered there still, and neither install holds one. 473 of
the 11,076 maps of Legacy and 473 of the 11,052 of Enhanced state a name that is
not the hash of their file's stem, each the stem of another map of the mount, so
a map is named by its file, and none of the 8,761 and 8,743 parents stated is a
stem the mount lacks. Three archetypes of Legacy and four of Enhanced are
declared by more than one type file, two of them with another box or another
distance. A mount stopped at the pack in the middle of each install's list keeps
43 of 86 packs and 260,860 of 394,262 files on Legacy, and 51 of 102 and 276,405
of 395,136 on Enhanced, and walks nothing of a pack it leaves out
(`a_real_install_at_a_level_of_dlc_walks_nothing_of_the_packs_listed_after_it`,
2026-11-25). On mounts built by hand, the cutoff by a pack's name hash (`--dlc`)
leaves out the folders a level leaves out
(`a_pack_past_a_name_hash_is_left_out_of_the_walk_as_one_past_a_level_is`), and
an archive one of whose files did not open is kept with no stamp and read again
(`a_file_that_did_not_open_is_read_again_by_the_next_build_though_its_archive_stands`).
At its second version the index keeps 12.9 MB on Legacy and 13.7 MB on Enhanced,
built first in 150 s and 151 s and read by a second start in 368 ms and 454 ms,
in the test profile on thirty cores, each install beside the other's suite at a
load of thirty to a hundred (the same suite, 2026-11-26). Alone at a load of
twenty the first version took 30 s and 36 s and was read in 52 ms and 219 ms
(2026-11-25), and beside building lanes 934 s and 1.7 s on Legacy, so a time
here says more of the machine than of the index.

The install suites of the world editor ran again on 2026-11-26, each on both
installs, on the tree that holds the map records, the story pack and the mends
of the install suites together, and each printed the figures stated for it
here, in [Source_Format_Design.md](../direction/Source_Format_Design.md) and
in [Dlc_Pack_Creation.md](../features/Dlc_Pack_Creation.md): the index with
what its files state, the ground, the models found and the forest; the doors,
the bounds and the path regions; the water files; the census of a map's
records; the typed world family; the first edit; how the packs carry their
maps, the flags of a manifest entry, the groups of the change sets and the
texture dictionaries no file holds; a map stated from the manifests kept of
an install; a resource checked against one; and a mount stopped at a level.
The deletion suite ran on Legacy alone that day, with the figures of its
earlier run. Every world file of each install re-encodes untouched to the bytes
it came as on that tree, 22,155 of 22,155 on Legacy and 22,810 of 22,810 on
Enhanced (`every_untouched_world_file_reencodes`, 2026-11-26), where an RBM
table now states a run of bytes another member counts.

`find` answers what a person typed from the indexes of a mounted install
([R70e](../direction/Roadmap.md#r70e-find-anything-and-go-there)). `find::find`
reads the text with `or_world::place::read_pasted`, which is why this crate
depends on `or-maps`; `or-maps` names this crate for its tests alone, as a
dev-dependency of the first edit's fixture, so `just ready` gates each of the
two when the other changes. It returns rows in groups, each
capped at the count asked for: a place, with the maps and the carried bounds
that hold it and, handed a `WorldCollision`, its ground, which is where two
numbers go; a hash in its three spellings, with the name a file of the install
states for it and what it names (`find::Named`: an archetype with its type file,
a map, a file of the `Catalogue` by its stem or, as an archive lists it, by its
whole name); the models whose name answers, each with the
type file that declares it and how many placements the `PlacementIndex` holds
of it, and from a view its nearest; and the maps whose name answers, each with
the centre of its extents. A name ranks as `find::Rank` says: the name itself,
a prefix, a prefix of a part after an underscore, then contained
(`a_models_exact_name_ranks_first_then_a_prefix_then_a_part_after_an_underscore_then_contained`).
`find::SearchNames` is built once and holds the names in order and each part
after an underscore in order, so a question is two binary searches and at most
one pass over the names, which ends at the count asked for; it visits the
placements of the rows it lists and no other
(`a_question_costs_no_more_than_the_names_of_a_mount_and_never_their_square`,
which counts `find::Work` on mounts of two sizes). ⚠ A type file states an
archetype's hash and never its name, so a part of a name finds a model only
where a file of the install carries that name (`find::names_of` takes the leaf
and the stem of every entry); its hash and its name typed in full find it all
the same, and `SearchNames::unnamed` counts the archetypes no file names.

`find::placements_of` lists one model's placements, nearest a view first, each
with its map file and, read from that file, the entity's index, its guid and
its heading as a script takes one. A map is opened once, one tree at a time,
while `find::Budget` allows, and a placement whose map was not read is listed
where the index holds it, with why (`find::Unread`)
(`a_models_placements_are_read_under_a_budget_and_a_model_nothing_places_says_so`).
⚠ A placement is paired with its entity by its position to the bit, each entity
once, because the `PlacementIndex` holds a position and a map and no index. The
index said is the entity's place in the array as the file holds it, whatever
stands before it
(`an_entity_is_numbered_by_its_place_in_the_array_whatever_stands_before_it`). It
holds a grass batch with no position, so a batch is listed last with none, and
it folds maps alone: a model that only the entity list of an interior's
archetype places reads as placed nowhere. `PlaceFound::script`,
`PlacementFound::script` and `ModelPlacements::script` write a result in a form
of `or_world_gta5::script_text`, and each form of the tree reads back
(`a_result_copied_for_a_script_reads_back_as_the_place_it_was_copied_from`). The
suite is `asking_a_mount_where_something_is`, on mounts built by hand; the
install suite
(`a_real_installs_own_models_are_found_by_name_and_each_placement_stands_in_the_map_it_names`,
slow tier) asks eight of an install's own models by name and holds each
placement to the entity of the map file it names, the check
`models_held_to_their_maps` also runs on a mount built by hand. On 2026-11-26
it held on both installs: on Legacy 18 of 18 placements read are the entity
their map file holds at the index said and lie inside that map's streaming
extents, of 53,264 models a file names and a map places; on Enhanced 16 of 16,
of 51,793.

`openrage-cli world find <install> <text>` asks it, as lines or with `--json`:
the groups, and the placements of the model the text names in full or by its
hash. `--near` is the view placements are ordered from, `--limit` the most rows
of a group, and `--copy` prints, alone, the place or that model's placements in
the form named, to three decimals; a flag's value follows it or stands behind
`=`, and a flag the verb lacks is refused. `--level` and `--mode` mount as `dlc-list`
does, with the index of a level kept in a file of its own
(`where_something_is_is_asked_from_the_command_line`), and its JSON lists what
its lines list (`the_json_lists_what_the_text_lists`). ⚠ The index keeps how
often each map places an archetype (`Map::placed`) and not where, and `find`
does not read that yet, so the verb reads every map the index names for the models
the text lists (`find::models_asked`, `find::place_maps`) and for no other, and
a text that lists no model reads no map.
Left of the row: every part on screen (the palette, the field of Files, Show in
world, stepping through placements, bookmarks, the Copy for script button); the
other things a script copies (a hash in both spellings as a line, the lines that
spawn an object); a type as a row; and the placements an interior's own entity
list makes. The palette, Go to File and the name index exist
([R59j](../direction/Roadmap.md#r59j-one-command-registry),
[R24b](../direction/Roadmap.md#r24b-go-to-file),
[R23](../direction/Roadmap.md#r23-names-and-hashes)).

`models::ModelCatalogue` is the models of a mounted install as a browser lists
them ([R70z](../direction/Roadmap.md#r70z-a-browser-of-models-and-vehicles)):
each archetype once, as the last type file to declare it does, with its kind as
that file states it (base, time or interior), its box, its sphere, its
level-of-detail distance, its asset and its two dictionaries, its type file and
pack (`ModelCatalogue::declared`) with the declarations a later one replaced
(`ModelCatalogue::replaced`), the file of the mount that holds its model
(`ModelCatalogue::held`), how often the maps the mount would load place it
(`Model::placed`) and how often the interiors of its type files hold it among
their entities and entity sets (`Model::inside`). A pack is the device of a
root archive, and for a file of a folder that patches a pack, that pack's
(`WorldIndex::pack_of`), and such a file is opened from the title update that
lists it
(`what_a_folder_that_patches_a_pack_holds_is_listed_under_that_pack_and_opened_from_the_update`).
A model is held as the resolver of dependencies has
it: by the drawable dictionary it states where the mount holds one, else by a
fragment of its asset's name, else by a drawable
(`a_model_is_held_by_the_dictionary_it_states_else_a_fragment_else_a_drawable_and_the_file_opens`).
The catalogue is built from a `WorldIndex` and nothing else, so it opens no file
and lists no archive
(`the_catalogue_of_a_kept_index_opens_no_file_and_lists_no_archive`). For that
the index keeps, from its third version on, what it used to drop: each
archetype's kind and sphere, each archetype a map places with how often
(`Map::placed`, entities and grass batches alike, as `PlacementIndex` counts
them:
`a_map_counts_each_archetype_its_entities_and_its_grass_batches_place_and_none_named_zero`),
each archetype the interiors of a type file hold (`TypeFile::inside`),
the type files whose declaration of an archetype a later one replaced
(`WorldIndex::redeclared`) and the logical path of every drawable, fragment,
drawable dictionary and texture dictionary an archive lists
(`WorldIndex::files`), which it names and never opens. A kept file of the
version before is refused and the install read again
(`a_kept_file_of_the_version_before_is_rebuilt_never_trusted`), and counts in a
kept file that sum past what a count holds stop there
(`counts_past_what_a_count_holds_in_a_kept_file_stop_at_the_most_a_count_holds`).
⚠ Only the copy
the mount would load counts: a map a later archive replaces places nothing
(`a_model_is_placed_as_often_as_the_maps_the_mount_loads_place_it`), and an
archetype several packs declare is one row under the last
(`an_archetype_several_packs_declare_is_listed_once_under_the_last_with_those_it_replaced`).
⚠ A model is named where a file the index keeps has its name as its stem (a
model or texture file, a map, a type file, a bound) and is listed by its hash
where none has (`ModelCatalogue::unnamed`): a model that is an entry of a
drawable dictionary has no file of its own, so most of those have no name.

`ModelCatalogue::page` answers a `models::Query` with a page and the total:
a text, read and ranked as `find` reads one (`find::models_ranked`, so a part of
a name, a name in full or a hash;
`a_text_lists_the_models_a_search_of_the_install_lists_for_it_in_its_order`), a
pack, a kind, a least and a most size in metres (the longest side of the box,
each end included, a model with no box in no range), placed or never placed
(`each_filter_lists_the_models_it_names_and_no_other`), in the order of
`models::Sort` by name, size or times placed, either way, a model with no name
or no size last whichever way
(`each_sort_orders_the_models_both_ways_and_a_model_with_no_name_or_no_size_stays_last`),
models that tie by name
(`models_that_tie_in_an_order_are_listed_by_name_however_many_there_are`),
from an offset and for a count
(`the_pages_of_an_answer_are_its_rows_in_order_and_each_states_the_whole_total`).
An order is sorted the first time a question asks for it and kept; a question
with no text is one pass over the models in that order, and a text is ranked by
`find::SearchNames` and then filtered. The suite is `the_models_of_a_mount`, on
a mount built by hand of two archives and two packs.

On 2026-11-26 the install suite (`the_models_of_a_real_install`, slow tier)
held on both installs, the catalogue built each time from a kept index that
listed no archive and opened no file. Legacy: 159,153 models, 154,749 base,
4,015 time and 389 interior, in 59 of the mount's 90 devices, and each kind's
and each pack's total, as the catalogue counts it and as its filter answers, is
the index's own count of its archetypes, the pack of each taken there by another
road: the device its type file's own path begins with, or for a path under one
of the 55 folders the mount says patch a pack, that pack's, which 1,139 models
are declared under
(`the_catalogue_of_a_real_install_agrees_with_its_index_kind_by_kind_and_pack_by_pack`).
77,305 are held by a drawable, 76,898 by a drawable dictionary, 4,462 by a
fragment and 488 by no file; of the 158,665 held one in 500 was opened, 318
files, each from the archive named and to the bytes the mount opens at that
path, each a resource, and each of the 154 dictionaries among them holds the
model's entry
(`every_model_the_catalogue_of_a_real_install_says_a_file_holds_opens_from_the_mount`).
150,671 are placed, 21,960 of them inside an interior alone, and 8,482 never;
the kept counts are those of a walk that reads all 11,076 maps again, which
makes 1,772,945 placements, 1,765,293 of the models and the other 7,652 of 28
archetypes no type file declares
(`the_placement_counts_of_a_real_install_are_those_of_a_walk_of_every_map`).
⚠ 75,388 of the 159,153 are named by no file the index keeps, and 75,380 by no
file of the mount at all, so nearly half the list is hashes. Enhanced: 159,358
models, 154,950 base, 4,016 time and 392 interior, in 66 of 106 devices, 1,158
of them declared under one of 88 folders that patch a pack; 77,537
held by a drawable, 76,901 by a dictionary, 4,515 by a fragment and 405 by no
file; 318 of 158,953 opened, each of the 153 dictionaries holding its entry;
150,836 placed, 22,117 inside an interior alone, 8,522 never; 11,052 maps and
1,764,265 placements, 1,764,231 of the models and 34 of 19 archetypes no type
file declares; 76,865 named by no file the index keeps and 76,857 by none of
the mount. ⚠ `Model::inside` counts what every interior of a type file the mount
would load holds, an interior a later type file declares again with it: no
model declared again is an interior on Legacy, where three declarations are
replaced, and one is on Enhanced, where four are (the same test, 2026-11-26).

What the index keeps for the list, by the same suite on 2026-11-26: on Legacy
the paths of 262,869 model and texture files, 22,696,406 bytes of them, 445,268
counts of an archetype a map places and 35,740 of one an interior holds, in a
kept file of 24,160,666 bytes; on Enhanced 263,027 paths, 445,092 and 35,958
counts and 25,615,481 bytes. No file more is opened to build it: 39,088 on
Legacy and 39,380 on Enhanced, as at its second version.

How long a question takes
(`the_questions_a_browser_asks_of_a_real_install_are_answered_in_milliseconds`,
2026-11-26: thirteen questions, each asked once and then fifteen times, a page
of 50, the dev profile) was measured four times on a machine of 30 cores that
other lanes were building on, and follows its load. On Legacy alone, at a load
average of 35 to 81, the middle run of each question took 1.2 to 5.1 ms. With
both installs asked at once and ten install suites and a build beside them, at
73 to 153, it took 1.6 to 5.5 ms on Legacy, and 14.6 ms for a text of three
letters with two filters and a sort, and 1.6 to 8.4 ms on Enhanced. At 113 to
181 it took 1.6 to 31.8 ms on Legacy and 65.7 ms for a text of three letters,
and 1.3 to 8.5 ms on Enhanced and 37.7 ms for that text. In a fourth run, both
installs asked at once at 79 to 130, it took 1.5 to 5.8 ms on Legacy and 1.5 to
5.6 ms on Enhanced. The first question in
an order sorts it, once: 31 to 71 ms in the first two runs, up to 959 ms in
the third and 37 to 51 ms in the fourth. ⚠ No run was made on an idle machine. The list itself took 0.9 to
1.5 s to put together from the index where the load was lighter and 9 to 11 s
where it was heaviest, most of it the name orders of `find::SearchNames`, and
the kept index read in 0.5 to 6.4 s.

`vehicles::VehicleCatalogue` is the vehicles of a mounted install as a browser
lists them, over what `or_title::install::vehicles::vehicles` reads: the
level's own vehicle data file (`LEVEL_VEHICLES`, which the mount opens as the
title update's copy where it has one), then each file a mounted pack registers
as `VEHICLE_METADATA_FILE` and leaves enabled, in the mount's order, a later
file's vehicle taking the place of an earlier one of the same model whatever
its case
(`each_vehicle_is_listed_once_with_what_the_last_file_to_state_it_states_and_that_files_pack`).
Of a vehicle it reads the model, the game name, the class and the type as the
file's own text states them (`VC_SPORTS`, `VEHICLE_TYPE_CAR`) and nothing else:
nothing in the tree interprets a class or a type, or reads a vehicle's colours,
variations or handling. A file that does not open or is no list of vehicles is
listed with why and adds none
(`a_disabled_file_and_a_file_of_another_type_add_nothing_and_a_file_that_does_not_read_says_why`),
and a level that states no vehicles adds no file of its own
(`a_level_that_states_no_vehicles_lists_the_files_the_packs_register_and_no_other`).
`VehicleCatalogue::page` answers a `vehicles::VehicleQuery`: a class, a type and
a pack, each compared as text in any case
(`a_filter_by_class_lists_the_vehicles_the_data_puts_in_that_class_and_no_other`),
and a text that ranks model names as `find` ranks a name and then lists the
vehicles whose game name holds it, since several models share a game name
(`a_type_a_pack_and_a_text_each_list_their_vehicles_and_a_page_is_a_slice_of_the_answer`).
The suite is `the_vehicles_of_a_mount`. On 2026-11-26
(`the_vehicles_of_a_real_install_are_each_listed_once_with_a_class_a_type_and_a_pack`,
slow tier) every vehicle data file of both installs read: 930 vehicles from 47
files on Legacy and 935 from 48 on Enhanced, each stating a class and a type,
24 classes and 14 types on each, one statement on each replaced by a later
file's, and every vehicle with a fragment of its name among the files the index
keeps. ⚠ That a later file's vehicle replaces an earlier one of the same model
is this module's reading and not a measure of the game.

`openrage-cli world models <install> [<text>]` and
`world vehicles <install> [<text>]` print a page of each, as lines or with
`--json`. `world models` takes `--pack`, `--kind <base|time|interior>`,
`--min-size` and `--max-size` in metres, `--placed` or `--unplaced`,
`--sort <name|size|placed>` with `--desc`, and `--offset` and `--count` (50),
and says each time how many models answer, how many the install has of each
kind (and, with `--json`, in each pack), how many no file names, and how long
the list and the question took; `world vehicles` takes `--class`, `--type`, `--pack`, `--offset`
and `--count`, and says the classes, the types and the data files read. Both
take `--level` and `--mode` as `dlc-list` does, and refuse a flag they lack
(`each_flag_of_world_models_filters_orders_or_pages_the_list`,
`world_vehicles_lists_each_vehicle_with_its_pack_and_filters_by_class_type_pack_and_text`,
and through the verbs themselves in a child process
`the_models_and_the_vehicles_of_an_install_are_listed_from_the_command_line_at_a_level`).
Left of the row: every screen (the browser, favourites, the models opened last,
back and forward, the placements of a model nearest first); the picture of a
model as a PNG; the vehicle colours and variations, which nothing in the tree
interprets, the vehicle drawn in its combinations, the copied lines and its
sheet; and the grid of thumbnails, which waits for ruling 2.

`world_forest::WorldForest` is what the streamed world needs of a mounted GTA V
install, with no screen: the input the rules of
`crates/domain/or-world/src/streaming.rs` take, and what they select of it. A
map's two boxes are `map_box` of its row, and what asks for it is `request_of`:
nothing, the gate of a manifest group of its name, or a script alone. The gate
is in `WorldIndex::state_groups`, which the index fills from each manifest's
groups and keeps on disk, beside each archetype's `assetName`, drawable
dictionary and texture dictionary; the kept file takes a new version for them
(`an_instance_names_the_files_its_archetype_states_and_a_kept_index_names_them_too`).
`stream` asks the index's tree for the maps near the view's column, takes those
whose box the rules want and whose request holds at the hour and the weather
given, and their parents with them, and reads each from the archive that lists
it (`a_map_the_view_leaves_is_dropped_and_a_night_group_s_map_is_wanted_at_night_alone`).
A map is one node an entity, in the file's order, so the index a file names a
parent by is that parent's node: in the map's own entities, or in the parent
map's where bit 3 of the entity's flags is set
(`a_parent_in_the_parent_map_swaps_with_its_children_as_one_in_their_own_file_does`).
`stream_some` reads at most the number of maps it is given, the nearest first
(`of_the_maps_a_view_wants_the_nearest_is_read_first`), and a child read before
its parent stands alone until the parent is read
(`a_child_whose_parent_map_is_not_read_yet_stands_alone_until_it_is`). ⚠ The
read is lenient, and a node's place is its entity's, so a map or an interior
one of whose entities did not read is refused whole: read past the gap, every
index after it would name the entity before the one it means
(`a_map_one_of_whose_entities_did_not_read_is_refused_for_no_link_into_it_holds`).
A file that gives nothing is listed with why and asked for once in the forest's
life (`a_file_that_gives_the_forest_nothing_is_said_with_why_and_opened_once`).
A map the
view left leaves the forest and stays held under a budget of bytes; the one
wanted longest ago is dropped first, never one in the forest, and is read again
when wanted
(`the_budget_drops_the_map_wanted_longest_ago_and_it_is_read_again_when_wanted`).
⚠ The tree is of streaming extents and asks by a circle, while the rules grow a
box along each axis: it is asked the circle about the grown box's corner, and a
map whose streaming extents do not hold its entities' is asked at every view
(`a_map_streams_by_its_entities_extents_where_its_streaming_ones_do_not_hold_them`).
⚠ An interior's entities are no part of the map that places it: they are read
from the type file that declares the interior while the view is within the
instance's distance and band, placed through the instance, and stand under it
as an instance stands under a list, so each draws by its own place and distance
(`an_interior_within_its_distance_brings_its_entities_placed_through_its_instance`);
an entity that names a parent inside the interior keeps it, and each instance
of one interior brings its own copy
(`two_instances_of_one_interior_each_bring_its_entities_and_a_link_inside_it_holds`).
`select` returns each instance with its archetype, its matrix, its level, its
fade and its `Model`: the files that draw it by name, or a box with its reason
where no type file declares its archetype, which waits for no model and is asked
of no one
(`an_entity_of_an_archetype_no_type_file_declares_is_returned_as_a_box_with_its_reason`).
`Selected::files` is what a selection needs, and `model_of` the same for an
archetype a selection waits for; nothing is asked ahead of the view. An
entity that states no distance takes its archetype's, and its radius is half
the diagonal of the archetype's box under its scale
(`an_entity_that_states_no_distance_takes_its_archetype_s_and_a_scale_below_one_keeps_its_radius`).
An entity that states no level stands as an
orphan and one that names a parent in a map the mount lacks stands alone, each
counted by `misfits`. ⚠ A parent that states more children than name it never
gives way, because the rules wait for as many as it states
(`a_parent_that_states_more_children_than_name_it_draws_whole_beside_them`), and
one whose children lie in several maps draws whole beside those the forest has
until every one of those maps streams
(`a_parent_whose_children_lie_in_two_maps_gives_way_once_both_are_in_the_forest`).
Grass and prop lists and an interior's entity sets are not read. An entity of a
time archetype is selected in the hours its type file states, by the hour of the
state the forest was last streamed under
([what streams](#what-streams-of-a-gta-v-mount)). `openrage-cli world select <install> <x,y,z>` says one view with every
model taken as loaded: the maps wanted and why, the count of instances at each
level, each that stands as a box with its reason, and each file needed with
where the mount holds it or that it lacks it; `--distance` lists only what
stands within it, `--hour` and `--weather` set what the groups let in, and
`--json` lists what the lines list (`the_json_of_a_view_lists_what_its_lines_list`).
A map or an interior that gave nothing is a line with why, and so is what did
not fit the rules
(`a_view_says_what_gave_nothing_what_an_interior_brought_and_why_a_parent_is_wanted`).
It takes no request by name, so a map only a script asks for is never in its
answer.
The install suite
(`the_forest_of_a_real_install_selects_what_its_index_holds_and_no_child_whole_beside_a_parent_that_holds_the_children_it_states`,
slow tier) selects at the centres of 24 maps spread over an install's index,
half of them maps that place an interior, and counts each child drawn whole
beside its whole parent by what the parent states against what the forest holds
of it. On 2026-11-26, with the index naming the copy of a map the title update
patches, on Legacy 143,035 instances were selected, none a box, with 143
interiors brought in, and no child stood whole beside its parent; on Enhanced
139,038 instances, none a box, 148 interiors and no child beside its parent.
⚠ On 2026-11-25, while the index named a pack's own copy where the mount opens
its patch, Legacy gave 141,552 instances and 160 interiors, and one child stood
whole beside a parent that states fewer children than name it, which the
patched copies do not show; Enhanced gave 130,667 and 150. ⚠ The suite asked at
first that no child stand so, and the parent it found then is not of the kind
the hand-built test stood for: it states fewer children than name it, where
[R32](../direction/Roadmap.md#r32-world-data-ymap-ytyp-and-interiors) records
nine entities that state more. The rules have a parent give way when as many
children as it states are found, so one that states another count either way
never does
(`a_parent_that_states_more_children_than_name_it_draws_whole_beside_them`,
which holds both ways), and the suite fails on a child beside a parent that
holds the children it states. Knowing a parent's true count needs every map
that names its map as parent, which a view does not hold; the index could keep
it for each parent. The maps and type files those tests write are in
`crates/domain/or-world-gta5/src/test_fixtures/forest_fixture/mod.rs`.

Where a GTA V tree does not fit the rules, nothing was changed in them: an
interior has no place in them, so its entities are brought in on the GTA V side;
and what the rules take from a GTA VI archetype's flags and from whole metres is
not assumed of GTA V, where every node is of the plain category and keeps the
distance its file states. Left of
[R70c](../direction/Roadmap.md#r70c-the-gta-v-world-streamed-and-drawn): every
screen part of the row (the seam, a viewer for each tab, the feed of models,
textures and materials, the room, the tab, the bar, the camera, the presets and
the frame cap); grass and prop lists; a time archetype's hours; an interior's
entity sets; whether an archetype's asset is a drawable or a fragment, which
the index does not keep; and a request by name for `world select`. World is
still a workspace shown while a GTA VI folder is set, with one viewer
(`src/state/gta6/world/gta6_world/worldview/mod.rs`), and the Map screen draws boxes, a scanned
GTA VI map body too.

⚠ A declared `drawableDictionary` outranks a loose file of the same stem, and
`assetName` is then an entry inside that `.ydd`. Read as a filename, 76,898
archetypes disagree; with the precedence right, 158,665 of 158,665 comparable
archetypes agree with their own `assetType` (`what_a_dependency_index_derives`,
a retail Legacy install, at `57c5b9a5`). `assetType` is not the dispatch, since
with no schema snapshot it is a bare ordinal.

**or-editor.** View models a panel shows without knowing what read the file:
`Summary::of(pack, type, image, at)` is a property grid for any described type,
and `Outline::of` with `PackPath` is the generic tree the Outline panel falls
back to. A row may carry an `Edit`, which `src/state/pack_edit.rs` applies;
`or-editor` writes nothing. `Summary::of_shown` takes which fields an owned
type shows and marks the rest internal and read-only, with a count, padding and
a pointer, and which fields its declaration types `Hash32` (`Reach::hash_fields`),
which read as a hash whatever they are called; a row holds the scalar its bytes hold, which an edit starts from
rather than its rounded `value`, an enum row its declared variants, and a row
with no `Edit` the reason. A field whose value counts, sizes or lays out data
elsewhere in the file, which `shapes_data` lists by type and field, draws
read-only too, its reason naming where that data changes. An outline keeps a
null slot at its index (`a_null_slot_keeps_its_index`) and says when it
truncates. `Pointee::Many` and `Pointee::ManyPtr` fold together for display and
must branch in a walker, because one is structs at a stride and the other
addresses to follow.

**or-interchange.** A drawable as a DCC tool sees it: `scene`, `extract`,
`gltf`, `fbx`, `import` and `doctor`, with its refusals and traps in
[Mesh_Interchange.md](../features/Mesh_Interchange.md). `doctor` is the mesh doctor's operations
(`decimate`, `levels`, `mirror`, `rig` and `uv`, and `through_scene`, which reads a drawable's meshes, changes
them and puts them back through `import`), with the guarantees of [the mesh doctor](../features/Mesh_Interchange.md#the-mesh-doctor). Export and import take either
target and read and write each as itself; neither converts through the other.
`fbx` reads a binary FBX of version 7.1 or later through `fbxcel` (MIT OR
Apache-2.0, with `libflate`, `indextree` and `string-interner` beneath it) and
never writes one; both readers say what a file held that a drawable has no
place for in `Scene::dropped`. `import` pairs a file with a drawable by the names of its meshes and materials before it
pairs by position (`ImportNames` states the names a caller knows), and cuts a mesh that overflows a geometry
into several (`ImportReport::splits`). `file` takes a `.ydr`, `.ydd` or `.yft` by its name and bytes:
`export_scene` and `replace_mesh` are the one computation behind `openrage-cli mesh export` and `mesh import`
and the app's glTF export and import.

**or-maps.** The maps engine, headless: the map files a person streams into the game, as content of a project, whose design is [Workbench_Views_Design.md](../direction/Workbench_Views_Design.md#maps). It has the shape of `or-particles`. `model` is `maps.json`, the file of a maps content (each map set with a stable id, a name, the sources it is made of as folders of the module, and the names a person typed for the hashes a map keeps, with the waivers); `layout` says where a source lands in a resource (at `stream/`, the one place a FiveM resource has) and in a singleplayer DLC (the maps and their manifest inside the nested archive of the level's folder the pack registers as map data, and each type file inside an archive of the props folder named for it, with the models and textures its archetypes name, asked for by an `.ityp` name stating props, as `how_the_packs_of_an_install_carry_their_maps` measured the packs of two installs to keep theirs); `facts` looks at each source (what it cooks to, what the map file places and the type file declares through `or-world`'s views of the typed roots `CMapData` and `CMapTypes`, with an interior's rooms and portals read off the document by `or-world`'s read views, which a test holds to the typed records of `or-io`); `rules` is the table `RULES` (twenty-six, each a code, a severity and whether a waiver can set a finding aside) and `check` applies it, a map being the file its source cooks to, known by the hash of that file's name whatever name the map states (`facts::map_name`: 473 map files of each install state the name of another, and none of them holds an entity), which the deletion, the comparison, the manifest and the notes of an operation follow too (`a_link_into_a_parent_map_leads_into_the_file_called_so_and_never_into_one_that_states_its_name`, `a_map_is_stated_in_the_manifest_by_the_name_of_its_file_whatever_name_it_states`); `plan` hands a build one `Contribution` (the cooked `.ymap` and `.ytyp` files and the models and textures at `stream/`, the manifest of the maps, the line that declares a FiveM resource a map, the figures and an item for each map set), laid out for the kind of build that takes it (`Shape`: a singleplayer DLC and the pack an `.oiv` installs take one layout, and the cell of each is locked by the same sentence, `an_oiv_of_a_maps_content_installs_the_pack_a_singleplayer_dlc_is_and_is_locked_as_one`); `manifest` is the `_manifest.ymf` of the content's maps, written by `or_world_gta5::manifest_build` from the manifests of the game the content keeps in its `manifests` folder (`keep`), with a derived entry for a map none of them states and a note for each map nothing is written for; `verify` reads a built resource back against the model, the manifest of the maps included; `adopt` is the recogniser `MapPack` and its `start_module`; and `import` makes sources of game files (a `.ymap` or `.ytyp` as a metadata source, the rest through the general import), refusing with its reason a file no source form holds. `mapping` is a mapping that comes in as a folder or a zip (`or_project::place`): `analyse` finds its resources and loose stream folders and says, with nothing written, what an adoption makes of each file (`Becomes`: a source of which kind, a manifest of the game's maps, a file kept whole, a file an asset escrow locks, which is told by its first four bytes and handed to no reader, a file refused with the reason, an archive left out), whether a build carries each line of the manifest, and what `rules` says of the map files, type files and models as one set; two files that would be one source folder (a map file and a type file of one name) are told apart there, the second kept whole with the reason; `check` says what stops an adoption before it writes (the root named, the folder it is made in, the length of its paths there); and `adopt`, which asks `check` first, makes a project of one of them in a folder that is new or empty, the map files, type files, models and textures as sources of a maps content and every other file kept whole at its place, removing what it made when it cannot finish. Five modules are the placement: `edit` changes what an entity or an archetype says in its source (it cooks the source, opens the typed root, changes a member, saves the root and writes the canonical XML back through `or_source::metadata::replace`, which refuses an XML that does not compile back to itself; an entity or an archetype that is added is a copy, and `add_new_entity` and `add_new_archetype` add one that is no copy, with the members the file's own class states), `operation` names each of those changes as an `Operation`, data whose JSON states a format name and a schema, with `apply`, which does one to the sources of a pack and returns the operation that puts them back byte for byte, and `apply_all`, which does a list or none of it and writes nothing on a dry run (an inverse carries the record, the LOD links and the extents it replaces, and is the XML as it was when it is not proven to save the file as it was, on the file as edited and, unless it holds by construction, on the file the new XML cooks to as well; the first entity or archetype of a file that holds none is built with what the donor states and is no copy; an entity of an archetype no type file of the pack declares is held by the extents where it stands, which `Applied::notes` says, and `Done::notes` in a session; an entity taken out of or put into a map alone leaves the LOD links of the map files under it on other entities, which the same notes say for each such file unless the list holds its renumbering, and which the rule `lod-children-uncounted` or `parent-link-broken` then reports; an entity at or after one a container LOD of the file names is neither taken out nor put in; a source that leaves the folder of the pack is refused, and a rotation is stored at length one). An operation may state `expects`, the SHA-256 of the XML its source is to hold (`digest_of`), and is refused with `Error::Stale` when the source holds another: every inverse states the digest of what its operation wrote, so an inverse applied after another edit of its source is refused, and a step of the Map screen's Undo is the operation and its inverse with no copy of the XML. `Session` (`crates/domain/or-maps/src/operation/session.rs`) holds the sources of a pack open as their typed roots, so that an edit costs no XML: `Session::apply` changes a root and writes nothing, the boxes of the type files are read once and read again after a type file is edited, and `Session::flush` writes the XML of every source that changed through the same guard, all or none, which is byte for byte what `apply` writes operation by operation; a session dropped with operations unwritten flushes, and can only log a refusal. ⚠ A session that refused an operation since its last flush writes nothing when dropped and logs it, since what it did before the refusal may be part of a list that is sound only whole: `Session::apply_all` does a list or takes back what it did of it, `Session::discard` lets a session go unwritten, and `delete::apply_in` does a planned deletion through a session. What a save or the guard refuses is refused at the flush, which names the first operation it could not write (`Error::Unwritten`). An inverse is given with no save where it holds by construction and is proven at the flush, and is done as `apply` does it where it does not (XML typed by hand, an insertion that claims a child another entity has, a name a type file declares twice, the last record of a class taken out of a file). ⚠ A state the session has not written has no XML to hash, so its inverse states a token that only that session accepts; `Written` gives the digest of what a flush wrote, and an operation that states the digest of an XML is refused while its source holds operations the session has not written. `delete` plans taking entities out of the map files of a pack with their chain of far models (`plan` follows each LOD link, inside a file and, where `flags` bit 3 is set, into the map the file names as parent, and says as a `Deletion` what goes, which is the entities chosen, what stands under them and each parent left with no child; which parents stay with their count of children lowered; which chosen entities are left because another of their archetype stands at their pose and the chain of no other chosen entity takes them; what the sources do not hold of a chain; every file written with what changes in it; the list of operations that does it, `remove_entities`, `set_num_children` and `renumber_for_removed`, whose inverses put every file back and which a session takes like the others (`remove_entities` holds by construction unless a class leaves the file with what it takes, and `insert_entities` is done as `apply` does it); and each model a script line would hide instead. It reads the sources of the pack and no other map, so a map that is not among them keeps its links, a parent that counts children no source holds stays, it skips a source that can be no map file and refuses one that does not open and may be one, and it refuses to take an entity out of a file that carries container LODs or out of a map two files each hold entities of), `scene` is a map set as the boxes its entities place, with `or-world`'s placement rules, and `gizmo` is the manipulator's maths with no renderer: a ray through a pixel, the handles, a drag that moves, turns or scales, the snaps, the pick of a box and the ground under it. Two modules are what a search field and the clipboard take: `place` reads what a person pastes as a position with an optional heading (a call of numbers as Lua and C# write one, a table that names x, y and z with its braces or without, bare numbers, a call or brackets behind what a line of a script assigns them to, the line a metadata source states a position by, with a comma read as a decimal comma only between semicolons), as a hash in hexadecimal, unsigned or signed, or as text, refusing a number no map stores, and spells a hash each way with the name a lookup the caller passes knows; `script_text` writes a position and a list of named objects as Lua, JSON and C# from the templates of `crates/domain/or-world-gta5/src/authoring/script_forms.json`, which a file of the same shape extends with no code, with the heading in degrees that `edit`'s pose gives, refusing a number that is not finite and more decimals than a 32-bit number has, and the line that hides a model within a radius of a position from the `hide_model` template of a form, by the hash of its name (the call the built-in forms write has not been run in a game). Two modules are the doors of a set, over `or_world_gta5::doors`: `doors` reads the name patterns that say a model is a door from `crates/domain/or-maps/src/door_patterns.json`, a starting guess a person extends, surveys a set into one row a door, reading an archetype two type files declare from the first as the scene and the extents do (what found it, what its box reads as, the other leaf of its double door, which is never held against its arc, how far it opens each way and on what it stops), names each source of the set that is not there or does not cook, and holds the rows to the table `DOOR_RULES`, whose codes `rule_of` knows so that a waiver of the pack names them; `door_text` writes a selection of doors, a double door once and whole, through the templates of `crates/domain/or-maps/src/door_forms.json`, where a form named after another project's door script states that it is unverified and begins what it writes with a comment that says so, and a form that could not is refused. `sample` writes small synthetic map files, type files and manifests for tests, which hold no game content. It depends on `or-io`, `or-world`, `or-project` and `or-source` and on no renderer or UI, and `openrage-cli maps` lists, validates and verifies it, applies a list of operations to it, plans or applies a deletion, keeps a manifest of the game for it and lists its doors.

⚠ An operation is not yet a step of the project's History. The Map screen holds a session for each pack it edits (`src/state/workbench/maps_session.rs`), so an edit and an Undo of the screen cost an operation on a root, and saving the project is the flush, on the thread that asks for it; until then the screen lays what the session holds over what its scan read of the disk, on the frame's thread: an entity moved or put back is said again in place (`entity_fact_of`), and after anything else the file is saved from its root and read as a scan reads one. On a synthetic map of 20,000 entities a move of the screen took 33 ms and the first one, which opens the source and reads it whole, 3.9 s; a file read whole was 0.85 s to save and 0.46 s to read, a flush of six moves took 16 s and saving the project after one more move 11.9 s, in the test profile on an Apple M5 Ultra under a load average of 60 to 80 (`one_move_on_the_map_screen_is_timed_on_a_synthetic_map_of_twenty_thousand_entities`, 2026-11-26, an ignored timing run by name). ⚠ That machine was some ten times slower that night than when the figures at the end of this paragraph were taken: the library's own timing, run minutes before under a load average of 74, gave 29.6 s for one bare edit of the same map and 39 s for one flush. A session kept open that long reads the map sets again before each edit (`reread_model`), names the sources something else wrote under it (`changed_on_disk`), and reads one again or keeps what it holds over the file (`read_again`, `keep_over_the_disk`; `a_source_changed_on_disk_under_a_session_is_named_and_read_again_or_kept_over_the_disk`), and `delete::plan_in` plans a deletion over the map files as the session holds them, each the map of the file its source cooks to (`Session::held_map` gives that file's name with the root; `a_deletion_planned_in_a_session_is_of_the_files_as_the_session_holds_them`, `a_map_file_held_open_counts_the_container_lods_its_bytes_carry`). An inverse that holds by construction is proven on the file as edited in memory; one that does not is proven again on the file cooked from the XML written, which is the file it is applied to, and is the XML as it was when that fails. The two files differ: a file read again names no class it holds no record of and saves no record of one, so the last entity of a map file or the last archetype of a type file is put back by the XML, in a session as one by one (`the_last_record_of_a_class_taken_out_of_a_file_is_put_back_by_the_xml`, and for several taken out at once `a_map_file_emptied_of_its_entities_gets_them_back_from_the_inverse_of_what_emptied_it`), and a file emptied that way takes its next record built from nothing, which a PSO file lays out and an RBM file, as the samples are, refuses for the signature nothing derives. The first entity or archetype of a file that holds none is built and no copy, so it is saved at the operation in a session too and never held to be sure; each of the five operations of a deletion refuses before its first change, since a session keeps the root an operation was refused on; and what the session, the deletion and an operation over a pack that holds too little were each built without is held through the others in `crates/domain/or-maps/tests/a_session_takes_a_chain_deletion_and_a_pack_that_holds_too_little.rs`. A game map is unmeasured. On a synthetic map of 20,000 entities, whose source is 11.7 MB of XML, one pose edit took 2.4 s one by one, and through a session 0.83 ms a step with one flush of 2.2 s for the drag, in the release profile on an Apple M5 Ultra under a load average of 70 (3.0 s, 1.2 ms and 2.5 s in the dev profile under a load average of 79); the flush is the XML that `or_source::metadata` exports, compiles back and exports again, and the operation with its inverse is 3,108 bytes of JSON where two copies of the XML are 23.4 MB (`one_pose_edit_is_timed_on_synthetic_maps_of_two_thousand_and_twenty_thousand_entities`, 2026-11-25, an ignored timing run by name).

**or-maps, the store behind the world contract.** `store` is GTA V's edit store as the contract takes one ([R71i](../direction/Roadmap.md#r71i-one-edit-stack-for-every-title)): `Gta5Edits` is its `EditTitle`, opened over the folder of a project (`Project::in_folder` finds the one project file and its first maps content that is no link). An envelope of `PLACE` or `DELETE` names an entity as a pick names it, by the logical path of its map file, its place and the guid and archetype it states (`store::place`, `move_to`, `turn_to`, `delete`, over `or_world_gta5::entity_of_address`); `apply_in` holds every guard, holds the entity at that place against the guid and the archetype, and does the edit through `first_edit::apply_in`, the first edit over a `Session` that is not flushed. The inverse is an envelope of `OPERATIONS`, the session's own inverses, each stating the state it applies to. `guard_in` is the state of the map's source (`Session::state_of`), or one token for the game's file and for a source that holds it as the import made it, and a guard is held by every name the session knows that state by (`Session::stands_as`), so one taken before a flush still holds after it; `body_in` saves what the session holds of a source and has the adapter build its body (`Gta5World::body_from`), which the session answers for its map until the next apply. The adapter is found through the contract's `WorldInstall::own`, and what the store refuses in its own words is `EditError::Refused`. `first_edit` was split for it into the import (`bring_in`) and the operations, a deletion planning through the session's held maps (`plan_reaching_held`), and gained `Change::Place`, a whole pose. The pieces take a borrowed session so that the app applies through the session its Map screen holds (`src/state/workbench/world_edit.rs`).

⚠ The import of a map file is written at the apply, and the inverse leaves the source in place. ⚠ A place is a place in what the session holds once the map is a source, not in the game's file. ⚠ A map file that is not the copy the mount loads is refused by the first edit (`NotTheCopyLoaded`). ⚠ An entity of an interior has no envelope. It is held by the kit's edit rules in `crates/domain/or-world-registry/tests/gta5_passes_the_kit.rs`, each seen failing with its part of the store broken: the guard of a source as imported, the guard unchecked, no body answered, the first body kept, and no base. What a flush writes is held in `crates/domain/or-world-registry/tests/gta5_edits_are_written_at_a_flush.rs`: a move flushed is exactly that move against the game's file as `source_changes` compares them, a second move made for a state the source has left is refused, and the inverse applied after the flush and flushed leaves no change, which failed until a guard was held across a flush; an envelope of `PLACE` or `DELETE` whose guards leave out the map file its body names is refused as malformed, since a stale move applied through one until it was (`a_move_whose_envelope_guards_another_file_than_it_names_is_refused`); and a deletion with its chain, then each inverse, leaves every guard and, flushed, every byte of the two sources as the imports made them (`a_delete_with_its_chain_and_its_inverse_leave_the_sources_as_imported`). ⚠ `turn_to` and `move_to` keep the scales the file states, where `place` states a whole pose: a pose read back from where a thing is drawn has another scale in its last bits, and the World screen's Turn wrote a change of scale nobody made until it asked `turn_to` (`a_turn_typed_again_and_again_is_drawn_as_typed_and_written_as_a_turn_alone`). `crates/domain/or-world-registry/tests/gta5_edits_with_a_schema_snapshot.rs` asks the same and the kit's edit rules with a metadata schema snapshot installed, in a binary of its own, and is skipped where none is staged.

**or-maps, a map of the project's own.** A source that cooks to a map the install loads no map by the name of is no row of the index ([the project's own maps](../features/GTA_V_World_Viewer.md#the-projects-own-maps)). `store::Shown` is a map as the session holds it for a world to draw: its id, its body and, for such a map, the `OwnMap` row, which `Gta5World::own_body` builds from the cooked file (the box from the extents the file states, none where it places nothing; the parent where the game loads it). `Kept` gives each such source an id past the index's last row, once, in the order met, and never takes one back; `held_bodies`, `body_in` and `apply_in` answer `Shown`, and the store's session states the rows from its open (`EditSession::own_maps`). An address of such a map is the source's own path, so `PLACE` and `DELETE` reach it through `first_edit` with nothing imported. `store::ADD` (`store::add`) puts an entity of an archetype at a pose into such a source through `Operation::AddEntity`, as a copy of a donor where `donor_of` finds one (an entity of a source of the content with no far model and no child); `added_map` is the source added objects go to, named by the project file's name and `ADDED`, made empty with `or_world_gta5::create` and `import::add_one` where the content holds none, stating the content flag of objects of the highest detail from the start, since no operation states a flag. ⚠ After a `PLACE` or an `ADD` in a map of the project's own, `settle_extents` grows the extents by the box and the distance the install's type files state of each archetype the pack declares none for, as one more `SetExtents` of the same step: grown by the pack's boxes alone, the map would state a point the game does not stream it from, and the world here would not either. ⚠ A list an inverse states is not grown again. ⚠ A new entity takes one more than the largest guid of its map (`or_world_gta5::create::free_guid`), so the guid of the last entity deleted is given again; an envelope holds the place, the guid and the archetype together and an inverse names a place, so within the map nothing is confused by it. Held by the kit's rule of a session's own map over the hand-built install, and by `an_object_added_to_the_projects_own_map_ships_in_a_build_for_a_fivem_server` in `crates/domain/or-world-registry/tests/gta5_edits_are_written_at_a_flush.rs`: the object flushed is in the map a FiveM resource of the project streams, the same envelope again is stale, and the extents hold it by the game's box. ⚠ A content that keeps no manifest of the game writes no `_manifest.ymf`, as before: what states the map to a server is the resource's own manifest, which declares it a map.

**or-maps, what changed.** `changes` says what a map or a type file changed of its base, by object and not by field: `map_changes` and `entity_changes` compare the entities of two typed roots (added, deleted, each one both hold with what it states differently, the unchanged as a count), `types_changes` the archetypes of two type files by name and member, with the entities of an interior, and `source_changes` cooks a metadata source and the base it keeps (`or_source::metadata::compile_base`) and compares the two. An entity is found by its guid where one entity of each file states it, else by its archetype at the same pose, else by its archetype with the nearest pose; two entities of one file with one archetype and one guid are twins, and a twin that moved is listed as ambiguous with the indexes of the entities it may be. The parent links are compared through the matching, since a deletion renumbers them. What a file states of itself beside them (its flags, its extents, the files it depends on) is compared member by member, the records a map types besides its entities are named by the member that holds each family that differs (`MapChanges::records`, such as `carGenerators`) and are not compared record by record, and what no typed member names is said to differ and is not listed. A link is the entity it names and not its number: an entity taken out of the middle of a map is one deletion though every later index shifted, a parent that counts one child fewer because the child is gone is unchanged, and a parent among twins is the same parent while the link stays among them. A link into the parent map is a position in that map's array, which a chain deletion renumbers: `map_changes_under` compares it by the entity it names where a `ParentMap` gives that map's entities, which `PackSources` does for the sources of a pack, so a chain deletion reads as what it took out and a removal alone in a parent map as each link it left on another entity (`a_link_into_the_parent_map_of_a_pack_is_the_entity_it_names_there_and_not_its_number`); `source_changes`, which reads one source, compares such a link as the number it is. A turn is said as the rotation that places the entity, which a `CEntityDef` stores conjugated and a `CMloInstanceDef` as it is. The nearest match needs each entity to be the nearest of the other with no second as near, and two entities of one archetype at one place whose guids both changed are ambiguous, since the order of the file does not tell them apart. Comparing in the other direction swaps what was added and what was deleted, a map compared with itself reports nothing, and four times the entities cost less than ten times the time (`several_thousand_entities_compare_in_time_that_does_not_grow_with_the_square_of_their_number`). The base of a source is cooked to its canonical form, so a source as it was imported reports nothing. `openrage-cli maps changes` prints it through `PackSources`, a name as its text where the reader or the names of the pack give one and as its hash where neither does; a source that cannot be compared, or is not there, is named with the reason and fails the command, and a model or a texture dictionary of the set is passed over ([R70y](../direction/Roadmap.md#r70y-what-a-project-changed-and-putting-it-back)).

**or-maps, putting back.** `put_back` (`crates/domain/or-maps/src/put_back.rs`) plans what makes one entity of a map source state what the base of its source states again ([R70y](../direction/Roadmap.md#r70y-what-a-project-changed-and-putting-it-back)), as a list of the operations of `operation` and no operation of its own, so a step of Undo and `openrage-cli maps apply` take it as they take any list. It reads every map source of the pack, and compares a source with its base only where the chain reaches, through the matching of `changes` (`map_changes_paired`). An entity is named by its index in the map file or by its index in the base (`Named`), which is how a deleted one is known. One both files hold is put back by a `replace_entity` of the record the base states, its LOD parent the entity the base names. One the map file lacks comes back by an `insert_entities` at the place the order of the base gives it, and with it each far model above it that the sources lack too, in its own file or in the file that holds the entities of the map its own names as parent, and each entity the base places under it that the sources lack. An entity the base places under one that comes back, and that names no parent now, names it again; the links of each map file under a file that gains entities move on by `renumber_for_inserted`; and an entity that comes back names its far model by the index that one has afterwards. A count of children follows the entities that name it: an entity that comes back counts what the base counts less the children the sources still lack, and one a file keeps counts one more for each entity put back under it, by `set_num_children` where that is another file. A file an entity is put into states the extents of its base, grown to hold each entity it places that the base does not place the same way (`set_extents`), so a map put back whole states the extents of the game's file, short where the game's own are. The first operation of each source states the digest of the XML the plan was made of, so a plan applied after another edit of one of its sources is refused whole (`a_plan_made_before_another_edit_of_its_source_is_refused_whole`); `apply` does the list through `apply_all`, and `apply_in` through a session. ⚠ A map file read again from its XML states the classes its records are of and no other, so where no schema snapshot is installed a record that was the last of its class does not go back into it, as into a map file a deletion left with no entity: the plan for such a file is one `rewrite_source`, the XML of what the file of its base saves with the entities the plan leaves (`on_the_base`; `a_map_file_emptied_gets_its_entities_back_one_at_a_time`), and is refused where the two differ in what no typed member names, which that file would state as the base does (`a_file_that_takes_no_record_and_states_what_no_member_names_otherwise_is_refused_and_not_written_as_its_base`). An entity the base places under one that comes back, and that cannot be told from a twin, stays out and is named in `PutBack::left`, and the entity that comes back counts no child for it (`what_the_base_places_under_an_entity_that_comes_back_is_left_where_it_cannot_be_told_from_a_twin`). Refused with a sentence: an entity that cannot be told from a twin, and one whose far model cannot be, unless the link it has stays among the twins, which it then keeps (`an_entity_whose_far_model_cannot_be_told_from_a_twin_keeps_the_one_it_names_and_is_refused_once_it_names_none`); an entity the base lacks, which the source added and a deletion takes out; one that states what the base states; a map two sources each hold entities of (`a_map_two_sources_each_hold_entities_of_is_refused_by_the_names_of_both`); one whose base names a far model past the entities of its own file, which no record may (`an_entity_whose_base_names_a_far_model_past_the_entities_of_its_file_is_refused_with_the_sentence`); and a base that does not cook. A link of the base into a parent map that names nothing there is stated as the base states it, and the plan says so in a note (`a_link_of_the_base_that_names_nothing_is_stated_as_it_is_and_said`). ⚠ An entity the comparison finds by its guid is put back where it stands: one added after the entity with the largest guid of its map went takes that guid, compares as that entity changed, and is put back as that entity at the index the added one has, so the map then states what its base states in another order and is not the bytes of its base (`an_entity_put_back_by_its_guid_stands_at_the_index_of_the_one_that_took_the_guid`). ⚠ A link that a removal alone in a parent map left on another entity is put back with the entity that states it, and not with the far model (`a_link_a_removal_alone_left_on_another_entity_is_put_back_with_the_entity_that_states_it`). `MapChanges::count`, `TypesChanges::count` and `SourceChanges::count` say how many changes a discard of the source would lose, a group nothing tells apart counting once and each family of records a map types beside its entities (`changes::RECORDS`) counting once where it differs (`what_a_discard_would_lose_counts_each_thing_the_comparison_lists_once`). ⚠ A map is the file its source cooks to, by the hash of that file's name (`facts::map_name`), as `delete` and the rules name one: a file that states the name of another map is no part of it (`a_file_that_states_the_name_of_another_map_is_no_part_of_it_and_an_entity_comes_back_into_its_own_file`), and a map is two sources only where two folders of the pack each hold a source that cooks to its file. ⚠ The records a map types beside its entities are the source's and no plan changes one: the operations edit entities alone, and a source written whole from the file of its base takes its parked vehicles, occluders, time cycle modifiers and far lights from the source (`an_entity_put_back_leaves_the_parked_vehicle_the_source_changed_as_the_source_states_it`); the extents put back are still the base's grown by the entities, so extents a person grew by hand to hold a record they moved are not kept. An archetype and an entity of an interior are not put back. On the two installs each entity the install suite sampled was moved with another flag and put back, then deleted with its chain and put back, each time to the bytes its pack was imported with (`an_entity_deleted_from_a_map_of_the_install_is_put_back_as_the_game_has_it`, whose body `the_checks_of_the_put_back_suite_hold_on_a_tree_of_maps_built_by_hand` holds where no install is, and which installs the staged schema snapshot first when `OPENRAGE_PUT_BACK_SCHEMA=1` asks, as the app does where `openrage-cli` installs none, under which it passes on Legacy and fails on Enhanced at the deletion, before a put-back; the figures follow).

**What holds putting back.** On packs built by hand (`crates/domain/or-maps/tests/an_entity_is_put_back_as_the_base_has_it.rs`): an entity both files hold is put back by one record, after which the comparison says nothing of it and its source is the bytes it was imported as (`an_entity_moved_and_flagged_is_put_back_and_its_source_cooks_to_what_it_cooked_untouched`); a deleted building comes back with each far model its deletion took, in its file and in its parent map, and the rules `parent-link-broken`, `lod-children-uncounted` and `extents-short` say nothing of what is left (`a_building_deleted_with_its_far_models_comes_back_whole_as_one_list_and_the_rules_are_silent`); each entity of the pack in turn, deleted with its chain and put back, leaves the pack the bytes it was made with (`each_entity_of_a_map_deleted_with_its_chain_is_put_back_to_the_bytes_the_pack_was_made_with`), and so does each entity of a chain inside one file (`a_chain_inside_one_file_comes_back_in_the_order_of_the_base_with_each_count_of_what_stands_under_it`); the extents hold an entity the source added and a twin that moved (`the_extents_hold_an_entity_the_source_added_and_a_twin_that_moved_once_another_is_put_back`); and a session takes a plan whole (`a_session_does_a_plan_whole_and_writes_what_the_list_writes`), refusing it while it holds an edit of one of the plan's sources it has not written. The two readings of the comparison that wait for the owner are held as they stand: the nearest match believes a place over a guid (`an_entity_taken_out_and_another_of_its_archetype_put_in_read_as_one_moved_with_another_guid`), and an entity added after the one with the largest guid went takes that guid and compares as that entity changed (`an_entity_added_after_the_one_with_the_largest_guid_went_takes_its_guid_and_compares_as_that_entity_changed`). The comparison counts the children of an entity in its own file, so a far model whose count a deletion in the map under it lowered is listed as changed, and putting it back alone is refused as nothing to put back. Discard is not built: the session's discard forgets what a session has not written and does not put a written source back as its base. On the installs (`an_entity_deleted_from_a_map_of_the_install_is_put_back_as_the_game_has_it`, 2026-11-26, before the lane was integrated, and on both installs again at 8530537a1 with it integrated, 2026-11-27, to the same figures) the suite samples one map in fifty of the 9,243 and the 9,210 that hold entities, less those in a tree of more than 24 map files, which leaves 31 and 29 maps, 12 of each with no entity that stands for nothing: 19 of 19 entities on Legacy were moved and put back and then deleted and put back, 23 entities with the far models, and 17 of 17 on Enhanced, 22 entities, each plan taken back to the edit it was made of. With trees of up to 80 map files the Legacy run put back 35 of 35 moves and 35 of 35 deletions, 48 entities, over 50 maps of which 15 had no such entity, in 18 minutes (`OPENRAGE_PUT_BACK_TREE=80`). ⚠ In 12 and 10 of the sources those plans wrote, the plan is the whole XML and no insertion: each is a map file the deletion left with no entity, which states no class of one and takes no record where no schema snapshot is installed. With the staged snapshot installed (`OPENRAGE_PUT_BACK_SCHEMA=1`), as the app installs it, the Legacy samples were put back by insertions alone, 19 of 19. ⚠ On Enhanced with the snapshot installed the suite fails before anything is put back: the 17 entities were moved and put back, and then 8 of the 17 deletions were refused, each one that leaves entities in its file, `remove_entities` saying that `CEntityDef` is missing the member Enhanced adds (`GEN9_MEMBERS` in `crates/io/or-io/src/meta/shipped.rs`); the 9 that emptied their file applied and were put back, each as the whole XML. That refusal is the deletion's own operation, which [R70k](../direction/Roadmap.md#r70k-removing-what-the-game-placed) and the typed save of `or-io` under a snapshot are to answer for, and no run without a snapshot shows it. The suite over trees of more than 80 map files has not run.

**or-maps, the first edit of a game object.** `first_edit` (`crates/domain/or-maps/src/first_edit.rs`) is the one way an object the game placed is edited in a project ([R70h](../direction/Roadmap.md#r70h-one-vocabulary-of-world-edits)). An `Edit` names an entity by the logical path of its map file in a mounted install, or by a source of the content, and by its index or its guid there, and moves it or deletes it with its chain. `plan` says what the edit would import and do and writes nothing; `apply` imports each map file the edit changes that the content does not hold, through `import::add_one` with the game's file as the base, tells `maps.json` of them, does the operations through a `Session` flushed once, updates the project's ignore rules, and returns a `Record`; `take_back` applies the record's inverses, removes the sources it made and puts back the files it rewrote. The crate sees no mount, so `first_edit::Game` is what the caller that has one answers: the bytes at a logical path, where in the install's archives that file lies, the map file of a name, the map files under a map and the edition of the install; `openrage-cli` answers it from the mount and `or_world_gta5::WorldIndex`. ⚠ A source made by a first edit states the path inside the archives as its `origin.virtual_path`, as every source taken from the game does, and never the logical path the mount loads the file by: `origin_check` reads the original there, and a later edit named by the logical path finds the source by it. For a deletion `delete::plan_reaching` plans over the content's map files and the game's beside them, and asks a `Beyond` for the parent map an entity that goes names and for the maps under a map that loses an entity, whose links move and which hold the children it counted; a map file read to follow the chain and left as it is stays the game's and is not imported. ⚠ A record's inverses are the session's, with the token of a state no XML holds replaced by what a disk reader knows: the first inverse of each source states the digest the flush wrote and the later ones state nothing, since the list is applied whole or not at all, and a source whose inverses the flush did not see put it back gets the XML it held. So a record kept as JSON is taken back after the project is opened again, and is refused with `Refusal::Stale` while a later edit of one of its sources stands. A source the record made is removed only when, the inverses applied, its folder has the digest the import left (`or_source::game_import::Created`); a person's file in it refuses the whole, is named in the refusal and puts the edit back, and what a file browser leaves in a folder (`LEFT_BY_A_FILE_BROWSER`) is no part of the digest. Refused before anything is written, each with the file's name: a path the install holds nothing at, a file that is no `.ymap` or does not read, an entity that is not there, a guid two entities state, a twin that would be deleted alone, a position that is not finite, an install of the other edition than a build that takes the content targets (a map ships as it is), and a source or a folder of the content under the name the source of the game's map would take, in whatever folder of the content a set names it and for each map file the chain brings in as for the entity's own (`Refusal::InTheWay`), so that a plan refuses what the import would. `take_back` refuses a record that names as a source it made anything but a folder inside the content (`Refusal::Outside`), since a record is a file anyone can write and such a source is removed. Refused by the import, with the sources made before it in the same call removed: a map file that cannot become a source. Refused after the import, with what it made removed and `maps.json` put back: an operation or a flush. `Record::told` is what the person is told, as the English texts a catalog is to translate (`first_edit::told`; none holds one yet, and no screen shows them) with their counts and names: what the edit did, the maps that came in, and what a source taken from the game is to a repository, in the words of the default commit policy or of a project that commits such sources. ⚠ Nothing of the app calls it yet, the import joins the first map set of the content, an entity of an interior is in a type file and cannot be named, and every check is on an install built by hand (`crates/domain/or-maps/tests/the_first_edit_of_a_game_object_imports_its_map.rs`): no sample reads as a map file and fails its XML fixed point, so the import's refusal is held on a map file whose name no source folder can take.

**What holds the first edit.** `first_edit` takes an edit of one entity, a move or a deletion, addressed by the logical path of its map file in a mounted install and its index or guid there, and gives one record of the whole. It imports each map file the edit changes that the content does not hold, through `or_maps::import::add_one`, with the game's file as the base and the path inside the install's archives as where it was taken from, which is where `project check-original` reads the original: for a move the one map (`moving_an_entity_the_game_placed_imports_exactly_its_map_with_the_games_file_as_its_base`), for a deletion every file its chain changes, which `or_maps::delete::plan_reaching` finds by asking the caller that has the mount for the parent map and the maps under a map that loses an entity (`deleting_a_building_whose_far_model_is_in_the_parent_map_imports_both_map_files`, `a_deletion_imports_each_map_file_it_changes_and_no_map_file_it_only_read`). The operations are done through a session flushed once, and the record's inverses state the digest of what was written, so they are applied after the project is opened again; taking a record back applies them, removes the sources it made and puts `maps.json` and the ignore rules back, and the folder is byte for byte as it was (`taking_a_first_edit_back_leaves_no_source_and_the_projects_files_as_they_were`, `a_second_edit_in_a_map_the_project_holds_imports_nothing_and_is_taken_back_first`). An object the project added, and an entity of a map the project already holds, is edited there (`an_edit_of_an_object_the_project_added_imports_nothing`). Refused with the file's name and nothing left written: a map file that does not read or that the import refuses (`a_map_that_cannot_become_a_source_refuses_the_whole_edit_by_name_and_writes_nothing`), a guid two entities state and a twin (`an_entity_named_by_a_guid_two_entities_of_its_map_state_is_refused_as_ambiguous`), an install of the other edition than a build of the content targets, for the entity's map and for a map a deletion in a source of the project brings in (`a_map_of_an_install_of_the_other_edition_than_a_build_targets_is_refused_with_the_way_out`, `a_deletion_in_a_map_the_project_holds_imports_nothing_of_an_install_of_the_other_edition`), a source or a folder of the content under the name the game's map would take, by the plan as by the edit (`a_folder_in_the_place_a_map_of_the_game_would_take_refuses_the_plan_as_it_refuses_the_edit`), and an edit the disk refuses after the import (`an_edit_the_disk_refuses_after_the_import_leaves_the_project_as_it_was`). A record that names a folder outside the content as a source it made is refused and removes nothing (`a_record_that_names_a_folder_outside_the_content_removes_nothing`). A place given with a path of the install is a place in the game's file, as `world find` and `world select` print one, and is carried to the source of that file by what the two hold, refused where the entity is deleted there or cannot be told from a twin; with the source's own name it is a place in the source (`a_place_in_the_games_file_names_the_same_object_after_an_earlier_edit_took_one_out_of_the_source`). A path that is not the copy of its map the mount loads is refused with the path of that copy (`a_copy_of_a_map_that_a_later_archive_replaces_is_refused_with_the_copy_the_install_loads`). A move that restates the rotation an entity has leaves the four numbers as the file stores them, so it reads as a move and no turn (`a_move_alone_leaves_the_rotation_of_an_object_as_the_game_stores_it`), and a record's notes say what the edit leaves where it was: the far model of a moved object, the nearer models a moved far model stands for, and the static collision, which `maps collision` changes (`a_first_edit_says_what_it_leaves_where_it_was_the_far_model_on_a_move_and_the_collision_on_both`). The record carries what the person is told as message keys (`first_edit::told`), which no catalog of the app holds yet: the maps that came in, and what a source taken from the game is to a repository, which is true since the managed ignore block names such a source wherever a content keeps it (`a_source_taken_from_the_game_is_left_out_wherever_a_content_keeps_it`). `openrage-cli maps edit-game` prints the plan, does it with `--apply`, and takes a record back; after it `project check-sharing` names the source and `project check-original` finds its original in the install (`crates/tools/or-cli/tests/an_object_the_game_placed_is_edited_from_the_command_line.rs`). The census of the map files a first edit refuses, each with its sentence, is the shared test code `crates/domain/or-maps/tests/common/census.rs`, held on the install built by hand (`the_census_of_an_install_counts_the_map_files_a_first_edit_refuses_each_with_its_sentence`). ⚠ All of it is held on an install built by hand: no map of the game was imported by it, and no sample fails its XML fixed point while it reads as a map file, so that refusal is held by the import's other refusal of a file that reads. A first edit is not yet a step of History: a step would keep the record as its attachment, take it back with `first_edit::take_back`, and for Redo keep the sources it made aside as an import's step does. Left: the Map screen on a session, a create across files, a new map and a built entity as operations, the donor and the install's boxes, History with the first edit as a step, the toast, the rule that names a source whose base is the other title's (no source states the edition of the install it was taken from, and the rules of a content read no build), an edit of an interior's entity, and the install measure. The census over an install is with the install suites, below.

**or-maps, the install suites of a deletion and of a first edit.** `the_map_files_of_the_install_a_first_edit_refuses_are_counted` plans the move of the first entity of every map file a mount loads, which takes each to its XML fixed point as the import would, and applies none: on 2026-11-25 none of the 11,076 map files of the Legacy install refuses, 1,833 of them holding no entity, and none of the 11,052 of the Enhanced install, 1,842 holding none. `deleting_an_entity_of_the_install_keeps_every_link` deletes one entity of a sample of an install's maps with its chain and holds what is left to the checks of `crates/domain/or-maps/tests/common/chain.rs`: the samples of one tree of maps share its pack, imported once and held to its bytes after each deletion is undone, and the trees, the map files of the survey and those of the census are spread over twelve threads. ⚠ A sample costs what its tree holds, because the pack is the whole tree of the sampled map, so that no link into a file that loses an entity is outside it, and the import, the plan, the deletion and its inverses each read every source of the pack. On the Legacy install the largest tree sampled at one map in twenty-five holds 233 map files and 75,237 entities, and that run, 370 samples in 122 trees, had not finished after 130 minutes of processor time on twelve threads, which is why the default is one map in two hundred. On 2026-11-25 on the Legacy install, of 9,243 maps that hold entities 47 were sampled: 7 hold no entity that stands for no other, and 40 deletions, 22 of them with a chain and 29 across files, took 66 entities out, renumbered 1,123 links inside a file and 15,008 into a parent map, lowered 25 counts, kept every link that stays and were undone to the byte, 13 of the inverses being the XML as it was; it took 69 minutes beside lanes that were building, of 98 minutes of processor time. On the Enhanced install the same day, of 9,210 maps that hold entities 47 were sampled: 8 hold no entity that stands for no other, and 39 deletions, 25 of them with a chain and 32 across files, took 70 entities out, renumbered 91 links inside a file and 15,749 into a parent map, lowered 27 counts and held to every check, 11 of the inverses being the XML as it was, in 112 minutes beside the same lanes, of 108 of processor time. On 2026-11-26, with a map found by the name of its file and no longer by the name it states, the Legacy install gave the same figures for the deletions, in 53 minutes beside building lanes, and for the census. Its body runs where no install is on maps built by hand (`the_checks_of_the_install_suite_hold_on_a_tree_of_maps_built_by_hand`). A suite that read only the map files a deletion changes, as `delete::plan_reaching` reaches them for a first edit, would cost a part of that; none does yet.

**or-maps, a mapping that comes in.** What holds `or_project::place`, `mapping` and the verb, on files and archives built by hand ([R70j](../direction/Roadmap.md#r70j-a-library-of-props-and-what-comes-in)). **A place to adopt from.** `crates/domain/or-project/src/place.rs` lists a folder or a zip archive and writes nothing: a zip is listed from its directory of entries, a file's bytes are read in memory, and only `Place::stage` writes, into a hidden folder inside the project that goes when the adoption ends. A zip lists, reads and stages as the folder of the same files does (`a_zip_lists_reads_and_stages_as_the_folder_of_the_same_files_does`). A name that begins with a dot is left out once, with everything under it, and a hidden folder of a folder is not entered, so the folder a version control keeps in a cloned resource is neither listed nor counted (`a_hidden_name_is_left_out_once_and_nothing_under_it_is_listed`). **An archive that is not safe to unpack is refused whole, by the entry, with nothing written.** An entry whose path is absolute, climbs out with `..`, names a drive or a device of Windows, in either separator (`an_entry_that_leaves_the_folder_is_refused_by_name_whichever_separator_it_uses`); a link (`an_entry_that_is_a_link_is_refused_by_name`); two entries that differ only by case, refused on every host because a project is shared (`two_entries_that_differ_only_by_case_are_refused_by_both_names`); a path longer than the destination holds (`a_path_longer_than_the_destination_holds_is_refused_before_anything_is_written`), and at the listing a path longer by itself than any folder could hold, which also keeps the listing's cost in line with the archive's size: every folder on the way to a file is kept by its whole path, and a name of thousands of folders cost its length squared (`a_path_no_folder_could_hold_is_refused_at_the_listing_by_name`); an encrypted entry (`an_encrypted_entry_is_refused_by_name`); and an entry that unpacks to more than it states, which ends the unpack and removes the staging folder (`an_entry_larger_than_it_states_ends_the_unpack_and_the_staging_folder_is_removed`). The limits are the rows of `LIMITS`, each with its reason, and the argument of `Place::open`: how many entries, the unpacked size, the ratio of the unpacked size to the size of the archive, the size below which the ratio is not judged, and the length of a path (`an_archive_past_a_limit_is_refused_at_the_first_entry_past_it`, `a_folder_past_a_limit_is_refused_as_an_archive_is`). An archive inside is listed and not opened (`a_nested_archive_is_listed_and_not_opened`). A file of a folder whose name holds a `\`, one name there and a folder and a file on Windows, refuses the folder by name (`a_file_of_a_folder_whose_name_holds_the_other_separator_is_refused_by_name`, on a host that can hold such a name). **What a mapping holds, before anything is written.** `crates/domain/or-maps/src/mapping.rs` finds the resources and the loose stream folders of a place and says of each file what an adoption makes of it: a source of which kind, a manifest of the game's maps the content keeps, a file kept whole, a locked file, a file refused with the reason, an archive left out. It says of each line of the manifest whether a build carries it and who states it, and applies the rules of `or-maps` to the map files, type files and models as one set (`the_map_rules_say_what_a_set_built_to_break_them_lacks_before_it_is_adopted`). A zip is reported as the folder of the same files is and adopted to the same project, every byte equal but the ids OpenRage gives a map set and a source (`a_sound_mapping_in_a_zip_is_reported_and_adopted_as_the_folder_of_the_same_files_is`). A place with no resource and no stream folder says what it found and adopts nothing (`a_place_with_no_resource_and_no_stream_folder_says_what_it_found_and_adopts_nothing`), and an adoption that cannot finish removes what it made (`an_adoption_that_cannot_finish_leaves_the_folder_as_it_found_it`). Two files that would be one source, a map file and a type file of one name or two models of one name in two folders, are told apart in the report: the first becomes the source, and the second is kept whole with the reason and a note that the rules do not read a type file kept so (`two_files_that_would_be_one_source_are_told_apart_before_the_adoption`). `check` is what stops an adoption before it writes, the root it names, the folder it is made in and the length of its paths there, and `adopt` asks it first (`what_stops_an_adoption_is_said_before_anything_is_written`). The JSON document states what the text states, line for entry, on a report that holds a line of every kind (`the_document_of_a_report_states_what_its_lines_state`). **A locked file is kept whole.** It is told by its first four bytes, counted, and handed to no reader (`a_locked_file_is_kept_whole_and_counted_and_no_reader_is_handed_it`). A build ships it byte for byte and names it in what it read back, where it stopped the build before (`a_file_an_asset_escrow_locks_ships_as_it_came_and_is_named_and_not_opened`), and a build for another edition, which has no layout to move a locked file from, ships it the same (`a_file_an_asset_escrow_locks_ships_as_it_came_whatever_the_target_and_is_named`, on a FiveM resource; a story pack and an OIV package call the same two functions and were not run with one). What reads the folder a build wrote agrees with it: the check of a resource names the locked file and opens it no more, and the acceptance sheet counts it under its kind though no reader saw what it holds (`a_built_folder_with_a_locked_file_is_read_as_the_build_read_it`); ⚠ the Build tab does not show `Verification::locked` yet, so only `openrage-cli project build` says a file shipped unopened. **The verb.** `openrage-cli project adopt <mapping.zip|folder> --into <folder>` adopts, `--dry-run` prints the report and writes nothing, and `--json` prints the same report as data (`a_dry_run_prints_the_report_as_text_and_the_same_report_as_json_and_writes_nothing`); the project it makes plans and builds (`a_mapping_is_adopted_into_a_project_that_plans_and_builds_with_its_locked_file_as_it_came`). A dry run that names `--into` or `--root` says what would stop that adoption and exits 1 (`a_dry_run_says_what_would_stop_the_adoption_it_is_asked_about_and_writes_nothing`). A model or a texture is judged by its name until the adoption, where its reader is asked: one it refuses is kept whole, and the build of the project stops at it by name until it is taken out, as the adoption says (`a_model_no_reader_opens_is_kept_whole_and_the_build_stops_at_it_as_the_adoption_said`). What is left: the Library tab, the ghost and the placement by surface; the import report of the app showing this report; a locked file drawn as a box; a place of several resources adopted as one project, which today is adopted one resource at a time with `--root`; a line of a manifest a build does not state, such as a script line, which the report names as not carried and the project file records; a map file and a type file of one name as two sources, which the name of a source folder does not allow; a dry run that asks the reader of a model or a texture, which today makes a source to answer; a count of entries held before the directory of an archive is read, which the zip reader reads whole first; and the unicode forms of one name, which are refused only at the unpack, on a disk that makes them one file (`two_names_the_disk_makes_one_file_are_refused_at_the_unpack_and_never_written_over`), and not before as two cases of one name are. **What the report says of a manifest is what the plan does.** `this_is_a_map` is carried only where a map file becomes a source, a `data_file` line that names files by a pattern (`*` in a name, `**` for any folders) is carried once each file it names is stated, by the maps content for a type file it cooks and by the Files content for a file kept whole, and a word whose text holds a backslash is not carried, since the reader keeps it as written and Lua reads an escape (`what_the_report_says_a_build_carries_of_a_manifest_is_what_the_built_manifest_states`). A file a `server_script` line names is kept beside the project and is no file of it (`KeptBeside`), since a build lists every file it ships outside `stream/` under `files`, which a server sends to every client (`a_script_of_the_server_is_kept_beside_the_project_and_no_build_publishes_it`); no script line is carried, so the scripts of an adopted mapping do not run until their lines are added by hand. `.fxap`, the file an asset escrow writes beside what it locks, is listed by a place though its name begins with a dot, kept whole, shipped at the root of a build and listed nowhere, and a root with locked files and none is a note (`the_file_an_asset_escrow_writes_beside_what_it_locks_ships_with_the_locked_files`). A file kept under a stream folder spelled otherwise is placed under `stream` (`a_stream_folder_spelled_with_a_capital_is_adopted_into_a_project_that_builds`), and a file kept at the path a source cooks to is left out with the reason (`a_second_model_of_a_name_where_the_first_cooks_to_is_left_out_and_the_project_plans`). No install was read: every check is on files and archives built by hand. Links, adoption of a folder in place, the thumbnail cache and the import report exist ([R48](../direction/Roadmap.md#r48-projects)). The ruling of 2026-09-22 keeps the XML a Blender export writes out ([R37](../direction/Roadmap.md#r37-metadata-and-xml-at-parity)), and [Workbench_Plan.md](../direction/Workbench_Plan.md#held-back) holds its import back; an `.oiv` of another tool waits for [R50](../direction/Roadmap.md#r50-package-installation).

**or-maps, roads.** `roads` is the path regions a folder holds as sources, every `<name>.paths.src` directly inside it ([R70p](../direction/Roadmap.md#r70p-roads-scenario-points-and-the-navmesh)). It is in `or-maps` because that crate holds the operations and the rules of the world, depends on `or-source` for the form and on `or-io` for the owned `CPathRegion`, and reads no mount. A node is named by its address, written `region:index` as a region's document writes it (`Address`), a link by its node and its place among that node's links, and a word as the document writes it (`Word`). `roads::operation` is the vocabulary: an `Operation` is data whose JSON states the format `openrage-road-operations` and a schema, `apply` does one to the sources and returns the operation that puts every document back byte for byte, and `apply_all` does a list or none of it and writes nothing on a dry run. The operations state a node's values (`street_name_hash`, `distance_to_target`, `coors_x`, `coors_y`, the height `coors_z` that `as_integer1` holds, and the two words whole, the second without the bits that count the links), state a link's word, add a link with the link back that the far node's region states, take a link out with the link back or alone, add a node after a region's vehicle nodes or after its pedestrian ones as a copy of the node it is linked to, take a node out, and put one back with its links, the links that named it and its junction. An operation edits the regions the sources cook to and writes each back as its document through `or_source::paths::Inputs::rules_of`, so a region is accepted only once its document compiles, reads back through the owned type and states the same document again. ⚠ Taking a node out, and adding a vehicle node before the pedestrian ones, renumbers the later nodes of the region: every link and junction reference of the set that names one is rewritten in the same step, a node another region of the set names by a link or a junction reference is not taken out and the refusal lists what names it, and the step is refused while a node it renumbers links to a region the set does not hold, since a link back from that region could not be rewritten; a node taken out that itself links to such a region is refused for its own link back, which would name a node that is gone (`a_node_that_links_out_of_the_set_is_refused_for_its_link_back_and_a_later_one_for_its_number`). An operation may state `expects`, as a map operation does: the digest of the documents the set is to hold (`roads::operation::digest_of`, over the digest a map operation takes of each document and the name of the source that holds it), and it is refused when the set holds others, in the words a map operation is refused with (`roads::operation::Error::Stale` prints `operation::Error::Stale`). Every inverse states the digest of the documents its operation left, so an inverse applied after another edit of the set is refused and writes nothing. ⚠ The digest is of every document of the set and not of those the inverse writes: a link names a node of another region by its index, so a neighbour renumbered since is a region the inverse writes no document of and would name the wrong node of (`an_inverse_is_refused_once_a_neighbour_it_links_into_was_renumbered_though_it_writes_that_neighbour_no_document`, with `an_inverse_applied_after_the_nodes_of_its_region_were_renumbered_is_refused_and_cuts_no_road` for one region). An edit of a region the inverse neither writes nor names is refused with it; inverses are taken newest first. An operation of a list is held to what the operations before it leave (`an_operation_that_states_what_the_set_holds_is_done_and_one_that_states_another_set_is_refused_in_a_list_too`, `the_digest_of_a_set_tells_its_documents_and_the_sources_that_hold_them`). A node the junction table names is not moved, since nothing samples the ground under it again; taken out, it takes its references and a junction no other reference names with the height samples of that junction, and the later references are renumbered. An inverse is given only once it is proven, read back from its JSON, to export every document as it was, and is otherwise the documents as they were (`rewrite_regions`), which is how a document a person typed is put back. ⚠ Only what the declaration names is named: a link's word is set whole because `CPathNodeLink` names no lane in it, and `disable_node` is refused because `CPathNode` names no state that disables a node. `roads::rules` is the table `RULES` and `check`, which reads what the documents state (`or_source::paths::stated`) and not what they cook to, so a link to a node its region does not hold and a node of more links than its word counts (`most_links`, asked of the declaration) are findings: a document that does not read, a region two sources state, a link to a region the set does not hold (a note) or past the nodes of a region it holds, a link the far node does not return, a link that joins a vehicle node and a pedestrian node, which the region of each tells by its count of vehicle nodes, a node no link reaches, two nodes at one place, and a node above or under the ground, measured against a closure the caller passes in the units the file states its heights in. A rule that was not decided is listed with its reason and never passed over: the two of the ground when no ground is given, and the rows of `UNDECIDED`, which is the lanes of a link. `openrage-cli maps roads` lists a folder and applies a list. What holds it, on sets built by hand: every operation followed by its inverse leaves every source byte for byte as it was (`every_road_operation_followed_by_its_inverse_leaves_every_source_byte_for_byte_as_it_was`, which fails for an operation with no case), a list is applied whole or not at all (`a_list_is_applied_whole_or_not_at_all_and_a_dry_run_writes_nothing`), a node another region names is refused with the links that name it (`removing_a_node_a_link_of_another_region_names_is_refused_and_names_the_link`), one none names is taken out with its neighbour renumbered (`removing_a_node_none_names_renumbers_the_links_of_the_neighbour_so_each_reaches_the_node_it_reached`, `renumbering_is_refused_while_a_region_that_may_name_a_renumbered_node_is_not_in_the_set`), an added node keeps the order and the counts (`adding_a_node_keeps_the_vehicle_nodes_before_the_pedestrian_ones_and_the_counts_the_file_states`, `a_link_added_across_two_regions_is_stated_in_both`), the junction table is kept (`a_node_the_junction_table_names_is_not_moved_and_takes_any_other_value`, `removing_a_node_takes_its_junction_and_leaves_each_other_reference_its_own`), and what cannot be is refused (`a_request_that_states_what_cannot_be_is_refused_for_what_it_states`, `a_node_put_in_by_hand_is_refused_where_it_would_misstate_its_region`, `an_inverse_that_leaves_a_source_as_the_operation_left_it_is_not_given`, `a_document_that_cannot_be_written_leaves_the_one_written_before_it_as_it_was`). An edit is also held to a second reading of the set that knows no index, a node told by where it stands and a junction by its patch (`each_node_taken_out_leaves_every_other_node_its_links_and_its_junction_by_where_they_stand`, `each_link_taken_out_leaves_every_other_link_and_goes_with_the_link_back_or_alone`, `a_node_added_beside_each_node_stands_after_its_kind_and_moves_no_link_and_no_junction`). Each rule fires on a set built to break it and on no other, with the severity its brief gives (`each_rule_fires_on_a_set_built_to_break_it_and_on_no_other`, `each_rule_is_listed_with_the_severity_its_brief_gives_it`), and the listing as JSON lists what its text lists (`the_listing_as_json_lists_what_its_text_lists`). On the staged corpus, with no install: the 259 regions as one set hold 77991 nodes and 162904 links, and the rules find 25 places where two nodes stand, no link that is not returned, none to a node that is not there, none between a vehicle node and a pedestrian node and no node unreached (`the_rules_read_every_staged_region_and_no_file_of_the_game_is_an_error`, 2026-11-25), and a node of one region is taken out with a neighbour written in the same step and put back (`a_node_of_a_staged_region_is_taken_out_with_its_neighbours_renumbered_and_put_back`, 2026-11-25). Left: the scenario points, the navmesh rules, every screen, the ground handed to the two rules that need it ([R70g](../direction/Roadmap.md#r70g-collision-as-a-query)), a region made from nothing, and the suite over an install. ⚠ `roads::operation` and `operation` are two vocabularies of one shape and are not one: a road operation's `expects` is of a set of documents where a map operation's is of one source, and its list is a format of its own. `openrage-cli maps roads --apply` keeps the inverses of its list with `--inverse`; it prints no digest of a set, so a list a person writes states `expects` from the library alone.

**or-maps, interiors.** The operations and the rules of an interior a type file declares, with no screen ([R70m](../direction/Roadmap.md#r70m-interiors)). The operations are in `operation`, the one vocabulary of world edits, and not a fourth: each is an `Operation` whose JSON names it by `op`, a type file source and the interior by its index among the archetypes (`archetype`), it states `expects` as the others do, a list of them is the format `openrage-map-operations` that `apply_all` and a `Session` take, and `crates/domain/or-maps/src/operation/interior.rs` does each to the typed `CMloArchetypeDef`. They add a room at an index or last (`add_room`), take one out (`remove_room`) and state its members, each named as the file names it (`set_room`: the name, the box and the rest, `RoomMembers`); add and take out a portal (`add_portal`, `remove_portal`) and state its two rooms, its four corners and its flags as one word (`set_portal`, `PortalMembers`); put an entity of the interior into the list of a room or of a portal and take it out (`attach_entity`, `detach_entity`); add an entity as a copy of one the interior holds, with a guid of its own, take one out and put one back with its attachments (`add_interior_entity`, `remove_interior_entity`, `insert_interior_entity`); add and take out an entity set with the entities it holds (`add_entity_set`, `remove_entity_set`) and move an entity into or out of one (`move_entity_into_set`, `move_entity_out_of_set`); and add and take out a time cycle modifier (`add_time_cycle_modifier`, `remove_time_cycle_modifier`). ⚠ An interior holds four kinds of index, and an operation rewrites each one it moves: a room added or taken out renumbers the rooms the portals and the locations of the entity sets name, an entity added or taken out renumbers the entities the rooms and the portals attach, a portal added, taken out or led to other rooms keeps the `portalCount` each room states, and an entity moved into a set leaves every list that attached it. A room is taken out only once no portal and no entity set names it, and the refusal names what does, so a removal and the `add_room` that takes it back carry nothing beside the room. An inverse is another of these operations, never a record of the whole interior: it states the members replaced, the index and the members of what was taken out, or the places an entity had in each list; a name is stated by its hash, since a root a session holds keeps the text an operation stated and the file read again keeps the hash alone. One that states members again, or puts one entity into or takes it out of one list, holds by construction (`sure`), and every other is proven at the operation as `apply` proves one. What the refusals hold an edit to is what the installs state, counted by the install suite below: room 0 is the outside and is neither taken out nor preceded, a portal has four corners and two different rooms the interior holds, a room and an entity set have a name no other has, and an entity is moved only while no entity of the interior states a LOD parent. ⚠ A room, a portal, an entity set and a modifier are built and not copied, and `or-io` lays one out by the class the file's own table states, so the first portal of a type file that holds none is refused at the save with the source unchanged. ⚠ A location of an entity set with bit 31 set is no room index (`NOT_A_ROOM`): six locations of each install state it, each with an index below the portal count of its interior in the low bits, and nothing here reads it, so a room renumbering leaves it alone, the rule holds it to no room, and an interior that states one takes a portal last and gives none up. `interior` is the rules and the listing (`crates/domain/or-maps/src/interior.rs`): `INTERIOR_RULES` is seven rules, `check` reads one interior through `or-world`'s read view, to which `Room::portal_count` was added, and `rules::check` says what it finds at the interior, among the findings of a set and beside `interior-broken`, each set aside by a waiver. They are `interior-portal-rooms-same`, `interior-portal-count`, `interior-set-room-missing`, `interior-entity-in-two-rooms`, `interior-entity-unattached` (in no room and on no portal), `interior-room-unreachable`, which is asked only of an interior that has a portal to the outside, and `interior-sealed`, a note for an interior that has none. `interiors_of` lists the interiors of a type file with their rooms, portals and entity sets (`Listed`), which is what `openrage-cli maps interior` prints. What holds it, on type files built by `sample::types_file_with_interiors` (the villa `sample::VILLA`): every operation has a case its inverse takes back byte for byte, and a step a session does as `apply` does (`every_operation_followed_by_its_inverse_leaves_every_source_byte_for_byte_as_it_was`, `a_list_done_through_a_session_and_flushed_once_leaves_what_doing_it_one_by_one_leaves`); the indexes are exact (`removing_a_middle_room_renumbers_the_portals_and_the_entity_sets_exactly_and_the_inverses_restore_them`, `removing_an_entity_renumbers_every_list_of_entity_indexes_exactly_and_the_inverse_restores_the_order`, `a_portal_added_taken_out_or_led_elsewhere_keeps_the_count_each_room_states`); an entity added is in the type file and in no map (`an_entity_added_to_an_interior_changes_its_type_file_and_no_map`); what cannot be is refused and a stale list or inverse is refused (`what_would_break_an_interior_is_refused_by_name_and_changes_nothing`, `an_operation_of_an_interior_edits_the_archetype_it_names_and_is_refused_one_that_is_no_interior`, `a_list_made_for_another_state_of_its_source_is_refused_and_changes_nothing`, `an_inverse_of_a_session_is_refused_once_another_edit_of_the_interior_follows_it`, `an_interior_whose_entity_set_states_what_is_no_room_takes_a_portal_last_and_gives_none_up`); an index past what a file can state, which only a broken interior holds, is never counted up into a room or an entity the interior holds, and is left to the save to refuse (`an_index_no_file_can_count_past_is_left_to_the_save_to_refuse_and_wraps_to_nothing_the_interior_holds`); a session gives no inverse it would itself refuse, so a room the file states no name for is refused a name when it is asked, as `apply` refuses it, the file having no storage for the string (`a_session_asked_to_name_a_room_that_has_no_name_is_left_able_to_write`); an entity set whose two arrays differ, which a save refuses, is listed with what each entity has, is refused a move of an entity, and is taken out by `remove_entity_set`, which mends the interior and is taken back by the XML as it was (`an_entity_set_whose_two_arrays_differ_is_listed_with_what_each_entity_has_and_is_taken_out_to_mend_the_interior`); and each rule fires on an interior built to break it and on no other, none on a sound one (`each_rule_fires_on_an_interior_built_to_break_it_and_on_no_other`, `no_rule_fires_on_a_sound_interior`, `a_room_cut_off_is_said_only_of_an_interior_that_opens_to_the_outside`, `the_rules_of_a_map_set_say_each_at_its_interior_with_its_severity_and_a_waiver_sets_it_aside`). On the installs, in the slow tier (`what_the_interior_rules_say_of_the_install`, on top of `94f8a639b`, 2026-11-26, Legacy then Enhanced): 541 and 556 interiors hold 2,149 and 2,184 rooms and 3,474 and 3,507 portals; room 0 is named `limbo` in every one, and each of the 2,118 and 2,146 portals that touch it names it as the room it leads to; no portal has other than four corners, no room miscounts its portals, none of the 67,543 and 67,971 entities states a LOD parent and no name is shared; no rule that warns fires, and `interior-sealed` fires on 52 and 54; and 45 of 48 sampled type files of each took a room with a portal to the outside, read back and were put back to the XML and the file their source cooks to, with no schema installed, as the command line runs (`a_room_with_a_portal_to_the_outside_is_added_to_sampled_interiors_read_back_and_put_back`); the other 3 hold no portal in the file and were refused their first, unchanged. ⚠ With the staged schema snapshot installed, as the app installs it, the Legacy sample gives the same 45 and 3, and every one of the 48 of the Enhanced sample is refused the edit, unchanged (`the_same_edit_is_taken_and_put_back_with_the_schema_snapshot_installed_as_the_app_installs_it`): a save lays a file whose shape an edit changed out through the schema the process installed, and that snapshot states a member of `CBaseArchetypeDef` the Enhanced files do not. It is no refusal of these operations, since the suite takes an archetype out of the same file with `remove_archetype` and is refused the same way, and nothing here answers it; a sample type file is refused alike under a schema that states more than it does, so the tests of `maps interior` are a test binary of their own. ⚠ No rule asks whether an entity stands in the box of its room: 35,671 of 64,841 attachments of Legacy and 35,782 of 65,220 of Enhanced stand outside it by their position. None asks whether it stands in the box of some room either, which few entities fail and many interiors do: 867 of 67,543 entities of Legacy and 867 of 67,971 of Enhanced stand outside the box of every room, room 0 among them, in 135 of the 541 interiors and 135 of the 556 (the same suite, 2026-11-26), where the one note fires on 52 and 54. Left: every screen, the builder among them, which waits for ruling 2; the entity set switches and their script lines; the sound passages; the first edit of an interior of the game, which imports its type file, where the operations edit a type file that is a source already; the rules of the brief not built (a portal with no area or not flat, two portals alike, a model nothing holds, a room's box, an empty entity set, the rooms a collision polygon tells apart); a new interior, a copy and a second instance; the first portal of a type file that holds none; a name for a room the file states none for, which the save refuses since the file has no storage for it; an edit of a type file of the Enhanced install in a process that installed the staged schema snapshot, which is `or-io`'s to answer and holds every operation that changes the shape of such a file; and what an instance states of its interior in a map file, the entity sets it shows by their names and a count of exit portals, which no operation here reads or keeps.

**or-maps, merging two copies.** `merge` merges two copies of one map against the file both were made from, which for a map of the game is the game's file: `merge_maps` takes the base, ours and theirs as typed roots and returns the merged root with a `Report`, `merge_types` does it for the archetypes of a type file, an archetype being the one of its name, `merge_files` reads three files and saves the result, and `merge_source` merges another copy into a metadata source, whose kept base is the base, and writes its XML. What a side changed is what `changes` says: `map_changes_paired` gives, beside the changes, the entity of the changed map that each entity of the base was found to be, and the merge compares two files no other way. A change only one side made is taken, a change both made to one value is one change, and the rest is a `Conflict`, which names the records as each of the three files indexes them and which the caller's policy answers with ours, theirs or stop, for each conflict by itself; a stop makes no file, and the report still lists every conflict with what was answered. The conflicts are one member both changed to different values, an entity one side changed and the other deleted, an entity both changed that is not merged member by member, an entity of one archetype both added at one position (a likely double, kept once only when the two state the same of every member and name no parent and no child of their own files), a group of twins, and a member of the file itself. ⚠ Twins are never paired: a group that either comparison lists as ambiguous is one conflict, the twins of the side taken stand in the places of the base's in the order of their files, and that holds when the other side is the base itself. ⚠ An entity one side gave another archetype is taken whole or not at all, since a guid a deletion freed is the guid the next added entity takes, and the comparison trusts a guid. A child left without a parent because its side deleted the parent is not read as a change of the child, so it keeps its parent where a conflict keeps the parent, and it is no conflict where the other side deleted it. An entity a side added keeps its guid when neither the base nor any other entity of the merged map states it, and takes one above every guid of the three files otherwise; the entities both hold keep the order of the base and the added ones follow in an order that does not depend on which side is called ours. The merged map is made of the base: each added entity follows the last, each record is put in its place by the operation of `operation` that an edit puts one with, and the entities that are gone are taken out by the one operation that takes several out of a map with one renumbering (`remove_entities` of `operation`, the one a chain deletion is made of), which renumbers the links, takes a child off its parent's count and refuses where a container LOD names an entity that would move or go (`a_merge_that_takes_out_an_entity_before_one_a_container_lod_names_is_refused_and_one_after_it_is_made`), so four times the entities take under six times as long (`a_merge_of_four_times_the_entities_takes_nowhere_near_sixteen_times_as_long`); a count of children is what its side states less the children of its own file, plus the children of the merged file, so what a child map adds is kept; and the extents are the union of what the sides state, grown to hold each entity where it stands. The result is saved and judged by the rules that judge a file by itself, `or_world_gta5::validate` among them, and an error refuses the merge with the reason, which names the base, ours or theirs where that file is refused by itself; a warning is a finding of the report. ⚠ What no typed member of the file names comes with the root it is in, so the side that changed it gives the merged file its container: a side in another container than the base is refused for it, and where both state the same of it the side in the container of the base is taken. A child of twins names the twin its own side has it under when that side is taken for the twins; a link from the other side to such a twin follows the order of the files, and a note says so. A `Conflict` says what each side did (`Disagreement`: the two values of a member, the members one side changed of what the other deleted, what each changed of a record that is not merged member by member, what a double differs in), `Ref::described` says a record as a person finds it (what it places, where, its guid), and a note names the entity it is about, the parent it named and which side deleted that. When one side states what the base states, the result is the other side as it is, byte for byte, once every conflict was answered with it. ⚠ A link into the parent map is a place among that map's entities, which a deletion there renumbers in every map under it, and this merge reads one file: a link both sides changed is a conflict of its own kind (`Disagreement::ParentMapLink`) though they state one number, a link one side changed is taken with a note that no parent map was read for it, and two copies of which either deleted an entity with its chain of far models are not merged file by file (`a_link_into_the_parent_map_that_both_sides_changed_is_a_conflict_of_its_own_though_they_state_one_number`); merging a pack through the pairing of the parent map's entities is not built. `Report::not_compared` says what the merge does not look into: what no typed member names is taken whole from the side that changed it, and with it, named in the report and in a conflict by the members that hold them, each family of records a map types besides its entities, such as its parked vehicles under `carGenerators` (`a_record_a_map_types_besides_its_entities_is_taken_whole_from_the_side_that_changed_it`), the flags of a file are one number, and the extents are not merged. ⚠ Three readings wait for the owner, each held by a test as it is built. Twins are a conflict though the other side is the base itself, where taking the side that moved one would guess nothing (`a_twin_a_side_moved_is_a_conflict_though_the_other_side_is_the_base_itself_and_taking_that_side_gives_it_byte_for_byte`). A guid two sides gave two different entities both hold is stated twice in the merged map, which the report lists as a finding and does not refuse (`a_guid_each_side_gave_another_entity_is_stated_twice_in_the_merged_map_and_is_a_finding_and_no_conflict`). And a double whose guid a merge gave anew differs from the other side's by that guid, so merging the two again is a conflict (`entities_both_sides_added_under_one_guid_both_take_a_new_guid_and_merging_a_side_again_meets_a_double`). A root built in memory that was never saved is refused in a merge that changes it, since an operation carries a record as the value tree its file saves it as (`roots_built_here_and_never_saved_are_refused_with_the_reason_and_merge_once_saved`), and an entity that took the guid of a deleted one of its own archetype compares as that entity moved, which no merge can tell from a move, and it takes what the other side changed of the deleted one (`an_entity_given_the_guid_of_one_its_side_deleted_is_read_as_that_one_moved_and_takes_what_the_other_side_changed_of_it`). The members of an interior instance merge one by one (`the_members_of_an_interior_instance_merge_one_by_one`); an interior archetype merges the members of its own type one by one and takes its entities whole from the side that changed them, a conflict when both did (`an_interior_and_a_time_archetype_merge_their_own_members_one_by_one_and_an_interior_takes_its_entities_whole`), and its rooms and its portals come with them, which no test builds. The module is `crates/domain/or-maps/src/merge.rs`, with the parts of an entity in `crates/domain/or-maps/src/merge/entity.rs`, the entities of a map in `crates/domain/or-maps/src/merge/map.rs`, the archetypes of a type file in `crates/domain/or-maps/src/merge/types.rs` and the files in `crates/domain/or-maps/src/merge/files.rs`. `openrage-cli maps merge` runs it over three files ([R70r](../direction/Roadmap.md#r70r-other-resources-of-the-server)).

**or-maps, collision.** `collision` is the collision of an area as a person changes it, over the bounds sources of `or-source` (`crates/domain/or-maps/src/collision.rs`). An `Operation` is data whose JSON states the format `openrage-collision-operations` and a schema: polygons of a soup taken out (`remove_polygons`), given a material by the game's value, which is added to the soup's list when it is not there (`set_material`), or moved by a turn and a shift in the space of the file (`move_polygons`), each naming a bounds source as a folder of the pack, a soup by the address its document gives it and polygons by their place in that soup as the source compiles now. `apply` and `apply_all` do one or a list, all or none, and a dry run writes nothing. The game reads an area's collision from up to three files told apart by name, `<area>`, `hi@<area>` and `ma@<area>` (`VERSION_PREFIXES`, the prefixes `or-depends` reads a map's static bounds by), and an operation on one is done to every bounds source beside it that is a version of the same area, on the polygons with the same corners in the file's space to within `SAME_CORNER`; a version that lacks one refuses the operation and is named, and so is a bound its source cannot build again, with nothing written (`a_version_that_lacks_a_polygon_refuses_the_operation_by_name_and_nothing_is_written`, `a_bound_the_source_cannot_build_again_refuses_the_operation_by_name_and_nothing_is_written`). An operation that states `alone` changes its one source. An inverse is `restore_sources`, the document and the glb of every source the operation changed as they were, the glb as hexadecimal, so it is as large as they are and puts them back byte for byte (`taking_the_proposal_out_changes_the_three_versions_alike_and_the_inverse_restores_every_byte`). A moved polygon gets corners of its own, so a corner it shared with a polygon that stays is left where it was, to the bit while the bound keeps its quantum (`moving_the_buildings_polygons_leaves_the_corners_a_neighbour_shares_where_they_were`); a move through a composite's matrix that is no rotation, one scale and a translation is refused. `propose` hands `or_world::collision::associate` the bounds sources that are folders of the pack, each read where its file states it, and `Proposal::removal` and `Proposal::moving` make the operations it comes to: one for each version and soup a polygon is proposed in, `alone`, on what is proposed in that version, so that a list applied whole or not at all writes the versions together (`versions_that_hold_other_polygons_are_each_changed_by_what_is_proposed_in_them`); a bound that is one shape, which no operation takes out, is a note. `object_box` is the box of an entity of a map source: its archetype's box, stated or declared by a type file of the pack, under its placement. `collision::sample` builds a small bound from triangles for tests, with no game content.

- ⚠ The versions of an area the game ships are not copies of one another, so an operation that asks them to be alike is refused on them and a proposal changes each by itself: of the 60,767 polygons of the staged versions of an area that has more than one, each looked for in each other version of its area, 462 are found, over 10 ordered pairs of versions, all of them between one area's version with no prefix and its `ma@` version (`the_staged_versions_of_an_area_hold_polygons_of_their_own`, 2026-11-25). The plan's sentence that the three versions are kept alike awaits the owner ([R70l](../direction/Roadmap.md#r70l-editing-collision)).
- ⚠ A place in a soup is good until the soup is edited: a soup built again holds its polygons in another order, so a proposal is made again after each operation. An operation a proposal makes states the digest of the source it was read from (`expects`) and is refused once the source on disk is another, or once an earlier operation of the same list has built its soup again (`a_list_that_names_one_soup_twice_by_the_places_of_one_proposal_is_refused_at_the_second`); one written by hand may state none, and then names whatever is at those places.
- ⚠ A maps content gives a bounds source no role (`role_of`), so `maps.json` names none: the proposal reads the `.bounds.src` folders of the content's own folder, the rule `source-unused` warns of each, and a build of the content ships nothing of a changed bound.
- A move that takes a polygon outside the box a composite keeps of its child is refused by the compile, as `or_source::bounds` refuses any child that outgrows it, and so is taking every polygon out of a soup, which leaves a bound over nothing (`a_soup_that_is_the_buildings_alone_is_not_emptied_and_the_refusal_names_it`).
- A source is named as the pack holds it, letter for letter: a disk that does not tell `S` from `s` would open one folder under two names and write it twice (`a_source_named_otherwise_than_the_pack_holds_it_is_not_edited`).
- The staged bounds hold three areas with more than one version, and the 462 polygons found are 231 each way between one area's version with no prefix and its `ma@` version, with none in the other eight pairs, among them an area whose three versions hold 10, 2 and 1 soups (`the_staged_versions_of_an_area_hold_polygons_of_their_own`, 2026-11-25). Whether a polygon picked in one version is ever to reach another is the owner's to rule on.
- ⚠ The move built is the building's: the corner a moved polygon shared with one that stays is left where it was. The move of a tool, in which the shared corners follow, is not built.
- An inverse states the digest of each source as its edit left it (`Restored::expects`), so `restore_sources` is refused over a later edit of the source, which would be discarded with no word, and edits are taken back the last first (`the_inverse_of_an_edit_is_refused_over_a_later_edit_of_the_same_source_and_taken_back_in_order`); a list a person writes may state none. ⚠ A source whose document was written and whose glb then could not be is not put back.
- Left: the tool, with its pick, its rectangle and the game's list of materials; the proposal inside the preview of a deletion ([R70k](../direction/Roadmap.md#r70k-removing-what-the-game-placed)) and behind a move in the world ([R70i](../direction/Roadmap.md#r70i-selecting-and-moving-in-the-world)), which nothing calls yet, and its step of Undo; a bounds source as content of a maps module; the import of the game's bounds for an object, which the caller does; and the judgement on game files, where the thresholds are unmeasured, on bounds built by hand and on the staged bounds alone.

**or-particle-model** is the particle editor's half over the owned `.ypt` records in
`or_io::gta5::particle`: behaviours, domains, keyframes and evolutions as the
editor shows them, and `or_particle_model::list`, which finds rules by name, adds,
renames and removes them, and lays a list out so each rule is held once before
a save.

**or-particles.** The particles engine, headless: the particle effects a person streams into the game, as content of a project, whose design is [Workbench_Views_Design.md](../direction/Workbench_Views_Design.md#particles). It has the shape of `or-weapons`. `model` is `effects.json`, the file of a particles content (each particle file with a stable id, an optional label, the folder of its source and the waivers); `layout` says where a source lands in a resource (at `stream/`); `facts` looks at each source (what it cooks to, whether its rules read, the effects it states and the rules and textures they name); `rules` is the table `RULES` (thirteen, each a code, a severity and whether a waiver can set a finding aside) and `check` applies it; `plan` hands a build one `Contribution` (the cooked `.ypt` files, the figures and an item for each particle file); `verify` reads a built resource back against the model; `adopt` is the recogniser `ParticlePack` and its `start_module`; and `import` makes sources of game files and of `.ypt` files a person adds, refusing with its reason a file the source form cannot hold. The source form itself is `or_source::particles`. It depends on `or-io`, `or-project` and `or-source` and on no renderer or UI, and `openrage-cli particles` lists, validates and verifies it.

**or-plugin.** The in-app plugin host over a `wasmi` runtime. A guest cannot
take a Rust type across the boundary, so the host speaks the description's vocabulary,
and the host patches and never rebuilds (`the_host_patches_and_never_builds`); a
guest that links `or-io` builds its own file and hands the bytes back, which the
app reads back and saves before it keeps them
([R44f](../direction/Roadmap.md#r44f-payload-and-gpu-access)). A `Session` keeps a guest loaded
and calls it each frame, and `surface` is the vocabulary a guest registers and
describes in: panels, commands, settings, widgets and the overlay it draws
([R45](../direction/Roadmap.md#r45-the-plugin-sdk-and-registration-surface)). `extension` runs a validator or an
emitter over the plan of a build: the plan goes in as JSON, findings and text files come out one call at
a time, and nothing else crosses ([A plugin that extends a build](Plugin_ABI.md#a-plugin-that-extends-a-build)); a validator granted the pack reads the clothing as data and states a finding with a fix. `transaction` is several files of the project written together, all or none (`write_files`; the app applies a kept set as one step of the project's History, `src/state/plugins/transaction.rs`). The ABI has a version number and an older plugin still loads (`manifest`, [Versions](Plugin_ABI.md#versions-an-older-plugin-still-loads)).
The contract is [Plugin_ABI.md](Plugin_ABI.md), the registries
`plugins/README.md`.

**or-project.** The project container, which the editor and `openrage-cli project`
share: the `modules` and `outputs` keys of a `.openrage-proj` (`Container`), the
path forms a project file stores (`store_path`, `resolve_member`), the plan of a
build as data (`plan`, a pure function of the container and what the caller saw
of each file), the paths of a project file that only one machine can use (`check`), the lock that makes a second window on a project read it and not write it (`lock`, on a file in a folder the caller names, beside the preferences and not in the project's folder, since Windows refuses to read a locked file and a zip of the project would stop), the steps of a file kept on disk for a history (`snapshot`: the bytes and label of each step, and what a step carries with it, in the `history` folder of `private_dir`, which is `.openrage/projects/<name of the project file>`; the newest 200, ignored by Git) and the executor (`build`, `build_all`, `BuildOptions`, and `verify`; `Watch` on `BuildOptions` says the file a build is on and the bytes done and stops it by a flag); `built` reads a file of a build by its path in the plan whether the build is a folder, a `dlc.rpf` or an `.oiv`, and `built::unpack` hands every file of a built pack or package to a function, the archives inside a pack opened and an archive that does not open handed over as the file it is, with the files an `.oiv` installs outside its pack told apart; what `verify` finds is data, `Verification`, which holds every file reloaded, the metadata read back, the names checked, the estimated streaming memory against the `memory` limit and, on request through `check_reproducible`, whether a second build writes the same bytes. A Files module holds the
project's documents, so a file with no `modules` key reads as one and migrates
when the editor saves it. A build writes a fresh hidden `.new` folder, reads
every file back, byte for byte and through the declared reader where one reads
the extension, swaps it in and keeps the replaced build as `.previous`; any
failure removes the fresh folder and leaves the last build alone. A `.src` folder is
planned as a file the build cooks (`Origin::Cook`, found by `find_sources`), through a cook the
caller hands in, since this crate takes no dependency on `or-source`; the cook comes before any
write; a source of the game's own content that is still the game's file is left out of every kind of output unless the build ships it, and a pack's registrations and a package's manifest are written again from what remains, a package whose pack is left with nothing installs no pack and ships the rest, and a build is refused only when it would add nothing (`left_out`). It deletes and
replaces folders, so it refuses to put one where the project is, inside the
project but for `build/`, or where a file it copies is, and to replace a folder
a hidden `.<resource>.openrage-build` beside it does not say it built. `build_all` builds the
resources of a split output and checks every one of them before it writes the
first; a failure while one is written leaves the ones before it built. `clean` removes a resource, the build it replaced, the record of its items and the marker, and only where that marker says OpenRage built it; `built_resources` finds every resource in a build folder by its marker, which is how a clean reaches one that no output declares now, such as the build of a removed output or a split's `<name>_1`.
`gta6_mod::archive_diff` is what one GTA VI archive changes against another, entry by entry, and `gta6_mod::changes` every row an
install's mods changed against the original the installer kept, with the package that changed it: what `rpf9 diff` and the app's mod
changes read.

`sizes` weighs the files of a plan by the content that wrote each (`Plan::made_by`, so a ranking adds up to the plan's totals, or to what a build wrote once it is given the sizes its cooked files came out at).

`resource` checks any resource folder as a server will read it, whoever made it and with no project. `resource::manifest` reads the lines of a manifest (a key followed by text or by a table of text, in single or double quotes, with comments and a glob), runs nothing and keeps the lines it could not read. `check` reads the manifest, the files it lists and its data-file lines name, and every file under `stream/`, which it opens through the reader a build reloads its own files through (`readers`); a file that opens with the marker of a server's asset escrow is counted, named and never opened, and a map, a type file or a `.ymt` kept as text is refused, since those readers also take the text a source is kept as. The rules are the table `RULES`, each a code, a severity and a sentence, and `Report` is what they found as data with its text lines. What an install knows of a name the folder lacks is asked through the trait `Install`, which the caller implements because this crate sees no mount, and the ceiling for the streaming memory of one file is the `file_memory` entry of a `limits` map, with no number of its own in the code. `openrage-cli project check-resource` runs it; `each_rule_fires_on_the_folder_built_to_break_it_and_on_no_other` holds every rule to a folder built to break it. `texture-dictionary-missing` is a note and no warning: asked of the game's own type files, the rule's question (`unheld_texture_dictionaries`) finds a dictionary no file holds in more than half of them on both installs, which the suite holds for as long as the rule's sentence says it: 1,651 of the 2,763 type files of Legacy and 1,723 of the 2,876 of Enhanced, each logical path counted once, 6,915 of 14,278 and 6,932 of 14,269 of the names, 3,316 and 3,323 of them the name of a model, while the control of the suite, the rule for a model, fires on none of those files (`how_many_texture_dictionaries_the_type_files_of_an_install_name_and_no_file_holds`, 2026-11-26). No manifest costs the reader (`crates/domain/or-project/src/resource/manifest.rs`) its stack (`brackets_opened_to_any_depth_cost_no_stack`), a sound folder reports nothing, a locked file is held by `a_locked_file_is_counted_named_and_not_opened`, and with an install the names a folder lacks are asked of a catalogue built by hand and, in the slow tier, of an install, which passes on the owner's two (`a_resource_checked_with_an_install_asks_the_game_about_what_it_places_and_does_not_declare`, 2026-11-25). Adoption reads a resource folder too (`crates/domain/or-project/src/adopt.rs`). It reads the files and never says a server starts the resource or the game loads a file. Open in it: no file is weighed without the `file_memory` limit, because the size at which a server warns has not been read from a server and is not in the tree; the types a server streams (`STREAMED`) were read from no server either, so a file of another type is a warning; `model-unused` is not run on a folder, where a model may be a vehicle's or a ped's that no type file names; nothing judges the game line, so a resource of another game has its files opened as GTA V's; a pattern of the manifest is not matched against the folder; that a version line or the line that declares a map is absent is said only of a manifest read whole; and a name is found whatever its case where the machine that checks ignores case, which a server on Linux does not.

`server` reads the resources of a server together. `scan` walks a resources folder through its category folders in brackets, takes as a resource each folder with a manifest and keeps a folder that is neither in `Scan::ignored` without walking it; a link to a folder is not followed and is kept in `Scan::unlisted`, so the scan is not whole and the warning `folder-unread` names it, since a server follows one (`a_link_is_followed_by_neither_the_scan_nor_the_configuration`); it reads each manifest through `resource::manifest` and each file under a `stream/` once, and keeps names, sizes and SHA-256 digests and no bytes: a type file or a map is held only while the names it states are read, and a file that opens with the marker of an asset escrow is digested and handed to no reader. Every file is opened through the trait `Files`, which is where a test counts the reads. `findings` gives rows of the table `RULES`, each with the resources and the names it is about: files of one name in two resources (`file-in-two-resources`, or `file-in-two-resources-same` as a note where every copy is the same bytes), an archetype two resources declare, two folders of one resource name (`resource-name-twice`), what was not read of a resource, and, through the trait `GameFiles`, a file of the name of a file of the game, which is a note. A manifest of maps, a `.ymf`, is in none of these: every build that keeps one writes it under one name, and it is kept by the resource that ships it (`two_resources_that_each_keep_a_manifest_of_their_maps_do_not_clash_over_its_one_name`). Names the same resources share are one finding, as mods that write the same paths are one conflict in `or_title::mods`. `server::config` reads a server's configuration as far as its `ensure`, `start` and `exec` lines, the included files each once and where their line stands, so a finding says which of its resources starts last (`Finding::starts_last`); a resource's place is the first line that starts it or a category it is in, the order is said to be not known where a later line starts one of the resources again, a path that leaves the folder the configuration is in is not followed, and the order is said to be not known when no configuration is given or an included file was not read. `Config::read_beside` takes the scan too and reads an `exec` of `@resource/path` inside the folder of the one resource of that name, where `Config::read` keeps such a line as an included file that was not read. `concerning` asks a scan what a build is about to write again, from the plan's files under `stream/` and what `Declares::of` gives, leaving out the resource of the build's own name. `Declares` is the plan's archetype claims (`Plan::claims`, kind `ARCHETYPE_CLAIM`), which only a content of maps states, and the archetypes of every type file the plan ships under `stream/`: one copied or generated is read from its bytes and one cooked through the cook its caller hands it, and one that does not read is kept in `Declares::unread`, which `check-build` prints in place of its all-clear (`a_type_file_a_build_ships_as_a_file_is_asked_about_by_the_archetypes_it_states`). `check-build` also prints the problems of a plan that cannot be built and exits 1 (`a_build_whose_plan_has_a_problem_is_not_told_that_nothing_concerns_it`). `placement` asks it about the folder a build is written as: where that folder is inside the server's, a folder above it that is no category (`build-folder-outside-category`) and another folder of the resource's name (`build-resource-elsewhere`), with nothing said of a build written outside the server's folder or inside a resource of it, which is where a project adopted in place builds (`a_resource_adopted_where_it_stands_is_asked_about_its_type_file_and_is_placed_nowhere`). Nothing calls either but `openrage-cli project check-build`, and `openrage-cli project check-server` prints a `Report`. Open in it: nothing says which copy a server loads; that a folder in brackets is a category, that a streamed file is resolved by its name alone, what the three commands do and that `@resource/path` names a file of that resource were read from no server, and a `stop` or a `restart` line is not read; a type file or a map that does not open is the note `resource-unread` here and the error `file-unreadable` of `check-resource`, which is the owner's to rule on; a type file outside `stream/` is not read; what a server does with two folders of one resource name was read from no server, so the finding names them and no more; a name is compared in lower case for a file and exactly for a resource; and every file is digested, which on a large server reads every byte once. Each rule is held on folders built by hand: `a_category_in_brackets_is_walked_and_a_plain_folder_with_no_manifest_is_no_resource`, `a_locked_file_is_counted_digested_and_handed_to_no_reader`, `two_resources_that_stream_one_name_are_a_warning_for_different_bytes_and_a_note_for_the_same`, `two_resources_that_declare_one_archetype_are_named`, `two_folders_of_one_resource_name_are_named_and_a_line_that_starts_the_name_orders_neither`, `a_folder_that_cannot_be_listed_is_a_warning_and_the_scan_is_not_whole`, `a_streamed_file_that_cannot_be_read_is_noted_and_is_never_said_to_be_the_same_bytes`, `a_configuration_says_which_of_two_starts_last_and_without_one_the_order_is_not_known`, `a_file_of_a_resource_that_a_configuration_includes_is_read_inside_that_resource`, `a_build_is_told_only_what_concerns_the_files_and_the_archetypes_it_writes` and `a_build_written_where_a_server_does_not_look_is_warned_of_and_another_folder_of_its_name_is_named`; a resource whose manifest does not read stays in the result with its note, and a folder under which no resource is found is refused by both commands, since it would report nothing and read as passed. ⚠ `check-server` and `check-build` exit 1 on a warning, and `check-resource` exits 1 only on an error.

`acceptance` is the sheet of what a person looks for in a running game, since no build can say the game loads a file ([In_Game_Acceptance.md](../guides/In_Game_Acceptance.md)). `acceptance.json` beside it holds the lines, each about one kind of file a build writes, which is an extension the build reads back (`readers::reads`, the table `reload` answers from) or the archive a pack is, with the results a person wrote down. `Sheet::parse` refuses a line or a result that is wrong and names the line by its id, `Sheet::about` gives a build the lines about the kinds of file it wrote with the newest result of each for an edition (`a_build_that_wrote_a_map_and_a_type_file_is_told_their_lines_and_that_nobody_checked_them`), `Sheet::seen` reads them as the kinds nobody saw the game load, or the day all were seen (`Seen`, whose `sentence` is the English that `openrage-cli project build` prints and the Build tab says in the language in use), by the results from where the build loads, story mode for a pack or a package and a server for a resource (`Place::of_output`, `Place::of_built`): a run on a server says nothing of a pack's maps (`a_result_counts_for_the_place_it_was_seen_in_and_a_pack_is_not_seen_by_a_run_on_a_server`). `Sheet::silent_sentence` names, beside a reading, the kinds the build wrote that no line is about, and `kinds_in` counts the kinds of a built resource, pack or package and refuses a folder that is none of them, such as a project's or the one it builds into. Nothing in it writes a result. ⚠ A line is matched by the kind of file alone, an extension: the line of a map made from nothing, which is a PSO where the game's own maps are RBM, is read for every build that wrote a map, so maps are not said to be seen until that line has a result too, and a build of none is told of a line it cannot check. The guide's example of a result is one the sheet reads (`the_guide_writes_a_result_the_way_the_sheet_reads_one`).

The Build tab reads the sheet under what a build read back. `Sheet::seen` gives the kinds of file a build wrote that a line is about and that nobody saw the game load, for the edition the build was written for and for each of the two when it states none, or the day of the newest result when every such line was last seen to load (`a_build_is_told_the_kinds_nobody_saw_loading_for_its_edition_or_the_day_all_were_seen`). The Verification part says it in one sentence that names the kinds as a person does and never says that a file loads, with a link that opens the guide at the steps that load a build of that kind (`a_build_that_wrote_a_map_and_a_type_file_names_both_kinds_nobody_saw_loading`, `the_link_opens_the_acceptance_guide_at_the_steps_that_load_the_build`); a result of loaded in a test's own copy of the sheet turns the sentence of that edition alone (`a_result_of_loaded_for_legacy_is_said_with_its_day_and_an_enhanced_build_stays_unchecked`, which also holds that a build already written is read for the edition it was written for when the build's edition is changed after it), a pack is read against the line about a story pack and sent to the steps for story mode (`a_pack_built_by_the_app_is_read_against_the_line_about_a_story_pack_for_its_edition`, `the_link_under_a_story_pack_opens_the_steps_for_story_mode`), a build of files no line is about gains nothing (`a_build_of_files_no_line_is_about_says_nothing_of_the_sheet`), and the sentences wrap in a narrow column in every catalog (`each_sentence_wraps_inside_a_narrow_column_in_every_language`). `openrage-cli project build` prints the same reading under each resource (`the_build_of_the_recipe_says_which_kinds_nobody_saw_loading_as_the_sheet_reads_them`), and so does `openrage-cli wardrobe build`, the other verb that prints what a build read back (`the_build_of_a_clothing_pack_says_that_nobody_saw_a_story_pack_loading_from_either_build_verb`), in the English the tab says (`the_tab_and_the_command_say_a_reading_in_the_same_english`). Help ▸ In-game acceptance guide shows the guide in the window of the Workbench guide, which now draws its table, its commands and its links (`help_opens_the_acceptance_guide_from_the_top_with_its_table_and_its_commands_as_text`), each row of the table whole and inside the page (`the_table_of_lines_is_painted_whole_with_no_row_over_another_and_none_past_the_page`). Every one of these runs on `or_maps::sample`'s files and on no install.

Content reaches a plan through one contract, `Contribution`: the files and
documents, manifest lines, claimed names, named figures and stable-id items
that one module hands over. `plan` is `plan_with` over what the Files module
contributes; `merge` holds the policy (a manifest key that describes the whole
resource must agree, any other adds up, a name claimed twice is refused across
the whole project even when an output splits, and figures add up against the
output's `limits`); `plans` divides an output that declares `split` at content
boundaries; `diff` and `since_last_build` say what moved, changed, was added or
removed since the last build by id, and `Diff::redirect_map` exports the moves.
A build records its items in a hidden `.<resource>.openrage-items.json` beside
the resource.

- A key this build does not know is carried, and a module or output of a type it
  does not know is carried and refused by a plan, so an older build opens a newer
  file (`an_older_build_carries_the_new_keys_and_a_newer_file_opens_in_this_one`).
- ⚠ The editor's session (`workspace`, `open`, `active`) stays in
  `src/state/project/mod.rs`, which reads the container through this crate; a file
  `Project::create` writes opens in the editor as an empty session. The editor writes
  `workspace` as the file stated it and leaves the documents outside the project's folder
  out of the shared file, in `src/state/project/machine.rs`.
- `readers` reloads a written file by its extension: a declared RSC7 format through
  `Format::open_declared`, a DDS, and a `.ymt` as the metadata document it is. The one
  document a plan writes as text is `fxmanifest.lua`, from general knowledge of the
  FiveM format, and a file whose bytes are not text is a `Generated` origin; nothing
  here has run in game, and a build says only that its files read back.
- A clothing or addon ped module is a kind this crate knows and keeps a folder for (`Module::path`), and
  contributes nothing itself: the `Content` trait of `content` is what a kind implements to hand a plan
  its modules' contributions, to be recognised in an adopted folder and to start an empty folder, and
  `content::plans_given` takes the list of kinds from its caller, which is `or-content`. `content` also holds
  what every such kind shares: `facts` looks at the files a module names (a listing for a crowded folder, a
  digest remembered while a file is unchanged, and from `Depth::Measure` on what a measurer a kind hands it
  counted in each file, remembered with the digest and handed from one session to the next as text by
  `remembered_under` and `remember_from`), `rule` is the severity and the row of a rule with its limit where it has one, `check`
  the lines a verifier reports, and `folder` the folder of a module, a new stable id, the lower case
  name the game resolves and the atomic write of a model file.
- `extension` is the plan as the JSON document a script or a plugin reads (`Plan::document`, the one
  `openrage-cli wardrobe plan` prints and [Plan_Document.md](Plan_Document.md) describes, and `Plan::guest_document`, which a plugin is handed without
  where on the disk each file is copied from) and `Plan::with_emitted`, which adds the text files an
  emitter returned and says in the plan's problems what it cannot take.
- `links` is a content whose folder is another project's (`Module::is_link`, the `link` key):
  `add_link` and `remove_link` edit the container, `links` reads where each leads and which
  project holds it (`Link::owner`), `refuse_write` is how anything that edits a pack is told it
  may not write a linked one, and `refuse_member` says why a file has no place in the project.
  `adopt` groups what a folder holds by what a `Recogniser` finds in it (`analyse`, `Adoption`),
  `place` is a place to adopt from, a folder or a zip archive read as one (`Place`): it lists
  the place and writes nothing, leaving a hidden name out once with what is under it (`left`),
  hands over a file's bytes in memory (`head`, `read`), and stages
  the files asked for in a hidden folder inside the project that goes when the `Staged` it returns
  is dropped; an archive is refused whole with a `Refusal` that names the entry (a path that is
  absolute, climbs out, names a drive or a device, a link, an encrypted entry, two names that
  differ only by case, a path longer than `Limits::path` with the folder it is unpacked into or,
  at the listing, by itself, more than the rows of `LIMITS` allow, an entry larger than it
  states), and the limits are an argument whose defaults and reasons are those rows; a build names
  a file an asset escrow locks in `Verification::locked`, equal to what the plan copies or would
  have moved to another edition, and hands it to no reader,
  and `template` is the file another project is made from (`Template`, `.openrage-template`);
  `edit_container` rewrites the container of a project file and carries every other key. All
  three are described in [what links, adoption and templates build](../direction/Project_Model_Design.md#what-links-adoption-and-templates-build).
- `reference` is what a content needs and does not own, a `<name>.ref.json` in its folder in one of three
  forms (`Reference::Here`, `Other`, `ById`) that `resolve` leads to a file, a source folder, an id alone or a sentence that
  says where it looked, and `content::content_owning` says which content owns a source folder, so that the Files content
  does not ship it ([what references build](../direction/Project_Model_Design.md#what-references-build)).
- An output has a kind (`OutputKind`: a FiveM resource, a singleplayer DLC, an OIV package) and
  may declare a `target` (`Target`, Legacy or Enhanced), in which case the plan marks each
  `.ydr`, `.ytd`, `.ydd` and `.yft` as an `Origin::Retarget` and a build moves it through
  `or_io::gta5::retarget::retarget_file`, or copies it when it is there already. `dlc` and `oiv` (private) plan, write and read back the other two kinds; `BuildOptions` carries the shader database (`remap`) a moved drawable is respelled through (with `Built::losses` naming what a file dropped), the source cooker (`cook`), the `BuildStep` observer (`observe`) and the cancellation `Watch` (`watch`) that the app's Build tab and job show, and `build_all` returns a `#[must_use]` `BatchBuilt`. The DLC and the package are written by
  `or_title::dlc::build_pack` and `or_title::oiv`, so this crate depends on `or-title`.

**or-source.** The folder an asset is edited as and compiled back from,
`<name>.<kind>.src`, whose design is [Source_Format_Design.md](../direction/Source_Format_Design.md):
`asset` reads and writes `asset.json` and knows a folder for a source by its header
and not its name, `json::canonical` writes every file of one with keys sorted,
two-space indent and LF, `textures` extracts a `.ytd` of either target into a folder
of exact DDS files and a `textures.json` and compiles the folder back (channel
packing, and a re-encode of only the blocks an edited image changed, in
`reencode`), `optimise` plans and writes the format, the mips and the size of the textures of a textures source (a mip chain added under the level that is there, a halving that keeps the levels below the top, a re-encode only where the size or the format changes, and the DDS of a texture that needs nothing left byte for byte), `models` does the same for a `.ydr` or a `.ydd` as a glb, a
`drawable.json` and the base it replaces the geometry of, and imports a glb, a glTF
or an FBX into one (`drawable_values` is what that `drawable.json` states of the base, the shaders and their parameters, distances, bounds and bone tags, which a compile sets where they differ), `fragment` does it for the common drawable of a `.yft` with the rest of the
fragment the base's, `particles` does it for a `.ypt` as one `particles.json` of its rules, the textures of its dictionary as a textures source and its models kept whole as `models.ypt` ([Source_Format_Design.md](../direction/Source_Format_Design.md#what-wave-p43-built)), `bounds` does it for a `.ybn` as a glb of its triangles and a `bounds.json` of what a glb cannot say, laid over the base (`bounds::edit` reads the polygons of the bound such a source compiles to, leaf by leaf in the order a collider numbers them, and states one soup again with other polygons, which the compile then checks: `leaves`, `Inputs::restated`, `crates/domain/or-source/src/bounds/edit.rs`; the 74 soups of the 21 staged `.ybn`, 132,858 polygons, each restated with what it holds cook to the canonical save of their file, and with one polygon taken out the 72 that hold more than one are built again into a bound that validates, none refused: `every_soup_of_a_corpus_ybn_restated_with_what_it_holds_cooks_to_the_canonical_save`, 2026-11-25), and `paths` for a `.ynd` as one `paths.json` of its nodes, links and junctions, with `stated`, which reads what a document states of its nodes and links with none of the checks of a compile, `Inputs::rules_of`, the document that makes the source cook to an owned region, and `write_rules` ([Source_Format_Design.md](../direction/Source_Format_Design.md#bounds-and-path-regions); `document` reads the members of such a sidecar by name, each fault with its place), `metadata` makes a `.ymt`, `.ymap` or `.ytyp` into canonical XML
beside the file it came from and compiles it back through that file's type table
(`or_io::meta::canonical`, `or-io`'s `meta` feature, which `or-source` turns on), with `metadata::check` saying, with nothing written, whether a file would become such a source, and `cook::Cooker` recooks the one asset a saved path belongs to
into a shadow folder, reporting a failure as `Problem` data and leaving the previous
output in place; `textures::replace_image` puts one image into a `.ytd` by the same compile and
`create` starts a source, empty or made of pictures (`new_source`, `author_textures`), and states no platform, `sample` writes the small valid game files a test drops at a door, `game_import::decompile` is the one door a game file's bytes enter a project by, a source folder or an `asset.json` comes in as it is, and `cook::cook_source` is that cook for one folder into a scratch folder, which a
build calls, and `cook::describe` says what a folder will cook to. `game_import` turns a game file, an archive entry's bytes or a folder
into sources under `sources/` (a table of kinds, a staging folder renamed into place, a
numbered folder for a name another origin holds, a report with digests that undo exactly
what it made, and for a game's file the hash of its own first cook in `asset.json`, `cook::cooked_sha256`, which is how a build tells the file is still the game's), and `git` keeps the managed blocks of a project's `.gitignore` and
`.gitattributes` (`git::Commit` is what the owner chose a repository holds, the sources, the build or the sources taken from the game, stated by a `# commit:` line of the block that every rewrite keeps; a source taken from the game is named by its path in the project wherever a content keeps it, found by the walk that finds a project's sources, so a game map a maps content changed is left out as one under `sources/` is); `openrage-cli project import` calls them, and a taken-back import is kept aside and put back by `game_import::Created::copy_to` and `restore_from`, so that Redo makes it again. `origin_check` compares `origin.sha256` with the file an install reads at `origin.virtual_path`, once and when asked, and says the game's original changed; `models::import` puts a glb, a glTF or an FBX into a model source and `Imported::lines` is what `openrage-cli source import-model` and the app's Replace geometry… print or list. `crop` cuts a textures source to a window of its pictures by copying whole blocks of every mip, and refuses a texture made from pictures ([Source_Format_Design.md](../direction/Source_Format_Design.md#cropping-a-textures-source)). `maps` makes a normal map and a specular map of a diffuse texture as new pictures of the source ([Source_Format_Design.md](../direction/Source_Format_Design.md#maps-made-from-a-diffuse)), `budget` gives each DDS texture a ladder of sizes and formats with the PSNR of each and chooses across sources to fit a memory target ([Source_Format_Design.md](../direction/Source_Format_Design.md#budgeting-a-textures-source)), and `textures::inputs_of` says which file each texture compiles from. `schemas` generates the JSON Schema of `asset.json`, `textures.json`, `drawable.json` and `dictionary.json` from the types that read and write them, with `schemars`, and holds the files of `crates/domain/or-source/schemas/` to them; `or_wardrobe::model::schema` is that of `wardrobe.json`, kept in the same folder. It depends on `or-io` and
`or-interchange` and has no UI and no watcher.

- A source is a folder anyone can edit or clone, so what it states never chooses where a
  build writes or how large a buffer is: the id and the name are each one plain file
  name, and a DDS header's sides and mip count are bounded before a size is computed
  from them.
- A DDS is copied block for block into the texture it makes, and a rule that would change a block is
  refused by name where it is stated and never skipped
  (`a_rule_a_dds_alone_cannot_honour_is_refused_by_name_and_one_it_can_is_taken`). The decode-and-recompress
  import in `or_io::authoring::texture_import` is not on that path. An image made to the
  size, format and mip count of its DDS keeps every block it did not change
  (`an_edit_changes_only_the_blocks_it_covers`), and any other image is encoded in full, as
  the rules in `textures.json` say.
- ⚠ A source drops what a DDS and the declared header words cannot say: bytes after
  a texture's declared mips, and the words an Enhanced texture holds only in its
  hidden `__carry`. A compiled Enhanced texture takes those at their declared defaults.
- Shipped Legacy files state a compressed texture's `mip_stride` per row of texels, a
  quarter of a row of blocks
  (`every_shipped_compressed_texture_states_its_stride_per_row_of_texels`), and
  `GrcTextureFormat::gen8_mip_stride` is that word for `or-source`, `GrcTexture::set_pixels`
  and `GrcTexture::from_png`, and the retargeting between Legacy and Enhanced states and
  reads it (`a_texture_keeps_the_mip_stride_every_shipped_one_states_through_both_targets`).
  ⚠ The app's loose-DDS document still states a row of blocks.
- No shipped Legacy texture states sRGB, so an image compiles in the colour space its
  DDS states, which is linear, unless its rules say `srgb`.
- `or_io::authoring::texture_import` is the one list of image inputs: PNG, JPEG, BMP, TGA, TIFF, a PSD
  (its flattened image, read in `or-io`), Radiance HDR and OpenEXR, which the `authoring` feature turns on
  through the `image` crate. Its `Levels` are the rule an image of more than 8 bits comes down by, which
  `textures.json` states as `clamp`, `tonemap` and `exposure`; floating-point light is refused until one is
  stated ([what a rule may ask](../direction/Source_Format_Design.md#what-a-rule-may-ask)). The header
  words of a texture are named lists in `header` (`processed` and the DX11 info bits, from `or-io`'s
  declarations, and every other bit as `0x…`).
- An image or a DDS no entry names is a texture of its own, so an image left beside
  nothing is compiled as one; a file an entry names as its `source` or a channel of its
  `pack` is that entry's input and no texture.
- BC7 is `or-io`'s `bc7-encode`, which `or-source` turns on in its own manifest, so a
  `textures.json` that asks for BC7 compiles in every build that holds the crate. A
  workspace build holds it, so it links the ISPC kernels, and a build of one crate that
  leaves `or-source` out does not.
- A cook gives each asset id one slot of the shadow: a second source with the same id is
  refused while the first still states it. An id or a name that Windows reads as a device
  (`CON`, `NUL`, `COM1` and the rest, with or without an extension) is refused.
- A model source is edit mode only: the glb replaces the geometry of a base that the folder
  keeps as `base.ydr` or `base.ydd`, so it compiles with no install, and `compile.base` in
  `asset.json` is that file's hash. `drawable.json` also states the base's shader parameters and
  texture names, draw bucket, flags, level distances, masks, bounds and bone tags, and a compile sets
  the ones it states otherwise; a source that states none keeps the base's
  ([Source_Format_Design.md](../direction/Source_Format_Design.md#what-wave-p12-built)).
  An extraction compiles what it wrote before it keeps it
  (`a_source_compiles_back_to_the_same_meshes`), a compile saves through the format's own
  validation and reads the file back, and a recook cooks a model as it cooks a texture.
- ⚠ A ped component's palette indexes a skeleton in another file, which a glTF cannot say, so an
  extraction takes that skeleton (`reference_skeleton`, from the ped's `.yft`) and embeds it in
  the glb, and `drawable.json` lists the bones by name: a glb whose skin lists them in another
  order is bound by name (`a_glb_that_lists_the_bones_in_another_order_is_bound_by_the_bones_names`).
  With no skeleton given, the weights stay the base's (`keep_skinning`), which holds only while
  the vertex count does, and a glb that states a skin is refused, because there are no names to
  bind it by (`a_skin_imported_into_a_source_extracted_without_the_skeleton_is_refused_and_not_bound_by_position`).
- A drawable dictionary is keyed by hash and a drawable's own name is not a key: two entries of a
  shipped `.ydd` state one name, so a folder is named by its drawable where that is one plain
  name no other entry has, and by its code otherwise, and `dictionary.json` maps code to folder.
- `drawable.json` and `dictionary.json` refuse a key this build has no code for, so author
  mode's `shaders` are refused by name and not skipped. Its `base` block is for a person to read
  and no compile reads it.
- A fragment source is a model's in the app (`models::fixed_file` and `models::output_name` answer
  for it) and its own kind in the cook: the glb goes into the common drawable of `base.yft`, and
  a `.yft` is never read as a `.ydr` or a `.ydd`
  (`a_yft_is_refused_by_the_drawable_readers_and_a_drawable_by_the_fragment_reader`).
- A metadata source compiles with an empty schema library through the type table of its base, so
  the bytes do not depend on the snapshot the host installed; only a file whose XML reaches the
  canonical fixed point with no value moved becomes one, and any other is kept by the import as a
  compiled file with the reason
  (`a_sample_of_the_corpus_ymt_reaches_its_canonical_fixed_point_through_its_xml_or_is_refused_with_the_reason`).

**or-wardrobe.** The Wardrobe engine, headless: a freemode clothing pack as data and
everything a build of it needs, whose design is
[Clothing_Tool_Design.md](../direction/Clothing_Tool_Design.md#what-the-engine-builds). `model` is
`wardrobe.json`, the file of a clothing content (garments with a stable id, a ped, a slot, a
pinned position or none, a model, variations, the metadata the engine states under its own
names, expressions, and the waivers); `resolve` reads the ped, slot, position, skin and
variation out of a file name, behind a streaming prefix such as `dlc^` or without one, takes an image
for a texture by its extension, and lists what it could not read; `alloc` places each garment
among the drawables of its slot, and cuts a slot past the cap of one collection into `<collection>_1` and on (the cap is the limit of the rule `slot-cap`, 128 unless the pack says another); `rules` is the table of rules (a code, a severity, whether a
waiver can set a finding aside and, for some, a limit with its unit) and `check` applies it, the pack's
`settings` (the `rules` of `wardrobe.json`: the edition it is built for and, for each rule a reason could
set aside, whether it is on, how serious it is and where its limit stands) and its waivers to what `facts`
read off the disk and `measure` counted in each model and texture dictionary; `cache` keeps what a session
read of a pack in `.openrage/files.json`, so that the next reads only what changed; `metadata` writes each ped's variation `.ymt`, the creature `.ymt` the peds
share and the shop metadata; `plan` hands all of it to a build as one `Contribution` (the
files, copied to the layout the staged packs share, the generated documents, the manifest
lines that register the collections, the collections as claimed names, the figures, and an
item for each placed garment whose name is the one a saved outfit points at); `verify` reads a
built resource back against the pack; `shop` reads the shop metadata a resource brings (the
files its manifest registers as shop apparel data and any file whose root is `ShopPedApparel`),
resolves each entry to the texture of a garment, keeps its id as written and carries the other
files registered with the shop; `import` makes a pack of the files of an existing
resource in place, shop metadata included; and `options` are what a build may change about the files of a pack (read from, and written to, the build's own entry), `dump` is the clothes dump a server's scripts read, `layout::Paths` names the folders and files of a pack in a FiveM resource or in a singleplayer DLC, and `adopt` is the recogniser (`Clothing`) that groups an adopted folder's
clothing into a content and lists what it could not place, and `start_module`, which makes the
folder of a template's clothing content with an empty pack; `dress` answers, with no renderer, which
model and texture each component slot of a ped wears (the garments chosen, and the ped's own drawable 0
in every other slot, named from the ped's variation metadata through `BaseOutfit`), and applies the sets of alternate variations in force (`Sets`: those a garment worn causes, none or one; the drawables they change are `Dressing::driven`) and the first person view (`Choice::first_person`: the garments flagged hidden there left out, the first person alternate worn, the ped's own head not drawn), `heels` names what a
feet drawable states in expression 4, `flags`, `mask`, `hair` and `audio` name the rest of what a garment's metadata does by the engine's words (each held to the staged documents), `behaviour` is the change of any of them with the read-back of what a build wrote, `alternate` makes the sets of alternate variations and the `pedalternatevariations.meta` they write and read, `firstperson` the first person alternates, `variations` is the textures of a garment (add, move, remove, tint, and the places a texture can hold with no file: `reserve` and `resort`, with `replace::texture` to fill one), `follow` leads a name of the pack to a file, a source folder, a reference or an id alone, `intake` is the one door of a pack (a dropped game file or picture becomes a source of it) and `source_facts` looks at a source as the file it cooks to, `search` says what a garment is found by (its place, slot, name, the name the game gives its model, group and tags), `query` reads a line of terms over a pack (`tag:wool polys>5000`, each turned round by a `-`) and keeps the lines a pack names, `bulk` says what an edit to the garments of a query would change and makes it as one `Revision`, `changes` words what differs between two garments or two packs, `review` compares two versions of a pack by the garment's stable id, `credits` reads the `credit` of each source a pack names and writes the credits file of a build, `pack_package` writes a whole pack as one zip of sources and settings and unpacks it, `sizes` ranks the files of a plan by garment and by slot and lists what the garments name, and four modules make an edit recoverable. `backup` keeps the
newest versions of `wardrobe.json` in `.openrage/versions` of the pack's folder through the store the
project's History uses (`Snapshots::keeping`), puts the last version that reads in place of a
`wardrobe.json` that does not, keeping the text that did not read, and puts one garment or one texture
back to what a version held. `redo` is the `Redo` that every Undo of `edit` returns: the pack on both
sides of the change and the files the Undo moved aside to `.openrage/held`, which `redo` returns and
`purge_held` deletes. Nothing is written over, so nothing keeps an original or a copy of a file written over. `fix` is Fix all safe: the repair, textures, order and mask steps with a report for each and the findings that stand (`all_safe`), and the repair of one garment's model (`repair_garment`, over the private `repair`, which rewrites a compiled `.ydd`'s counts from their runs losslessly and refuses `FXAP` by name); `textures` is the optimiser of a pack, which copies a textures source that has something to change and has the garments name the copy (`optimise`, `safe_options`). `replace` puts a `.ydd`, a `.ytd`, an image or a `.drawables.src` folder in the place of a garment's model or of one of its textures, `duplicate` copies garments to a ped with files of their own, `variations` adds, takes out, moves and tints a garment's textures, and `export` writes a garment's files out under the names a build gives them; each but the last returns the `Revision` of `edit`. `reopen` makes a project of a built singleplayer DLC or `.oiv` (`reopen`, and `reopen_watched`, which counts the files of the pack it has read and, once the `Watch` it is given is asked to stop, makes nothing: the garments with everything their metadata states, each model and texture a source, a cloth compiled, and every file it could not place kept under `files/` and named), `gctproject` does the same for the one foreign project format read, grzyClothTool's (a zip with every byte XORed with `0x2B`, holding a resource), and `package` writes a garment as one folder of sources and settings (`garment.json`) and adds it to another pack as an equal garment, one `Revision` (`export`, `import`; a shop id the pack already writes is let go and said, and a reopened file whose staged name another file shares is kept under a folder of its own) `lock` is the system's advisory lock on `.openrage/lock`,
which one window holds to write a pack. `freeze` is `wardrobe.lock.json`, the drawable of every garment as the last build that went through shipped it, which the rule `renumbered` holds a pack to (`keep_for` writes it for the contents a build took); `dummies` are the four choices over the garments that hold a place and ship no model (`take_out`, `replace_on_add`, `fill`, `resort`); and `replace_mode` is the plan's note, with its words, of a ped whose files replace the game's own, which the `rules` name by the game's collection. `mesh` is the mesh doctor over a garment (`examine`, which writes nothing, and `run` with an `Op`: levels of detail, the rig, the weights, a mirror and a crop of the texture coordinates, each a new drawables source that the garment names and one step of Undo; the crop is in `mesh/uvcrop.rs`, the optimiser of the textures embedded in a model in `mesh/embedded.rs` and the completion of a material's constants, `Op::Materials` and `run_many` over a whole pack, in `mesh/materials.rs`). `maps` and `budget` run the engines of `or-source` of the same names over the sources the garments name, each in a copy that the garments name and one step of Undo (`budget::plan` writes nothing), and `slots` binds a folder an external editor saves into to a slot of a texture and puts what is saved there into its source. `wind` reads the wind scale of each cloth of a `.yld` and states another in every cloth of one, and `Garment::wind_scale` is what the plan ships in place of the linked file's own; `shop_edit` edits the shop entry of one texture (the price, the restriction tags and the forced components typed, any other element kept as the XML it is written in); `outfit` takes the streaming pages of the heaviest outfit a pack can make; and `dress` also answers for props, one at each anchor (`Dressing::props`), and for the alternate model a garment is worn with (`Choice::alternates`). It depends on `or-io`, `or-interchange` (the mesh doctor's operations), `or-job` (the progress and the stop of a drop of many files), `or-project` and `or-source` and on
no renderer or UI.

- `openrage-cli wardrobe` validates, prints the plan as JSON, builds, diffs and imports, writes the list of rules (`wardrobe rules`) and the clothes dump of a pack (`wardrobe dump`), runs Fix all safe (`wardrobe fix`) and the texture optimiser (`wardrobe textures`, in `wardrobe_fix.rs`), makes maps, plans and applies a texture budget and binds a watched folder (`wardrobe maps`, `wardrobe budget`, `wardrobe slot`, in `wardrobe_maps.rs`), the mesh doctor (`wardrobe mesh`, in `wardrobe_mesh.rs`), reopens a built pack (`wardrobe reopen`), packages a garment and adds one (`wardrobe package`, `wardrobe add`), selects the garments of a query and edits them with a dry run first (`wardrobe query`, `wardrobe bulk`), reviews two versions, credits a garment, ranks the files of a build and packs and unpacks a whole pack (`wardrobe review`, `wardrobe credit`, `wardrobe sizes`, `wardrobe pack`, `wardrobe unpack`, in `wardrobe_power.rs`) and reads a build back resource by resource (`wardrobe verify`), all in `wardrobe_exchange.rs`, says how many drawables are frozen (`wardrobe freeze`) and fills or sorts the dummies of a slot (`wardrobe dummies`), in `wardrobe_places.rs`, which also freezes what a build shipped, which also holds the four routes of `serve` that change a pack (`wardrobe-add`, `wardrobe-set`, `wardrobe-fix`, `wardrobe-waive`; [CLI_Server_Protocol.md](CLI_Server_Protocol.md#routes-that-change-a-pack)), and
  `openrage-cli project` plans clothing content through `or_content::plans`. The app plans it
  through `or_content::plans_given`, with the contribution of each pack that its scan made once for the builds that state no clothing option, so what the
  Wardrobe shows and what a build writes are one reading (`planned_with_model`); a build of another kind or with an option of its own is planned for itself (`planned_for`).
- `edit` is every change a screen makes, so the screen holds no rule: `add_clothes` adds the garments
  that dropped files state, makes the `.ytd` of each picture named as a texture through the compile of a textures source,
  and copies the files in without replacing any; `add_clothes_watched` is the same with a `Watch` that
  tells how far it has got and stops it with the pack as it was; `undo` takes a drop back and
  removes only what it copied, and only the folders that drop made, `apply` sets what one garment
  states, `take_out` and `put_back` remove a garment whole and return it where it was, `rename_pack`
  names the pack, `remedy` is the fix of a finding
  with the sentence that says what it changes, `waive` records a reason, and `create` makes a clothing
  folder with an empty pack. `revise` is any other change made so that it can be taken back, keeping the pack as it was
  and as the change left it, and `undo_revision` takes it back unless the pack has changed since;
  `locate_texture` and `remove_texture` put right a texture that is not there, `moved` says which garments
  took another place, and a drop leaves out a garment the pack holds, of the same ped and slot with the same model bytes and texture bytes (`Added::already_held`). `link_cloth`, `unlink_cloth` and `undo_cloth` link the `.yld` of a
  garment (its child: `ownsCloth` is written from the link) and take that back, `set_shop_id` gives a
  texture an id of its own, and `add_clothes` reads the shop metadata among what is dropped;
  `shop.durty_hashes` names the shop entries that state no id as Durty Cloth Tool does. `apply_all` makes one edit to a list of garments, all or none, and `reorder` swaps a garment's place with its neighbour's in its slot.
- A clothing content that is a link leads to a folder of another project: `module_folder`
  follows the link, and `module_folder_to_edit` refuses it, because that project is its only
  writer. Every write the Wardrobe workspace makes asks it first (`folder_to_edit` in
  `src/state/workbench/wardrobe.rs`), so a linked pack is refused with a sentence that names its project.
- A pinned garment keeps its place whatever happens around it, and an unpinned one takes
  the lowest place no pin holds, so removing a garment renumbers the unpinned ones after it,
  and the diff of two builds says so by id, with a redirect map
  (`removing_a_garment_before_unpinned_ones_moves_them_and_the_diff_says_where`). A place is a
  number in a slot of a ped; a collection holds as many as the cap, so `Placed::position` and `Placed::part`
  are the drawable and the collection the files and the metadata name, and `Placed::place` is what a pin states.
  A pack that has been built is frozen: a garment that would take another drawable is the error `renumbered`
  until it is pinned back, a dummy holds its place, or a waiver says why. A place
  nobody fills is a drawable with one texture, as the staged packs keep.
- The planner is a pure function of the model and of what the disk said of its files; reading
  those at `Depth::Digest` reads every byte of every file a garment names, so a pack of 3.8 GB
  is read whole to be planned once. `facts` remembers the digest of a file by its size and time
  and reads it again only when either changes, and never trusts a file written in the last two
  seconds, so a scan that runs again while the Wardrobe is on screen finds nothing changed
  without reading a byte (`a_file_not_touched_since_is_not_read_again_and_one_touched_just_now_always_is`). The same holds across sessions: `cache` keeps what a session remembered of a pack in the pack's private folder and the next takes it back before its first look, so a pack of 1,946 garments and 13,333 files that took 9.6 s to read and count the first time, in a release build, took 0.14 s and read no file the next (`the_pack_of_a_server_is_counted_once_and_then_read_by_what_changed`, `a_second_session_reads_only_what_changed_since_the_first_kept`). A folder that holds many of the named files is listed once and their sizes and times are taken from the listing, because on Windows asking for a file opens it, and a scan of a pack of 12,000 files that found nothing changed spent two seconds there (`the_files_of_a_crowded_folder_are_listed_once_and_each_reads_as_if_it_were_asked_for_alone`).
- It is held to packs that exist: 1,772 of the 1,839 staged variation documents come back out of an
  import and a plan with the same drawables, textures, component infos, props and anchors
  (`a_staged_variation_document_survives_being_held_as_places_and_planned_again`), and the
  plan of a server's resource of 13,331 drawables and textures has its files, the metadata of
  both peds, the header and entries of their shop files and its creature file
  (`the_plan_of_a_reference_pack_matches_the_reference`, which takes the resource from
  `OPENRAGE_REFERENCE_PACK` and skips without it).
- ⚠ A drawable's `propMask` is read bit by bit (`mask`), and the game builds the names of a
  component's files from it, so a garment that states none gets the mask its skin implies (17
  for the race skin, 1 for the other) and the plan, the read-back and the rule `mask-skin`
  read it. The staged documents state seven values and no value is shared by every slot, so a
  mask a pack states is kept as stated, and Fix states the skin bit again where it alone
  disagrees with the skin. The flags that say a ped has variations follow nothing a document
  holds, so a pack states both true, as the freemode packs do.
- A garment's model may be a `.drawables.src` folder instead of a game file: `plan` plans it as
  `Origin::Cook`, the preview and `openrage-cli wardrobe build` cook it, and `export` writes the file a
  build makes of it. Hide hair is a preset of the hat's hair scale (`hair::HIDES`, which `dress` reads to take the
  ped's own hair off); not built: hide ears as a named flag (the game states none that this build can
  name), a prop placed at the bone it attaches to, and addon peds.

**or-weapons.** The weapons engine, headless: weapons a person streams into the game and the metadata that defines them, as content of a project, whose design is [Workbench_Views_Design.md](../direction/Workbench_Views_Design.md#weapons). It has the shape of `or-addonped`. `model` is `weapons.json`, the file of a weapons content (each weapon with a stable id, an optional label, the name the game resolves it by, the sources it is made of as folders of the module, and the waivers); `layout` says where a source lands in a resource (a model or a texture at `stream/`, a data source at `DATA_FOLDER`, which is `data/`, registered by that path under the type its root names, `DATA_FILE_TYPES`); `facts` looks at each source (what it cooks to, whether it opens, and the weapons its metadata defines); `metadata` reads what the typed family says a weapon is (`DefinedWeapon`: name, model, audio, slot, group and the attach points with their components); `rules` is the table `RULES` (a code, a severity, whether a waiver can set a finding aside) and `check` applies it; `plan` hands a build one `Contribution` (the cooked files, the data file with the manifest line that registers it, each weapon's name as a claim, the figures and an item for each weapon and component); `verify` reads a built resource back against the model; `adopt` is the recogniser `WeaponPack` and its `start_module`; `import` makes sources of game files (a text `.meta` becomes a metadata source, the one row this content adds to what a project imports) and says which weapons they define; `edit` changes one weapon's metadata through the typed family and returns the text before and after, so one Undo step puts the text before back; and `assemble` is the pure query of which part a weapon wears at which bone and which model each is drawn with. It depends on `or-io` (its `meta` feature), `or-project` and `or-source` and on no renderer or UI, and `openrage-cli weapons` validates and verifies it.

**or-world.** The world core, which names no game: its modules are listed under **The world core** below. It depends on `or-job` alone among the workspace's crates, and on `or-io` for its tests.
GTA V's model, which it held until [R71n](../direction/Roadmap.md#r71n-the-gta-v-files-moved-into-the-adapter),
is `or-world-gta5`'s.

**or-world-gta5, the model.** GTA V's model over `.ymap` and `.ytyp`, which was `or-world`'s until [R71n](../direction/Roadmap.md#r71n-the-gta-v-files-moved-into-the-adapter) (`MapData`,
`MapTypes`, `Archetype`, `ArchetypeIndex`, `MapGroup`, `WorkingSet` and the
rest), each a view over the reader's `MetaInstance`: it borrows and never
copies, reads fields by name hash, and `write` edits the tree against the
document's own layout. `MapData` reads a map's parked vehicles, time cycle
modifiers and far lights as views too (`CarGenerator`, `TimeCycleModifier`,
`LodLights` and `DistantLodLights`), held to the typed records of `or-io` by
`the_read_views_of_a_maps_records_read_what_the_typed_records_read`. `scenario` is the exception: it names a scenario
region's points over the typed `CScenarioPointRegion`. The rules of which maps a
camera streams in and which nodes of their level-of-detail forest draw are the
core's (`or_world::streaming`), over plain values, for any title, and so is
collision as a query: a `BoundCollider` is one bound's shapes under a tree built
once, a `CollisionSet` holds colliders by key with the transform that places
each, and the set answers a ray, a swept sphere, a box overlap and the ground
under a point in world space. What reads one of `or-io`'s declared bounds into
those shapes is this crate's (`crates/domain/or-world-gta5/src/archetypes/collision/bound.rs`):
`collision::bound_collider` builds on the core's `BoundCollider::of_shapes`, which refuses a shape that is not sound whoever hands it (`a_collider_of_shapes_refuses_a_shape_that_is_no_number_and_names_its_piece`); the ground asked at a
height the query itself answered, with no rise, is the same ground, since what
lies within a rounding of the top of the probe is looked for first
(`the_ground_asked_at_the_height_it_answered_with_no_rise_is_the_same_ground`:
1,716 of 4,000 such asks at up to 7,000 m found none before). `doors` is the other exception,
over the views and the collision: it finds the doors among the entities of a
set of maps by the door extension the entity or its archetype states and then
by name patterns its caller hands it, reads a leaf's hinge, width and motion from the
archetype's box, pairs the leaves of a double door, and opens a swinging leaf
through its arc against a `CollisionSet` and the boxes of the other entities.
`collision::associate`
is a judgement over the same set and no query: which pieces of the bounds under
the oriented box of a placed object are the object's own, as data a person edits
(`crates/domain/or-world/src/collision/association.rs`).

**or-world-gta6.** GTA VI's adapter crate, which so far holds what left the app with no change of
behaviour ([R71b](../direction/Roadmap.md#r71b-the-gta-vi-world-behind-the-contract), its second
part): it states no title yet, and `or-world-registry` lists none for it. `index` is the index of an install the
World screen streams from (`WorldIndex`: the maps each pack registers with their boxes, each
archetype by its word, where each model's body lies), with what the core's kept file holds of it
(`crates/domain/or-world-gta6/src/index/install.rs`, `crates/domain/or-world-gta6/src/index/rows.rs`
and `crates/domain/or-world-gta6/src/index/open/mod.rs`), the mount binding that reads the registration
documents (`crates/domain/or-world-gta6/src/index/mount/mod.rs`), the scan of an archive
(`crates/domain/or-world-gta6/src/index/scan.rs`) and the world states
(`crates/domain/or-world-gta6/src/index/states/mod.rs`). ⚠ `index::open` and `index::build` are handed the key snapshot,
and `index::open` and `index::keys` the configuration folder: the crate takes neither from the app, and
`src/state/gta6/world/gta6_world/worldview/index.rs` is where the app gives its own. `occluders` streams
the occluders of the maps near a view through the core's `Pool`; `material` is a model's
material record (`CpuMaterial`); and `ambient` holds the ambient scales of an interior, by which the
streaming tells indoors from outdoors. The feature `made-up` builds
`index::tests_support`, indexes made up by hand, outside a test, for the tests of the app. It
depends on `or-world`, `or-io`, `or-title` and `or-job`, and on no other adapter
(`no_adapter_crate_depends_on_another_or_above_itself`).

What [R71b](../direction/Roadmap.md#r71b-the-gta-vi-world-behind-the-contract)'s row leaves to this
document. The move changed no behaviour: the tests of the moved files run in their new crates,
changed in imports alone, and `the_world_reads_as_its_reference_says` held after it to the digests
written before it, and failed with the key snapshot kept from `index::build`. The app keeps
`src/state/gta6/world/gta6_world/worldview/index.rs` (the configuration folder and key snapshot it opens with,
and `land_and_water`) and every file of the viewer that names the renderer or the app. ⚠ A line a
moved file logs below an error no longer reaches the terminal, and one below `info` no longer
reaches the Log panel: both are filtered by crate (`src/diagnostics/mod.rs`). Left: the rest of part 4 and part 5;
the adapter's title and its line in `or-world-registry`, which wait for the readers a title opens
with, since an `Entry` of the registry is a title and can state none without one; and the pool's workers keeping their open files in the contract's `Worker`. The
contract as built changes the later parts: the world thread is rewritten around the core's driver,
so GTA VI's rules go to its rows' gates, its body and its policy, and the kit, which opens a world
through the title's own `open`, passes only with the last part.

**or-world-gta6, the index on the core's kept file.** The third part of
[R71b](../direction/Roadmap.md#r71b-the-gta-vi-world-behind-the-contract) deleted the adapter's own
kept file. `index::open` is what the World screen calls: it takes the index from
`worlds/gta6/` of the configuration folder through `or_world::kept`, and `index::build` reads
every archive and keeps nothing.

- **The inputs.** Every archive under the install's root is an input with its size and
  modification time, and `fresh_game.json` is the one other input where the file is there. No
  archive is opened to list them, and the mount is read only when rows or the derived section are
  asked for, so a start the kept file serves opens no archive
  (`a_second_start_opens_no_archive`).
- **An archive's section** (`Rows`) holds what a scan found in it, names unresolved: its maps with
  their parents' names, its archetypes, lights, model and interior bodies, dictionary codes and
  far stand-in claims. An archive the mount names none of the world's has a section that says it
  was not read. An archive that changed is read again and no other is
  (`a_changed_archive_alone_is_read_again`).
- **How an archive is read.** Where the key snapshot opens its tables of contents an archive is
  read through them (`scan_by_table` of `crates/domain/or-world-gta6/src/index/scan_table/mod.rs`):
  the table of every nested archive is listed, a map, a map-types body and a dictionary are read
  where their rows place them, a run of rows a thread, and a drawable or a fragment is taken from
  its row's name, which is the word its body states, with no byte of it read. An archive with no
  key, with a table that does not open or whose maps do not read where their rows place them is
  read by `scan_archive`, every byte of it. The two give the same rows
  (`an_archive_read_by_its_tables_gives_the_rows_a_scan_of_every_byte_gives`, install-gated, which
  failed on a fragment's word altered by one). Measured on the Xbox Series build 1.0.2.1 with a
  release build on 32 threads at `680ae6356`, one run each, by the line the app logs when the
  world is opened: the index with nothing kept took 6.8 s with the archives in the system's cache
  and 15.8 s without, where the read of every byte took 101 s; with the index kept, 0.3 s.
- **The derived section** holds what the archives decide together: which inputs are the world's,
  each map's modes from the mount's binding, the far stand-ins, the switches, the places with
  their outlines, the dictionaries and the report. A changed `fresh_game.json` makes it again and
  scans no archive (`a_changed_fresh_game_derives_again_and_scans_no_archive`). ⚠ An archive the
  mount newly names the world's, whose own stamp stands, is read while this section is made and its
  rows are kept in it (`an_archive_the_mount_newly_names_is_read_though_it_did_not_change`).
- **The link** runs after every load: it lays the rows end to end in the world's order, places
  each map and gives the core's `Index` a row for each map name, with `Linked` riding on it: the
  `WorldIndex` the viewer's readers stream from
  (`the_linked_index_names_each_map_once_with_its_parents_its_gate_and_its_archive`,
  `an_index_built_with_nothing_kept_is_the_index_the_kept_file_links`).
- **An archive that does not open** gives the world nothing at that open and is read again at
  the next, by `Section::in_part` (`an_archive_that_did_not_open_is_read_again_at_the_next_open`).
  The derived section has no stamp of its own, so it says the same of itself where an archive it
  reads did not open, and is then made again at the next open with no archive of the world read:
  an archive the mount newly names
  (`an_archive_the_mount_newly_names_that_did_not_open_is_read_again_at_the_next_open`) and the
  archive of the world states
  (`world_states_whose_archive_did_not_open_are_read_again_at_the_next_open`,
  `a_game_shape_archive_that_does_not_open_is_said_and_one_that_opens_is_not`).
  ⚠ While it stays unreadable every start reads it again and writes the kept file again.
- **What an earlier build left.** The first open of an install deletes the index kept under
  `gta6_world/` and moves `fresh_game.json` from beside it to `worlds/gta6/`, where one file now
  serves every GTA VI install; a file already there stands and the old one is left
  (`an_old_kept_file_is_deleted_and_its_fresh_game_moved`,
  `a_fresh_game_already_at_its_new_place_stands_and_the_old_one_is_left`). The folder is left,
  since the Map screen keeps its own files in it.
- **What is refused.** A kept file of another version of the rules or of another title, and one
  cut short, are refused and the index is built again
  (`a_kept_file_of_other_rules_or_another_title_is_refused_and_built_again`,
  `a_truncated_kept_file_is_refused_and_built_again`). A kept file that reads whole and whose
  sections do not link, which no later open would mend, is deleted and every archive read, once
  (`a_kept_file_whose_sections_do_not_link_is_deleted_and_the_index_built_again`,
  `the_rows_of_a_section_whose_tables_count_other_maps_are_refused`). An index of no map is not
  kept (`an_index_of_no_map_is_not_kept`).

⚠ `index::RULES` is the version of what a section holds and of what a scan reads: a change to
either takes another number, and every person's index is then built again at their next start.
Measured on the GTA VI build of this machine, 2026-11-27, by
`the_world_reads_as_its_reference_says` with the kept file's folder named
(`OPENRAGE_GTA6_WORLD_INDEX_KEPT`): with nothing kept the index was held after 167 s, every one
of the 22 archives under the root asked for its rows, and a file of 124,689,946 bytes was
written; at the second start it was held after 1.0 s with no archive read. The 961 digests held
built afresh, through the new kept file and on the second start, and 37 of them failed once with
the link's far stand-ins zeroed. The same test at the revision before took 181 s to hold an index
built afresh, on a machine other lanes were building on.

**or-world-gta6, the selecting half.** The fourth part of
[R71b](../direction/Roadmap.md#r71b-the-gta-vi-world-behind-the-contract) moved the selecting half
of the viewer and rewrote none of it.

- **What moved.** `stream` (`crates/domain/or-world-gta6/src/stream/mod.rs`: `Streamer`, the maps
  around a camera and the selection of what draws, `select_asking`) with its child modules: the
  read of a map body, the far stand-ins, the census, grass, and `World`, the world's own thread
  (`crates/domain/or-world-gta6/src/stream/world.rs`); `interior` and `interior_rooms`, the
  interiors a map places and the walk through their rooms; `ambient`, the two ambient scales an
  instance states, which `or-renderer` now takes from the adapter and names again as its own; and
  `streaming_rules`, the rules read from the build. The core keeps in
  `crates/domain/or-world/src/streaming_rules.rs` what its forest and its portal walk call
  (`map_streaming_sphere`, `distance_alpha` and the constants they and the walk read), and the
  adapter's module names those again beside its own.
- **What the app keeps.** `src/state/gta6/world/gta6_world/worldview/grass.rs` is the one method of the
  app's `Viewer` that stood in the moved file, and `src/state/gta6/world/gta6_world/worldview/stream_viewer.rs`
  the two tests that build a `Viewer` to see a dead thread started again. The other tests of the
  moved files run under their names in the adapter. The feature `made-up` also builds what the
  app's tests drive a `Streamer` and a `World` by.
- **What held.** `the_world_reads_as_its_reference_says` held after the move to the digests
  written before it: 961 of 961 on the GTA VI build of this machine, 2026-11-28. The shots
  script, drawn once after the move, held against the first part's run and not one made at this
  part's base. What `ambient` packs by face is held to the law the G-buffer's program unpacks it
  by (`a_share_packed_by_face_unpacks_to_its_axis_its_way_out_and_the_room_s_share`).
- **Why the suite and the screen count one map apart.** At the city stop the suite's selection
  wants 3,189 maps and the screen's dump 3,190 (`the_world_reads_as_its_reference_says` against
  the dump of the reference script, 2026-11-27 and 2026-11-28). The one map is script-managed,
  holds no node, and is a parent of another. A `Streamer` that reads it while it is wanted only
  for itself finds it empty and wants it no more; one that first read it as a parent, as the
  screen does from where its camera starts, keeps it, and still wants it for itself at the city.
  The nodes in the forest are the same either way (32,430). ⚠ So the count of maps wanted
  follows the path of the camera, and what draws does not; made-up maps show both paths in
  `a_script_managed_map_read_empty_as_a_parent_stays_wanted_where_a_camera_that_starts_past_its_child_drops_it`.

Left of the part, and what stands in its way. The world's thread still streams and selects
through GTA VI's own `Streamer`, the occluders still have their own loop and
pool, and `select_asking` is whole. The core's `Driver` cannot hold GTA VI as both are built:

- **It is made over a `WorldInstall`**, which wants a model reader and a look; GTA VI's are
  the fifth part's.
- **A wanted map's parents.** The driver wants them whatever switches them. GTA VI leaves out a
  parent that is not switched on and follows none of its own, unless it is one that holds nothing
  and is a link alone.
- **A map's modes are not in its gate**, so the driver would stream a map of a mode that is off.
- **A map found empty** is wanted no more by GTA VI, and the driver has no word for it: the
  maps wanted, which the digests and the dumps hold, would differ.
- **A selection's swaps.** `Drawn` hands a body its nodes and lists that draw; the parents held
  for their children and the children waited for, which GTA VI lays out as chunks a frame swaps,
  are in the forest's selection and not in what a body is handed.
- **What crosses bodies.** A batch level hides instances of its parent list, which another map
  may hold, a far stand-in yields to a tree any map places, and the walk through rooms marks what every map
  placed outdoors as casting only; `lay` is called once a body.
- **Interiors.** GTA VI's stand outside the forest and draw by the rooms seen from the camera;
  the driver's are bodies in the forest.
- **A model's key.** `AssetKey` is 64 bits and GTA VI's `ModelRef` is an archive, an offset and
  an entry, so the adapter needs a table between them.

**The world core.** The modules of `or-world` name no game and are what every title's
world sits behind ([R71a](../direction/Roadmap.md#r71a-the-world-contract-the-conformance-kit-and-the-fake-title),
[Unified_World_Plan.md](../direction/Unified_World_Plan.md#the-contract)). Since
[R71n](../direction/Roadmap.md#r71n-the-gta-v-files-moved-into-the-adapter) they are the whole crate: beside
those listed here it holds `aabb` (the box a tree, a placed bound and a title's extents are measured in, and `aabb::agreement`, how far a box is from a stored one, which GTA VI's map verbs ask with no edge to GTA V's adapter),
`collision` (shapes, a collider of shapes, a set of placed colliders and their queries, and `associate`),
`transform` (a scale from the two numbers that carry it, the corners of a placed box, and `Pose`, where an
entity stands), `gizmo` (the manipulator, which was `or-maps`') and `place` (what a person pastes read as a
position, a hash or text, which was `or-maps`' too). The ledger of
`crates/domain/or-world/tests/the_core_names_no_game.rs` went, on 2026-11-28, from 22 files that name a game and 29 pairs that
lean on one to `streaming_rules.rs` and the two modules that lean on it, and the split of the streaming
rules (the selecting half, above) emptied it: both ledgers hold nothing.

- `contract` is what a title answers. A `WorldTitle` opens a `WorldSpec` (a game by the id its
  profile registers, an install, the options chosen at open, read-only layers) into a
  `WorldInstall`, which states its `WorldCaps`, its `StreamPolicy` and its `Extras` and hands out a
  `WorldIndexer`, a `MapReader`, a `ModelReader` and a `WorldLook`; where its capabilities state
  them it answers the ground under a point, a ray and a box overlap, and refuses them where they
  do not. A look lists its switches from the linked index. An `EditTitle` opens an
  `EditSession` the same way, over an opened world. ⚠ Every reader is handed the linked `Index`
  its ids are rows of: a `MapId` is made by a link and never stored, and what it stands for is the
  title's, which the title's link leaves on the index (`Index::with_title`). ⚠ An interior's
  body is made from the body that places it, which is an edit session's after an apply, so a
  title reads where the instance stands from the body it is handed (a `MapBody` is `Any`) and
  never from the map as the install holds it
  (`an_interior_follows_its_instance_when_an_edit_moves_it`). ⚠ A title opens a world it owns,
  and an install made over values a caller lends is driven for as long as they are lent, with no
  copy of them: `Driver` and `EditPlace` carry that lifetime
  (`a_world_that_is_lent_is_streamed_and_selected_with_no_copy_of_it`). ⚠ Nothing of a title is
  called once a node: a body says what draws every node of it in one call (`MapBody::draws`), asked
  again only where the moment or the body changed
  (`a_body_says_what_draws_its_nodes_once_a_moment_and_never_once_a_node`). An edit session may
  state maps of its own (`EditSession::own_maps`, an `OwnMap` each: an id past the index's last
  row, a name no row bears, a label, the boxes, the parents and a gate), whose body it answers
  by that id. The driver wants one by the rules a row is wanted by, asks no reader for it, lists
  one that answers no body as unread, drops what the session stops stating, and streams none
  stated under an id or a name a row bears
  (`a_map_of_the_sessions_own_streams_by_its_box_is_asked_of_no_reader_and_goes_with_the_session`,
  `a_map_stated_under_a_rows_name_or_id_is_not_streamed_and_one_with_no_body_says_so`); a node of
  one is named through `WorldInstall::name_of` by what its body says of itself and read back
  through `WorldInstall::node_in`. The kit's rule
  `a_sessions_own_map_streams_inside_its_box_alone_is_named_and_goes_when_let_go` asks it of a
  title through `EditFixture::own`, and the fake title's `ADD` and `TAKE` with six faults
  (`Fault::OwnBodyHidden`, `OwnIdARow`, `OwnBoxUnbounded`, `OwnUnnamed`, `OwnNotReadBack` and
  `OwnKept`) each break it alone.
- `model` is the read model: the rows of an `Index` (`MapRow`, with the `Gate` that lets a map
  in by the clock, the weather, a switch or a request), what a `MapBody` states beside its nodes
  (`Light`, `Occluders`, `InteriorPlaced`), `Instances` as fixed columns with a block of the
  title's own words an instance, and a `Model` and a `Texture` as plain data. An index refuses
  rows where a name is borne twice or a parent is no row (`IndexFault`).
- `caps` is `WorldCaps`, the capabilities as data; `policy` is `StreamPolicy`, whose defaults a
  title overrides (how many children a parent waits for, the rule that streams a map in, the
  scale and the fade band of each level, the budget of bodies held); `slots` is what a title lets
  a person choose at open and switch while open and the layers, rules, panel sections and streamed
  extras it adds, each shown by a `Sentence`.
- `driver` is `Driver`, the synchronous machine around `Forest` of
  `crates/domain/or-world/src/streaming.rs`: `want` gives the maps a view wants whose body is to
  be read, `give` takes a body, `settle` puts the bodies in the forest and lists the interiors
  within their instance's distance whose body it waits for, which `give_interior` takes, `stream`
  does all of it on the caller's thread, and `select` gives the instances, each body laid out
  once. ⚠ A `settle` reads nothing, so a world thread hands every read, an interior's too, to its
  workers (`a_world_that_is_owned_is_read_on_worker_threads_and_never_on_the_drivers`). An edit
  session is asked for a map's body before the reader
  (`an_edit_session_is_asked_before_the_reader_and_its_body_taken_once`), a read that comes in
  after an apply took its map does not take the place of the session's body
  (`a_body_read_before_an_apply_does_not_take_the_place_of_the_sessions`), and a held map is read
  once (`a_held_map_is_read_once`). ⚠ A map's nodes leave the forest the moment its
  body is replaced or let go of, and come back at the next `settle`: a body is never laid out
  over the nodes of another (`a_body_given_after_its_map_left_the_view_stands_in_no_forest`).
- `kept` is the one kept file of an index: a head (the title, the world, the version of the
  title's rules, a stamp for each input), a section of rows for each archive, one section derived
  across them, and a link after every load. `kept::refresh` reads again only an archive whose
  stamp changed (`a_changed_stamp_reads_that_archive_again_and_leaves_the_others`) and refuses a
  file of other rules whole (`a_kept_file_of_another_rules_version_is_refused`). ⚠ An archive
  with no stamp is read at every open (`an_archive_with_no_stamp_is_read_at_every_open`), and
  what else the index reads derives the section across archives again when it changes or bears
  no stamp. The file is named by `WorldSpec::identity`, in which a path is written quoted, so
  that no install's name reads as another world's layer. It is written beside itself under a
  name of its writer's own and moved over the file that stood, so two writers at once leave a
  whole file of one of them (`two_writers_at_once_leave_a_whole_file_of_one_of_them`). GTA V's adapter and GTA VI's keep their rows by
  it. ⚠ A stamp is taken before the rows are read, so a title that could read an archive only
  in part says so with `Section::in_part`: the rows are kept, the stamp is not, and the next open
  reads that archive again
  (`an_archive_read_in_part_keeps_no_stamp_and_is_read_again_at_the_next_open`). The derived
  section says the same of itself, and is then kept beside an input of no name and no stamp, so
  that the next open makes it again and reads no archive
  (`a_derived_section_made_in_part_is_made_again_at_the_next_open_and_no_archive_is_read`). GTA VI's
  adapter calls it and GTA V's does not: a file of a GTA V archive that did not open stays unread
  until the archive changes. `kept::refresh_with` is `refresh` for a world that is no
  `WorldInstall` yet, which GTA VI's is not.
- `sentence` is `Sentence`, the key of a text a title shows a person, made by `sentence!` alone
  (`the_key_of_a_sentence_is_made_by_its_macro_alone`); the language gate reads the core and
  every adapter crate for that macro
  (`a_sentence_a_world_adapter_names_that_no_catalog_holds_fails_the_gate`).
- `kit` is the conformance kit: `conformance_kit!` writes one test for each `Rule` over a
  `Fixture`, each under the rule's name, so a title that breaks a rule fails the test of that
  name. Each test keeps the world's index in a folder `tempfile` makes and removes, so a crate
  that calls the macro lists `tempfile` among its dev-dependencies. A fixture may keep what its
  world lives in, such as a scratch folder an install is written to, name the executable whose
  keys open it, and state no list. `fake` is the title that
  proves the core with no game, a public module no registry lists, and each `Fault` of it breaks
  one rule and no other (`each_broken_fake_breaks_the_rule_it_was_built_to_break_and_no_other`).
- `layers` is what a world holds and a frame does not draw, asked by place
  ([R71j](../direction/Roadmap.md#r71j-the-world-tools-built-once),
  [the layers of a GTA V world](#the-layers-of-a-gta-v-world)). A title lists its layers in
  `Extras::layers`, each a `LayerKind` (an id, the word a command line names it by, a label, the
  kind of shape, the radius it is asked at and the most items an answer holds), and sets of them
  in `Extras::presets`. `WorldInstall::layers` answers the items of the layers asked within a
  radius of a point as a `LayersAnswer`: each a `Shape` (a point with the way it faces, a segment,
  a turned box, a polygon, a sphere), a category and a file by their place in the answer's lists,
  and the address `word@file#place`. `Gathered` is what every title cuts an answer with: nearest
  first, at the layer's count, with how many were left out
  (`an_answer_is_cut_nearest_first_and_counts_what_it_left_out`). The kit's rule of the layers
  asks each stated layer at a place its fixture names, again, cut at one, at half the nearest
  distance and at a radius that is none, and the fake title's posts and zones break it five ways.
- `pick` is the pick every title's world is clicked through
  ([R71j](../direction/Roadmap.md#r71j-the-world-tools-built-once)). `pick` meets a `Ray` with the
  instances of a selection and returns the one met first: an instance whose model's triangles are
  in hand (`PickShape::Mesh`, a `Shape` of one `ShapeLod` a level) is tested by the level drawn at
  its distance, one whose model is not by the sphere it states (`PickShape::Sphere`), and one that is
  not drawn not at all (`PickShape::Unseen`). `describe` adds what the world says of it, as `Picked`:
  its map, its name, where it stands with its rotation and scale, its level, and the node that
  draws in its place from afar. ⚠ A model in hand is found by its own box and never by its
  instance's sphere, since a title may state a sphere about where the instance stands
  (`a_model_is_tested_by_the_level_drawn_at_its_distance_and_by_its_own_box`); ⚠ a ray that starts
  inside a sphere meets it at its far side. An instance's rows are read a row of the matrix each,
  so a turned and scaled instance is met where it is drawn
  (`an_instance_turned_and_scaled_is_met_where_its_rows_put_its_triangles`), and a triangle behind
  where the ray starts is not met (`a_triangle_behind_where_the_ray_starts_is_not_met`). The contract gained two calls for it, with the kit,
  the fake title and GTA V's adapter: `WorldInstall::name_of`, how a node of a body is named
  (`NodeName`: the file that places it, its place there, an address of one line, and its
  archetype), and `WorldInstall::node_at`, which reads an address back to its node;
  `Capability::Pick` states them, a world without it names nothing, and the kit's rule
  `a_node_is_named_by_an_address_that_names_it_alone` holds both ways: the fake title fails it
  with every node named as its body's first, and with a node named while no pick is stated. `Driver::name` asks them
  for a node whose body is in the forest, and `model::interior_of_key` gives the map and the
  instance an interior's key was made of.
- `pose` is the camera line of a script, read and written.
- `pool` is `Pool`, the reader pool: workers that answer the nearest request first, the queue set
  anew as the camera moves, so a request no longer wanted is never served, with a bound on what
  the answers not taken yet may weigh. A worker keeps a state of the caller's kind between reads,
  which is where a title's reader keeps its open files; a read that panics answers that one
  request with the default and the worker goes on. ⚠ The World screen's readers still hand it
  states of their own, and none hands it the contract's `Worker` yet.

`crates/domain/or-world/tests/the_core_names_no_game.rs` holds the core to naming no game, no
title's crate and no file extension of a game outside two ledgers that only shrink, to holding no
static outside them, and to depending on no crate of its own layer or above
(`the_core_depends_on_no_crate_of_its_own_layer_or_above`); and it holds an adapter crate to
depending on no other adapter, on no crate of the runtime, on no tool and not on the app.
⚠ It reads text: a module of GTA V's model that states neither a game nor an extension is found
only where a shared module leans on one that does. A name is read as the compiler reads it and
not as it is laid out: a path broken before its `::`, a string carried over a line's end and
the literals `concat!` joins state it all the same, and a dependency under another name is the
package it names.

What [R71a](../direction/Roadmap.md#r71a-the-world-contract-the-conformance-kit-and-the-fake-title)'s row leaves to this document, as the row stated it. The driver is held by the tests of `crates/domain/or-world/src/driver_tests.rs`: a held map is read once (`a_held_map_is_read_once`), an edit session is asked before the reader, an interior stands about its instance where an edit put it (`an_interior_follows_its_instance_when_an_edit_moves_it`), a body that comes in after its map left the view stands in no forest (`a_body_given_after_its_map_left_the_view_stands_in_no_forest`), and a body says what draws its nodes in one call and never once a node (`a_body_says_what_draws_its_nodes_once_a_moment_and_never_once_a_node`). Two worlds the fake title is not stand behind the contract in `crates/domain/or-world/tests/a_world_lent_and_a_world_read_on_threads.rs`: one whose install borrows the world it reads, and one whose bodies and interiors are read on worker threads while the driver's thread reads nothing. The kept file is held by `a_changed_stamp_reads_that_archive_again_and_leaves_the_others`, `an_archive_with_no_stamp_is_read_at_every_open`, `what_else_the_index_reads_derives_across_again_when_it_changes_or_bears_no_stamp` and `two_writers_at_once_leave_a_whole_file_of_one_of_them`; the language gate by `a_sentence_a_world_adapter_names_that_no_catalog_holds_fails_the_gate`; and the architecture by `the_core_names_no_game_outside_its_ledger`, `the_core_depends_on_no_crate_of_its_own_layer_or_above` and `no_adapter_crate_depends_on_another_or_above_itself`. `with_exact_children` is gone: the forest takes `Children` from the policy.

Left for the rows that follow: the world thread around the driver and the reader pool ([R71b](../direction/Roadmap.md#r71b-the-gta-vi-world-behind-the-contract)), the render profile ([R71f](../direction/Roadmap.md#r71f-the-render-profile-and-the-programs-of-gta-v-legacy)), the architecture tests of the frame host and of the app's world modules, and the World panel's own `Pose`, which stands beside the core's until [R71c](../direction/Roadmap.md#r71c-one-world-session-one-frame-host-and-panels-by-capability). GTA V's index is kept by the core's file, GTA VI's not yet. A map an edit session holds is put in the forest afresh at each apply, so a far model at its root fades in again where the camera stands still, which [R71i](../direction/Roadmap.md#r71i-one-edit-stack-for-every-title) meets first. [The plan's outline](../direction/Unified_World_Plan.md#the-contract) is the contract as built, which departs from the plan of 2026-11-26: among the departures, a game is an id and no `Game`, every reader is handed the linked index, a body is laid out from its entities and its lists together and says what draws its nodes in one call, an interior is a body of its own that the map reader makes from the body that places it and that a settle waits for and does not read, and an install may be lent to its driver.

**or-world-gta5.** GTA V's world behind the contract, one crate for the Legacy and the Enhanced game ([R71d](../direction/Roadmap.md#r71d-the-gta-v-world-behind-the-contract-and-one-kept-file)). The mount is `or-title`'s. The model of a map and a type file, the world index, the entities of a map and the collision of a mount are this crate's own since [R71n](../direction/Roadmap.md#r71n-the-gta-v-files-moved-into-the-adapter), moved from `or-world` and `or-depends` as they stood, and its contract half turns them into the contract's terms; what a map states beside its entities, a model and a texture it reads through `or-io`. `world_index::parse`, a metadata file as its value tree, and `world_forest::read::entities_of`, the half of the map reader after the parse, let a map's file be parsed once for its entities and for what stands beside them. ⚠ A map is keyed by its row of the linked index behind the contract, where the world index and `WorldForest` key it by the hash of its name. ⚠ Two things the row asked for are not built, and why is in the row: `WorldForest` still runs its own loop beside the core's driver, and `world_index::refresh` still keeps the index in the file of its own that `openrage-cli world index` writes, beside the core's kept file that the contract's index stands on.

- **The title.** `Gta5Title` is the title `gta5`, for the games `gta-v-legacy` and `gta-v-enhanced`. Its options are the pack of the DLC list the mount stops at, by name (`LEVEL`), and the map as story or as multiplayer (`MODE`); with neither, every pack and every change set. A world takes one layer, the install's own overlay folder, which the mount reads an archive at a time, and with none it reads the install alone. A game that is not its own, an option it does not take and any other layer are refused (`a_world_of_another_game_an_option_it_does_not_take_and_a_layer_it_cannot_mount_are_refused`). The keys of an opening are none for an install built by hand, a keys cache, or the user's executable.
- **The opened world.** `Gta5World` owns its `MountedGame`; `Gta5World::over` takes a mount a caller made with keys of its own. It states a height of the ground, a collision query, placement rows, a weather gate and water, and two words an instance: the name of the archetype, then the level in the low byte with why the instance stands as a box above it (`BOXED_UNNAMED`, `BOXED_UNDECLARED`). Its policy is GTA V's: a parent waits for exactly the children it states, and a map streams in by its box grown by the distance it is asked for ahead (`streams_in`).
- **The index, through the core's kept file.** `rows` reads one root archive as a mount of its own with `WorldIndex::build` and writes what `WorldIndex::seal` makes of it, with the folder that patches the archive; `link` unseals each section and joins them with `Kept::joined`, which `or-depends` gained for it, then states a row for each map in the index's order: its name, its box where its file read, its parent as a row, and its gate. A map a group lets in by the clock or the weather is a `Gate::When`; one that only a request lets in, or whose group names no weather, is held behind a switch of the map's own name. What the link made rides on the index as `Linked`. The joined rows are byte for byte the index `or-depends` builds of the mount (`the_rows_joined_from_the_kept_sections_are_the_index_or_depends_builds_of_the_mount`). ⚠ An archive keeps its stamp at every level of DLC, where `MountedWorld` drops it: a world at a level has a kept file of its own, so two levels share no index, and a second start reads no archive at either (`two_levels_of_one_install_share_no_index_and_no_kept_file`, `a_second_start_reads_no_archive_and_an_archive_that_changed_is_the_one_read_again`). ⚠ A file of an archive that does not open leaves its row unread until the archive changes, where `or-depends`' own kept file reads the archive again at every start.
- **Bodies.** `Body` is a map or an interior as `or_world_gta5::world_forest::read` reads one, which is public for it, with each parent's key turned from the map's name to its row. An interior is a body of its own, read from the body that places it. ⚠ An entity of an interior whose archetype no type file declares draws as far as the instance does under a view that scales no distance, where `WorldForest` takes the view that brought the interior in. Beside its entities a map's body states what `crates/domain/or-world-gta5/src/map/beside.rs` makes of the map (`Beside`): its box occluders, each as the rows that take the unit cube to it; its occlude models, each as points and triangles; and its far lights. ⚠ A box's turn is stored the other way round from the names of its two numbers. ⚠ A far light is stated in two halves, its kind, direction, reach and hours in the map and where it stands and its colour in the map that map names as its parent, so a map of far lights has its parent read with it, the parent states none by itself, and a light whose other half is absent or whose type the contract has no kind for is counted in `lights_unread`. A far light has no distance to fade by; the scale of a cone's bytes and of a capsule's, and colour and intensity as a byte over the most it holds, are not measured against the game. A map's grass lists are read by `crates/domain/or-world-gta5/src/map/grass.rs` (`GrassList::read`) from the members the file's own type table names, with no typed record of `or-io`: the list's box, its archetype, its distance and its scale range, and of each instance three 16-bit shares of the box, three bytes of colour and a byte of scale. `Body` adds a node for each list after its entities, a box of `Kind::Grass` that draws within the list's distance of the box's middle grown by half its diagonal, and `lay` lays every instance of a list the selection draws, upright and unturned, at the size between the two numbers of the scale range by its scale byte and tinted by its colour, a byte over the most it holds, its sphere about where it stands and as wide as the far corner of its archetype's box, since a tuft stands on its origin (`a_grass_list_reads_each_instance_as_its_file_packs_it_and_stands_it_inside_its_box`, `a_grass_list_is_a_box_drawn_within_its_distance_and_lays_each_instance_it_states`). A list whose box is the wrong way round or is no place is not read. ⚠ What the game makes of the scale byte, of the two bytes of an instance's ground normal and of its `Ao` byte is not measured, and the last two are read by nothing. ⚠ `WorldForest` lays out no grass list, so the comparison of the adapter with it (`crates/domain/or-world-gta5/tests/compare/mod.rs`) leaves the instances of a list, and a model lists alone draw with, out of what the two are held to. A list that does not read, or whose archetype no model draws, is counted with the prop lists in `Beside::lists`; no member of a prop list is read (`a_grass_list_whose_instance_states_a_member_no_number_fits_is_not_read`, `a_map_holds_the_grass_lists_that_read_and_counts_the_rest_with_its_prop_lists`). Measured on 2026-11-29 by `every_grass_list_of_an_install_reads_by_the_members_the_adapter_names` (slow tier, `crates/domain/or-world-gta5/tests/what_a_map_holds_besides_entities.rs`): on Legacy 88,267 of 88,267 grass lists of 19,392 map files read, holding 38,427,099 instances, and on Enhanced 88,331 of 88,331 of 19,956 map files, holding 38,467,941; on both a list holds 1,023 instances at the most, states a distance from 30 to 100 m, and its scale range lies within 0.2 to 1.65. No light of an archetype is stated either: the index keeps no extension of an archetype, and the lights a drawable carries have no place in the core's model. An interior's body states nothing beside its entities.
- **Models.** A model is asked for by the name of its archetype, and `BOX`, a name above every archetype's, is the cube an instance stands as where nothing says what draws it; such an instance is laid with the sphere about that cube as its entity places it, since its node has no archetype to state a radius. The link lists every file that holds models by how it holds them (`Holding`: a drawable of its own file, an entry of a drawable dictionary, the drawable of a fragment) and the hash of its stem, the last copy in the mount's order. An archetype's model is looked for in the drawable dictionary it states where the mount holds that file, then in a fragment of the asset's name, then in a drawable (`held_at`), and its file is read by the layout its own RSC7 version names, through `or-io`'s owned values of either target, each file once a batch. A mesh is a geometry: the game's vertex bytes as the file has them where it interleaves them, with an element for each channel the core has a format for, and gathered a vertex at a time where an Enhanced file keeps a channel in a run of its own. Its `Surface` is the fallback's: the colour is the texture the shader's colour parameter binds, else the first it binds; the normal is the texture its bump parameter binds; the alpha is by the shader's draw bucket. ⚠ A texture bound by name is asked for in the model's own dictionary where that dictionary holds one of the name, and in the archetype's otherwise: the files of the Enhanced installs bind by name what they carry. ⚠ An Enhanced file hashes a parameter under the spelling the shader's program has for it and a Legacy file under the sampler's, so the two targets ask by different names. The model's `title` is `Materials`: each shader's name, preset, draw bucket and every texture it binds, and which shader draws each mesh. `Gta5World::read_models` answers each ask with an `Outcome`: how the file holds it, its target, and the model or a `NoModel` that names why not. ⚠ The contract's `ModelReader` hands back models alone, so through it a model that does not read is logged and dropped.
- **Textures.** `crates/domain/or-world-gta5/src/archetypes/textures.rs`. An ask's scope is the name of a texture dictionary, or, with the bit `EMBEDDED`, the archetype whose model carries the texture in a dictionary of its own. A named dictionary that lacks the texture falls through to its parent and on, as the install's relationship files state: an archive's section of the kept file holds those files as bytes, and the link reads them, in XML or binary, into `Linked::texture_parent`, so a second start opens none. A dictionary is read once a batch, by its own version's layout, whatever the asks that reach it. A texture's levels are the file's bytes, undecoded, from the first level no larger than the pixels asked. `Gta5World::read_textures` answers each ask with the texture or a `NoTexture`: a format the core's texture has no word for, a cube or a volume, a tiled Enhanced texture, a chain that holds none, or a scope that names no dictionary.
- **A node's name.** `crates/domain/or-world-gta5/src/map/named.rs`. An entity of a map is named by the logical path of its map file, its place among the file's entities and its guid, as `<path>  entity <place>  guid <guid>`: the words `openrage-cli world find` prints a placement by, and what `maps edit-game` takes as `--map` and `--entity`. An entity of an interior is named by its instance's address, then `interior entity` and its place among the interior's own, which no verb takes yet. Its archetype's name is the stem of its model's file where that file is the archetype's own and is called by it; an entry of a drawable dictionary has a hash alone (`a_node_is_named_by_the_path_of_its_map_file_its_place_and_its_guid_there`). `world_forest::read::Placed` carries the entity's guid for it. ⚠ An address is read back by its path and its places alone: no map file is opened to hold the guid against. A node of a map of a project's own (`Body::own`) is named `project  <source>  entity <place>  guid <guid>`, the source being its path in the project's maps content; `entity_of_address` reads it back with `Addressed::project` set, `node_at` refuses it, having no row to give, and `WorldInstall::node_in` finds its node in a body it is handed. `model_search` is the names a search of the models reads from a linked index, and `find::models_typed` the models a text typed so far lists, each with its name.
- **The look, the ground and the collision.** One switch for each map only a request lets in, all labelled alike, since a switch has no name of its own. Its day is its programs', so `WorldLook::frame` hands nothing by name. Its weathers are the names a group may state (`WEATHER_NAMES`), the clear day first, which is the one a session opens under, then any weather a gate of the index names that none of those names hashes to, listed by its number so that the map it gates can be seen (`a_weather_a_group_names_that_no_name_is_known_for_is_listed_by_its_number`). Its water is the level's water file through `or_io`'s `CWaterData`, each quad the game draws as a `WaterQuad`, the hidden and the left-out ones dropped and a cut one as the half that keeps its corner, which is where the file's own `covers` says it lies for every type (`a_cut_quad_of_any_type_is_water_where_the_file_says_it_covers_and_nowhere_else`); an install with no such file has no water, and a file that is no water file is refused (`the_water_file_of_an_install_reaches_the_world_as_sheets_at_their_heights`). ⚠ A pack's own water file is not read. Each ask about the ground, a ray or a box makes a `WorldCollision` and reads the bounds of its column afresh.

It is held by the kit over an install built by hand (`crates/domain/or-world-registry/tests/gta5_passes_the_kit.rs`, in the registry's crate, which alone names the title and its edit store; the install in `crates/domain/or-world-gta5/src/test_fixtures/hand_built/mod.rs` over the fixtures of the world index's own suites), where the rule of a list holds nothing of it; by the comparison of `crates/domain/or-world-gta5/tests/compare/mod.rs`, which asks the core's driver over the adapter and `WorldForest` about one view, each from nothing, and names the first difference in the maps wanted, the interiors, each instance's archetype, level, fade, place and box, and the models waited for (`the_scene_of_the_kit_is_selected_as_the_forest_selects_it`, `boxes_orphans_an_interiors_own_ladder_and_a_lost_parent_are_selected_as_the_forest_selects_them`); and by the kept file's tests above. Each part of the adapter was broken once to see its check fail. What neither asks is held in `crates/domain/or-world-gta5/tests/what_no_rule_of_the_kit_asks_of_gta5.rs`, each test seen failing with its part broken: a group's weathers as the gate of its map (`a_map_its_group_gates_by_the_weather_comes_in_under_the_weathers_the_group_names`), a drawable's levels, distances, elements, vertex bytes and triangles (`a_drawable_of_its_own_file_reads_as_the_levels_the_vertices_and_the_triangles_it_states`), the box and what gives no model, the last copy of a drawable, a box overlap by the bound's name and a ray's reach, a placement row's archetype and place, the link of an interior's entity under its instance or its own parent (`an_entity_of_an_interior_stands_under_the_instance_or_under_its_own_parent_there`), an instance's sphere, the capabilities, a map that names itself, a pack the title update patches (`a_pack_the_title_update_patches_links_from_its_sections_as_or_depends_indexes_it`), the sun's side and the keys of an opening; what an option and a layer make of the mount is held beside `mount_of` in `crates/domain/or-world-gta5/src/streaming/title.rs`. Over the installs, in the slow tier (`crates/domain/or-world-gta5/tests/gta5_over_a_real_install.rs`, 2026-11-27, Legacy then Enhanced, with the keys of each executable): the rows joined from the kept sections are byte for byte the index `or-depends` builds, of 11076 and 11052 maps; at eight fixed cameras, each at noon and at midnight, with every model ready and with one in three loading, the driver over the adapter and `WorldForest` want the same maps for the same reason, bring in the same interiors and select the same instances, 16 of 16 views on each install, from 2661 to 8284 instances a view (`the_adapter_selects_as_the_forest_does_at_fixed_cameras_of_a_real_install`); a world at the pack in the middle of the DLC list keeps a file of its own and holds 10032 and 9996 maps, and a second start of either world reads no archive (`a_level_of_a_real_install_keeps_an_index_of_its_own_and_a_second_start_reads_no_archive`); and 12 of the kit's rules hold over a scene read off the index, the world opened with the keys of the executable (`the_rules_of_the_kit_that_take_no_built_scene_hold_over_a_real_install`, 2026-11-28): the policy, the frame, the slots, what streams, what draws, the columns, a child's parent, a held map, a map by the clock, and three more below. ⚠ The rule of the capabilities is no longer one of them: since GTA V states an edit store it wants that store beside the world, which this crate cannot name, so that suite asks the world itself for the ground, the highest of a fixed camera's column as `or-depends` finds it over a mount of its own, for a ray down to it, and for the placement rows, counted against the map as its reader reads it (passed on Legacy on 2026-11-28 after that change, not seen failing since it, and not run on Enhanced). The three more: the kept index, built afresh in a folder of its own; an interior, at a fixed camera whose selection holds instances inside one, counted as `WorldForest` selects them; and the lights and occluders, counted against the maps in the forest as `or_world_gta5::MapData` reads them, 80791 far lights and 1374 occluders at the first camera on Legacy and 79527 and 1374 on Enhanced. ⚠ The rule of the models is asked there and its answer printed, and it holds on neither install: it wants every texture of every model, and some do not read, as below. The others are not asked there: a parent that draws alone until its children load states a scene no real map is arranged as, a list has nothing laid out, and the capabilities and the four rules of an edit store want the store, which the registry's crate names.

What a selection draws with is measured by `the_models_and_textures_a_selection_draws_with_read_at_fixed_cameras` of the same suite (2026-11-28), over the selections of the eight cameras at noon, each camera's asks read as one batch and summed, so a model two cameras see is counted twice. Every model reads: 11558 of 11558 on Legacy, all by the Legacy layout, 2799 from a drawable of its own file, 8191 from a drawable dictionary and 568 from a fragment; 11559 of 11559 on Enhanced, all by the Enhanced layout, 2799, 8192 and 568. Their surfaces ask for 18590 textures on Legacy, of which 18247 are answered, and 18592 on Enhanced, of which 18249 are. The 343 not answered are the same on both: 220 in a format the core's texture has no word for, DXT3, and 15 in another, A8; 22 bound by name on an archetype that states no texture dictionary; 56 that no dictionary of their chain holds; and 30 whose archetype names a dictionary the mount holds no file of. ⚠ Before a texture bound by name was looked for in the model's own dictionary, Enhanced answered 11499 of 17711: an Enhanced file binds by name what a Legacy file binds by its place in the dictionary the model carries (`a_texture_bound_by_name_that_the_models_own_dictionary_holds_is_asked_for_there`). The first camera's read, on one thread with the files in the system's cache: on Legacy 1880 models from 747 files of 122 MB in 2.4 s and 2938 textures from 478 files of 252 MB in 4.2 s, 431 MB held as vertex, index and level bytes; on Enhanced the same asks but one from 747 files of 108 MB in 3.5 s and 478 of 206 MB in 5.6 s, 450 MB held. The bodies of those selections state 277641 far lights on Legacy and 276874 on Enhanced with none left unread, 2668 box occluders and 645 occlude models on each with none unread, and 7560 and 7562 instance lists that are counted and not laid out. The hand-built checks are in `crates/domain/or-world-gta5/tests/gta5_reads_what_a_frame_draws_with.rs`: a drawable of each holding and each target, written by `or-io`'s own writers and its retargeting, reads to the vertex bytes, the layout, the levels and the surface built; a model that cannot be read states its reason and the contract's reader hands back the rest; a texture is found through its chain with each dictionary opened once, and one whose chain lacks a file or holds one that does not read says which; and a body states the far lights and occluders of a hand-built map. Sixteen breaks of the adapter, one at a time, each turned one of them or the kit's rule of the lights red. A second pass of 23 breaks (2026-11-28) left eleven green, and the same file now holds what they guard: a channel an Enhanced file keeps in a run of its own (`a_channel_an_enhanced_file_keeps_in_a_run_of_its_own_is_gathered_a_vertex_at_a_time`); the dictionary before the fragment before the loose drawable, and the blend by draw bucket; a model with no level, no drawable or no triangle list; each format the core's texture has a word for, with DXT3, a cube, a volume, a tiled texture, a store that holds no whole level and a chain that comes round on itself (`a_texture_reads_in_the_format_its_file_states_and_one_that_cannot_says_why`); an occlude model whose triangle names a point it lacks; and the count of a map's lists. A geometry `or-io`'s writer refuses, with an index past its vertices or part of a vertex, is built in memory beside `mesh_of` in `crates/domain/or-world-gta5/src/archetypes/models.rs`. ⚠ The install measure asserted only that something read. It now fails below 99 in 100 models or 19 in 20 textures, on a far light or an occlude model left unread, and on a mesh one of whose positions is no number within 10 km of its model's origin; it was seen failing on Enhanced with a texture bound by name never the model's own, and on Legacy with an element's offset one byte off. ⚠ No file states its colours as sRGB, 0 of the 18247 textures answered on Legacy and 0 of the 18249 on Enhanced (the same test, 2026-11-28), so a frame takes a colour texture's space from what its surface asks it as and never from the texture's own flag. ⚠ At these cameras no Enhanced file keeps a channel in a run of its own: with the gathering made to write wrong bytes the measure there does not change, so the file built by hand is all that holds it.

⚠ The first run of the comparison differed at 6 of the 16 views of each install, and the difference was the driver's: a parent map that three wanted maps name was wanted as the parent of the last of them in the index's order, where the forest says the first. `Driver` now follows the parents of one wanted map before the next map's, which the core holds over rows of its own (`a_parent_several_wanted_maps_name_is_wanted_as_the_parent_of_the_first_in_the_indexs_order`) and an install built by hand with three maps under one parent holds over the adapter.

### What streams of a GTA V mount

What the index holds of a mount is what the game loads of it, by the change sets of its packs
([R71e](../direction/Roadmap.md#r71e-the-gta-v-world-drawn-in-the-fallback-pass)). Every figure
here is of the owner's two installs on 2026-11-28, Legacy then Enhanced.

**What was wrong.** A pack that changes a part of the map carries a copy of that part's maps
under names of its own, entity for entity with the same guids, in an archive at the base
game's path under its own device. The index kept one copy of a name and so kept both, and
both streamed: at the adapter's eight fixed cameras at noon, of the 43,110 instances selected
on each install, 23,158 and 23,157 were drawn by a second map or more at the same place with
the same archetype at the same level, up to five copies of one thing (a count made on
2026-11-28 before the mend, by a measure the tree does not hold). The
manifests' groups say nothing of it: neither copy is held back.

**The rule**, each part taken from a measure that showed its lack:

- *An archive a pack registers is off until a change set turns it on.* A pack's `content.xml`
  registers each archive as a data file, disabled, and a change set enables it; `or-title`
  states what the change sets a mode runs switch, in their order
  (`MountedPack::switches`, `ArchiveSwitch`;
  `what_a_change_set_switches_is_stated_in_its_order_off_before_on_and_a_map_groups_as_run_with_the_map`).
  The index holds no file of an archive that is off, and none of an archive nested in a pack
  that no data file registers. ⚠ The groups that name a pack's change sets are read from the
  title update's copy of its `setup2.xml` where there is one: a patch that adds a change set
  names it there alone, and read from the pack's own setup it ran in the story and before the
  map's change sets, which left multiplayer no far light. A copy that does not parse is named
  among the mount's diagnostics and the pack's own groups stand
  (`the_groups_of_a_pack_are_those_of_the_title_updates_copy_of_its_setup_and_a_copy_that_does_not_parse_is_named`).
- *A change set that invalidates an archive invalidates every copy of it that is on.*
  `world_index::Switching` (`crates/domain/or-world-gta5/src/streaming/world_index/switching.rs`) runs
  the change sets that run when a pack starts, pack after pack, then those of the map groups.
  A copy is an archive at the same path after its device and the platform folder. The pack
  that then enables its own copy is the one that is on, so the last pack to take a part over
  wins. Taken by the invalidated path alone, or by the mount's order alone, doubles stayed.
- *An invalidated archive keeps every file but the maps a copy stands in for.* A pack names
  its copy of a map by the map's name behind a prefix (`world_index::Copies`), and such a map
  of an invalidated archive is no map of the index; a change set also invalidates a map by its
  name. Every other file stays. With the type files dropped, 1,549 of 2,721 instances at the
  first camera stood as boxes; with the models dropped, 6,861 of 9,676 models did not read;
  with every map dropped, multiplayer lost 373 maps of Legacy no pack carries a copy of, 294
  held back until asked, 45 let in by an hour or a weather and 34 that stream by default.
- *A map a copy stands in for still names the bounds of its place.* The packs carry no
  collision, and a bound stands in the world by the map its stem names, so those maps are kept
  apart for that alone (`taken_over`). Without it the ground under the road nodes was within a
  step at 0.377 of them, where it had been at 0.963. A bound whose file states no box is asked
  where such a map stands as where a map that streams does (`boxless_bounds_near_column`); the
  first form of the mend asked it of the maps that stream alone, so in multiplayer a part a
  pack took over lost that collision, which the install built by hand now holds.

`WorldSource::switching` hands the index the rule, and `MountedWorld` and the adapter's own
source answer it from the mount. ⚠ A source that wraps another answers that nothing is switched
unless it hands the question on. Every row an archive holds is still read and kept, so a kept
file serves every mode and the link applies the rule.

**The mode.** A world that states no mode is mounted as the story (`mount_of` in
`crates/domain/or-world-gta5/src/streaming/title.rs`), where it had every change set of every pack: with
every one, the map is multiplayer's, which no game starts on. `openrage-cli`'s world verbs keep
no mode as every change set, and say under `--mode` what the mode leaves out.

**A time archetype.** The index keeps `timeFlags` of each archetype (`Archetype::hours`), a map's
reader hands each node the hours of its archetype, and `Body::draws` answers nothing for a node
outside them, as `WorldForest::select` does: the two are mended alike, so their comparison
stands as it was.

**What holds it.** On installs built by hand:
`of_a_map_and_the_copies_packs_carry_of_it_the_one_the_change_sets_leave_on_streams` (a town the
base game, a patch, two packs in turn and a late patch each place, with a copy registered
nowhere that holds a file of each kind the index reads, an archive registered on, an archive
nested in the title update, a map no pack copies, a map invalidated by name, a bound with no
box, a patched map and a patched setup),
`an_instance_of_a_time_archetype_draws_in_the_hours_its_type_file_states_and_in_no_other`, and
the unit tests beside `Switching`. Each was seen failing with its part of the rule broken.
On the installs, in the slow tier,
`nothing_is_drawn_by_two_maps_and_a_time_archetype_out_of_its_hours_at_fixed_cameras` selects
at the eight cameras at noon and at midnight, as the story and as multiplayer:
of 4,606 and 4,601 maps as the story and 5,822 and 5,839 as multiplayer, where the index held
11,076 and 11,052, no instance is drawn by two maps and none stands as a box at 16 of 16 views
of each mode on each install, with 18,052 instances over the eight noon views of the story on
each. At the camera above the city, the story at noon draws 1,007 instances, none of a time
archetype, with 360 entities of one in range that the hour hides; at midnight 1,231, of which
224 are of a time archetype, and the hour hides none. Every model the first two cameras ask
for reads in both modes, 1,488 and 921 as the story.
It was seen failing on Legacy with every archive taken as held and with the hours ignored.
The suites that held the index to a walk of the mount hold it to the files the game holds,
asked of the same `Switching` (`winners_held` in
`crates/domain/or-world-gta5/src/test_fixtures/world_fixture/mod.rs`); the walk and its order are the
suite's own. Two install suites of other crates shared that walk and failed on Legacy until
they were restated on 2026-11-29, having been run with no install named:
`the_doors_of_maps_of_an_install_are_listed_from_the_command_line` of `or-cli`, which asked the
command for a map of an archive that is off, and
`a_pack_keeps_its_maps_in_an_archive_of_the_level_stated_as_map_data_and_asks_for_its_type_files_from_archives_of_models`
of `or-maps`, whose groups are now those of the title update's copy of a setup
([maps in a pack](../features/Dlc_Pack_Creation.md#maps-in-a-pack)). With every change set applied, as those suites mount, on Legacy then
Enhanced: `the_world_index_names_everything_a_real_install_lists` holds 5,822 and 5,839 maps,
1,702 and 1,694 type files and 13,294 and 13,307 bounds, of which all but two are carried;
`the_ground_under_a_real_installs_road_nodes_is_within_a_step_of_them` finds ground within a
step at 4,242 of 4,404 nodes and 4,237 of 4,403, as before the mend;
`the_models_and_textures_a_selection_draws_with_read_at_fixed_cameras` reads 9,699 of 9,699
models on each and 15,640 of 15,741 and 15,642 of 15,743 textures, and its bodies state 55,516
and 56,678 far lights, one pack's where five packs' were summed; and the driver over the
adapter and `WorldForest` select alike at 16 of 16 views
(`the_adapter_selects_as_the_forest_does_at_fixed_cameras_of_a_real_install`). The figures
this document gives elsewhere for those suites, dated before this rule, are of the index that
held every copy.

**Levels of detail.** No fault was found.
`the_forest_of_a_real_install_selects_what_its_index_holds_and_no_child_whole_beside_a_parent_that_holds_the_children_it_states`
selects at the centres of 24 maps: 54,079 instances on Legacy and 54,975 on Enhanced, none and 2
of them boxes, and no child drawn whole beside its whole parent, whatever the parent states.
Before the mend the same suite selected 143,035 and 139,038, each copy of a part with a far
model of its own, which is why no copy fought another. In the shots of the screen from height and at the
street, at noon, no far model shows through its children and no hole stands where neither
draws.

**What a world opens with on.** As the story, of the 4,606 maps of Legacy, 4,176 stream
wherever their box is wanted, 385 are held back until asked (286 of them named by a group of a
manifest, and together they place 10,404 of the 780,476 things the maps place), and 45 are let
in by the hour, the weather or both; of the 4,601 of Enhanced, 4,171, 385 and 45. A camera at
the pier streams in 220 maps by their box, 15 of them held back; one in the city 396 and 38;
one in the country 177 and 15 (a count made on 2026-11-28 with the mend, by a measure the tree
does not hold). The maps held back are off, as in the game before a
script asks. ⚠ A new game's own script asks for some of them at its start, and nothing the
index reads says which, so the screen can lack a place the game shows from its first minute;
`WorldLook::switches` states a switch for each, and no screen shows them.

**or-world-registry.** The titles whose world this build opens, listed once (`titles`), in the manner of `kinds` in `crates/domain/or-content/src/lib.rs`: an `Entry` is a title and, where its edits go through the contract, its edit store, which GTA V's do not yet. ⚠ GTA V's is the one title it lists: `or-world-gta6` states no title until its readers stand behind the contract, and an entry cannot be without one. `of_game` maps a registered `Game` of `or-title` onto the core's `GameId`, which the core cannot do, having no edge to `or-title`; `of_install` does it for the game a folder is detected as. Every game a title answers for is a registered one and finds that title, and no two titles share an id or a game (`every_game_a_title_answers_for_is_registered_and_finds_its_title`, `no_two_titles_share_an_id_or_a_game`). `crates/tools/or-cli/src/world/neutral.rs` is the world verbs any title answers through it: `openrage-cli world index`, `at`, `ground`, `find` and `select` with `--neutral` open the install through the title the registry gives for it, keep its index in the core's kept file under the configuration folder, and answer by capability, a verb whose capability the world lacks being refused with what it lacks (`a_verb_whose_capability_the_world_lacks_is_refused_with_what_it_lacks`). An option is `--option <id>=<value>` by the title's number of it, which `world index --neutral` lists, and its value is read as the option's kind takes it: `on` or `off`, the number of a choice or its label in any case, or a name as it stands, digits included. A weather is the title's number, in tens or in sixteens after `0x`. They are held over the fake title (`crates/tools/or-cli/src/world/neutral_tests.rs`) and, through `or_cli::run`, over a GTA V install built by hand that the registry finds and GTA V's title opens, where `select` draws what GTA V's own verb draws (`crates/tools/or-cli/tests/the_world_verbs_answer_for_gta5_through_its_title.rs`). ⚠ Without `--neutral` the five verbs are GTA V's own, over `or-depends`, and print what the contract does not state: the files a selection needs, the bound under a point.

**or-world-registry.** The titles whose world this build opens, listed once (`titles`), in the manner of `kinds` in `crates/domain/or-content/src/lib.rs`: an `Entry` is a title and, where its edits go through the contract, its edit store, which is `or_maps::store::Gta5Edits` for GTA V: the registry depends on `or-maps`, which depends on GTA V's adapter, so the store is named here and no ring forms. The kit's test of GTA V lives in this crate for the same reason (`crates/domain/or-world-registry/tests/gta5_passes_the_kit.rs`). ⚠ GTA V's is the one title it lists: `or-world-gta6` states no title until its readers stand behind the contract, and an entry cannot be without one. `of_game` maps a registered `Game` of `or-title` onto the core's `GameId`, which the core cannot do, having no edge to `or-title`; `of_install` does it for the game a folder is detected as. Every game a title answers for is a registered one and finds that title, and no two titles share an id or a game (`every_game_a_title_answers_for_is_registered_and_finds_its_title`, `no_two_titles_share_an_id_or_a_game`). `crates/tools/or-cli/src/world/neutral.rs` is the world verbs any title answers through it: `openrage-cli world index`, `at`, `ground`, `find` and `select` with `--neutral` open the install through the title the registry gives for it, keep its index in the core's kept file under the configuration folder, and answer by capability, a verb whose capability the world lacks being refused with what it lacks (`a_verb_whose_capability_the_world_lacks_is_refused_with_what_it_lacks`). An option is `--option <id>=<value>` by the title's number of it, which `world index --neutral` lists, and its value is read as the option's kind takes it: `on` or `off`, the number of a choice or its label in any case, or a name as it stands, digits included. A weather is the title's number, in tens or in sixteens after `0x`. They are held over the fake title (`crates/tools/or-cli/src/world/neutral_tests.rs`) and, through `or_cli::run`, over a GTA V install built by hand that the registry finds and GTA V's title opens, where `select` draws what GTA V's own verb draws (`crates/tools/or-cli/tests/the_world_verbs_answer_for_gta5_through_its_title.rs`). ⚠ Without `--neutral` the five verbs are GTA V's own, over `or-depends`, and print what the contract does not state: the files a selection needs, the bound under a point.

What [R71d](../direction/Roadmap.md#r71d-the-gta-v-world-behind-the-contract-and-one-kept-file)'s row leaves to this document, beside the two crates above. The contract gained, each with the kit and the fake title: the ground under a point, a ray and a box overlap as methods of `WorldInstall` that a capability gates; a look that lists its switches from the linked index, since GTA V's switches are its files'; a kit scene that states a place with ground under it and may state no list; and a fixture that may keep a scratch folder and name the executable whose keys open it. The fake title states its ground, and its twenty-sixth fault breaks the rule of the capabilities by answering a ground it does not state. For [R71e](../direction/Roadmap.md#r71e-the-gta-v-world-drawn-in-the-fallback-pass) the contract gained, each a provided method so that no other adapter changed: `WorldInstall::water`, level sheets of water as `WaterQuad` behind `Capability::Water`; `WorldLook::weathers`, the weathers a world is looked at under as `WeatherKind`, the first the one it opens under; and `MapBody::unlaid_lists`, how many lists a body states and lays out none of. `TextureFormat` gained `Bc2` and `A8`. The kit asks water of a world that states it and refuses an answer from one that does not, and holds a look to weathers listed once, the fixture's among them, with at least one where a weather gates what streams; the fake title has a pond (`POND`) and one weather, and its three newest faults (`WaterUnstated`, `WeatherTwice`, and `WaterAskew`, a sheet whose edges are the wrong way round) break those rules. `or-depends` changed in three places and in no behaviour: `world_forest::read` and six of its items are public, and `Kept::joined` is new. Left for the owner or a later row: whether those three changes stand or move in [R71n](../direction/Roadmap.md#r71n-the-gta-v-files-moved-into-the-adapter); a name for a switch and a shared reading of a weather's name, each a change of the contract; and whether a file of an archive that does not open is read again at the next start.

- `create` makes a map, an entity, a type file and a base archetype from nothing,
  with no donor and no snapshot, over the typed roots: the file is a PSO, RBM is
  refused for the signature word no tool derives, and a guid, the content flags
  and the extents are derived as they are for a file that arrived
  (`crates/domain/or-world-gta5/src/authoring/create.rs`). A free guid is one more than the largest an
  entity of the map states (`free_guid`), so the guid of a deleted last entity is
  handed out again, which the comparison of a map with its base reads as that
  entity kept ([R70y](../direction/Roadmap.md#r70y-what-a-project-changed-and-putting-it-back));
  and a root that arrived in another container than the one
  asked for is refused (`CreateError::SavesAs`). A placement whose scale is not
  above nought is refused, here and by `or-maps`'s `place_entity` operation, since
  the box a map streams by is spread from an entity by its scale and no entity of
  either install states one at or below nought (0 of 3,074,477 entities of the
  Legacy install's maps and 0 of 3,224,163 of the Enhanced one's, a throwaway
  count of 2026-11-26); an entity that arrived mirrored is spread by the size of
  its scale, and `write::apply_extents` refuses a streaming box that comes out
  holding nothing
  (`a_scale_that_is_not_above_nought_is_refused_before_anything_is_placed`,
  `a_map_whose_entity_states_a_scale_of_nought_is_not_saved_with_streaming_extents_that_hold_nothing`).
  ⚠ Only what the family types is
  stated: an entity made so states no `lodLevel`, no `priorityLevel` and no
  extension, and an archetype no `assetType`, which reads as the enum's zero. The
  flags a plain prop of the game carries are not measured, so `flags` is the
  caller's and zero when not given; an interior, a timed archetype, a room, a
  portal and an entity set are not made from nothing. An entity that is no copy
  is refused in an RBM map that holds none, and the XML of such a source compiles
  a first entity over a PSO base only
  (`an_xml_that_adds_the_first_entity_compiles_over_a_pso_base_and_never_over_an_rbm_one`).
- `parentIndex` does not index its own map when bit 3 of `CEntityDef::flags` is
  set, and `write::refuse_if_broken` honours the bit. A map name names a set of
  files, which `MapGroup` merges (`crates/domain/or-world-gta5/src/map/group.rs`).
- `manifest_build` writes a `_manifest.ymf` for the maps a pack ships
  (`crates/domain/or-world-gta5/src/authoring/manifest_build.rs`). It makes none from
  nothing: the document is typed by the type tables of manifests the game
  ships, and each entry is a copy of the one they state for a map of that
  name. A map taken from the game keeps its entry whole. The flags of an
  entry a kept manifest states are kept, every bit, and `Built::flags_differ`
  names the maps whose kept interior bit is no longer what `interior_flags`
  gives for what the map places, which the plan says in a note
  (`a_map_a_kept_manifest_states_keeps_its_flags_and_is_named_where_they_no_longer_follow_what_it_places`).
  A map none of them states takes the shape of an entry they hold, the type files it needs and
  the flags `interior_flags` derives, the interior bit where the map places
  interiors and nothing else, a rule that gives the stated flags on every
  entry of two installs, 15,126 of 15,126 on Legacy and 15,095 of 15,095 on
  Enhanced, where the four candidates near it miss 6, 6, 6 and 515 on both
  (`what_the_flags_of_a_manifest_entry_follow`, 2026-11-25,
  `a_map_no_kept_manifest_states_that_places_interiors_alone_takes_the_flag_of_an_interiors_map`);
  one that needs no type file gets none and is named, as no manifest of the
  installs states a map without one. On each install, five maps a manifest
  states were taken as sources with the install's manifests kept by
  `openrage-cli maps keep-manifest --game`, and the manifest written for each
  states the type files the install states for it
  (`a_map_taken_from_an_install_is_stated_as_the_install_states_it_from_the_manifests_kept_of_it`,
  2026-11-25); the suite takes the first five that become a source, not every
  map. A
  derivation that left an archetype unresolved adds to the stated type files and
  never replaces them, and an entry a later manifest states as an earlier one
  does is written once.
  A kept manifest with a member that does not decode is refused and never read
  short, and the manifest written is read back strictly. Of the 1,798 staged
  manifests a build writes from, 185 state a map: their 15,126 entries with
  flags set none in 13,561 cases, so a flag written as nought for a map nothing
  states would be wrong about one entry in ten of the game's, and they state
  9,704 map names in 16,469 entries, 10,614 of which no earlier manifest states
  (`every_staged_manifest_of_the_game_is_written_back_stating_what_it_states`,
  2026-11-25). ⚠ The type table of a shipped manifest names an enum for those
  flags and the one written names none, as for every PSO document the tree's
  writer lays out; the bits are kept. The lists the derivation does not give
  (world-state groups, texture bindings, a type file's own dependencies, interior
  bounds) are written empty. The cell of the Builds window asks each kind of
  build for the files as that kind lays them out
  (`the_cell_of_a_kind_of_build_is_judged_by_what_the_content_hands_that_kind`),
  and a content says what locks that kind where its paths do not show it
  (`Contribution::locks`), as a type file that declares an interior locks a
  singleplayer DLC.
- Create and delete are set operations, because a map exists for the game only
  through its `_manifest.ymf`. Deleting an entity renumbers every index above
  it in every file, and a delete takes a parent with its children
  (`delete_subtree`); 9,113 Legacy and 9,079 Enhanced deletes keep every link
  (`executing_a_plan_keeps_every_link`, at `c33ae1c1`). Recomputing
  `contentFlags` only adds bits, since nothing derives bit 9, which marks a
  `_critical_` map.
- A namespaced extension type has two hash spellings, `rage__…` in the file and
  `rage::…` in a snapshot, and a kind must match both: 196,119 shipped
  extensions conform with a snapshot and without
  (`what_every_extension_in_an_install_carries`, at `ccec84bf`).
- A map lists its LOD parents ahead of the entities nothing names, so a suite
  that only deletes leaves moves no index and tests nothing.
- A world-state group is named for the map it switches, and its `Bounds` lists
  collision files, not member maps (`what_every_world_state_group_holds`).
- A prefab is typed by its entities' member set, which Enhanced extends, so a
  catalogue is one title's and a prefab of the other is refused
  (`a_prefab_round_trips_every_map`).
- A door is read from its archetype's box and never from the game's door
  tuning, so a hinge, a motion and an arc are proposals
  (`crates/domain/or-world-gta5/src/map/doors/leaf.rs` states the rule). What the closed
  leaf already touches never blocks it, because a leaf stands in a frame, on a
  floor and inside the box of its building
  (`what_the_closed_leaf_stands_in_does_not_block_it`), and the box that is swept
  is cut back at its faces, its bottom and its hinge by three constants measured
  on no install
  (`the_wall_a_leaf_hangs_in_and_the_floor_its_box_dips_into_do_not_block_it`).
- The doors are found among the entities an interior always places and not
  among those of its entity sets, each saying whether the extension or a name
  found it
  (`a_door_is_found_by_its_extension_or_by_its_name_and_a_model_with_no_name_is_counted`,
  `a_door_an_interior_places_is_found_where_the_instance_puts_it`). ⚠ The door
  extension is asked of the entity before its archetype: in both of the owner's
  installs no archetype states it, and 56 entities of the maps and 164 of the
  interiors do
  (`a_door_whose_entity_states_the_door_extension_is_found_by_it_whatever_its_archetype_states`,
  `the_doors_of_the_install_are_counted_by_their_extension_and_by_their_name`,
  2026-11-25). Over the Legacy install that suite looks at 1,836,128 entities,
  those the interiors place among them, and finds 470 doors by the extension and
  9,427 by a name, 5,080 by `*door*` and 4,347 by `*gate*`; 168,333 entities of
  75,402 models have no name, of 145,500 models placed. Over the Enhanced one it
  looks at 1,821,146 entities and finds 470 by the extension and 9,231 by a
  name, 4,884 and 4,347; 165,495 entities of 76,872 models have no name, of
  145,351. A model's name there is the stem of a file the mount lists, so a
  model that is an entry of a drawable dictionary has none, and a name for such
  a model is left. ⚠ Whether a model the patterns name is a door is not
  measured: they find twenty times what the extension finds, and stay a guess.
  The suite is
  `crates/domain/or-maps/tests/the_doors_bounds_and_path_regions_of_the_install.rs`,
  which also takes every `.ybn` and `.ynd` the mount lists through its source
  and back
  (`every_bound_and_path_region_of_the_install_becomes_a_source_that_cooks_to_its_canonical_save`,
  [figures](../direction/Source_Format_Design.md#bounds-and-path-regions)); it
  fails where an entity of a map states the extension and is no door by it, and
  what it counts and compares is held in the default tier on files built by hand
  (`crates/domain/or-maps/tests/common/install_measures.rs`:
  `the_doors_of_two_maps_are_counted_by_what_found_each_and_a_model_with_no_name_once`,
  `a_bound_and_a_path_region_built_here_cook_back_and_what_is_neither_is_said_unopened`,
  the second holding one file to another's save so that a source that cooks to
  other bytes is seen to be said). A leaf's hinge
  is at the end of the width its model's origin stands by, and a box of no finite
  size once scaled is not read
  (`a_leafs_box_says_where_its_hinge_is_and_whether_it_swings_slides_or_lifts`,
  `a_door_with_no_box_or_a_box_that_is_none_is_not_read`). Two leaves that reach
  toward each other in one plane, across an opening their two reaches fill, are a
  double door, and a leaf is in one pair at most
  (`two_leaves_that_face_each_other_pair_and_two_side_by_side_stay_single`,
  `a_leaf_is_paired_once`). `DoorArc` is the volume a swinging leaf sweeps, and
  `clearance` opens the leaf in steps and answers the first angle at which it is
  met and by what
  (`furniture_in_the_arc_blocks_a_door_at_the_angle_the_geometry_gives_and_an_empty_room_does_not`,
  `a_door_against_a_wall_opens_one_way_and_not_the_other`), the same for a scene
  turned, leant and moved as a whole and for a leaf hinged at the other end of
  its other axis
  (`a_turned_box_blocks_a_door_where_it_stands_and_a_scene_carried_whole_blocks_it_at_the_same_angle`,
  `a_leaf_hinged_at_the_high_end_of_its_y_is_swept_as_one_hinged_at_the_low_end_of_its_x`).
  The arc opens to the angle its caller asks, a quarter turn each way in
  `or-maps`, and the three cuts of the swept box are `ARC_SKIN`, `ARC_SILL` and
  `ARC_HINGE_STRIP`. In `or-maps` the door rules each fire on a map built to
  break them (`each_door_rule_fires_on_a_map_built_to_break_it`), the other leaf
  of a double door is not held against a leaf's arc, since it opens with it
  (`a_leaf_of_a_double_door_is_not_stopped_by_the_other_leaf`), a source that is
  not there or does not cook is named
  (`a_source_that_is_not_there_or_does_not_cook_is_named_and_never_passed_over`),
  every door form writes both leaves of a pair
  (`every_door_form_writes_both_leaves_of_a_pair_to_the_decimals_asked_and_reads_back`),
  and the JSON of `maps doors` lists what its text lists
  (`the_json_lists_the_same_doors_as_the_text_with_their_pairing_and_what_the_rules_say`).
- The association proposes and applies nothing. Its rule is in its module header
  and its six thresholds are named constants, none measured on a game file: a
  piece wholly in the box, grown by `BOX_SLACK`, is proposed; a triangle the box
  cuts is listed with the share of its area inside and proposed from `MOST` up,
  which is above the three quarters one triangle of a rectangle cut across its
  middle has; a cut shape that is no triangle is left; ground is left unless
  `AssociationOptions::take_ground` asks for it; and an object lower than
  `JUDGED_FROM` is not judged. Ground is a triangle within `GROUND_SLOPE` of
  level, whichever way it is wound, whose part in the box is no more than
  `GROUND_STEP` above the foot, the lowest point a standing piece reaches in the
  box, so a roof is not ground and the floor the walls stand on is
  (`a_box_building_on_a_flat_floor_gives_its_walls_and_its_roof_and_keeps_the_floor`,
  `a_floor_of_the_buildings_own_goes_with_it_once_its_walls_reach_under_it_by_more_than_a_step`);
  or one whose surface goes on past the box, sharing an edge, through level
  triangles the box reaches and corners within `SHARED_CORNER`, with one the box
  cuts and holds less than `MOST` of, so the ground on the high side of a
  building on a slope stays and so does a deck that crosses the box
  (`the_ground_uphill_of_a_building_on_a_slope_is_left_with_the_ground_downhill`,
  `a_level_surface_that_goes_on_past_the_box_is_left_and_one_that_ends_in_it_goes`).
  ⚠ A flat roof that goes on at one height over the house next door is left as
  ground (`a_roof_is_the_objects_at_a_shared_corner_and_ground_along_a_shared_edge`),
  the floor over a cellar the box holds is proposed, and a wall or a rail of
  something else that the box holds whole is proposed.
- A collision shape is exact, where the particle preview's `BvhCollider` makes
  triangles of the same bound, so the two differ on a curved one. A box
  primitive's four vertices are corners no edge joins
  (`a_box_primitive_names_four_corners_no_edge_joins`), a placing transform is
  a rotation, one scale and a translation or it is refused, a ray in a
  triangle's plane meets nothing, and a query that starts inside a solid meets
  it at distance 0, which the ground under a point passes through
  (`crates/domain/or-world/src/collision/shape.rs`). A shape is refused by asking each of its
  numbers, never its box alone, because `min` and `max` pass over a NaN
  (`a_bound_of_sizes_and_places_that_are_no_numbers_is_refused`). `BvhCollider`
  also leaves out the primitives of a geometry and passes over a polygon that
  names a missing vertex, where the query refuses the bound, and two of its
  suites count its triangles (`a_shipped_disc_bound_collides_with_thickness`),
  so making it a caller changes what the particle preview collides with. The
  staged capsule, disc, cylinder and box bounds each fill the box their header
  states, which holds the axis and the radius each is read with
  (`every_staged_primitive_bound_fills_the_box_it_states`); no sphere bound is
  staged, so a sphere's reading is held by bounds built by hand alone. Of the
  staged corpus, 948 bounds become colliders with none refused
  (`every_staged_bound_becomes_a_collider_whose_ray_and_swept_sphere_agree`,
  2026-11-25). `BoundCollider::size_in_bytes` is what a collider holds in memory,
  which is what `or-depends` budgets by.
- An archetype's bounds match its drawable's only about half the time, because
  the archetype's frame is not recorded in the drawable, and `lodDist` and
  `textureDictionary` are authoring decisions
  (`what_an_archetype_takes_from_its_drawable`). The measured figures behind
  these are [R32](../direction/Roadmap.md#r32-world-data-ymap-ytyp-and-interiors)'s.

**What the R70 rows of the Roadmap leave to this document.** A row of
[R70](../direction/Roadmap.md#r70-the-gta-v-world-editor) is held to its length, and these sentences
left a row for here when its sentence on [R71](../direction/Roadmap.md#r71-one-world-for-every-title)
came in:

- **[R70](../direction/Roadmap.md#r70-the-gta-v-world-editor).** A screen part and an open part of [R69](../direction/Roadmap.md#r69-one-window-of-tabs-and-a-rail) that edit the same shell file never run together.
- **[R70b](../direction/Roadmap.md#r70b-the-gta-v-world-index).** An interior's bound states its box about the interior, so the index answers one at no position (`an_interiors_bound_whose_box_is_about_the_interior_is_answered_at_no_position_and_named_by_its_map`, measured by `what_the_files_of_a_real_install_state_where_the_index_takes_one_reading`).
- **[R70c](../direction/Roadmap.md#r70c-the-gta-v-world-streamed-and-drawn).** `crates/domain/or-world-gta5/src/streaming/world_forest/mod.rs` streams an install's maps and selects their entities by the shared rules, behind `openrage-cli world select`.
- **[R70d](../direction/Roadmap.md#r70d-the-day-sky-water-and-shadows-of-the-world).** `openrage-cli convert` and the formats census take the file by its name.
- **[R70e](../direction/Roadmap.md#r70e-find-anything-and-go-there).** `crates/domain/or-world/src/place.rs` reads what is pasted, `crates/domain/or-world-gta5/src/authoring/script_text.rs` writes a position for a script, and `crates/domain/or-world-gta5/src/streaming/find/mod.rs` answers what a person typed from an install's indexes, which `openrage-cli world find` prints.
- **[R70g](../direction/Roadmap.md#r70g-collision-as-a-query).** The ground asked at a height the query itself answered, with no rise, is the same ground (`the_ground_asked_at_the_height_it_answered_with_no_rise_is_the_same_ground`).
- **[R70h](../direction/Roadmap.md#r70h-one-vocabulary-of-world-edits).** A place given with the game's path is a place in the game's file, carried to the source the project holds of it, and a copy of a map a later archive replaces is refused with the copy the install loads ([or-maps](#domain-crates)).
- **[R70k](../direction/Roadmap.md#r70k-removing-what-the-game-placed).** A map that is not among the sources keeps its links, and the rules `parent-link-broken` and `lod-children-uncounted` name what a removal alone leaves.
- **[R70l](../direction/Roadmap.md#r70l-editing-collision).** `crates/domain/or-world/src/collision/association.rs` proposes the polygons under an object's box, `crates/domain/or-maps/src/collision.rs` takes them out, sets a material or moves them, with inverses, and `openrage-cli maps collision` runs both.
- **[R70m](../direction/Roadmap.md#r70m-interiors).** Seven rules of `or_maps::interior` stand beside `interior-broken` (`each_rule_fires_on_an_interior_built_to_break_it_and_on_no_other`), and `openrage-cli maps interior` lists an interior and applies a list.
- **[R70n](../direction/Roadmap.md#r70n-doors).** A pack's path names the copy a title update patches it with, which is the one the index lists, and another copy is refused (`a_path_that_lies_where_the_copy_the_install_loads_does_names_it_and_another_copy_is_refused`).
- **[R70o](../direction/Roadmap.md#r70o-parked-vehicles-zones-lights-and-occluders).** What the census judges is held in the default tier on records built by hand (`the_census_of_a_maps_records_names_one_typed_and_never_stated_and_one_stated_and_not_typed`).
- **[R70p](../direction/Roadmap.md#r70p-roads-scenario-points-and-the-navmesh).** A road link's lanes are not named: its word is set whole. `maps roads --apply --inverse <file>` keeps the list that takes a list back (`the_list_that_takes_a_list_back_is_kept_before_a_source_is_written_and_is_refused_once_the_set_was_edited_again`).
- **[R70v](../direction/Roadmap.md#r70v-the-keys-settings-and-guide-of-a-mapper).** A conflict is one key for two commands read in one place (`no_two_commands_of_the_table_read_in_one_place_share_a_key`).
- **[R70y](../direction/Roadmap.md#r70y-what-a-project-changed-and-putting-it-back).** `openrage-cli maps changes` prints the comparison of a map source with its base (`crates/domain/or-maps/tests/what_a_map_changed_of_its_base.rs`). `openrage-cli maps put-back` runs a plan, and `MapChanges::count` is what a discard asks.
- **[R70z](../direction/Roadmap.md#r70z-a-browser-of-models-and-vehicles).** The world index keeps what the list of models needs at its third version, and a kept file of the version before is read again (`a_kept_file_of_the_version_before_is_rebuilt_never_trusted`).

## Runtime crates

**or-anim.** Skeletal animation from a decoded `.ycd` to a moving figure,
GPU-free so CI tests it; `resolve` answers which skeleton a document offers.
Skinning is `world * inverse_bind`, in that order
(`reversed_multiplication_order_would_be_wrong`). It stays apart from
`or-simulation`, because a clip is a pure function of time and particle state
is integrated ([Animation_Preview.md](../features/Animation_Preview.md)). Its `gta6` feature poses a
GTA VI animation on a GTA VI skeleton (`crates/runtime/or-anim/src/gta6.rs`): a track moves the bone
whose name's hash is its id, and a track that poses nothing is reported by name.

**or-gta6-interchange.** GTA VI's drawables and animations out to the interchange scene a glTF carries, and
back in: `export` makes the scene of a drawable, a fragment or a dictionary entry and carries its textures as
images, `import` replaces a drawable's geometries from a scene, `import::geometry` one geometry from one
primitive, `model` a whole model with its lower levels of detail, and `anim` one animation of a clip
dictionary. `bulk` writes every file of an archive or an install out as people open it, one body at a time
within a memory budget, and `textures` writes a texture's faces as PNG or DDS. The commands (`model`,
`gta6 anim`, `rpf scan-export`, `rpf scan-import`, `rpf9 export`) and the app's actions call the same
functions. ⚠ It is a runtime crate and no module of `or-interchange` because a skinned export joins each
vertex to its skeleton through `or_anim::gta6::skin`, the join the viewport poses a mesh with.

**or-simulation.** The particle simulation behind the `.ypt` preview, following
the engine's solver and behaviours at full fidelity (D9)
([Particle_Preview.md](../features/Particle_Preview.md)).

**or-renderer.** The wgpu viewport on `RenderContext` and `Renderer`. It has no
egui dependency, which is why the texture preview cache in
`src/state/texture_cache.rs` stays in the app. The particle shader contract is
[Particle_Shader_ABI.md](Particle_Shader_ABI.md). `game_shaders` builds the game's
own shaders into pipelines: it reads a SPIR-V pack into `naga` modules, reads what
each module binds from the module, links the stages of a pass for interpolation,
builds the pipeline with the bind group layouts those bindings ask for, and
draws a triangle with stand-in resources, as the `draw_pass_check` example does
for a whole pack, or a quad with real constants written by name (`constants`, with the
engine's own values in `engine`) as `quad` does, for the `first_render` example and
for every pass of a pack in `render_pass_check`. A `frame` holds a colour and a depth target that
several passes draw into one after another, each testing depth when its pipeline was
built to, and `mesh` draws a mesh's surfaces with the pass its material's effect names, the
material's values and its textures, prepared once as a `MeshScene` that a frame updates and
records into a pass the caller owns, for the colour and depth `Target` the caller says (its `Route` picks the
techniques: the forward ones, the ones that write the G-buffer, or the forward ones for what blends), `screen`
draws any pass over the whole target by a quad with the textures it is given, and `deferred` uses both to
light a G-buffer with the game's `directional` pass, reflecting the `sky` of the day, after `shadow` has multiplied the sun's shadow into the G-buffer and `ambient` has darkened the
ambient scales of the G-buffer by the game's `ssao` passes, `dome` draws the sky of the day with its clouds, and the discs of the sun and the moon on it, where nothing was drawn, `point_lights` and `spot_lights` add the light of the particles as spheres of the game's `point` pass and cones of its `spot` pass, both through `light_volumes`, `fog_volumes` lays their fog over the lit frame as spheres of the game's `vfx_fogvolume` pass, `bloom` blurs the bright part of the lit frame and adds it back, and `antialias` draws the mapped frame to the screen, and `sprite` draws
a particle's sprites with a pass of `ptfx_sprite` (a `SpritePass` for each kind of batch, read
from a second, per-instance vertex buffer), which `particle_sprites` lays a frame's batches out for;
`trail` and `model` do the same for a trail's
strip and a model's indexed mesh, which `particle_trails` and `particle_meshes` lay out, and
`particle_game` bundles the three hosts for a kind of target. `or-shader-tool` depends on it under its
`native-front` and `device-check` features, so the check builds a pass the way the
renderer will. `gpu_timer` writes a timestamp between the stages of a frame on a device that has
timestamp queries (`gpu_timer::FEATURES`) and reads them back a frame late, so that the viewport
reports what each stage took on the device without waiting for it; the Statistics panel and
`or-shader-tool render-drawable --frames` show it. `recorder` notes, for a frame drawn inside its
`recording`, each pass begun through it by its label and each draw by a game program under it, with
the effect, the technique and the instances; outside one it notes nothing. `game_shaders::states`
turns the render states a pass sets, which the pack's manifest carries, into what a pipeline is built
from. `game_shaders::store` holds a world's meshes on the device as their files lay them, and
`plain` is the one program of the plain modes
([the store](#what-the-store-holds-and-what-it-measured)).

`instance` holds what every wgpu instance of the app and the tools is given.
OpenRage draws through Vulkan, Direct3D 12 or Metal. **OpenGL is not supported**:
it indexes no table of textures at a computed place and updates no texture in a
step, which a game's shading passes do, so the app opens no OpenGL adapter and
`WGPU_BACKEND=gl` is refused in those words (`backends_from_env`) by the
self-check and by the shader tool's device checks. A shader for Direct3D 12 is
compiled by DXC, since FXC refuses valid ones (a gradient inside a loop, a barrier in a
branch) and has no 64-bit integers: `instance::dx12_compiler` takes the
`dxcompiler.dll` beside the program, else the first on `PATH`, else the newest
Windows SDK's, and falls back to FXC with a warning that says so where there is
none; the app then says it once a run in a notice whose Details button brings the Log forward (`instance::fell_back_to_fxc`),
since a package for Windows ships neither `dxcompiler.dll` nor `dxil.dll`
(whether the SDK's licence lets them be shipped is the owner's to rule on).
`WGPU_DX12_COMPILER` overrides the choice,
and the app takes `WGPU_BACKEND` as the self-check and the tools do. A compiler older than 1.8.2502,
such as an SDK's, loads `dxil.dll` by name and Direct3D 12 opens no device on it
without one, so the folder of a compiler found with its `dxil.dll` is put on the
process's `PATH`. On Direct3D 12 the feature `TEXTURE_INT64_ATOMIC` is offered
and the layout of such a texture refused; `updates_64_bit_textures` asks the
adapter instead. AMD's Direct3D 12 driver ends the process while it builds a mesh
stage that holds a loop inside a loop: `instance::refused_by_driver` gives the
reason such a stage is not built on such an adapter (`amd_under_dx12`), a loop
reached through a call counting as one, and the builder of a GTA VI pass
(`game_shaders::meshlets`) asks it of the mesh stage it builds with, so the
surface draws as Material with that reason. The app opens a card two backends
hold under Vulkan with no code of its own: an instance ranks adapters by their
kind and lists Vulkan's first.

`gta6` is what a host hands the renderer of a GTA VI model its own programs draw.
`gta6::meshlets` makes a drawable's geometries into surfaces with what fills each
binding (`meshlets_of`, from the `Sources` a host gives it): the record of a layered
material (`layers`), a vehicle's paint (`paint`), a ped's component and skin (`ped`),
a terrain tile (`terrain`), the records of instances (`instances`) and the pose a ped
is skinned by (`ped_pose`). `hair` makes guide strands into ribbons, `frame_light` and
`trace` hold across frames where the game's lighting passes and the traced sun's mask
stand, and `maps` is the pool a map is decoded on. None of it knows a document or
where an install lies: the app finds what the active document shows, reads a ped's
skeleton, clip and hair from the install's archives and names the archive whose effect
container `frame_light` reads its programs from (`src/render/gta6_meshlets.rs` and the
files beside it), and words what a person reads of where a pass stands.

### An entity drawn as the game draws it, and a world in the frame

[R74d](../direction/Roadmap.md#r74d-an-entity-drawn-as-the-game-draws-it) and [R74e](../direction/Roadmap.md#r74e-the-gta-v-world-g-buffer-and-shadows-by-the-programs-of-the-game) draw the GTA V Legacy world in Shaded by the game's own programs, fed and not altered: one indexed draw for each mesh of each entity in each view of the frame, by the technique the game's rule gives its material. Their modules:

| Module | What it holds |
|---|---|
| `crates/domain/or-world-gta5/src/map/profile.rs` | What GTA V's frame states of a draw, as data with no device: `PER_DRAW`, the variables the game sets for a draw, each marked where it is a product with the view; `technique`, the technique a material of a draw bucket takes in the G-buffer, in a cascade, as a decal over the G-buffer and over the lit frame, with `camera_step`, the step of the camera's view a bucket is drawn in, and `forward_techniques`, the ones tried for what blends; and `GBUFFER_STATES`, `CASCADE_STATES`, `DECAL_STATES` and `FORWARD_STATES`, the render states of each step where a pass states none of a block. ⚠ Neither table of states is read from the game: the depth and the face are what the frame of one drawable sets by hand, and the stencil is every surface writing its material |
| `crates/runtime/or-renderer/src/game_shaders/geometry/fed.rs` | `class_of` classes a constant buffer; `build` builds a pass for meshes of one file layout, with each buffer written for a draw bound at an offset a draw sets; `Feed` holds the three arenas, makes a material's groups for a pass once (`bind`) and writes what a draw of an entity reads in a view (`offsets`): a copy of the matrices' buffer an entity a view, and of every other one an entity |
| `crates/runtime/or-renderer/src/game_shaders/geometry/fed/arena.rs` | One device buffer of runs at the device's offset alignment, written on the CPU and sent in one write; it is made again, larger, when a frame or a material outgrows it, and counts that up |
| `crates/runtime/or-renderer/src/world/fed.rs` | `FedMaterial`, a mesh's shader as its file states it with each map on the device read as the file stores it; the world's draws of a frame, entity by entity, in rows: the surfaces of the G-buffer and each cascade's casters sorted by pipeline, material and page, then the decals, then what blends, the farthest first; the pipelines, built by workers; `FORWARD_NOT_FED`, the variables a forward program reads that a frame gives no value; and `FedReport`, what a frame drew by its own effect, by the default effect, not at all and not yet |
| `crates/runtime/or-renderer/src/world/shadow.rs` | The fit of four cascades about what the camera sees by the game's split, with what the cycle gives them (`CycleShadow`); `spanning`, which has their one depth reach what the frame draws; and `CasterTiles`, by which a host keeps what casts into a tile from out of the camera's sight |
| `crates/io/or-io/src/gta5/data/weather.rs` | `weather.xml` read typed under the engine's names: the weather types with their sun, cloud, wind, rain, snow and fog, and the order they follow in; `wetness_at_rest` is how wet a world held under one comes to be |

**What a pair of programs binds** (`no_pair_of_the_packs_world_techniques_sets_more_buffers_for_a_draw_than_a_layout_takes`, with `OPENRAGE_GAME_PACK` naming the Legacy pack, 2026-12-01): 13 constant buffers at most over the G-buffer and cascade techniques, skinned and not, of the pack's effects, and 5 of them at most written for a draw, where a device's layout takes 8 bindings at an offset a draw sets.

**What a city view asks** (`just shots scripts/shots/gta5_world_shaded.shots OUT` over the Legacy install with the pack of version 5, 1,600 by 900 at noon, on Metal on the owner's Mac, the `dev` profile as that recipe builds it, the machine's load average between 28 and 64 on 30 cores; 2026-12-01 at `7997d8631`). A mesh is counted once a draw of the world, however many entities place it:

| Stop | Draws, camera | Draws, four cascades | Bytes written for the draws | Copies written | Meshes by their own effect | By the default effect | Not drawn yet | Frame at rest |
|---|---|---|---|---|---|---|---|---|
| street | 2,838 | 110 + 191 + 436 + 1,205 | 547,520 | 1,882 | 2,602 | 2 | 188 | 61.7 ms |
| height | 2,227 | 32 + 44 + 68 + 248 | 229,872 | 898 | 2,227 | 0 | 34 | 102.0 ms |
| country | 1,960 | 50 + 63 + 109 + 293 | 264,176 | 1,032 | 1,936 | 0 | 88 | 81.4 ms |
| coast | 584 | 135 + 156 + 251 + 540 | 178,624 | 697 | 540 | 0 | 132 | 78.9 ms |
| sea | 2,227 | 37 + 37 + 66 + 377 | 281,328 | 1,099 | 2,131 | 0 | 38 | 156.1 ms |
| lake | 1,844 | 41 + 44 + 79 + 380 | 270,576 | 1,057 | 1,844 | 0 | 27 | 25.9 ms |

**What the cascades ask once they are fed as the game's** (the same recipe and machine, at `0e33f06f1` with the panel's lists after it, the machine's load average between 57 and 63 on 30 cores; 2026-12-01). The split reaches 256 m where it reached 176.6 m, and a frame is handed what casts into a tile from out of the camera's sight; an entity inside its fade band is drawn by the technique that clips, which is a pipeline more for its material.

| Stop | Draws, camera | Draws, four cascades | Bytes written for the draws | Copies written | Pipelines asked for and built |
|---|---|---|---|---|---|
| street | 2,838 | 130 + 255 + 888 + 3,070 | 1,149,632 | 3,469 | 72 |
| height | 2,227 | 40 + 54 + 113 + 604 | 296,432 | 1,158 | 76 |
| country | 1,960 | 68 + 176 + 649 + 2,409 | 1,103,600 | 4,311 | 101 |
| coast | 584 | 237 + 501 + 1,588 + 4,359 | 2,398,656 | 7,584 | 115 |
| sea | 2,395 | 37 + 37 + 146 + 486 | 390,384 | 1,525 | 120 |
| lake | 1,923 | 41 + 69 + 96 + 829 | 343,792 | 1,343 | 121 |

The pipelines are counted since the pack was read, stop after stop: the six stops ask for 121 and 121 build. The frame times of that run are not given: under that load they ran from 48 ms to 252 ms and say nothing of the change.

**What the decals and what blends ask** (`just shots scripts/shots/gta5_world_shaded.shots`, 2026-12-01 at `10f5e2d76`, the machine's load average between 71 and 95 on 30 cores). Decals are a row of the pass that fills the G-buffer, after its surfaces, and what blends a row of the pass over the lit frame; a mesh is counted once however many entities draw it, those out of the camera's sight that the cascades are handed among them.

| Stop | Draws, surfaces of the G-buffer | Draws, decals | Draws, what blends | Draws, four cascades | Meshes by their own effect | of them decals | of them what blends | Meshes of a bucket no step draws | Pipelines asked for and built |
|---|---|---|---|---|---|---|---|---|---|
| street | 2,856 | 173 | 13 | 130 + 255 + 900 + 3,129 | 4,004 | 382 | 21 | 12 | 97 |
| height | 2,285 | 17 | 0 | 88 + 102 + 164 + 678 | 2,489 | 18 | 0 | 17 | 102 |
| country | 2,129 | 78 | 8 | 78 + 190 + 687 + 2,483 | 3,378 | 313 | 23 | 2 | 136 |
| coast | 624 | 120 | 9 | 281 + 550 + 1,641 + 4,432 | 1,741 | 217 | 28 | 10 | 161 |
| sea | 2,409 | 20 | 2 | 37 + 37 + 159 + 499 | 2,345 | 21 | 2 | 16 | 166 |
| lake | 1,960 | 25 | 0 | 41 + 69 + 96 + 831 | 2,268 | 49 | 0 | 2 | 167 |

In that run of 2026-12-01 at `10f5e2d76`, of the 16,286 meshes of the six stops, 16,225 are drawn by their own effect, 2 by the default effect and none is refused; the 59 meshes of a bucket no step draws, in the same run, are all of water effects. The pipelines are counted since the pack was read, stop after stop: the six stops ask for 167 and 167 build, in 2.1 s of the workers' time in all, the driver having the programs compiled already. The frame times of that run are not given: under that load they ran from 84 ms to 263 ms and say nothing of the change. What blends at those stops is of four glass effects, the cable effect, three that glow, and the effects `spec` and `default`, each by `lightweight0_draw`.

- **Materials, before the decals and what blends were drawn.** In the run at `7997d8631` of 2026-12-01, of the 11,789 meshes of the six stops, 11,280 are drawn by their own effect, 2 by the default effect (`glass_breakable`, in the cutout bucket, has no technique that clips) and none is refused; 507 are of a bucket no step draws yet: 422 of decal effects, 56 of water effects, and 29 of glass, cables and what else blends.
- **Pipelines.** The six stops ask for 87, and 87 build, none refused. The workers spent 33.0 s building them, 1.95 s the longest, in the first run of the day (at `1103f5f60`), and 1.0 s, 35 ms the longest, in the run at `7997d8631` after it, when the driver had the programs compiled already.
- **The frame.** The same street in Material is 6.8 ms a frame at rest, in the same run. Of a Shaded frame laid out again, making the world's draws takes 2.7 ms to 36.0 ms and recording the frame 1.9 ms to 11.5 ms on the CPU, by stop; the rest of a frame is the device's and was not split, since the device's timer gave no stage a time in that run. ⚠ The times are of a machine other work loaded, and two runs of one stop differ by more than two stops do.

### A world's sea and the fog over its depth

[R74i](../direction/Roadmap.md#r74i-water-by-the-water-effect) draws the sea and the lakes of the GTA V Legacy world in Shaded by the game's water effect, and lays the day's fog over the world's depth by the game's own pass ([R74h](../direction/Roadmap.md#r74h-clouds-fog-and-the-reflection-map)). Its modules:

| Module | What it holds |
|---|---|
| `crates/io/or-io/src/gta5/data/watertune.rs` | `watertune.xml` read typed under the engine's names: the sea's colour and the opacity of a quad that states none, the scale of the ripples and of the foam, the glint's tightness, how far the sun pierces the water's fog, and the rectangle of the level the fog map lies over. |
| `crates/domain/or-world-gta5/src/map/sea.rs` | What the game's water programs are given, as data with no device: `sea_of`, the sheets of a water file with the opacity of their corners and a count of the quads that are none; `mesh_of` and `vertex_layout`, the sheets as the vertex program reads them; the pass a flat sheet is drawn by and its stencil; and each register as the tuning, a weather's ripples, the cycle and the clock give it. |
| `crates/runtime/or-renderer/src/world/water_fed.rs` | `FedSea`: the mesh in a store of its own, the pass built on a worker, the install's maps bound by their sampler's name with what the frame lends (the copy of the lit frame, the half depth, the map of the sky, the map of the sun's shadow), the sheets culled to the view and the reach, and `SeaReport`, what a frame drew and set. |
| `crates/runtime/or-renderer/src/viewport/world_water.rs` | The two steps in the frame: the sea over a copy of the lit frame, writing its depth and its mark in the stencil, and the fog over depth; and the registers the water programs of a frame share. |
| `crates/domain/or-world-gta5/src/map/profile.rs`, `crates/runtime/or-renderer/src/world/fed.rs` | A river, a pool and a fountain: `Step::Water`, the step of the camera's view a material of the water bucket is drawn in, with the two techniques tried and the states of the step; and the row of the frame's draws for it, issued in the pass of the sea after its sheets, with what the sea lends a map's water bound by each sampler's name (`lent_to_a_map`). A far tree card that states no alpha to cut under is left out there by the profile's `left_out`. |
| `crates/runtime/or-renderer/src/game_shaders/post/depth_fog.rs` | `DepthFogPass`: the pass of the post effect that lays the fog over depth, with the states the game draws it by. |
| `crates/io/or-io/src/gta5/data/branch_bend.rs` | The settings file of the trees' wind read typed under the engine's names: the wind speeds a leaf moves low and high at, how far and how much slower the three winds beside the main one are turned, the clamp of a bend and how stiff a tree whose cards alone move is. |
| `crates/domain/or-world-gta5/src/map/wind.rs` | What the game sets for a draw of a tree, as data with no device: `WorldWind`, the wind of a world held under a weather; `tree_wind`, the four winds, the clamp, the shift of phase and the height over the water of one tree; `Random`, the game's generator that turns a tree's three winds; and `grass_bending`, how far the wind leans the grass. |
| `crates/domain/or-world-gta5/src/map/grass.rs` | A grass list as the game's grass program reads it: `Packed::raw`, the 16 bytes of an instance; `shared_rows`, the eight turns and sizes every list shares; `GrassList::draw_parameters`, what the game sets for a draw of a list. |
| `crates/runtime/or-renderer/src/world/fed.rs` | `WorldBatch`: a list on the device, drawn by one draw of every instance of each of its meshes, in the G-buffer and in each cascade, with groups of its own that bind the list's buffer of instances. |
| `crates/io/or-io/src/gta5/data/clouds.rs` | The level's cloud hats and its kinds of cloud cover read typed: `CloudHatManager` and `CloudSettingsMap`, with `PtxKeyframe::at`, a curve through the day mixed between its rows. Read with the day and drawn by nothing yet. |
| `crates/runtime/or-renderer/src/game_shaders/post/meter.rs` | `Meter`: a world's exposure measured by the post effect's own passes, in the chain of targets the game holds for the frame's height (`chain`, `between`), with `Metering`, the registers the exposure pass reads. |
| `crates/runtime/or-renderer/src/game_shaders/post/resolve.rs` | `ResolvePass`: the simple pass that maps a frame to the screen, and for a world's frame the game's composite pass, handed the blurred light of the bloom, the vignette and the gamma (`Tone::composite_values`). |

**What the passes read.** The water effect's technique has 20 passes, and a flat sheet's one-pass form is the seventh; the post effect's technique has 129, of which four read the fog's registers, the first being the one run (`the_pass_the_sea_is_drawn_by_reads_the_map_of_the_sky_and_no_picture_drawn_for_its_reflection`, with `OPENRAGE_GAME_PACK` naming the Legacy pack of version 5, 2026-12-01).

**What the six stops draw of the sea** (`just shots scripts/shots/gta5_world_shaded.shots OUT` over the Legacy install with that pack, 1,600 by 900 at noon under the weather CLEAR, on Metal on the owner's Mac, the `dev` profile as that recipe builds it, at `eb6e3a841`, 2026-12-01). The level's water file states 504 quads, and each is a sheet: none is stated invisible, of the type the game leaves out, or without extent. Each stop's frame records the sea's pass after the lighting pass and before the fog's and the sky's, every draw of it by the effect `water` and its technique `water`, and one draw of the fog by the post effect.

| Stop | Sheets drawn | Out of view | Past 6,000 m | Draws of the sea | Draws of the world, camera |
|---|---|---|---|---|---|
| street | 154 | 205 | 145 | 17 | 2,838 |
| height | 135 | 151 | 218 | 29 | 2,227 |
| country | 149 | 257 | 98 | 27 | 1,960 |
| coast | 15 | 305 | 184 | 10 | 584 |
| sea | 127 | 143 | 234 | 20 | 2,395 |
| lake | 123 | 318 | 63 | 23 | 1,923 |

A sheet is counted drawn where the camera's frustum holds the sphere about it, so a stop inland draws sheets that the land hides. The registers at every stop: the ripples 0.273 rough (the weather's 0.42 in its least wind of 0.3, moved by half) and 0.04 wide, the glint 5 strong and 1,118 tight, a reflection of 0.25, the sun piercing the fog by 1.1, and a sea 0.25 rough. The frames at rest took 33 ms to 174 ms in the run at `eb6e3a841` of 2026-12-01, with the machine's load average between 43 and 62 on 30 cores: they say nothing of what the sea costs.

### A world's lights

[R74g](../direction/Roadmap.md#r74g-the-lights-of-the-gta-v-world) lights the GTA V Legacy world in Shaded by the lights of its streamed models and the far lights of its maps. Its modules:

| Module | What it holds |
|---|---|
| `crates/domain/or-world-gta5/src/map/lights.rs` | The rules, as data with no device: `model_lights`, the light attributes of a drawable or a fragment in the model's own space; `lit_at`, `cutoff_fade`, `reach` and `corona`, when a light is on, how it is cut off, how far it reaches and what glow it has; what a byte of a far light counts in, the ranges by category and the hours the far lights are held; `light_id`, the number a far light is matched by; and `entity_lights` and `far_lights`, the lights of a frame as an eye sees them at a moment of the day. |
| `crates/domain/or-world-gta5/src/archetypes/models.rs`, `crates/domain/or-world-gta5/src/map/beside.rs` | A model's record carries its lights and the box they are matched by; a far light is unpacked by the rules above, with the category of its map. |
| `crates/runtime/or-renderer/src/world.rs` | `WorldLights`: the lights of a world a frame draws beside the particles', each kind for the game's own pass of that kind, and the glows. |
| `src/render/viewport/world_lights.rs` | The bridge: the lights of the models on the device and of the maps a selection stands on, culled to what the view can show, held to `MOST_LIGHTS`, and counted (`LightsDrawn`). |

At the six stops of `scripts/shots/gta5_world_shaded.shots` at midnight (2026-12-01, one run of the development profile at 1,600 by 900, on a machine other work loaded; the dumps of that run):

| Stop | Lights of models lit | Far lights lit | Far lights given way | Drawn as volumes | Glows | Frame at rest, ms |
|---|---|---|---|---|---|---|
| street | 279 | 2,066 | 105 | 576 | 12 | 193 |
| height | 0 | 302 | 0 | 27 | 0 | 187 |
| country | 26 | 153 | 0 | 3 | 1 | 168 |
| coast | 230 | 1,067 | 3 | 238 | 12 | 210 |
| sea | 0 | 57 | 0 | 57 | 0 | 129 |
| lake | 4 | 61 | 0 | 24 | 0 | 97 |

No stop reaches the cap of 1,024. ⚠ The times are of a loaded machine and say little of the lights' own cost: in the same run of 2026-12-01 the same stops at noon took 56 ms to 363 ms, where a frame drew 13 lights at the most.

### What the store holds and what it measured

[R74c](../direction/Roadmap.md#r74c-one-store-with-a-model-as-its-file-lays-it) put a world's meshes on the device as their files lay them. Its modules:

| Module | What it holds |
|---|---|
| `crates/runtime/or-renderer/src/game_shaders/geometry/store.rs` | `Store`: a mesh's vertex bytes as its file has them and its indices, in pages of their own for each vertex layout; `put` takes a core `Mesh`, `Stored` says where it lies, and an element in an encoding the device has no vertex format for is rewritten in its own bytes as it is uploaded and counted by the encoding the file states (`rewritten`). No vertex is expanded to floats and no index to a vertex |
| `crates/runtime/or-renderer/src/game_shaders/geometry/store/pages.rs` | the allocator of a layout's pages, which the app's bridge held before: first fit of the fullest page, a page let go with its last mesh, a mesh moved out of the emptiest by a copy on the device. A caller's budget reaches it as numbers (`Sizes`), and a layout's first page is a whole one halved eight times, each after it twice the one before |
| `crates/runtime/or-renderer/src/game_shaders/geometry/store/matched.rs` | `matched`: for a file layout and the inputs of a vertex program, the vertex buffers of a pipeline. Each input reads the file's element of its meaning at the file's offset, in the device's format for what the file holds as the kind the program declares; a program that declares another width is given the element as it is, and the device fills the rest. An input the file has no element for, or one the device reads nowhere, is fed its meaning's default from a buffer of one vertex whose stride is nought, and is listed (`Lacking`, with why: `Lack`). `inputs_of` reads a program's inputs from its module and `signature_inputs` from the signature the pack's manifest holds; `build_pass_pipeline` in `crates/runtime/or-renderer/src/game_shaders/core/pipeline.rs` builds a pass that reads a mesh so |
| `crates/runtime/or-renderer/src/game_shaders/geometry/gta5.rs` | what the renderer reads of the record a GTA V model carries (`Materials` of `or_world_gta5`): the maps a mesh's shader binds, the effect of a pack a shader names, and `streams`, what the vertex programs of that effect's G-buffer and cascade techniques read that a mesh's bytes do not feed |
| `crates/runtime/or-renderer/src/plain.rs` | `PLAIN_SHADER`, the one program of the plain modes: a drawable's meshes and a world's instances are lit by its one `shade`, and `crates/runtime/or-renderer/tests/shader_ledger.rs` holds the ledger to one such module (`the_plain_modes_are_one_program`) |
| `src/render/viewport/world_host.rs` | what both of the app's bridges of a world call: the budgets of a device, a mesh of the store as the renderer draws it, a material made again when its map changes, and a frame's draws sorted and handed to the renderer with the marks of what is picked |

A world's plain modes read the store: `crates/runtime/or-renderer/src/world/pipelines.rs` builds one set of pipelines a vertex layout by the same `matched`, a normal stored as fractions of one read as the numbers from −1 to 1 it stands for, and a mesh that states no normal lit by the way each triangle faces. GTA V's meshes go there as their files' bytes. A GTA VI model's vertex data lies in blocks of its own that the app still decodes, so its meshes go to the same store as the vertices that decode gives, under the layout `MeshVertex::layout` states.

What it measured over the Legacy install at the eight fixed cameras of `crates/domain/or-world-gta5/tests/gta5_over_a_real_install.rs`, with the pack baked on 2026-11-30 (`every_mesh_drawn_at_fixed_cameras_feeds_its_effects_programs_or_is_listed` in `crates/runtime/or-renderer/tests/the_streams_a_real_install_feeds.rs`, 2026-12-01 at `ffa3e09f8`):

- **Streams.** Of 44,550 meshes, 27,387 feed from their own bytes every input the vertex programs of their effect's G-buffer and cascade techniques declare, 16,948 lack one and 215 are drawn by an effect with none of those techniques. 16,550 of those that lack one lack a tangent alone: the G-buffer programs of the effects with no normal map declare one, and their models' files hold none. 395 lack a second or a third texture coordinate, and 3 a tangent and the first coordinate. Each is fed the default of its meaning. All 310 meshes of a skinned model feed their weights and bone slots.
- **Encodings.** The meshes are of 19 vertex layouts. Of their 254,150 elements, 2 are in an encoding the device has no format for, both packed normals of ten bits a number, which the store rewrites as eight bits a number: 202 values. The store refuses no mesh: every vertex is a multiple of four bytes.
- **A material.** Each of the 44,550 meshes is drawn by a shader of its model's group whose effect the pack names (`the_models_and_textures_a_selection_draws_with_read_at_fixed_cameras`, 2026-12-01 at `7b31e8323`).

**Every map.** A fed world's texture pool takes every map a material binds, each by the hash of its sampler's name, though a plain mode samples the colour map alone; `OPENRAGE_WORLD_MAPS=colour` leaves the others out (`the_pool_takes_every_map_a_material_binds_where_the_budgets_say_so`). The maps beside the colour are sized by distance and let go as the colour map is. What the device holds at the six cameras of `scripts/shots/gta5_world.shots` over the Legacy install, in MiB, by the script's dumps (`just shots`, 2026-12-01 at `115b44e66`; the first column is the same script on 2026-11-30 at the head of R74a, when every mesh was repacked to a vertex of 52 bytes in pages of 256 MiB):

| Camera | Before the store | The colour map alone | Every map | Textures, colour alone | Textures, every map |
|---|---|---|---|---|---|
| street | 296 | 246 | 269 | 908 | 1,315 |
| height | 299 | 250 | 272 | 1,168 | 1,616 |
| country | 569 | 483 | 523 | 1,590 | 2,330 |
| coast | 606 | 528 | 588 | 1,974 | 3,072 |
| sea | 608 | 541 | 605 | 2,145 | 3,333 |
| lake | 612 | 574 | 647 | 2,283 | 3,617 |

Every map costs between 22 and 73 MiB more at a camera, and the most a camera holds with every map is 647 MiB, pages and textures together, against the 1 GiB the textures alone may keep and the 3 GiB the models may (`Budgets::of`). It fits, so every map is taken, and a world drawn by the game's own programs will find them on the device. Until one is, they are read and held for nothing a frame shows, which is what the switch is for.

### What the measures found

What [R71m](../direction/Roadmap.md#r71m-the-measures-that-decide-the-design) measured of the frame and of RDR2 on 2026-11-27, at `cb55fc42` with this change, each with the command that measures it again; GTA VI's programs are in [GTA_VI_Builds.md](../features/GTA_VI_Builds.md#what-a-builds-programs-come-to).

**The deferred frame is four kinds of step, each by a program of the game or by none.** `render_deferred` in `crates/runtime/or-renderer/src/viewport/game_frame.rs` draws one frame: a GTA V drawable in Shaded, or a GTA V Legacy world ([below](#an-entity-drawn-as-the-game-draws-it-and-a-world-in-the-frame)). `crates/runtime/or-renderer/tests/the_frame_as_targets_and_passes.rs` lists it in order and counts the kinds (`cargo nextest run -p or-renderer --test the_frame_as_targets_and_passes --no-capture` prints the list); a pass added to the source, or a call that records into the frame added to, taken from or moved within `render_deferred`, fails it until it is entered. What kind a step is, whose program draws it and how often are a reading entered by hand.

| Target | Format | Written by |
|---|---|---|
| The G-buffer, four targets | `GBUFFER_FORMAT` | the G-buffer pass; the third's alpha by the shadow's receive, the fourth's red and green by the occlusion's last pass |
| Depth and stencil | `DEPTH_STENCIL_FORMAT` | the G-buffer pass, the nearer the greater; the stencil holds a material (`MATERIAL_DEFAULT`, `MATERIAL_TREE`, `MATERIAL_CLEAR` where nothing drew) |
| The sun's shadow | `MAP_FORMAT` of `shadow` | the cast |
| The depth at half size, and two of occlusion | 16-bit float, 8-bit | the occlusion's passes |
| The lit frame | `HDR_FORMAT` | the lighting pass and every pass after it until the frame is mapped |
| The map of the sky | 16-bit float, with levels | the CPU, when the day changes (`ReflectionMap`) |
| The cloud noise, the copy water reads, the bloom's buffers | their own | one pass or copy each |
| The mapped frame, then the screen | the display's | the resolve, then the anti-aliasing |

| Kind of step | What it is | Where the frame uses it |
|---|---|---|
| Surfaces | a scene's surfaces, each by the program its material's effect has for the pass's route; a world's entities, each mesh by the technique the game's rule gives its material | the G-buffer, the cast, what blends, the water's fog, the sky's dome and discs |
| Screen | one program over the whole target, with its stencil test, blend and write mask | the shadow's receive, the occlusion, the directional light, the sky's noise, the bloom, the resolve with the background or the halo it maps where nothing drew, the anti-aliasing |
| Instances | one program over a mesh the host keeps, once a record of a list the frame wrote | the light volumes, the distant lights, the fog volumes |
| Copy | one texture into another | the copy water reads |

`the_frame_is_listed_in_the_passes_the_source_labels_and_the_kinds_it_needs_are_counted` holds the list to the source, every step to a program of the game's or to none, and the four steps a world's entities are drawn in, the G-buffer's surfaces, its decals, the cast and what blends over the lit frame, to the game's programs. A row of a list must also state what the reading found in every kind: a condition on the frame's values (the occlusion's strength, whether the sun shines, whether a camera stands in a fog volume), one of several passes of a technique picked by them (the sky's variants, the directional light's), a stencil reference, a blend constant, and whether the pass keeps or clears what its target held.

Between passes the CPU picks the sky's variant and writes its constants, builds the map of the sky when the day changes, writes each list of lights as records, and writes every constant, a game program's by the name its reflection gives it (`EngineConstants::values`, `lighting_values` and each pass's own). The bloom is already a list of steps as data (`plan` in `crates/runtime/or-renderer/src/game_shaders/post/bloom.rs`).

**A world's entities enter that frame's G-buffer and its shadow map, and no other target.** In the plain modes a world is drawn by the host's own program, in the viewport's forward passes ([the world session](#the-world-session)). GTA VI's own frame is another matter: its pixel programs write their own targets over a float depth with no stencil (`TARGETS` in `crates/runtime/or-renderer/src/game_shaders/geometry/meshlets.rs`), and a surface its programs do not draw is drawn after the frame is lit, as Material over the same depth, never into those targets.

**RDR2's maps and types are GTA V's, in paged metadata under another head.** `crates/io/or-io-verify/tests/rdr2_world_census.rs` mounts an install with the keys its executable unlocks, counts every file by extension, puts a sample of each world extension to every reader that could take it, and looks in the bodies for what a world asks (`OPENRAGE_GAME_ROOT`, then `cargo nextest run --profile all -p or-io-verify --test rdr2_world_census --no-capture`). On the owner's install:

- **Mounting.** Every top-level archive opens, 89 of 89, and 4,871 of the 4,874 archives inside them; the three refused are sealed with a key the bundled snapshot lacks. Of the 488,718 files they hold, 353 carry a name, the four shader containers and 349 files of no extension; every other row is a hash, with an extension for all but 13,437 of them. No mount exists: nothing orders the archives or lets one replace another's file, and the order was not measured, since the rows state none.
- **What a world is made of.** 13,577 maps (`ymap`), 2,494 type files (`ytyp`), 69,684 drawables (`ydr`), 33,744 drawable dictionaries (`ydd`), 10,021 fragments (`yft`), 88,356 texture dictionaries (`ytd`) and 26,064 bounds (`ybn`), every one a resource by its row, and an RSC8 by its head in every body sampled.
- **What opens.** Of a sample of about 240 of each, every body comes out of its archive and every RSC8 container opens but one drawable's, whose Oodle stream the decoder refuses. The texture dictionary reads through its declaration, 240 of 240. Nothing else has a reader: every GTA V declaration stops at the head (`Invalid RSC7 magic`), and the metadata reader at `binary meta: unknown leading magic`, because it takes paged metadata only under an RSC7 head.
- **What a map and a type file state.** All 239 sampled maps and all 227 sampled type files are paged metadata by the sentinel GTA V's carry, and they name their types and members by the hashes of GTA V's own names: all 34 names looked for of a map (its two boxes, its parent, an entity's place, parent index, level and distances, an interior's instance, the occluders, the distant lights, the instance lists) and all 25 of a type file (an archetype's box, sphere and dictionaries, an interior's rooms and portals). An interior's instance is named by 14 of the 239 maps, and an interior's archetype by 27 of the 227 type files. The measure reads a body for a name's hash and does not decode it, so it says what a body's schema names, not what its arrays hold; a name no file states is found in none.
- **How a file is named.** By the hash its row carries: the 227 type bodies hold 35,864 words that are the hash of a model's row and 16,065 that are a texture dictionary's, and 100 of the 239 maps hold another map's, where as many hashes found nowhere match 14, 12 and 6.
- **The shader containers** are four files of one head: two hold Direct3D bytecode (12,255 and 367 programs by their magic) and two hold SPIR-V (12,875 and 369), which no front end has to translate.

⚠ A metadata body names a member by the hash of its name as spelled. The hash that folds case finds only the names that are lower case already, which reads as six of the map's names where the census finds them all.

## Tool crates

**or-cli** holds the `openrage-cli` subcommands (`openrage-cli help` lists
them), built into a binary by the app package; the `serve` protocol is
[CLI_Server_Protocol.md](CLI_Server_Protocol.md). An install census such as
`formats --all` stops classifying at a byte budget, its only memory ceiling,
which `--no-byte-budget` or `--budget-gib unlimited` lifts. `awc which` and
`awc index` read `or-depends`' audio index; `awc export` decodes through
`or-media`, and it and `awc replace` take a multi-channel container as one
interleaved WAV; a GTA VI Opus stream `awc export` writes as Ogg Opus, one file per
stream or channel, or decoded to WAV with `--wav`, and `awc decode-check` decodes every
Opus stream of a container in memory, writing nothing. `convert retarget`, the app's Convert and a project build with a
target share one call, `or_io::gta5::retarget::retarget_file`.
Its library exports nothing but its entry points (`run`, `accepts`, `COMMANDS` and `read_mined_parser_names`): what a command and the app both
compute lives in the crate of its layer and subject, which each names directly (`or-io`, `or-title`, `or-depends`, `or-interchange`,
`or-project`, `or-world-gta6`, `or-gta6-interchange`), and no tool depends on `or-cli`.
`addonped validate` and `verify` are the rules and the verifier of `or-addonped`; the plan and the build of its content are `project`.
`weapons validate` and `verify` are the rules and the verifier of `or-weapons`, and its plan and build are `project` as well.
`maps changes` prints what each map file and type file of a maps content changed of the base its source keeps, by object (`or_maps::changes`), with what the file states of itself differently on a line of its own, and `--json` gives the same changes as data; it exits 1 when a source cannot be compared, and it is in `crates/tools/or-cli/src/maps/changes.rs`.
`maps put-back` takes one entity of a map source, named `<source>:<entity>` by its index in the map file or `<source>:base:<entity>` by its index in the base, as `maps changes` lists a deleted one, and prints the plan `or_maps::put_back` makes of it: what is put back, each entity that comes back and why, each count of children that changes, each source it would write, and how many changes of its base the source holds, which is what a discard of the map would lose. It writes only with `--apply`, every source or none; `--inverse <file>` keeps the list that takes it back, which `maps apply` does, before a source is written; `--json` gives the plan as data, with its operations as a list `maps apply` takes; and it exits 1 with the reason for what is not put back. It is in `crates/tools/or-cli/src/maps/put_back.rs`, and `crates/tools/or-cli/tests/an_entity_is_put_back_from_the_command_line.rs` runs it in a process of its own.
`maps merge --base B --ours O --theirs T --out FILE [--take ours|theirs] [--json]` merges two copies of one map file or type file against the file both were made from (`or_maps::merge`), the base's extension saying which kind the three are, and prints what each side changed, what was applied, each conflict with what each side did, what was taken and what that leaves, and under it a line for each record it names as its file indexes it (what it places, where, its guid), the notes, and what the merge does not look into; with no `--take` a conflict stops it, nothing is written and it exits 1, and a merge that cannot be made valid fails with the reason. It is in `crates/tools/or-cli/src/maps/merge.rs`.
`particles list`, `validate` and `verify` are those of `or-particles`, and its plan and build are `project` as well.
`maps list`, `validate` and `verify` are those of `or-maps`, and its plan and build are `project` as well; `maps apply` does a list of `or_maps::operation` operations to the sources of a maps content, all or none, prints the notes of each and remembers in the content the names the list states (`Operation::names`), which a file keeps the hash of alone, and `--dry-run` says what it would change; an operation of the list that states `expects` is refused, and the list with it, when its source does not hold the XML of that digest; `maps delete` takes entities named as `<source>:<entity>`, prints the plan `or_maps::delete` makes of them (what goes, what stays, what is left as ambiguous, each file with what changes in it, and the script line that hides each model, in the form `--script` names within `--radius` metres) and writes it, every file or none, only with `--apply`; `maps edit-game` moves or deletes an object the game placed (`--game`, `--map <logical path>`, `--entity <index>` or `guid:<guid>`, `--move x,y,z` or `--delete`): it prints what `or_maps::first_edit` would import and do, with what the person is told, does it with `--apply`, keeps the record with `--record <file>`, takes one back with `--take-back <record.json>`, and prints the record as JSON with `--json`, in `crates/tools/or-cli/src/maps/edit_game.rs`; `maps keep-manifest` keeps a manifest of the game in a maps content, from the files named or from an install (`--game`), for a build to write the manifest of its own maps from; `maps doors` lists the doors of each map set with what found each, what its box reads as, its pairing, how far it opens each way against the boxes of the other entities and what the door rules say, `--names <file>` gives it the names of models a name a line, for a pack that remembers none, and `--json` prints the same doors as JSON; with `--game <install root>` and `--map <logical path>` it lists the doors of one map file of a mounted install as it lists those of a set, the file named as `world index`, `world at` and `world find` print it (`crates/tools/or-cli/src/maps/doors.rs`): it reads the type file the world index says declares each archetype the map places and each one an interior it places holds, takes a model's name from the files the mount lists or from `--names`, holds an arc against the boxes of the map's other entities alone, and writes nothing but the kept index (`--kept`, `--fresh`, `--keys`), which is the index of every pack; a path that is not the one the index lists names the copy the install loads when it lies where that copy does, as a pack's own path does once the title update patches the file, 2 of the 12 on Legacy and 3 on Enhanced, and another copy of the map is refused with the path of the one loaded (`listed_path`; `a_path_that_lies_where_the_copy_the_install_loads_does_names_it_and_another_copy_is_refused`) (`the_doors_of_a_map_file_of_an_install_are_listed_as_those_of_the_same_map_in_a_project`, `a_door_an_interior_holds_is_read_by_the_type_file_that_declares_it_which_the_map_names_nowhere`, `a_map_the_install_lacks_and_an_install_flag_with_no_install_are_refused`, on installs built by hand, with `a_door_two_type_files_declare_has_the_box_of_the_one_the_index_believes` and `a_type_file_that_does_not_open_is_said_once_and_its_doors_are_listed_with_no_leaf` for the type files it hands the search; over an install, a dozen map files spread over its map files by name are each listed by a run of the command, 12 of 5822 on Legacy and 12 of 5839 on Enhanced, with no type file unread, 5 doors on Legacy, all by name, and none on Enhanced, in `the_doors_of_maps_of_an_install_are_listed_from_the_command_line`, 2026-11-29, which samples the maps the game holds as the change sets of the packs leave them ([what streams](#what-streams-of-a-gta-v-mount)) since the command refuses a map file the game does not load, a suite of the slow tier whose first run builds the world index of the install and is held to forty-five minutes); no verb writes a door form or reads a person's own patterns file yet. `maps interior` lists the interiors the type files of a maps content declare, or the ones named as `<source>` or `<source>:<archetype>`, the index of the interior among the archetypes of its type file: the rooms, the portals and the entity sets of each as `or_maps::interior::interiors_of` reads them, and what the rules of an interior find, with `interior-broken` as an error; `--json` gives the same as data, and it exits 1 when an interior holds what a save refuses. With `--apply <operations.json>` it does a list as `maps apply` does, through the same code, so the operations of an interior and the others are one list, all or none, and `--dry-run` writes nothing. It is in `crates/tools/or-cli/src/maps/interior.rs`, held by `crates/tools/or-cli/tests/the_interiors_of_a_map_pack_are_listed_and_edited_from_the_command_line.rs`. `maps roads <folder>` lists the path regions the folder holds as sources, each with the region it states and its nodes, links and junctions, and what the rules of `or_maps::roads::rules` find over the set, with the rules that were not decided and why; `--json` gives the same as data, and it exits 1 when a finding is an error. With `--apply <operations.json>` it does a list of `or_maps::roads::operation` operations to those sources, all or none, and `--dry-run` says what it would change; an operation of the list that states `expects` is refused, and the list with it, when the set does not hold the documents of that digest, and `--inverse <file>` writes the list that puts every source back, newest first and each stating the set it expects, before a source is written (`the_list_that_takes_a_list_back_is_kept_before_a_source_is_written_and_is_refused_once_the_set_was_edited_again`). It is in `crates/tools/or-cli/src/maps/roads.rs`, and it takes a folder and not a project because a path region taken from the game is a source of the project's `sources` folder and of no maps content.
`maps collision` prints what `or_maps::collision` proposes as the collision of an object, an entity of a map source named `--object <source>:<index>`, over the bounds sources the content holds: for each source and each soup the polygons proposed, those left and why, and the operations the proposal comes to. `--box` states the archetype's box where no type file of the content declares it and `--take-ground` proposes the ground too. It writes nothing unless asked: `--apply` takes the proposal out, `--move` and `--turn` move it about where the object stands, `--operations` applies a list a person edited, `--inverse` writes the list that puts every source back, before a source is written, `--dry-run` writes nothing and `--json` gives the proposal and its operations as data. It is in `crates/tools/or-cli/src/maps/collision.rs`, and it moves no entity.
`project adopt <mapping.zip|folder> --into <folder>` adopts a mapping that comes in (`or_maps::mapping`), `--dry-run` prints what it holds and writes nothing, and with `--into` or `--root` what would stop that adoption, `--json` prints the same report as data, and `--limits` states the bounds of `or_project::place`; it is in `crates/tools/or-cli/src/project/mapping.rs`, and `project adopt <folder>` with none of those flags makes a project of the folder in place, as it did.
`project acceptance` prints, for a folder a build wrote, the lines of `or-project`'s acceptance sheet about its files and which of them nobody has checked in game, and `project build` and `wardrobe build` say under each resource they wrote which kinds of file nobody saw the game load, as the sheet holds it (`project_acceptance.rs`).
The GTA VI commands are the `gta6_*.rs` files of `crates/tools/or-cli/src/`, one concern a file, reached from
`crates/tools/or-cli/src/rpf/mod.rs` as the `rpf scan-*` verbs, which address a body by the offset a scan found it at;
`rpf list` and `rpf extract` take an RPF9 archive too and answer from the scan. `ttpf` is
`crates/tools/or-cli/src/ttpf.rs` (a pack listed, exported, replaced into, planned and calibrated), `gta6-save`
and `gta6-mission` are `crates/tools/or-cli/src/gta6/save.rs` and `crates/tools/or-cli/src/gta6/mission/mod.rs`, and
`navmesh scan`, `disable` and `delete` take a scanned or loose cell. A command that writes writes a loose
resource or a new pack, never the archive. `crates/tools/or-cli/src/gta6/translate.rs` runs a GTA VI program
through the front end its payload takes, and the app's Shaded calls the same function
([the commands in one table](../features/GTA_VI_Builds.md#commands)).
**or-shader-tool** translates shaders, `.fxc` to a pack of SPIR-V modules, with a
binary of its own. Its `inventory` command counts what an install's shaders are
(the bytecode, shader model, stage, container parts and feature flags of every
DXBC or DXIL container, and the capabilities of any SPIR-V module) from the
bytes alone, so a translator is chosen by measurement; it reads a file, a folder
of loose files or an install, and writes JSON with `--json`. Its `spv-check`
command runs translated SPIR-V through the legalizer (`legalize`), naga's reader
and validator and its MSL writer, and counts how far each module gets. With its `native-front` feature,
`translate-check` runs a whole install through `or-shader-front`, the legalizer and naga
in one command, on every core; with its `device-check` feature, `--device` builds a
pipeline from each module that survives on the machine's own GPU, which runs the platform's
shader compiler. `pass-check` then asks the question a viewer asks: it reads each
effect, translates and builds the programs a pass binds (`passes`, `pass_check`),
and counts a pass as built only when every stage it names is, by stage set and by
technique, and with `--device` builds each pass of a vertex stage and at most a pixel stage as one pipeline and classifies how the pixel inputs meet the vertex outputs (`signature`). `translate-check` also counts each translated module's bindings against its
container's reflection (`bindings`). `bake-pack` (`spirv_pack`) writes the SPIR-V
pack: one legalized module per program a pass runs and a manifest of what each
binds, which pass runs which and the render states each pass sets (types in `or-io`'s `spirv_pack`).
`census` needs no translator: from the effect files it prints what each pass binds and states, every
constant buffer's class and the bytes a draw writes, and with a pack what cannot be built
([the census](../direction/Shader_Pipeline_Design.md#what-the-effects-state)). With its
`render-drawable` feature, `render-drawable` draws one drawable of a file or an install
with a pack into a PNG, taking the scene from `or-cli`'s `export_scene` and the textures
from the `.ytd` beside it, and `render-census` counts how much of an install's
drawables a pack draws (`render_drawable`). `pack_protocol` is what `bake-pack --progress`
says on stdout, one JSON event a line, that the app's `src/state/game_pack/mod.rs` reads.

**or-shader-front** turns a DXBC container into a SPIR-V module with the vendored
dxbc-spirv translator (`crates/tools/or-shader-front/vendor/dxbc-spirv`, MIT),
one call per shader through a thin C shim, with the options naga needs set in
the shim. The C++ is compiled by the crate's build script, with the `cc` crate and
no CMake or Meson, only under its `native` feature, which is off by default: a
build without it has no C++ and every call says so. `BindingLayout` (always
compiled) says where each register binds, and the shim places it. `or-shader-tool`
turns `native` on behind its `native-front` feature, so the editor's own build holds
no C++.

**or-loader** implements the OpenRage Mod Standard (`openrage-mod/1`, [Mod_Standard.md](Mod_Standard.md)) and its runtime mod loader ([Mod_Loader_Architecture.md](../direction/Mod_Loader_Architecture.md)). `crates/tools/or-loader/src/core/` is pure cross-platform Rust with no OS dependencies (manifest parsing with legacy `openrage-gta6-mod` and LML `install.xml` fallback, target gating, Kahn topological load-order resolution, indexed O(1) VFS over `data/`, `stream/`, and `files/`, Scaleform `.gfx`/`.swf` validation and PS5-to-Xbox symbol rewriting, root-preserving path rewriting, and `oml-report.json`). `crates/tools/or-loader/src/win/` holds the Windows `or_loader.dll` runtime hooks (`fiPackfile` vtable with `Size64` and `GetFileSize`, Scaleform `URLBuilder::BuildURL` vtable, and build-independent Win32/DirectStorage PE32+ IAT + COM hooks). `crates/tools/or-loader/src/main.rs` builds `openrage-loader`, providing cross-platform `check <game-dir>` validation on every OS and suspended DLL injection (`--game`, `--engine`) on Windows.

**xtask** is the repository's own tasks, run as `cargo xtask <task>` (an alias
in `.cargo/config.toml`): the chunked formatter, the encoding and provenance
lints, the pre-commit hook and its installer, the test tiers' environment and
skip ledger, the baseline recorder, the format scaffold, `lane-new`, the janitor and `dist`, the
packager. It
replaces the PowerShell scripts so one implementation runs on every OS, depends
on no workspace crate because the hook runs its binary, and is depended on by
nothing.

## The resource machinery

What a decompressed resource is read and laid out through, under the owned
values and the canonical writer.

- `DatResource` (`crates/io/or-io/src/container/paging/resource.rs`) is a
  decompressed payload with pointer resolution, read as bytes; `PgRscBuilder`
  lays one out.
- System memory is addressed from `0x50000000` and graphics memory from
  `0x60000000` (`crates/io/or-io/src/constants.rs`). `Error`
  (`crates/io/or-io/src/error.rs`) is this machinery's error.
- ⚠ `ErrorMode::Lenient`, the default, succeeds with less than the file holds:
  a dictionary skips an entry it cannot read. A read path with no compiled
  fallback reads `Strict`.

## The app

`src/main.rs` runs `app::run()`, or the headless self-check with
`--self-check`; `src/app/` drives the editor and the settings window over one
`SharedGpu`, `src/render/` bridges the scene to `or-renderer` (and `src/render/game_scene/mod.rs` makes the open drawable the surfaces Shaded mode draws, and `src/render/dressed.rs` holds what the Wardrobe hands the viewport to draw for a ped that is no document, and `src/render/gta6_meshlets.rs` finds what the active GTA VI document shows for the renderer's `gta6` to make into surfaces),
`src/platform/` holds file dialogs, drag and drop, file associations, the
Recycle Bin, the clipboard's file list and the probe for the libraries the app
loads on Linux,
`src/video/mod.rs` previews a `.bik` and plays its sound, Bink 1 and Bink 2 alike, through
`or-media`'s own decoders, `src/video/bink.rs` reads a movie's header and holds the install's
DLL that the Windows test comparing the Bink 2 decoder to it loads, and
`src/audio/mod.rs` plays, through `rodio` on every platform, exports and replaces an
`.awc`'s streams, decoding them through `or-media` and re-encoding a
WAV into each stream's own codec, PCM16, ADPCM or MP3, through
`AwcFile::with_stream_replaced`, which also rebuilds a multi-channel stream's
shared blocks.

⚠ A call that reaches past the app, a file dialog, the clipboard, the file
manager, the Recycle Bin or the registry, goes through `src/platform/`, which
hands it to a stand-in that logs what it was asked in a test build and in a
self-check (`stand_in_for_the_desktop`); one made anywhere else reaches the
owner's desktop from a `just shots` click, and
`nothing_outside_the_platform_layer_reaches_past_the_app` refuses the ones it
knows.

### Where the app's behaviour lives

`AppState`'s methods are split across `src/state/` by concern, each module with
its own `impl AppState`. The struct is deliberately flat: its fields are mostly
handles to types with their own modules, and nesting them would make borrows
harder in an immediate-mode UI (`the_shell_is_flat_rather_than_deep`).

| Module | Owns |
|---|---|
| `mod.rs` | construction, the document list, the per-frame tick, dirty tracking |
| `file_io.rs` | opening and saving, on worker threads |
| `closing.rs` | closing documents, a new session, opening a project and exiting, each asking before it drops unsaved work |
| `reload_open_file.rs` | a recook, or an answer to the changed-on-disk question, reading again every tab open on a file: in place, dropping the steps that hold its old contents and the previews drawn from it |
| `pending_prompts.rs` | the edit gate's verdict, and the prompts a write into an install or the open of an Enhanced file waits on |
| `tabs.rs` | the tab strip's bookkeeping: which document has a tab and its name, the preview tab a single click in Files opens, the order tabs were used in for `Ctrl+Tab`, and the closed tabs `Ctrl+Shift+T` reopens |
| `document_io.rs` | bytes to payload and back as free functions, because the parse runs on a worker and must not touch app state |
| `payload_handlers.rs` | one `PayloadHandler` per resource format: parse, serialize, a blank document |
| `kinds.rs` | one `KindInfo` row per `DocumentKind`: noun, tooltip, glyph, colour, default workspace |
| `capabilities.rs` | what the editor can do with a kind (below) |
| `pack_edit.rs` | editing a described scalar in a document's bytes |
| `plugins.rs` | the embedded plugin host: the plugins directory, consent kept in the preferences, the edit mode as the write gate, and every refusal kept to show; its child `surface` holds the plugins that stay loaded: what each registered, the frames it describes, the settings kept in the preferences, the overlay it draws over the open document and the clicks it takes |
| `selection.rs` | the focused row every single-row reader sees, and the rows a multi-select adds |
| `edit_history.rs`, `undo.rs`, `meta_edit.rs`, `rpf_undo.rs` | each document's own history of edits and where its file stands in it, undo and redo through it, and a metadata edit and an archive session's edit as a step holds them. An edit records its step through `AppState::record`; `Document::mark_edited` stands for an edit no step holds, and empties the history |
| `bone_numbers.rs` | a bone's name, position, rotation and scale as one edit of its skeleton: the bone a selection names, the rotation's Euler order, and the step it records, which swaps the whole skeleton, and each skeleton of a fragment equal to it, in one step |
| `animation_session.rs`, `preview_scene.rs`, `viewport_camera.rs` | clip preview, what the viewport shows, one camera per open document |
| `rpf_session.rs`, `rpf_tree.rs`, `extract_job.rs`, `extract_planning.rs` | an archive's tree, lazy extraction, edits, extraction to disk, opening what an extraction names on workers |
| `clipboard/` | copy, cut and paste: rows held as the files a paste and Explorer read, a field of the inspector's grid whole, and records of a metadata array |
| `jobs.rs` | every background job in one list, read from its own controller each frame: what it is doing, its progress, its Cancel and what it left; and the files the jobs read, which a save, a delete, a move or a rename on disk and a defragment ask about first |
| `workbench/` | the open project as the Project workspace shows it: a worker's scan of its files and `.src` folders and the plan of each build (`scan.rs`), a saved source recooked into the shadow folder by a watcher and a worker (`cook.rs`), game files imported into the project on a worker with the report they leave and Undo import (`imports.rs`), builds as a job (`builds.rs`, which reads a clothing pack's build back against the pack, and `build_cooker.rs`, which says what each `.src` folder cooks to), the problems (`findings.rs`, the clothing engine's among them with the fix and the waiver each offers), the project's commands (`commands.rs`), the edits the Builds window makes to the builds and the locks of its matrix (`build_edits.rs`), how Locate asks for a folder or a file and a copy of a source is given an id (`members.rs`), the steps every change to the project is, kept beside it for Undo, Redo and a rollback (`project_history.rs`), the picture the quick look draws, read on a worker (`glance.rs`), the one rule and the plurals every count is said by, the one count of errors and warnings and the one name of a content and of a build (`tally.rs`), linked content (`links.rs`), the strip of workspace buttons (`strip.rs`), the Weapons screen's packs, selection and edits, each a step of its own Undo (`weapons.rs`), and the assembled weapon's scene, read on a worker (`weapons_scene.rs`), the Particle screen's packs and the effect it shows, with the commands that give a project particles and add files to them (`particles.rs`), the Wardrobe's packs, selection and the worker that runs its edits one after the other (`wardrobe.rs`), the edits that are each a step of Undo (`edits.rs`), the garments picked in the list and what the keys do with them (`wardrobe_select.rs`), what makes them recoverable (Redo, the one Undo of the Wardrobe workspace, the lock on a pack another window edits, the card of a pack that does not read, the versions of a pack: `wardrobe_recovery.rs`), Fix all safe, the repair of a model and the texture optimiser (`wardrobe_fix.rs`), the maps, the budget plan with its pictures, the completion of materials and the folders bound to slots with the watcher that puts a saved picture in (`wardrobe_textures.rs`) and the sentences of a drop and of what an edit moved (`wardrobe_words.rs`), the dressed ped it shows, whose files are read on a worker (`dressed.rs` and `dressed/read.rs`) and whose scene the viewport draws, with the way it is seen (`dressed/view.rs`), the key light it is seen in (`dressed/light.rs`), a prop carried to the bone of its anchor and skinned to it (`dressed/props.rs`), the clip it plays on the skeleton of the install (`dressed/motion.rs` and `dressed/clips.rs`), each garment alone for a picture (`dressed/alone.rs`) and the catalogue of pictures a worker draws of the pack (`dressed/catalogue.rs`), and the watch on the folders of those packs that asks for a rescan when a file changes, in place of the clock (`watch.rs`) |
| `front_door/` | what a launch opens and how a project is begun: the start page raised over the shell, the recent projects as cards read on a worker (`cards.rs`), the New project dialog's templates and the one plan its tree and its write follow (`new_project.rs`), the offer to make an opened folder a project and the preview of what the folder holds, read on a worker (`adopt.rs`), the template files the dialog lists, the project made on a worker while the dialog waits (`mod.rs`), the count and the plural a sentence of another crate is read with (`words.rs`), and the question a second project asks while one is open |
| `compare/` | a file compared with another, or one in the mods overlay with the game's own copy: read and lined up on a worker, and opened as a document of its own |
| `mod_manager.rs` | the active install's mods, the load order saved for it, the winner of two mods writing one path, and moving a mod between `mods` and `mods_` once the edit gate permits and the user answers |
| `install_lifecycle.rs`, `game_discovery.rs` | choosing a game and finding installs |
| `explorer.rs`, `navigation.rs` | archive-tree sorting, favourites, back and forward, and the walk that opens the archives on a path before revealing, opening or extracting what it names |
| `gta_vi.rs`, `rpf9_scan.rs`, `rpf9_list.rs`, `rpf9_kept.rs`, `gta6_install_scan.rs` | a GTA VI archive opened as what a scan finds, a slice at a time on a worker; which rows of the list show and which an extraction takes; a whole scan kept in the configuration folder; every archive of a folder scanned as one job |
| `ttpf_document.rs`, `ttpf_reshape.rs`, `gta6_bcpack_calibration.rs`, `gta6_texture_index.rs`, `gta6_dictionary_index.rs` | a texture pack as a document, a texture reshaped, the coder's tables fitted as a job, and the packs and dictionaries indexed by texture key so a drawable's key opens what holds it |
| `gta6_names.rs`, `gta6_install_harvest.rs`, `gta6_texture_naming.rs`, `gta6_texture_names_file.rs` | the harvested vocabulary served to every view, the harvest of an install as a job, the naming rules run on a worker, and a file of names the user picks |
| `gta6_resource.rs`, `gta6_resource_save.rs`, `gta6_edit.rs` and the other GTA VI edit modules beside them | a scanned body's facts, its edits as steps of undo, and its save as a loose resource through the `edited_sections` cell |
| `gta6_map.rs`, `gta6_map_edit.rs`, `gta6_map_links.rs`, `gta6_world.rs`, `gta6_world_fill.rs` | a scanned map on the Map screen, its entities edited, its links, and the lights, lane graph and other maps of an archive kept for the overlay |
| `gta6_shaders.rs`, `gta6_effects.rs` | the effect containers read and the programs a drawable's effects run translated on a worker, once a session, into a pack held in memory |
| `gta6_dialogue.rs`, `gta6_text.rs`, `gta6_audio_links.rs` | dialogue lines, radio and texts indexed from the open scans; a text table edited and saved; what audio game data links to |
| `file_index.rs`, `vfs_session.rs` | every file of the install and of each folder and archive open in Files, nested archives included, walked off the UI thread: what Go to File and the search of every archive read. Each file keeps its size, its kind and its GTA VI table's name hash, no body; a folder's index is kept under the configuration folder between runs and an archive is read again only when its size or table hash changed; a query is words of the path and `kind:`, `ext:`, `hash:`, `in:`, `size:>N` and `size:<N` |

### The layers of a GTA V world

`crates/domain/or-world-gta5/src/streaming/layers/mod.rs` answers `WorldInstall::layers` for a GTA V install
([R70f](../direction/Roadmap.md#r70f-layers-of-what-the-game-hides); what a person sees is in
[GTA_V_World_Viewer.md](../features/GTA_V_World_Viewer.md#layers)). Its `kinds` are the ten layers
and `presets` the three sets.

- **Which file is opened.** A bound by the box its header states, through the world index, and
  never one only an interior carries; a map by its streaming extents, for occluders and far
  lights only where its content flags state them; a path region and a navmesh by the cell their
  file's name gives (`cell_of_path_region`, `cell_of_navmesh`), listed once through
  `world_index::winning_files`, which walks every archive's entries and opens none. The boxes of
  the maps come from the index alone.
- **What is kept.** `layers/read.rs` keeps of a file the few numbers its items are drawn by. The
  opened world holds them under the file and its archive within `KEPT_BYTES`, 256 MiB, and sheds
  the file asked for longest ago, never one of the question in hand
  (`what_is_kept_is_shed_oldest_first_down_to_its_bound_and_never_of_the_question_in_hand`), so a
  question asked again opens nothing. An occlude model is named by its place in its map, and one
  whose bytes are no mesh is counted as lost, so that a model after it keeps its address
  (`the_occluders_are_the_boxes_and_the_triangles_their_map_states`).
- **What holds it.** The install built by hand has an item or two of each layer by its yard
  (`crates/domain/or-world-gta5/src/test_fixtures/hand_built/layers.rs`); the kit's rule of the layers runs
  over it in `crates/domain/or-world-registry/tests/gta5_passes_the_kit.rs`, and
  `crates/domain/or-world-gta5/tests/the_layers_of_a_mount.rs` holds each layer's item to where
  its file puts it, inside the radius and not outside.
- **Measured** by `the_layers_of_a_real_install_at_three_places` (slow tier, 2026-11-30) at a
  city crossroads, in open country and at the coast, each asked 2 m over its ground, on Legacy
  and on Enhanced. Every road node given lies in the cell its region's name states (2,993 of
  2,993 on Legacy, 2,634 of 2,634 on Enhanced) and every navmesh corner in its mesh's (26,772 of
  26,772 on both); 176 of the 184 vehicle nodes within 100 m have ground within a metre, and the
  other 8 stand over no static bound; of the 1,315 navmesh polygons within 30 m, 1,053 stand over
  a static bound and 1,039 of those have it within a metre of their middle, which holds a corner's
  height; of the maps within 300 m, the 46 that hold occluders and the 118 that state where far
  lights stand all state the flag the layer asks by. At the crossroads on Legacy the collision
  within 40 m is 3,782 pieces of 9 files, the road nodes within 300 m are 2,354 and their links
  4,744, the far lights within 1,000 m 13,185 of 81 maps, and the parked vehicles within 150 m
  100, for which 428 maps were opened. A second question opens no file and takes under 6 ms for
  every layer. A first question took from under a millisecond (the map boxes) to 15 s on Legacy
  and 1.6 s on Enhanced (the time cycle zones in open country, about 140 maps); the first question
  of the roads, which lists every archive, took 2.5 s on Legacy and 4.0 s on Enhanced. ⚠ Both
  runs were taken with a load average near 100 from other builds on the machine. 37 navmeshes of
  each
  install state no cell in their name and are not opened.
- **The screen.** `src/state/world_session/layers.rs` holds what is shown, asks on a thread made
  when a layer is first switched on, and keeps the last answer (`Layers`), less a layer since
  switched off, which leaves the picture at once and not with the next answer
  (`a_layer_switched_off_leaves_the_picture_at_once_and_the_rest_is_not_asked_again`);
  `src/ui/panels/world_viewer/layers.rs` is the section, the painting over the frame, the legend
  and the pick in pixels (`src/state/tests/the_world_screen_shows_layers.rs`).
- **The verb.** `openrage-cli world layers <install> --at <x,y,z> [--radius <m>] [--layers
  <word>,...] [--json]` answers through the registry for any title that states layers
  (`the_layers_a_world_states_are_said_within_a_radius_as_lines_and_as_json`), and reads the place
  and the radius before it opens the world
  (`where_the_layers_are_asked_is_read_before_a_world_is_opened_and_a_wrong_one_is_refused`).

### The world session

The World screen reads one world through a seam of the app's own, `src/state/world_session/mod.rs`
([R71c](../direction/Roadmap.md#r71c-one-world-session-one-frame-host-and-panels-by-capability),
[R71e](../direction/Roadmap.md#r71e-the-gta-v-world-drawn-in-the-fallback-pass)). `AppState`
holds it as `world`, and `world_session::wanted` says whose world that is: the active game's where
a title opens a world of it, else the first GTA VI build's with a folder set. A session is keyed
by game, install and the options chosen at open (`WorldKey`); another key drops the session held
and opens the next.

| Module | What it holds |
|---|---|
| `src/state/world_session/mod.rs` | `WorldSession`, what the screen and the panel ask (where it stands, its capabilities, its title's options, its camera and hour, what is waited for, what could not be read with its reason), and `WorldFeed`, what the bridge takes and tells back: the last selection, models and textures as plain data, the look's frame values, where a model stands on the device |
| `src/state/world_session/driven/mod.rs` | `DrivenSession`: a title of `or_world_registry` opens the install, the core's `Driver` streams and selects on the session's thread, and maps, models and textures are read in three of the core's `Pool`s; an interior is read on that thread. Nothing is read on the thread that draws |
| `src/state/world_session/mesh.rs` | a core `Model`, the game's vertex bytes with their layout, handed on as they are with the maps each mesh's shader binds (`arrived`), its positions alone decoded on a reader to the `Shape` a pick tests |
| `src/state/world_session/gta6.rs` | `Gta6Session`, a shell over GTA VI's viewer that hands the bridge no feed, answers a click on a thread of its own, draws a map as its document's tree places it (`lay_document`) and states `Capability::Pick` and `Capability::Edits` |
| `src/state/gta6/world/gta6_world_edit.rs` | the World screen's edits of a GTA VI build: `edit_gta6_world_selection` stands, turns or scales the entity picked in the document of its map, opened behind the screen, as one step of that document; `world_follows_the_documents` lays each such map over the world by its document's revision; `world_edited_document` is the document the screen's Undo steps |
| `src/state/gta6/world/gta6_map/world_delete.rs` | an entity taken out from the World screen, a submodule of `gta6_map`: `delete_gta6_world_selection` asks the session which maps the removal renumbers (`WorldSession::renumbered_with`, from the index's parent names), reads those no document holds on a worker (`WorldRemoval`, a job the list shows and stops), and `poll_world_removal` makes `or_world_gta6::edit::entities`' removal a step of each document, kept as one group (`MapsWork::world_groups`) that `world_step_follows` steps together from `AppState::step` |
| `src/state/gta6/world/gta6_world_fits.rs` | whether the map document the World screen last changed still fits its archive: `world_fit_is_asked` plans its save on a worker with `AppState::archive_copy_plan`, the plan File ▸ Save into a copy of the archive… makes, writing nothing; `world_fit` gives the `Fit` of the document's revision and asks again where it changed |
| `src/ui/panels/world_viewer/keys.rs` | the keys of a World view, shared by GTA V's and GTA VI's: `holds_keys` (a field that holds the keyboard takes its keys), `fly`, `world_command`, `edit_key` and `run`, which runs Undo, Redo and Delete for a view that holds the keyboard and the view's own command |
| `src/render/viewport/world_plain.rs` | the bridge's path for a feed: each mesh in the renderer's store as its file lays it, one material a colour map and bucket, every other map a material binds brought to the device where the budgets say so, instances culled by their spheres and laid a run a model and level, drawn in the plain mode chosen for the world under the viewport's own lights and background |
| `src/render/viewport/world_host.rs` | what that path and GTA VI's bridge both call ([the store](#what-the-store-holds-and-what-it-measured)): the budgets, a mesh of the store as the renderer draws it, a material made again, a frame's draws handed over, and the overlay's draws of what is picked (`marks`) |
| `src/ui/panels/world_viewer/plain.rs` | the view and the panel of a fed world; `sections` lists what it shows from the capabilities, the options and where the world stands, and the Selection section holds the fields that move what is picked and the button that deletes it where the world states an edit store |
| `src/ui/panels/world_viewer/shaded.rs` | the panel's Shaded section of a fed world: what the frame of the game's own shaders drew by each material's own effect, by the default effect and not at all, the switch that marks those, and what is not fed yet; or why the frame is Material |
| `src/state/workbench/world_edit.rs` | the World screen's edits: `move_world_selection`, `turn_world_selection` and `delete_world_selection` apply an envelope of GTA V's store over the session the Map workspace holds the project's maps in, keep the step in that workspace's Undo, record an import as a step of History, and hand the changed bodies to the world session |
| `src/state/workbench/world_tool.rs` | the World screen's manipulator: `WorldTool` (the tool, the handle under the pointer and the drag under way), `world_gizmo`, and a drag as `world_drag_begins`, `world_drag_moves`, `world_drag_ends` and `world_drag_given_up` |
| `src/state/workbench/world_add.rs` | adding and copying on the World screen: `WorldAdd` (the Add field's text, the model chosen and the add that waits for its place), `world_add_suggestions` over `or_world_gta5::find::models_typed`, `add_world_object`, `world_add_settles` and `duplicate_world_selection`, each an envelope of `store::ADD` into the map `store::added_map` gives |
| `src/ui/panels/world_viewer/change.rs` | the fields of the Selection section that change what is picked: the tool, the position, the turn, the scale and the deletion; several fields typed before one Enter are one change of each part typed (`TypedPose`), which `src/state/workbench/world_edit.rs` applies part by part and joins into one step |
| `src/ui/panels/world_viewer/add.rs` | the Add row of the Selection section: the field, the models listed under it with the arrows' choice, Duplicate, and the note of what a build ships |
| `src/ui/panels/world_viewer/gizmo.rs` | the manipulator in the World view: the pointer handed to the tool, the handles painted over the frame, and the row of tools with the keys they are on |
| `src/ui/commands/world.rs` | the commands the World view reads while it takes the keys (`Place::World`): the three tools by where a key sits, the copy and letting the selection go; Edit ▸ Delete reaches the selection as `Target::WorldObject`; GTA VI's view reads the tools and letting go too |
| `src/state/world_session/driven/building.rs` | `Building`: one build a kept index file, so a session opened on a file another still reads into waits for it; `src/state/world_session/driven/counted.rs` stops reading archives once its session is let go |
| `src/state/world_session/driven/opening.rs` | how a session's thread opens its world and takes its index from the kept file, why it did not as the core's sentence with what the error names, and `Refusals`, what the thread counts as unread |
| `src/self_check/shots/world_fed.rs` | the `world` steps over a fed world, and its dump |

- **The pick and the selection.** `WorldSession::click` asks what stands along a ray and returns
  at once; the session's thread tests it against the selection of its turn, each model by the
  `Shape` kept from when it arrived while the device holds it, and a later poll takes the answer
  as `Picking`: nothing, what was picked (the core's `Picked`), or why the click met nothing.
  The core's pick is held by `a_ray_through_a_gap_between_two_meshes_of_a_model_meets_what_stands_behind`
  and `what_a_pick_met_is_named_by_an_address_the_title_reads_back_to_it`, GTA V's address by
  `a_node_is_named_by_the_path_of_its_map_file_its_place_and_its_guid_there`, and the session's
  answer by `a_click_is_answered_on_the_sessions_thread_with_the_entity_that_stands_under_it`.
  `clear_pick` lets go at once, and a click not yet answered with it; an answer of a click the
  frames asked past or let go while its turn ran is dropped
  (`an_answer_of_a_click_a_frame_asked_past_or_let_go_is_not_handed_to_the_frames`). The view makes the ray with
  `world_session::ray_through` from a click that was no drag, and Escape over the view lets go,
  but never the Escape that leaves a clean frame
  (`a_click_in_the_view_selects_what_stands_at_that_pixel_and_escape_lets_it_go`). The panel's
  Selection section is `selection_lines` with three buttons, shown where the world states
  `Capability::Pick`. The bridge marks the picked node, asked of the feed as `picked_node`, by the
  renderer's overlay (`marks`, `set_world_picked`, in the tint `PICK_TINT`), and with it every
  instance of its model laid exactly where it stands: `Picked::twins` names those, the panel says each, and which of two such
  the device shows is only the order they are drawn in. ⚠ A model the device let go is not drawn and
  is not met. ⚠ The position is copied through GTA V's script forms whatever the title: a title
  with script forms of its own would need a slot for them.
- **GTA VI's edits.** The session states `Capability::Edits` in the app's shell too, and
  the edit goes through the tools GTA V's selection has: `selection` and `change` of the shared
  panel files draw Move, Turn, Scale and Delete in GTA VI's panel
  (`selection_drawn` with `Edits`), `world_viewer::change::done` applies what either panel asked,
  and `world_viewer::gizmo` drives and paints the manipulator over GTA VI's view. What is
  GTA V's alone is behind `AppState::world_is_of_documents`: `world_edit_refused` asks for no
  project, `edit_world_selection` hands the change to `src/state/gta6/world/gta6_world_edit.rs`, and the
  tool's target takes GTA VI's address as it is.
  - *Placement.* The adapter's pure placement, `crates/domain/or-world-gta6/src/edit/mod.rs`
    (`placing`, `set`, `place`, `over`, with the extents of
    `crates/domain/or-world-gta6/src/edit/extents.rs`), which the Map screen's move and retype call
    through `place_map_entity` and `set_map_entity`: the document's tree takes the values and the
    undo is the values it held.
  - *Removal.* `crates/domain/or-world-gta6/src/edit/entities/mod.rs` is the edit of a map's entities
    over the sections of its body and of the maps that name it (`gta6_entity_edit`), moved from
    `or-cli`, which re-exports it for `rpf map-entity` and the Map screen; its hand-built bodies
    are `entities::made_up`, behind the `made-up` feature. The World screen finds the maps to
    renumber through the index (`MapRow`'s run of parent names, `WorldIndex::parents_of`):
    `Gta6Session::renumbered_with` gives the rows that state the entity's map and the row its
    parent names, as document paths. ⚠ The index states the build as indexed, so
    `src/state/gta6/world/gta6_map/world_delete.rs` also reads the links of each open map document.
  - *What the world draws.* `crates/domain/or-world-gta6/src/stream/laid.rs`: `World::lay` holds
    a map in `Laid`, which the streamer's readers and `Bodies::read` read before the archive, and
    `Streamer::relay` reads a loaded map again on the streamer's thread and swaps its nodes in the
    same turn, so the far model never stands in. `Gta6Session::lay_document` takes a `LaidTree`:
    the body the document writes back, read by `or_io::gta6::map::stream::open` with its sections
    for its interiors, which holds an entity taken out and an index another map's removal lowered;
    where a document writes none, `edit::over` of its tree on the archive's body. It says what is
    picked again (`stream::pick::restated`). The session lays every document again over a world
    started in the place of the one it laid them over, which `Laid::is` tells apart, and lays
    nothing while there is none; a document is named beside its revision.
  - *What takes no edit.* A click's thread states what it met (`stream::pick::Kind` in `Found`),
    so `picked_takes_edits` of the seam refuses an instance of a list and what an interior draws
    by a sentence, with nothing read: `world_edit_refused` says it, the tool has no target, and
    `selection_drawn` draws no tool, field or Delete.
  - *A drag.* `shift_picked` keeps the shift with the rows the drag began over
    (`Viewer::picked_shift`); the bridge lays the instances placed by those rows through it
    (`Layout::shifted`, `plain::shifted_rows`), and lays out again at each step. After the release
    the session stays `pick_pending` while the selection drawn still holds those rows, so the
    manipulator ends the shift only once the map was read again.
  - *Whether it fits.* `src/state/gta6/world/gta6_world_fits.rs`, above.

  ⚠ The body of a map is read and written back on the UI thread at each change. ⚠ An instance a
  drag moves is culled where it stood. Held by
  `a_placement_stands_the_entity_grows_the_extents_and_its_undo_gives_the_tree_back`,
  `a_placement_refused_changes_nothing_of_the_tree`,
  `a_map_an_edit_holds_is_drawn_and_named_as_the_edit_stands_it_and_as_its_archive_has_it_once_let_go`,
  `a_map_laid_again_while_a_reader_held_its_body_is_taken_in_as_it_is_laid_now`,
  `what_a_click_selected_is_moved_in_its_maps_document_drawn_where_it_was_moved_and_put_back_by_undo`,
  `an_entity_taken_out_from_the_world_screen_renumbers_each_map_that_names_its_map_as_one_step_of_undo`,
  `a_drag_of_a_handle_draws_the_picked_entity_under_the_pointer_and_is_one_step_at_release`,
  `a_handle_dragged_with_the_pointer_over_gta_vis_view_draws_the_entity_under_it_and_is_one_step_at_release`,
  `what_a_drag_moves_is_laid_through_its_shift_with_its_sphere_and_nothing_else_moves`,
  `a_removal_one_of_its_maps_cannot_take_is_made_in_none_of_them`,
  `what_is_selected_is_changed_and_taken_out_only_where_its_maps_document_holds_it_at_its_place`,
  `a_changed_map_whose_save_cannot_be_planned_says_so_and_not_that_nothing_is_to_save`,
  `a_change_of_a_map_whose_document_writes_back_as_no_body_is_refused_when_it_is_asked_for`
  and
  `no_tool_field_or_delete_is_offered_where_what_is_picked_has_no_record_and_the_section_says_why`.
- **GTA VI's pick.** GTA VI's world has no title behind the contract, so its session states
  `Capability::Pick` itself (`gta6::CAPS`) and answers a click without a `Driver`. The viewer
  keeps, for each model the device holds, the `Shape` its reader built with the model
  (`CpuModel::shape`, `Viewer::hold_shape`, dropped when the bridge says the model left), and
  `Viewer::pick_standing` hands a click the last selection, those shapes, which models are ready
  and the maps' bodies. `Gta6Session::click` starts a thread on that and returns; the thread runs
  `stream::pick::pick` of `crates/domain/or-world-gta6/src/stream/pick/mod.rs`, which lays the
  selection out as the core's columns (`columns`: an instance of a chunk a swap gates is met on
  its side of the swap alone, and one that only casts a shadow never), calls the core's `pick`,
  and names what was met from its map's body read again (`Bodies`): the node's place is
  `Instance::node`, which the streamer now states for every instance it lays. `poll` takes the
  answer as the same `Picking`, and tells the viewer what to tint (`Viewer::picked`, a `Tinted`):
  the bridge asks the layout which of the instances it laid are those (`Layout::picked`,
  `picked_laid`), hands their meshes to the renderer's overlay (`set_world_picked`), and lays the
  frame out again when the pick changes. The overlay draws them again after the world in the flat
  tint `PICK_TINT`, tested against the frame's depth, so no surface's shading knows of a pick and
  an instance keeps its own tint and fade. The address is the archive, the offset of the
  map's body and the place, the words `rpf map-entity` takes, the archive between quotes where
  its path holds a space
  (`an_archive_whose_path_holds_a_space_is_one_word_of_the_address`). ⚠ Each click's thread
  leaves its answer in one place: an earlier click's thread that ends after a later one's does
  not replace that answer, or the later click would wait for ever
  (`the_answer_of_an_earlier_click_that_ends_last_does_not_take_the_place_of_a_later_clicks`).
  `WorldSession::picked_document`
  names the body as the Map screen opens it, and `open_world_selection_on_the_map` opens it and
  selects the place once the map is shown; a body that never opens is let go
  (`what_another_screen_asked_for_is_selected_once_its_map_is_shown_and_let_go_where_it_never_opens`). GTA VI's panel draws the section of
  `world_viewer::plain` through `src/ui/panels/world_viewer/selection.rs`: `selection_drawn`
  draws it, with the button that opens the Map screen where the session names a document, and
  `selection_done` does what it asked once the panel no longer holds the viewer. Held by
  `a_ray_meets_the_entity_it_points_at_which_is_named_by_its_archive_its_body_and_its_place`,
  `a_model_the_device_does_not_hold_is_not_met_and_what_stands_behind_it_is`,
  `what_an_interior_draws_selects_the_entity_that_places_it_whole_and_a_far_model_is_named`,
  `an_instance_a_frame_does_not_draw_is_not_met`,
  `what_another_node_places_exactly_where_the_picked_stands_is_named_as_its_twin`,
  `a_click_at_a_pixel_selects_the_entity_that_stands_there_and_a_click_on_the_sky_lets_go` (a
  session over a viewer of its own, on a world `World::of_maps` holds by hand),
  `what_a_person_picked_is_laid_as_picked_and_nothing_else_is_laid_otherwise_than_before` and, on
  a device,
  `what_is_picked_is_marked_over_the_frame_in_the_overlays_tint_and_what_hides_it_hides_its_mark`.
  ⚠ The shapes are a second copy of the positions and indices of every model on the device; what
  that costs in memory is not measured. ⚠ The view's click, the panel's section and the opening of
  the map's document are drawn by `scripts/shots/gta6_world_pick.shots` on a build, and by no
  test; nor does a test select what an interior draws through the streamer itself.
  Drawn on the GTA VI build of this machine with a baked pack, 2026-11-29: a click on a building
  of the city stop tinted it, 315,457 of the view's 986,508 pixels more than 16 levels from the
  frame before; a click on the sky left 5,632 so, and two runs of the unselected frame differ in
  7,647; the unselected frame of the program before the pick's change differed from the one
  after in 7,791. **Open in the Map screen** showed the entity's map with that entity selected,
  at the position the World panel gave. `the_world_reads_as_its_reference_says` held after the
  change to the digests written before it, 961 of 961 on that build, 2026-11-29.
- **An edit.** `WorldSession::opened` lends the opened world and its index to the thread that
  draws, where the project's store applies; `lay` hands the session's thread the body of each map
  an edit changed, or none for a map the install's body stands for again, and the thread hands
  them to `Driver::want` as an edit session that answers bodies alone (`Laid`), so a changed map
  is never read from the install. `pick_again` says what is picked again once a selection draws
  it, and lets it go where another entity now stands at its place. Every operation the Map
  workspace's session does, an Undo and a Redo among them, is laid over the world
  (`lay_the_map_session_over_the_world`), and on the World screen Edit ▸ Undo, Redo and Save are
  the maps'. ⚠ The view holds the keyboard for the keys that fly, and the window leaves the keys of
  Undo and Redo to whatever holds it, so the view runs them itself while it does
  (`undo_pressed_while_the_view_holds_the_keyboard_takes_the_move_back`). ⚠ A pick said again is
  taken at the start of a turn, with the bodies laid: taken later it would be answered from a
  selection made before the edit reached the forest, which the shots of a real install showed. A world opened over an open project draws that project's maps from its first
  frame (`world_follows_the_project`, over `store::held_bodies`), and what another project laid
  is drawn as the install has it again. Held by `src/state/tests/the_world_screen_edits_a_project.rs`.
  ⚠ Every source of the maps content is read on the frame the world opens.
- **A map of the store's own, an add and a copy.** `lay` takes a `LaidMap`: a body and, for a map
  the index has no row of, the `OwnMap` row the store states, which `Laid` answers the driver as
  `EditSession::own_maps`; a map laid as `None` is stated no more and leaves the forest.
  `WorldSession::probe` asks the session's thread where a ray first meets what the world draws,
  else the ground under a point ahead by the world's own query, else that point, and `probed`
  gives the answer once; `pick_node` selects a node once a selection draws it, which is how an
  added object is selected at the turn its map enters the forest and its model is read. An add
  is therefore two frames or more: `add_world_object` probes through the middle of the view and
  `world_add_settles`, run each frame by the view, applies it when the answer came. ⚠ The names
  the Add field searches are read from the index once a world, every archetype looked up by the
  model file called by it, on the thread that draws. Held by
  `src/state/tests/the_world_screen_adds_and_copies.rs`, each part seen failing: a probe that meets
  nothing drawn, an added node not picked, a copy with no offset, extents not grown by the game's
  boxes, and a world opened over a project that lays none of its own maps. The probe's ground
  and point-ahead answers are held on the fake title
  (`a_probe_that_meets_nothing_drawn_comes_to_the_ground_under_the_point_ahead_else_to_that_point`),
  the Add field's arrows and Enter through real frames
  (`the_arrows_choose_among_the_models_listed_and_enter_adds_the_one_chosen`), and an add that
  waits when its world is let go is let go with it
  (`an_add_that_waits_for_its_place_is_let_go_when_the_world_is`). The copy's key is a command the view reads
  (`the_copy_is_a_command_on_its_key`), and so is the key of Delete while the view holds the keyboard, which the window hands to no command then
  (`the_key_of_delete_pressed_while_the_view_holds_the_keyboard_deletes_what_is_selected`). ⚠ A
  click on Duplicate is drawn through no test. ⚠ An edit that leaves a map the store cannot
  save as a map file is taken back: `store::apply_in` takes its operations back where the
  body of a changed source does not cook, and `apply_in_map_session` takes an Undo or a Redo
  back where `lay_the_map_session_over_the_world` reports such a map (`store::unsaved`), since
  the World screen shows no pack and nothing else tries the save. ⚠ No test reaches either since
  a record built in the project is laid out as declared: the session saves every step but one
  whose inverse needs no proof and the inverse of the step done last, and refuses whole the one
  that does not save
  ([adding and copying a thing](../features/GTA_V_World_Viewer.md#adding-and-copying-a-thing)).
- **The manipulator.** The geometry is the core's `or_world::gizmo`, which the Map screen's scene
  draws with too; the World view paints its lines with egui over the frame's image, so no pass
  of a title lights it. A drag changes nothing but how the frame draws the picked node:
  `WorldSession::shift_picked` hands the session a matrix, `WorldFeed::picked_shift` hands it to
  the bridge, which lays that node, and no twin of it, through it with its sphere
  (`the_picked_node_is_laid_through_the_shift_of_a_drag_and_a_twin_of_it_is_not`). Letting go
  asks `world_edit` for what the handle changed alone: a move, a turn, or a scale, which is
  `first_edit::Change::Scale` through `store::scale_to`. ⚠ The shift stands after the drag until
  the session says its selection again: the changed map enters the forest afresh, and the object
  would be drawn where it stood for the turns between. The view's rectangle is kept in
  `WorldTool::view` for the shots step that pulls a handle. Held, through real frames of the
  view with no window, by `src/state/tests/the_world_screen_has_a_manipulator.rs`.
- **What is still GTA VI's own.** `Gta6Session` answers the seam from the viewer of
  `src/state/gta6/world/gta6_world/worldview/mod.rs`, which is one static; GTA VI's screen, its panel and
  `refresh_world` of the bridge reach that viewer themselves and name its types. The seam is where
  they are to meet the driven path, and nothing of GTA VI's frame goes through it yet.
- **Reasons.** The core's `ModelReader` gained `models_or_why` and `textures_or_why`, which answer
  every ask once, a refusal as `Refused`: a sentence of the catalogs and what the file said. Their
  defaults know only that nothing came; GTA V's adapter answers with `NoModel::said` and
  `NoTexture::said`. A session counts each thing once by its reason, and the panel lists them.
- **Colour space.** No GTA V texture states one, so the bridge reads a map bound as a surface's
  colour as sRGB (`a_colour_map_is_read_as_srgb_wherever_its_format_has_such_a_form`). No normal
  map is bound.
- **Traps.** A model handed to a frame is asked of no reader until the frame tells where it
  stands, and a texture queued for a frame is dropped from that frame's own asks: without either,
  each is read once a frame. A stand-in box is asked of no reader, so an entity with no archetype
  draws nothing; the session counts such instances and the lists no body lays out (`Undrawn`), and
  the panel says how many.
- **Light.** A fed world draws in the plain mode chosen for it, Material at first, and in Shaded by
  the game's own programs where its panel offers it and a pack of them is read
  (`a_fed_frame_is_drawn_in_the_plain_mode_chosen_for_a_world_and_in_shaded_only_where_offered_with_a_pack`); in a plain mode each
  material one colour map, under the key light and over the background the viewport has: the bridge sets
  no light, sky, exposure, water or glow of its own
  (`a_fed_frame_leaves_the_key_light_and_the_background_the_viewport_has`). An instance's tint is
  what its body states (`an_instance_takes_the_colour_its_body_states`).
- **Weather and formats.** A session opens under the first weather its title names and
  `set_weather` changes it
  (`a_map_a_weather_gates_is_in_under_that_weather_and_out_under_the_one_the_world_opens_with`).
  DXT3 goes to the device as BC2, and coverage alone as black under that coverage (`on_device`).
- **The pick, looked at.** On the Legacy install on 2026-11-28, by `scripts/shots/gta5_world_pick.shots`
  at 1600 by 900 with the panel open (shots in scratch, no suite of the tree holds this): a click
  on a far building selected entity 17 of a map file of the heist pack, at its far level, and a
  click on a palm's trunk selected entity 237 of another, each address the path, the place and
  the guid `openrage-cli world find` printed for that model at that place. ⚠ For both, `world find`
  listed a second map file that places the same model at the same position with the same guid,
  the file the heist pack's is a copy of: both streamed then, and the panel named that second
  file as placing it a second time. One copy of a map streams since the same day
  ([what streams](#what-streams-of-a-gta-v-mount)). Of the view's pixels, those that differ from the shot before the
  click by more than 24 of 255 in a channel: 19,107 for the building, and for the palm none while
  the picked node alone was tinted and 3,341 once its twin was tinted with it, the tint then a
  multiplier of the surface's colour and not the overlay.
- **Measured.** On the owner's Mac on 2026-11-28, with the code as this section first described
  it, by a shots script kept in scratch at 1600 by 900 pixels (no suite of the tree holds these
  figures). At a street camera
  of the Legacy install's city the world settled 30 s after its kept index was taken, drew 1,243
  of 4,816 selected instances in 3,419 draws, and held 1,998 models and 1,106 textures in 314 MB
  on the device. A frame of the whole app at rest took 32 ms in one run, 40 ms in another and
  133 ms in a third, the machine shared with other builds at a load average of 30 to 90: none is
  a budget, and the frame's cost is still to be measured on a quiet machine. Over the four Legacy cameras flown in
  turn, 53 of 2,370 textures were not read (36 for a format with no word, DXT3 or A8; 8 that no
  dictionary of their chain holds; 5 whose chain names a dictionary the install lacks; 4 whose
  scope names none) and 2 of 5,243 models (their dictionary holds no drawable of the name). At
  the one Enhanced camera, over the city from height, 29 of 995 textures were not read (21, 6 and
  2 for the first three reasons) and every one of 997 models was. ⚠ Two runs of one camera differ
  by a model or two and a few textures on the device, which nothing explains yet. With DXT3 and
  A8 read (same day, `scripts/shots/gta5_world.shots`, six Legacy cameras flown in turn, kept in
  scratch): the textures refused for their format went from 48 to none, 20 of 2,793 textures
  stayed unread for the other three reasons, the level's water came as 504 sheets, the maps
  loaded at the lake camera stated 510 instance lists that are not laid out, and the selection
  at each camera under the clear day held the same count of instances as before a weather was
  named. Enhanced, the same script and day: 20 of 2,784 textures unread, none for its format,
  and 504 sheets.

### Panels, docks and panel state

Panels are a registry keyed by a string id (`src/ui/panel_registry.rs`), and
`src/ui/panels/registry.rs` registers the built-in dock panels, and a plugin that
stays loaded registers its own as `plugin.<plugin>.<panel>`
(`src/ui/panels/plugin_panel.rs`); settings (its
own window) and the command palette are not dock panels. A large panel is a directory with a thin
`mod.rs`, as `text_editor/` and `meta_editor/` are, and `src/ui/timeline/` is
the format-agnostic timeline both previews use.

- `src/ui/dock_layout.rs` persists a dock arrangement and the workspace on
  screen, which the next start opens in, versioned and flushed on close; a
  saved id no panel provides keeps its tab as a `MissingPanel` placeholder. ⚠ A `PanelId` is `&'static str`, so an id read from a file is
  interned for the life of the process and the file decides how much leaks,
  which is why tabs per workspace are bounded. And a `DockState` not yet laid
  out holds infinite rects, which `serde_json` writes as `null` and then
  refuses, losing every other preference in the file; the geometry is flattened
  on capture and the layout read through a `serde_json::Value`.
- Panel scratch state lives in the `PanelStore` of `crate::ui::panel_state`,
  never in an `AppState` field, so a runtime-registered panel keeps state across
  frames (`a_panel_registered_at_runtime_keeps_state_across_frames`). `get`
  serves a value touched at one point, `take` and `put` state held across a
  long draw; but a taken slot reads as `Default` to anything reached before the
  put-back, which then discards what that code wrote, so a draw that dispatches
  into other modules, as the Files and Outline panels' do, uses `get`
  (`a_taken_slot_reads_as_default_and_the_put_back_wins`).
- **Keys by where they sit, by place and by preset**
  ([R70i](../direction/Roadmap.md#r70i-selecting-and-moving-in-the-world),
  [R70v](../direction/Roadmap.md#r70v-the-keys-settings-and-guide-of-a-mapper)). The binding by
  where a key sits is built, and no tool is on it. A row of the command table says whether its keys
  name a position (`by_position` in `src/ui/commands/table.rs`): such a binding answers the key at
  that place whatever it types, and Shift is part of it, so a digit and Shift with it are two
  bindings (`the_fourth_key_of_the_digit_row_answers_by_its_place_on_a_french_keyboard`,
  `a_digit_with_shift_and_the_digit_alone_are_two_commands_by_position`, on presses built by hand,
  never on a French keyboard in a window), and a panel that reads its own keys reads the place from
  the press egui hands it (`a_panel_reads_a_key_bound_by_position_from_the_place_its_press_states`).
  A hint and Settings name such a key by what it types once a press has shown it, and before that by
  its place on a US keyboard, said as such
  (`a_key_bound_by_position_is_named_by_what_it_types_once_a_press_has_shown_it`,
  `a_hint_reads_a_key_bound_by_position_as_the_keyboard_in_use_types_it`,
  `src/ui/shortcuts/position.rs`), and Settings takes the place of the key pressed for such a
  command (`a_key_captured_for_a_command_bound_by_position_is_the_place_pressed`). No row of the
  table says so yet and no default changed: the tools, their keys and the Map scene's own keys as
  rows of the table come with the screen, and until a row says so no check draws a hint or a row of
  Settings for such a command. ⚠ Two limits stand. egui names a digit of the numeric keypad as the
  digit row's, so the two are one place, and the keypad is only kept from renaming the row
  (`the_numeric_keypad_does_not_rename_a_key_of_the_digit_row`). A conflict is judged on a US
  keyboard, where Shift and the key at a place meet the character that key then types
  (`a_shifted_key_by_position_meets_the_character_a_us_keyboard_types_there`); a keyboard whose key
  at a bound place types another binding's character makes two bindings meet that the check does not
  see. The rest is not built. The Map screen's manipulator, snaps and typed fields work over boxes
  ([built](../direction/Workbench_UX_Design.md#what-the-map-screen-builds)), and no command targets
  a placed thing (`src/ui/commands/target.rs`). Presets of keys and the place of a binding are
  built, ahead of the row they were planned in, because the tools of
  [R70i](../direction/Roadmap.md#r70i-selecting-and-moving-in-the-world) need both. Settings ▸
  Keyboard shortcuts offers a preset (`src/ui/shortcuts/presets.rs`): OpenRage's own, which changes
  no command, and CodeWalker's, which holds only what a command of today's table can take, Ctrl+N
  for New project…; the keys of its tools and of its camera wait for the commands R70i and
  [R70c](../direction/Roadmap.md#r70c-the-gta-v-world-streamed-and-drawn) add. A preset changes the
  commands it names and no other, a key the person chose stays over it and after it, the choice is
  kept in the preferences, and the page says how many commands it changes and how many keep a key of
  the person's
  (`a_preset_changes_the_commands_it_names_and_no_other_and_openrages_own_puts_them_back`,
  `a_key_the_person_chose_stays_under_a_preset_and_after_it`,
  `a_preset_is_picked_from_a_named_control_and_says_how_many_commands_it_changes`). A conflict is
  one key for two commands read in one place: a row of the command table names its place (`Place` in
  `src/ui/commands/table.rs`), two panels share a key, and a command the key dispatcher reads shares
  with none (`two_commands_share_a_key_only_when_the_table_reads_them_in_two_places`,
  `no_two_commands_of_the_table_read_in_one_place_share_a_key`,
  `no_preset_binds_one_key_to_two_commands_of_one_place`, and on the page
  `the_page_gives_a_panels_key_to_another_panels_command_and_refuses_it_to_the_dispatchers`). A key
  that two panels share is refused to a command of the dispatcher with each of the two named, and
  Overwrite unbinds both and says so
  (`the_page_names_every_command_a_key_is_taken_from_and_overwrite_unbinds_each`). Restore all
  defaults is offered under a preset and returns to OpenRage's own
  (`restore_all_defaults_is_offered_under_a_preset_and_returns_to_openrages_own`), and a command set
  by hand to the key its preset gives is the preset's again
  (`a_key_set_to_what_the_preset_gives_is_no_key_of_the_persons_own`). Seen on `just shots` screens,
  not in a window. That presets exist is the default of the plan's ruling on the keys, which the
  entry of 2026-10-03 left to the owner
  ([Project_Context.md](../direction/Project_Context.md#the-ux-reviews-plan-is-the-apps-next-work-2026-10-03)).
  Left: the page of a mapper's settings, the hover of a panel's title, the map rules' sentences in
  the catalogs, the tour, the chapter of the guide and the template. A library crate's sentences are
  English, and `Template::Maps` opens on the Map screen.
- Every command is a row of `COMMANDS` in `src/ui/commands/table.rs` (the checks that enable one are `src/ui/commands/predicates.rs`): its id,
  label, category, default bindings, an enabled-when that says why not, and
  what it runs. A row also says where its keys are read (`Place`: the key
  dispatcher, or the panel that reads them itself under the pointer or with
  focus) and whether they name where a key sits and not the character typed
  (`by_position`). `src/ui/shortcuts/mod.rs` holds a press against the bindings: a
  key the person chose first, then the chosen preset's
  (`src/ui/shortcuts/presets.rs`), then the table's; two commands share a key
  only when both are read by panels, in two places (`taken_by`), and
  `src/ui/shortcuts/position.rs` names a key bound by where it sits by what it
  types once a press has shown it. A command that acts on something (`TargetHandler`) takes a `Target`: what
  a context menu was opened on, else the focused panel's selection
  (`src/ui/commands/target.rs`). The menu bar, the context menus, the command
  palette, Settings ▸ Keyboard shortcuts and the key dispatcher read it, and
  `src/ui/commands/mod.rs` adds what recent files, workspaces, edit modes,
  panels and plugins offer, and the commands of Tools, Help and
  Notifications are `src/ui/commands/tools_and_help.rs`. ⚠ A context menu's command runs once the frame's
  rows are drawn, so it never changes the tree the menu is drawn from.
  ⚠ `prefs.json` keeps a user's binding under the command's id, so an id is
  never renamed.
- Every workspace has one job per region: on the left Files
  (`src/ui/panels/hierarchy/files/mod.rs`, each install, folder and archive open as
  a tree) above the Outline (`src/ui/panels/hierarchy/outline_panel.rs`, the
  active document's own tree), its own centre, and Details on the right: the one panel of what is selected on the screen
  in front, a task screen's row naming what it draws there (`src/ui/task_screens.rs`). A rail at the
  left edge (`src/ui/panels/rail.rs`) runs the commands that lead to Home, Game, Project and
  Automate, and the screens of a project are tabs before its files' (`src/ui/panels/document_tabs.rs`).
  Every tab bar shows its titles, and the focused panel's is in the accent:
  the panel Maximize shows. A click, Back, Forward or a breadcrumb in Files
  makes its document active only where the workspace on screen shows that kind
  (`activate_if_shown`), so moving through Files never switches the workspace;
  a click on a file of a kind the workspace shows opens it in the preview tab,
  except in Browse, whose centre is the Files view
  (`src/ui/panels/hierarchy/files/view.rs`): the folder where the user last went
  in Files (`AppState::files_view_folder`, a file's being its folder), in
  Details or Icons, beside the preview pane. Its pictures, a texture's image and
  a model's render, are read and decoded off the UI thread
  (`src/state/files_view/pictures.rs`), and a model's geometry reaches the
  thumbnail renderer with its request, since no open document holds it.
  ⚠ A panel drawn inside the dock changes a copy of the arrangement that the
  drawn one then replaces, so it shows another panel through
  `WorkspaceDocks::reveal`, which applies once the dock is drawn.
- `Workspace::Project` is the neutral view of an open project and is offered only
  while one is: `commands::workspaces` lists the six workspaces of a window with
  no project, seven with one and eight with one that holds clothing, and the strip draws what fits, then More. Its panels are
  `src/ui/panels/project/` (Project, Assets, Properties, Problems and Build, the buttons of a finding that Problems and Properties share in `fixes.rs`, what the Build tab says of the acceptance sheet in `in_game.rs`, and the Builds window in `builds_editor.rs`) with History
  (the project's events there), Jobs and Log, and each reads what
  `AppState::workbench` holds and never touches the disk. It handles no kind of
  document, so opening an asset moves to the workspace that suits it. The commands are
  `src/ui/commands/project.rs`: the Project menu, Ctrl+B for a build and Ctrl+1 to Ctrl+9 for a
  workspace, in the order of the buttons shown and then the rest. Import game files…, Import folder…, Import into
  Project (a row's menu in Files), a drop on the Project workspace (`DropTarget::Project`, planned in
  `src/state/os_drop.rs`; the dock notes the workspace's area and `src/ui/os_drop.rs` reads it) and Add
  images as a textures source… start `src/state/workbench/imports.rs`,
  a job in the status bar with a count of files, a bar and a Cancel (`or_source::game_import::Watch`) whose report is the window
  `src/ui/panels/import_report.rs`, drawn with the
  other questions; Undo import removes the folders that import made while none was changed. Import built pack… and a drop of a built pack ask `Question::Reopen` (`src/ui/panels/project/reopen_question.rs`) and run `src/state/workbench/reopen.rs`, a job of the same list with a Stop (`JobKind::ProjectReopen`) that ends in the window `src/ui/panels/reopen_report.rs`; it writes a new folder and never the pack, so it has no Undo. ⚠ A project's
  `shown_workspaces` key holds the buttons it pinned, and a build of the editor that does not read it
  carries it.
- The table of task screens is `src/ui/task_screens.rs`: one row (`TaskScreen`) for each screen that belongs to a kind of content, read through `all`, `of_workspace`, `of_kind` and `of_template`. A row holds the workspace and the kind of content, the words of the content and of its count, what Open in answers for other content and for one of its rows, the heading of the empty state and the command that adds the content, the hint of a drop and its command, the commands the Project menu and the Assets landing list, the layout and the panels a saved layout must keep, the template that starts it with the buttons it pins and what its chip on the start page says, the folder at which a data source of the content ships, how a content is counted and how a start page card counts it, and how the screen is made to show a content. The strip, the palette, Content, Open in, the empty state, the start page, the Project menu, the status bar, the saved layouts and the counts read it, and none of them names a kind of content or a task screen. ⚠ A second task screen is a variant of `Workspace` named in `Workspace::ALL`, a row and its panels. `no_site_matches_on_the_kind_of_a_task_screen` fails when a place outside the table matches on the clothing content (the files that read a pack with the Wardrobe's engine are listed with the reason) or on the Wardrobe, `a_second_task_screen_is_one_row` adds a stand-in row for the length of one test, and `the_task_screens_draw_as_they_did_before_the_table` compares the Project and Wardrobe screens with a record of what they drew (`OPENRAGE_RECORD_SCREENS=1` records it again when a change to them is meant).
- `Workspace::Wardrobe` is the first row of that table: the screen of a kind of content, offered only while the project holds clothing; it follows a separator in the strip and takes the last key. Its panels are `src/ui/panels/wardrobe/` (the garments, the header with the filter, whose commands `header::bar` draws in the row of tabs, the chips and the line of figures under the list, and the garment selected; the rows and the slot headings of the list are `rows.rs`, its keys, menus and quick look are `keys.rs`, `menus.rs` and `quick.rs`, and the Garment panel keeps its place form, its tags and group, its texture rows and its problems in `garment/`; the dressed ped is `preview.rs` for the rows, the view and its notes, `wear.rs` for who wears it and which version is shown, `tools.rs`, `parts.rs`, `light.rs` and `views.rs` for how it is drawn and what plays on it, `overlay.rs` for the helpers under the view and what is drawn on it, `tiles.rs` for the strip under it and `kit.rs` for the controls they share); the bottom of the workspace is the Project workspace's Problems, Build, History, Jobs and Log. A drop on the Wardrobe's panel is `DropTarget::Wardrobe` and is Add clothes (`src/state/os_drop.rs`). The commands are `src/ui/commands/wardrobe.rs`, and a toast can carry a button (`ToastAction`), which is how a drop offers Undo.
- `Workspace::Weapons` is the second row of that table: the screen of a kind of content, offered only while the project holds weapons, after the Wardrobe in the strip. Its panels are `src/ui/panels/weapons/` (`list.rs` the weapons grouped and filtered, `weapon.rs` the weapon selected with the rows of its typed info in `fields.rs`, and `preview.rs` the assembled weapon, which the viewport draws through the scene of `src/state/workbench/weapons_scene.rs`); the bottom of the workspace is the Project workspace's. A drop on the list or on the assembled weapon is `DropTarget::Weapons` and is Add weapons (`src/state/os_drop.rs`), the commands are `src/ui/commands/weapons.rs`, and the state, whose edits are each a step of Undo, is `src/state/workbench/weapons.rs`.
- `Workspace::Particle` is the third row of that table, and the first of a workspace that is also the editor of a kind of file (`edits_files`): it is offered with no project, keeps its name and its own saved arrangement, and while a project holds particles it gets a second one, `SavedLayouts::for_a_project`, which is the row's layout and holds the Effects panel (`src/ui/panels/particles/`, the effects of every particle file of the pack by file, with the filter and the two buttons). A click on an effect cooks the source if it is not cooked and opens the cooked file (`show_effect`), and a save of that document goes into the source (`or_source::particles::write_back`). A drop on the Effects panel is `DropTarget::Particles` and is Add particle effects, the commands are `src/ui/commands/particles.rs`, and the state is `src/state/workbench/particles.rs`.
- `Workspace::Map` is the fourth row of that table: the screen of a kind of content, offered only while the project holds maps. Its panels are `src/ui/panels/maps/` (`list.rs` the sources of the set shown with the entities and archetypes under them, `scene.rs` the set as boxes in the viewport with the tools and the manipulator, `plan.rs` the set seen from above, and `entity.rs` the selection, every number a field that takes what is typed). The viewport is not changed to draw it: the scene panel builds the lines of the frame (`src/render/map_overlay.rs`), keeps them in `state.workbench.maps.overlay`, and the viewport's list of lines in front, the one plugins draw through, takes them with `map_overlay::append`, while `step_viewport_camera` hands the Map workspace its own camera, as it does the Wardrobe and the Weapons. A drop on the scene, the plan or the list is `DropTarget::Maps` and is Add map files (`src/state/os_drop.rs`), the commands are `src/ui/commands/maps.rs`, and the state, whose edits are each an operation of `or_maps::operation` and a step of Undo, is `src/state/workbench/maps.rs` (the scan, the scene and the selection), `maps_edit.rs` (the edits, the deletion with its chain, and their steps) and `maps_session.rs` (the session each pack is held open in: what it holds laid over the scan, the flush at a save, a source changed on disk, and the warning of Problems for a source with an edit a build goes without).
- The start page is `src/ui/panels/start_page.rs` (the five ways in, the goals of a first launch and the
  recent projects as cards) over `src/ui/panels/game_picker.rs` (the installs, the recent files and the
  keys), drawn by the Document panel while nothing is open and by `src/ui/dock.rs` in place of the
  workspace while `FrontDoor::raised` says it is raised over it. The New project dialog and the
  question a second project asks are `src/ui/panels/new_project.rs`, drawn with the other questions,
  and the banner over an opened folder is `src/ui/panels/adopt_banner.rs`, drawn by the Files view.
  The commands are `src/ui/commands/front_door.rs`. ⚠ `platform::new_window` starts the second
  window as a process, so a self-check and a test tell its stand-in instead; two processes share
  `prefs.json`, and `save_prefs_to` writes over the file only the keys this one changed.
- A workspace with nothing of its own, nothing active or an active document of
  a kind it does not handle (`has_nothing_to_show`), draws its empty state from
  `src/ui/panels/empty_state.rs`: in the Document panel where the workspace has
  one, with the inspector naming only what is missing, and otherwise in the
  inspector. Outside Browse an install is the tree beside the work, and in Data
  a model is another workspace's, so a panel that drew it there would be
  drawing another kind's view.
- Drawing a panel never changes a document
  (`opening_a_file_of_every_kind_and_drawing_every_panel_modifies_no_document`). An
  egui `DragValue` rewrites the value it is handed with no input, a NaN to an
  infinity and a value past its range to the range's end, and reports that as a
  change, so a panel draws a document's number through `ui::panels::drag_value`,
  which writes only what the user changes. A value the file leaves out is shown
  as unset, and only an action the user takes writes a default.
- A question the user answers before going on (unsaved changes, a delete, a
  name already taken) is drawn through `ui::panels::question`, an egui modal
  that keeps clicks from the shell behind it, and a key command or a dropped
  file waits for its answer
  (`every_question_leaves_the_shell_behind_it_inert_until_it_is_answered`).
  ⚠ An `egui::Window` leaves the shell working behind it.

### What a format costs the app

A paged format is three registrations and no lines in `src/`: a `FormatHandler`
in `src/state/format_handlers.rs` (which extensions name it), a
`PayloadHandler` (how to read, write and create it) and a `FormatCapabilities`
row (what the editor can do with it). A builtin `PayloadHandler` reads through
`or_io::from_bytes_as`, which picks the owned root from the extension and the
RSC7 version, and saves through `Asset::to_bytes_repairing`; only `.ypt` (its
canonical step) and `.ysc` (its decompiled listing) add to that. A `kinds` row is optional; without one
the row is visibly provisional
(`a_format_nobody_described_gets_an_obviously_provisional_row`).
`src/state/tests/adding_a_format.rs` declares a format inside itself and walks
detected → named → opens → described (`a_synthetic_format_is_fully_usable`); it
lives in `src/` because the `openrage` package has no library target. The opens
rung needs a payload of the requested kind, since counting a parse error as
reaching it would pass a handler that always fails.
`every_registered_resource_extension_opens` reads the live format registry, not
`ResourceType::extensions()`, and every kind's default workspace shows it
(`a_kinds_default_workspace_can_show_it`), or activating the document bounces
it to another workspace. A new format gets a document view, not a workspace:
the Document panel (`src/ui/panels/document_view.rs`), the centre of Browse and
Data, draws a kind with no editor of its own from its inspector body, and the
inspector then shows only that document's facts
(`a_kind_with_no_editor_of_its_own_is_drawn_once_in_the_centre`).

`DocumentKind` names `Ypt`, `Ytd`, `Ydr`, `Ydd`, `Yft`, `Ybn`, `Yld`, `Ycd`,
`Yed`, `Yfd`, `Ynd`, `Ynv`, `Ypdb`, `Fxc`, `Gxt2`, `Bik`, `Awc`, `HeightMap`,
`DistantLights`, `WaterMap`, `WorldBlanket`, `NavPrecalc`, `DatTable`, `Rel`, `NameTable`, `Gfx`, `MoveNetwork`, `Dds`, `Ttpf`, `Rpf`, `Rpf9`, `Gta6Anim`, `Gta6Drawable`, `Gta6Text`, `Gta6AudioData`, `Gta6Expressions`, `Gta6Save`, `Gta6Script`, `GameRoot`, `Folder`, `Text`, `Meta`, `Hex` and `Compare`, and `Registered`
carries the `ResourceType` of a detected format the enum does not name
(`src/repo_tests/doc_counts.rs` holds the list). Only the format's own
rows look inside `DocPayload::Registered`, by downcasting to the reader's type
(a `.ysc`'s `ScriptDocument` holds the listing the inspector shows and
its decompiled source in the Data workspace), and the generic panels read the
document's resource image. A kind is generation-agnostic, so a Gen9 payload finds its
format's row (`an_enhanced_payload_shares_its_formats_row`). A file no kind
names, or a binary `.dat` no reader opens, opens as `DocumentKind::Hex`: its
bytes, read-only, in the inspector, and never saved. A file no kind names whose
bytes are text (UTF-8 with no NUL in its first 8 KiB, or a UTF-16 byte order
mark) opens as `DocumentKind::Text` instead. `DocumentKind::Compare` is no
file's: it is two files compared (`src/state/compare/`), opened and never saved.

A GTA VI kind costs more than a paged format, because it has no `ResourceType`, no extension and no
declared root: `Rpf9`, `Ttpf`, `Gta6Anim`, `Gta6Drawable`, `Gta6Text`, `Gta6AudioData`,
`Gta6Expressions` and `Gta6Save` each take arms in `src/state/document_io.rs`, a `KindInfo` row and a
capability row, and a scanned body is opened from a row of its archive's scan, by its offset, where
another kind is opened from a path. One kind serves the headerless resources: a drawable, a fragment, a
bound and a dictionary are all `Gta6Drawable`, whose payload is whichever resource the reader read. A GTA VI
metadata body is a `Meta` document, and its mission state tables, its anim scene's timeline and its
map on the Map screen are views over that document and no kind of their own. A kind that saves its
edits returns them from `edited_sections`, and `src/state/gta6/bodies/gta6_resource_save/mod.rs` writes them as a
loose resource.

`src/state/capabilities.rs` is the table, builtins plus a process-global behind
a lock (per thread in a test build, `plugins/README.md`), keyed by `kind` because a `FormatId` cannot name an archive, a text
document or a metadata document. Every other field is an `Option` cell, and
`None` is the usual answer:

| Cell | Answers |
|---|---|
| `selection_summary` | the status bar's line for a selection |
| `outline` | the Outline panel's tree |
| `has_outline_children` | whether this document has anything to expand |
| `inspector` | a hand-written inspector body |
| `meshes` | the viewport's geometry for the document alone |
| `scene_meshes` | the geometry it adds to a composed preview scene |
| `lines` | wireframe overlays |
| `bounds` | the sphere the camera frames |
| `textures` | the textures the gallery lists |
| `models` | the models the gallery lists |
| `texture_for_selection` | which texture a selection names |
| `texture_at` | fetching a listed texture for the gallery and the preview |
| `texture_named` | the viewport's material lookup by name |
| `mesh_sources` | what the preview-scene picker offers |
| `skeleton_sources` | which skeletons a document offers |
| `skeleton_data` | the skeleton behind one of those sources |
| `edited_sections` | the sections a GTA VI resource document holds edited, which a save writes |

- A later registration replaces an earlier one within its
  `format_handlers::Tier`, and lookup walks preferred, standard,
  fallback. ⚠ A registration replaces the whole row and never merges, so an
  override built from `FormatCapabilities::none` clears every cell it does not
  set; start from the current row
  (`a_later_registration_replaces_an_earlier_one_in_the_same_tier`). The title
  and panel registries refuse a duplicate id instead (`plugins/README.md`).
- Cells that look like one decision are two, and a test pins each difference:
  an empty dictionary has an `outline` and no `has_outline_children`; an
  unnamed dictionary entry is drawn alone by `meshes` and with its siblings by
  `scene_meshes`; `texture_named` leaves out `.ytd`, a global fallback
  (`a_material_lookup_is_not_the_same_set_as_a_browsable_dictionary`);
  `mesh_sources` leaves out `.ybn` and `.yld`
  (`two_formats_can_be_drawn_into_a_scene_and_never_offered_to_one`).
- A fragment's texture tiles are addressed by index under
  `FRAGMENT_ENTRY_HASH`, as a `.ydd` garment's are; the `.ydr` encoding makes
  tiles the preview cannot read
  (`a_fragments_tile_is_addressed_the_way_its_outline_row_is`).
  `TextureResolution` has three cases, because a selection that is not a
  texture and a texture that is gone are different facts.
- A kind with no hand-written inspector or outline gets the described grid
  and `Outline` (`every_reachable_format_has_an_inspector_or_a_described_root`),
  which show a root's scalars and not a `.ypt` behaviour tree, so most named
  kinds keep a body of their own. The grid reads the built-in description of
  the format `or_io::gta5::formats` declares for the kind's extension, at the
  target the file's RSC7 version names, and needs no pack
  (`every_declared_format_and_target_gets_a_described_outline_and_summary`).
  Its two empty answers (no declared format, as for `.ypdb`; a version no
  declared root reads) stay distinct.
- An array of `DocumentKind`s drifts silently where a `match` would not, so the
  New menu is one derived list, `kinds::creatable`
  (`nothing_offered_would_refuse_if_clicked`); `Workspace::handles_kind` stays a
  `match`, because grouping is a product decision.
- A kind with no `ResourceType` still costs arms in `src/state/document_io.rs`:
  `GameRoot`, `Folder` and `Compare` have no bytes, `Rpf` needs a crypto provider, and
  `Text`, `Meta`, `Gxt2`, `Ypdb`, `Fxc`, `Bik`, `Awc`, `HeightMap`, `DistantLights`, `WaterMap`, `WorldBlanket`, `NavPrecalc`, `DatTable`, `Rel`, `NameTable`, `Gfx`, `MoveNetwork`, `Dds`, `Ttpf`, `Rpf9`, `Gta6Anim`, `Gta6Drawable`, `Gta6Text`, `Gta6AudioData`, `Gta6Expressions`, `Gta6Save`, `Gta6Script` and `Hex`
  are not paged.

### What a kind of content costs

A kind of content is a typed family or a source form under it, a crate, one line in two lists, one row of a table and its panels. Weapons (wave P42) was the second, Particles (wave P43) the third and Maps (wave P44) the fourth, and the steps below are the order they were built in. Each step ends on a check that has been seen failing, and the next does not begin before it passes.

1. **The data.** Measure the owner's install read only (`OPENRAGE_GAME_ROOT`), and declare in `or-io` only what was measured, with the engine's names (D15) and as an owned value (D16): `meta::typed::weapon` is the example, each root declared in the PSC's dialect (`typed::weapon_types`) so it opens with no schema snapshot, and a record keeps what no member names so that a save loses nothing. The check is a suite that opens every file of the install, saves, compares the two texts element by element, saves the saved text again and holds the declared members to the install (`every_weapon_file_of_the_install_opens_saves_and_arrives_as_it_was`). It is install-gated, so it reports a skip in the skip ledger when no install is named and is never counted as a pass; a second suite with documents of its own runs everywhere. No game content goes into the repository, a fixture or a document, and what was not measured stays raw and is reported as unmeasured.
2. **The kind.** A `ModuleKind` variant with its folder and manifest in `or-project` (`container.rs`, `links.rs`, `template.rs`), the reload of the files a build wrote in `readers.rs`, and a crate in the shape of `or-addonped`: `model`, `layout`, `facts`, `metadata`, `rules` as data, `plan` as a `Contribution`, `verify`, `adopt` as a `Content` and a recogniser, then `import`, `edit` and a pure query where the kind has them. One line in `kinds` and one in `recognisers` of `or-content` register it, and `openrage-cli` verbs are one file. Build cells are not written: `cannot_ship` derives them from what the contribution hands over (`a_singleplayer_dlc_cell_is_derived_from_what_the_content_hands_over`), and a data source ships at the folder the row of the kind's task screen states.
3. **The row.** One `TaskScreen` in `src/ui/task_screens.rs` (the workspace, the kind, the words and hovers, the empty state, the drop, the menu, the layout, the template it starts, where a data source ships and what is held), a `Workspace` variant listed in `ALL`, a `Template` variant (`src/state/front_door/template.rs`), the commands (`src/ui/commands/weapons.rs`, with its `Action`s in `src/ui/commands/table.rs`), the state (`src/state/workbench/weapons.rs`, which `Scan` reads with the rest), the panels registered in `src/ui/panels/registry.rs` and the drop target of `src/state/os_drop.rs`. No other place may name the kind: `no_site_matches_on_the_kind_of_a_task_screen` fails one that does, and the row appears in the strip, Content, Open in, the start page, the empty state and the Project menu with no line of its own. A screen over a workspace that already edits a kind of file (the Particle workspace) sets `edits_files` and takes no new `Workspace` variant: the workspace keeps its name, its arrangement and its place in a window with no project, and the row's layout is a second arrangement used while a project holds the content.
4. **Every string, and its translations in the same wave.** Each sentence goes through `tr!`, `tr_n!` or `tr_key!` and has its entry in every catalog of `src/i18n/languages`, the French one with the no-break space before `:`, `;`, `?` and `!` and inside « and »; the sentences of the engine crate stay English ([Interface languages](#interface-languages)). `the_french_screens_clip_break_and_overflow_nothing_the_english_ones_do_not_at_the_smallest_window` draws the new screen in both languages, and it found a control that ran past the window in English too.
5. **Every control, with a name a screen reader speaks.** A row in the control inventory of [Workbench_UX_Design.md](../direction/Workbench_UX_Design.md#control-inventory) for each control, found by a walk of the screen (`weapon_controls` in `every_control_of_the_project_screens_has_a_row_with_its_place_and_its_reason`).
6. **The screens.** The record of the task screens is taken again and what changed is said (`the_task_screens_draw_as_they_did_before_the_table`), and `just shots` takes the screens at 1280 by 720 in both languages, since nobody opens a window.
7. **The documents.** The crate's section and the layer row here, the screen and its inventory rows in the UX design, what the design draft asked in [Workbench_Views_Design.md](../direction/Workbench_Views_Design.md), and the crate's name in the workspace table of `AGENTS.md`.

### Two address spaces for a selection

`src/state/selection.rs` (`SelectionKey`) names a place in the parsed model and survives
an edit; `or_editor::PackPath` names a place in the file's bytes and survives
the description changing. Neither replaces the other. `Document::mark_edited` drops a
document's bytes at the first structural edit, deliberately, since drawing from
stale bytes is worse than drawing nothing
(`mark_edited_is_the_only_way_a_document_becomes_dirty`); most YPT selections
address a tree the app mutates; and a dictionary selection (`SelectionKey::DictEntry`) is
keyed by name hash, which survives insertion. So only a description-derived outline
row selects by `PackPath`. What a YPT selection should be is open.

### Interface languages

Every sentence a person reads in the app goes through the mechanism in
`src/i18n/mod.rs`. The English text is the key, so English needs no catalog and
a sentence nobody has translated reads in English. A language is a `.po` file
of the part of gettext a translation needs: `msgid`, `msgid_plural`,
`msgstr`, `msgstr[N]`, `#` comments, and a header entry with `Language-Name`
and `Plural-Forms` (only `n != 1`, `n > 1` and the three forms of Russian are
understood). Nine catalogs are built in (`BUILT_IN` in `src/i18n/mod.rs`, the
files of `src/i18n/languages`), and the gates hold each complete; a file `CODE.po` in the `languages` folder of
the configuration directory is laid over the built-in one of that code, or is
a new language when no built-in has it, and is read once at launch
(`a_file_of_the_folder_lies_over_the_built_in_catalog_and_a_new_code_is_a_new_language`).
The Settings page, Appearance, Language, picks one or the system's, which is
the default; `AppState::set_language` saves it, applies it from the next frame
and refreshes what was said when it was read (the start page's cards). A test
build's system language is English, and a test that draws text pins its own
language with `crate::i18n::pin("en")` (a guard for its thread) so no other
test sees it. Chinese, Japanese and Korean have no glyph in the fonts the
program carries: `font_definitions` in `src/app/gpu.rs` adds the system's fonts
for them last, the one of the language in use first, and a window restyles
when the language changes.

**How a new string is added.**

1. Write the sentence in English with one of three macros, and nothing else
   around it:
   - `tr!("Add clothes…")` is a `&'static str`. With names it is a `String`:
     `tr!("Built {ago}: {size}", ago = ago(at), size = size(n))`. A name is a
     plain `{name}` of letters, digits and underscores, takes the value it is
     given once, and is written in lower case (an upper case name does not
     compile in the pattern the macro builds). `{{` and `}}` are the braces
     themselves.
   - `tr_n!("{count} file", "{count} files", n)` is a sentence that depends on
     a number, with both forms in English and `{count}` standing for the
     number. More names follow the number: `tr_n!("…", "…", n, folder = f)`.
   - `tr_key!("Open")` is the literal itself, for a `const`, a `static` or a
     table row (a command's label, a column's title) that cannot call a
     function. It is translated where it is drawn: `crate::i18n::tr(label)`,
     and a key drawn without `tr` stays English in every language
     (`the_empty_wardrobe_and_the_level_of_detail_are_said_in_french`).
2. Say the whole sentence. A sentence built from pieces (`format!` over a
   translated noun, a plural made by appending `s`) cannot be put in another
   language's order: give each sentence its own `tr!` or `tr_n!`, and let the
   words a number counts be a `tr_n!` of their own
   (`src/state/front_door/words.rs` has `counted`).
3. Add the entry to every catalog of `src/i18n/languages`, sorted by its English
   text, with the same names in braces under the same spelling, and one form
   per form of the language's rule for a plural. The French catalog's words are in
   [Interface_Languages.md](../guides/Interface_Languages.md#french).
4. Run `cargo nextest run --bin openrage i18n::` (the gates below), then
   `just ready`. Changing the English of a sentence changes its key, so the
   entry follows it.
5. Wrap every English word a sentence puts together, not only the sentence: the
   fallback of an `unwrap_or("…")`, a noun a `format!` joins and a word a
   `tr!` takes as an argument are each a `tr!`, or the French sentence holds
   English in the middle of it. Nothing flags a literal that has no `tr!`, so
   draw the screen in French once (`just shots` with a `language fr` step) before
   a wave is done.
6. Two places read the English and must not translate it. A text the code looks
   for in what a library crate wrote (`plain` in
   `src/ui/panels/import_report.rs`, which cuts the library's own words) is
   matched as the library wrote it, never with `tr!`: a catalog entry for it
   would change the text looked for and the cut would never match. A value the
   preferences or a project file keeps names its choice by a key of its own
   (`ThemeChoice::from_key` reads `Dark` and `Light`), never by a label, which
   is in the language in use.

**When the list of languages is read.** `AppState::new` reads the `languages`
folder before the preferences (`read_the_languages` in `src/state/mod.rs`),
because the first text any code asks for fixes the list of languages for the
process. Code that asks for a text while the preferences or a project are read
must come after that call
(`a_language_file_in_the_folder_is_listed_by_a_launch_that_has_saved_preferences`
runs a launch in a process of its own).

**What stays English** because a person does not read it as a sentence of the
app: ids and file names, format names and hashes, anything `tracing` logs, the
developer tools (the renderer, the particle and animation editors), the
sentences that a library crate returns (`or_wardrobe`'s and `or_weapons`'s rules and
`or_project`'s build reports, which reach the screen as they were written),
and a value a person typed. A `tr!` of such a text only adds an entry nobody
translates.

**What the gates check.** All of them are in the app's own suites, so
`just ready` runs them.

| Check | Fails when |
|---|---|
| `every_text_the_code_asks_for_is_in_every_built_in_catalog_and_every_entry_is_asked_for` | a text the code asks for has no entry in a built-in catalog, an entry has nothing in the code asking for it, an entry is empty or in the catalog twice, or a text is plural in the code and plain in the catalog (or the other way round) |
| `a_translation_keeps_every_argument_of_its_text_under_its_own_name` | a translation of any built-in catalog drops, adds or renames a `{name}` of its English text; a form of a plural entry may take the names of either English form |
| `every_built_in_catalog_names_itself_and_counts_in_a_rule_this_reader_knows` | a built-in catalog has no `Language-Name`, a `Plural-Forms` the reader does not know, an entry twice, or a plural entry without one form per form of its rule |
| `every_character_a_built_in_catalog_writes_is_in_the_fonts` | a built-in catalog writes a character that draws as a box (Chinese, Japanese and Korean are checked on Windows only, where the system has their fonts) |
| `a_text_with_a_name_in_braces_is_asked_for_with_the_value_of_the_name` | a `tr!` with braces and no arguments |
| `a_text_no_catalog_has_is_shown_in_english_and_the_log_says_so_once` | a text with no entry is not shown in English, or is logged each time it is drawn |
| `every_noun_a_count_is_said_of_has_its_own_words` | a noun that a number counts has no words of its own (`counted`) |
| `the_french_screens_clip_break_and_overflow_nothing_the_english_ones_do_not_at_the_smallest_window` | the Project workspace, the Wardrobe, the start page or the New project dialog (its gallery and the details of each template, opened on their own, since `Action::NewProject` is the Close all command) at 1280×720 has, in French, an ellipsis, a word broken in two, a text the edge of its panel cuts off or a control past the side of the window that English has not, or a dialog screen is not drawn at all |
| `a_language_file_in_the_folder_is_listed_by_a_launch_that_has_saved_preferences` | a launch that has saved preferences does not list a language file of the `languages` folder |
| `a_saved_theme_reads_back_whatever_language_is_in_use` | a preference is read back by a label in the language in use |
| `a_reason_is_put_plain_in_french_as_it_is_in_english` | the import report's reason keeps its jargon in French |
| `the_empty_wardrobe_and_the_level_of_detail_are_said_in_french` | the empty Wardrobe's drop sentence or the Level of detail combo stays English in French |
| `switching_to_french_redraws_the_project_the_wardrobe_the_menus_and_the_palette_at_once` | a switch of the setting leaves English on screen |

The scan that finds the calls (`src/i18n/used.rs`) reads every `.rs` file under
`src/` as the compiler reads a literal, tests included, so a sentence a test
asks for needs its entry too. It reads `crates/domain/or-world/src` and the
`src` of every world adapter crate beside it as well (`source_folders`), for
`or_world::sentence!`, the key a title names a sentence by: a crate below the
app cannot call `tr!`, so it returns the key and the app shows it through
`crate::i18n::tr` (`a_sentence_a_world_adapter_names_that_no_catalog_holds_fails_the_gate`).
The macros check at compile time that a text and its names agree. The control inventory and the figure gates
(`src/ui/tests/the_task_screens_draw_as_they_did_before_the_table.rs` among them)
pin English, so a language never changes what they read.

When a French sentence is too long for a control, shorten the French, not the
English: the layout test above names the text, and `just shots SCRIPT DIR` with
a `language fr` step shows it ([screenshots](../guides/Development_Workflow.md#screenshots)).
A menu is as wide as its widest row in every language but English
(`room_for_the_words_of_the_language`, `src/ui/mod.rs`).

## The src/ code-line gate

What the app crate's own suites hold about its size and shape:
`src/repo_tests/shell_budget.rs`, `src/repo_tests/suppressions.rs`, `src/repo_tests/story_imports.rs` and
`src/state/tests/mod.rs`, each a `#[cfg(test)]` module run by `cargo test --bin openrage`.

### No file in src/ is over 900 code lines

A code line is one that is not a comment, a doc comment, blank, or inside a
`#[cfg(test)]` item (`no_file_in_src_exceeds_the_code_line_gate`). A file that
should not be split goes in the gate's `DECIDED` list with its reason; the one
entry is `ui/panels/text_editor/mod.rs`, whose virtualized paint-and-input loop
costs more split than whole. A file over the line and due to be split goes in
`NOT_YET_SPLIT`, pinned to its own count; that list is empty, and an entry that
stops breaching has to leave (`the_not_yet_split_list_shrinks_and_never_lies`).

The gate counts code because a raw-line gate points backwards. It would split
`src/state/capabilities.rs`, mostly documentation and tests, and pass
`src/ui/panels/inspector/ypt/mod.rs` and `src/ui/panels/hierarchy/ypt/mod.rs`,
almost all code and untested: it taxes documentation and tests and rewards a
file for having neither. `src/state/kinds.rs` was the second example until its
one table row per document kind outgrew its notes.
`the_gate_reproduces_the_arguments_shape` asserts that shape rather than a
figure: `src/state/capabilities.rs` stays mostly not code, the YPT panels mostly code,
`src/state/capabilities.rs` is over the line raw and under it in code, and
something in `src/` still exceeds it in code.

Pins do not ratchet down automatically, because a gate that fails for a reason
the committer did not cause teaches people to raise the number; a pin is
lowered in the commit that earns it.
`cargo test --bin openrage shell_budget::report -- --ignored --nocapture`
prints the largest files beside their budgets; splitting redistributes code, so
the crate's total measures nothing.

### Every .rs file in src/ is declared by a module

A file no `mod` declares is compiled and tested by nothing, and still looks like
part of the tree. `every_rs_file_in_src_is_declared_by_a_module` follows the
`mod` declarations from `src/main.rs` and `src/cli_main.rs` as rustc does,
`#[path]` included, and fails on a file under `src/` that none reaches. It reads
a declaration only at column 0, where rustfmt leaves one, so a `mod name;`
indented inside an inline module is not followed.

### AppState holds application state; no panel reserves a field on it

`no_panel_reserves_a_field_on_app_state` fails on an `AppState` field whose
type is declared under `src/ui/`; application state that is spelled in the UI
layer is listed in `UI_TYPED_BY_DESIGN` with its reason, and panel state goes in
the `PanelStore`. The gate keys on the type, so it cannot see a primitive
field: it finds a panel's surface, not every field of it.

### Suppressions name their reason

- No module-level `allow(dead_code)` in `src/`, whatever its reason: a blanket
  over a subtree hides what is really dead beside what only looks dead, such as
  the plugin API's seams
  (`a_module_level_suppression_is_the_one_that_has_to_argue_for_itself`).
- A suppression of a lint about unused surface (`dead_code`, the `unused_*`
  lints) carries a reason: a comment on the line above, or an `expect` with a
  `reason`, which the compiler retires once the lint stops firing
  (`a_suppression_that_hides_unused_surface_says_why`). An `expect` cannot
  serve a registration seam, which is dead in the bin build and live in the
  test build.
- A `clippy::too_many_arguments` suppression needs no sentence and must sit on
  a function (`a_too_many_arguments_suppression_sits_on_a_function`); nothing in
  `src/` suppresses a deprecation (`no_file_in_src_suppresses_a_deprecation`).
  When adding a suppression, name the item and what retires it.
- The registration seams (`capabilities::register`, `kinds::register`,
  `payload_handlers::register`) are called by nothing in-tree by definition, so a
  mechanical dead-code sweep deletes the plugin API; `panel_registry::register`
  has a caller, the panels a plugin that stays loaded adds. A sweep intersects what `cargo check -p openrage --bins` and
  `--tests` report dead, and still misses a field read only through a derived
  `Debug` and a live call graph nobody feeds data into.

### A story test module shares code through support

The app's tests are modules named for what they hold, under `src/state/tests/` and `src/ui/tests/`.
What two of them share (a builder, a fixture, a driver of real frames) lives in
`src/state/tests/support/` or `src/ui/tests/support/`, a file for each thing staged. A story module
is a private `mod` that imports from `support` and from the code under test; nothing in `src/` names
an item of another story module (`no_story_test_module_is_imported_by_another_module`).

Splits the gate does not require are [R13](../direction/Roadmap.md#r13-step-5-shrink-the-shell)'s.

## Gen8 and Gen9: Enhanced is a separate target

Code and documents say Gen8 and Gen9 for a resource's target, with a `G8` or
`G9` suffix on a type; anything a user reads says Legacy and Enhanced, through
`Generation::edition_label()`. An Enhanced install ships Gen8 resources, so a
layout comes from the file's own RSC7 version
(`ResourceType::generation_of_version`), never the install. `Generation`
(`crates/io/or-io/src/generation.rs`) is an open newtype over a target id. The
rules carry into `or-io` ([Gen8 and Gen9](../direction/OR_IO_Specification.md#gen8-and-gen9)).

- A type whose field set Gen9 changed keeps a `G9` type: the vertex buffer, the
  index buffer, the texture and the shader. Every other type both carry is
  described identically.
- A type that differs only in what it points at takes a target parameter,
  `GtaDrawable<Gen9>`, with no `G9` alias.
  A Gen8 type never holds Gen9 data: a struct with per-target field presence
  was built and reverted because it let a Legacy document carry Enhanced data.
- `.ytd`, `.ydr`, `.ydd`, `.yft` and `.ypt` open and save as Enhanced as the
  owned Gen9 roots `or_io::Asset` names (`DrawableGen9` and its siblings),
  with no pack, in the one `DocPayload::Resource` payload
  (`every_enhanced_row_opens_and_saves_with_no_pack`).
- A generic write defaults to Gen8, and the Gen9 writers name their target
  (`gen9_registration_does_not_change_the_write_version`). Two defaults are
  still guesses: `parse_payload` reads a version it cannot place as Gen8, and
  `PayloadRegistry::get` falls back to a format's Gen8 handler.

An Enhanced drawable frames the camera, draws a wireframe
(`an_enhanced_drawable_draws_a_wireframe`) and its mesh through the walk the
Legacy one takes, browses its textures, outlines through
`section_drawable_tree` and inspects through
`src/ui/panels/inspector/gen9.rs`. Every path the viewer runs takes both
targets (`every_viewer_path_that_matches_a_legacy_asset_handles_its_enhanced_twin`):
Material mode finds an Enhanced file's embedded textures, the Animation
workspace offers its meshes and skeletons, and the gallery lists an Enhanced
`.ypt`'s models, the one selected drawing and framing. The panels around the
viewer take both targets too
(`an_enhanced_particle_file_fills_the_outline_as_a_legacy_one_does`): an
Enhanced `.yft` and `.ypt` list their textures, and an Enhanced `.ypt` has its
outline, status-bar summary, Inspector and timeline, each reading the list
through `ParticleTarget` in `src/state/particle_target.rs`. An Enhanced `.ypt`
is not simulated, and the material lookup by name has no Enhanced row, because
an Enhanced shader names its effect by a numeric preset.

⚠ A round trip cannot see a coherent wrong description, because it reads and
writes through the one description: a Gen9 description whose fields move
together stayed green through a round trip, and a swap of two same-sized
fields left every Enhanced `.ydr` opening unless something dereferenced them.
The recorded testimony sees both. The layouts are the local
[Gen9_Resource_Layouts_Specification.md](../extra/Gen9_Resource_Layouts_Specification.md).

## Adding a title

A title costs two things, and `crates/title/or-title/tests/adding_a_title.rs`
proves it with a synthetic title declared and registered inside the test: one
`impl GameProfile`, whose required methods are all facts about the title (the
file stops compiling if the trait gains another), and one registry line, placed
by how specific its install marker is. Detection, executable lookup, mount
layout, DLC policy, support status, store discovery, the keys-cache filename
and the picker's artwork follow from those. No pack is loaded for a title
(OD-OTHER-TITLES, P63, #335): a title on GTA V's target reads GTA V's
declarations, and one with its own target reads nothing until its formats are
declared.

- Registry order is load-bearing: a title with a loose install marker asked
  first claims installs that are not its own, and an Enhanced install ships
  `GTA5.exe`. A registered title is asked after the builtins
  (`registering_a_title_does_not_reorder_detection`).
- `Game` is a handle over a `GameId` string, not an enum; `Game::GtaVLegacy`
  and its siblings are associated constants, and `prefs.json` still loads the
  enum names it once stored.
- `is_supported()` derives from the container family, so a title whose
  container is unimplemented is greyed out with its reason.
- A title, a target and an edition are three things, and a title declares its
  own targets, as RDR2 declares `Generation::from_id("rdr2")`. A title that
  declares `Generation::Gen8` reads "Legacy" wherever a user sees its target.
- A title is not yet a data manifest, because Enhanced names `GTA5.exe` for
  key extraction and refuses it for detection
  (`one_shipped_title_needs_behaviour_and_the_rest_are_data`).

RDR2 is declared, discovered and unsupported until a second container exists;
[R56](../direction/Roadmap.md#r56-rdr2-the-second-container) is its plan.
GTA VI is declared with a target of its own (`Gta6` in
`crates/title/or-title/src/game/profiles.rs`): its install opens as a plain folder and an archive as a
scan, since the archive's table is encrypted
([GTA_VI_Builds.md](../features/GTA_VI_Builds.md)).

## The container seam

Where a second container would plug in; RSC7 and RPF7 are the only
implementations, and a joint exists only where a second consumer does.

### The resource envelope

`ResourceEnvelope` (`crates/io/or-io/src/container/resource/envelope.rs`) is
`detect`, `peek`, `open` and `reseal` with an opaque `Seal`; `Rsc7` is the one
implementation. `Opened` carries the payload (the virtual half, then the
physical), both sizes, the version and the seal.

- ⚠ An envelope is defined by the round trip, not the read: whatever the format
  preserves has to survive `open` → `reseal`, so `Rsc7Seal` reproduces its
  header and has no public field-by-field constructor. RBM's byte-identity gate
  is the only thing that would notice otherwise.
- `Rsc7::author` invents a header for a new file; `reseal` reproduces one, and
  only that can be byte-identical. `reseal` refuses a payload whose length the
  seal does not describe. `Rsc7::header_from_entry_flags` rebuilds the
  header an RPF7 entry stripped from the flag words it kept.
- The magic is `pub(super)` in `resource/`, and nothing outside names the old
  header reader and writer. The header is also declared for `or-io` as the
  public `DatResourceFileHeader`.
- DEFLATE stays outside the envelope because RPF7 inflates entries that are not
  resources, and
  the envelope stays usable with no paging context because RBM carries metadata
  in RSC7.

### The paging model

`PagingModel` (`crates/io/or-io/src/desc/image.rs`) is two bases and an offset
mask. Both readers, `DatResource` and `Image`, carry one
(`a_resource_with_other_bases_reads_through_both_readers`), and
`ResourceHeap::with_paging` takes one for writing
(`crates/io/or-io/tests/a_second_paging_model_on_the_write_half.rs`), where
`virtual_address` invents an address and `virtual_offset_of` inverts it. Within
`paging/` only the heap invents an address that reaches a file
(`only_the_heap_invents_an_address_that_reaches_a_file`); `or-io`'s `decl` and
`gta5::formats` still subtract the named base by hand. The test model widens the
mask as well as moving the bases, because code hard-coding the top nibble passes
a test that only moves them. The pointer width is parameterised nowhere.

### The heap and the packer

`ResourceHeap` (`crates/io/or-io/src/container/paging/heap.rs`) appends to a
virtual and a physical heap and records fixups; `PgRscBuilder` adds the RSC7
bucket packer. The canonical writer takes a `ResourceHeap`, so reaching the
packer from it does not compile (`nothing_here_reaches_the_bucket_packer`).
RSC7 stores no fixup table, since the game walks types to rebase pointers; the
fixups are kept for an envelope that does. The write half is
concrete types, not traits: a trait with one implementation is a guess, and
promoting one later is mechanical, while the read seams keep traits because
they have a second consumer.

### The archive and the version registry

`RpfCryptoProvider` is the only trait on that side: a new title brings keys, a
new archive generation brings a layout, and those are different events. A
generation is a value of `RpfVersion` and its table a module under
`container/rpf/layout/`: `classic.rs` for RPF0, RPF2, RPF3 and RPF4, `rpf6.rs`,
`rpf8.rs` and `img.rs` for IMG1 to IMG3. RPF7's header and entry table stay
declared (`FiPackHeader`, `FiPackEntry`); the others are ordinary code, because
a declaration follows the GTA source and these are other titles'. No archive
trait was added: every layout reads into the entries and names RPF7 already
reads into, so a hash that has no text is spelled `hash_XXXXXXXX` and nothing
above the reader sees the difference. A table with no directories (RPF8, the
images) gets a root directory at entry 0.

`RpfArchive::open` and `from_bytes` find the version from the first four
bytes (an IMG1 has none: its `.img` opens beside its `.dir`), and their `_with`
forms take the keys of an encrypted one, which the archive keeps, so no read or
nested open asks for them again. `edit` hands back an `RpfBuilder` holding every
file, laid out and encrypted as it was and read only when the builder writes;
`insert`, `remove` and `rename` change it by path and `save` replaces the file
only once all of it is written, so an archive is saved over itself safely. The
builder keeps paths, not a table: the table is laid out from the sorted paths
at save, so the same files give the same archive whatever order they were added
in, and adding to a path replaces what was there. `insert_stored` carries a body
exactly as its entry stores it, which is how an RPF8 holding Oodle is rebuilt
without decoding it, and the only way a resource before RPF7 is written: its
header is not one this crate can author from a file. `edit` carries every body
as stored in every version but RPF7, and `Defrag` is `edit` with a size preview.
`RpfEntryTag::of` is the one decoder of RPF7's entry
bitfield, so NG key recovery cannot misread it and report every key wrong;
`hide_big_resource_size` and `read_big_resource_size` are the one rule for a
resource too big for the entry's size field. The key code under
`container/rpf/crypto` is title work and moves with nothing else.

A table, or a body, the title enciphers (RPF2 to RPF6 and IMG3 with a header
tag, RPF8 with a key id other than `0xFF`) is `RpfEncryption::Tagged` and is
refused by name until a provider holds that title's key; the GTA V provider
refuses it too, where `Other` would have been taken for an NG mode. An RPF8
table in the clear opens and writes without one.

`VersionRegistry` is keyed by `(TitleId, ResourceType)` and ships one title,
`GTA5` (`the_shipped_registry_holds_exactly_one_title`); a second title adds
rows (`a_second_title_is_a_register_call`), and an openable title must have a
table (`every_openable_title_has_a_version_table`). `ResourceType` is still GTA
V's enum, so a second title's format list is an edit to `or-io`.

### What a second container costs

| Concern | Seam | What it pays |
|---|---|---|
| Paging, read and write | `PagingModel` | nothing, if it keeps RAGE's two bases and the virtual-then-physical payload |
| Page packing | the heap and packer split | its own `allocator.rs` and `chunk_map.rs` |
| Resource envelope | `ResourceEnvelope` | an implementation, and call sites that name `Rsc7` directly |
| Archive | `RpfVersion` | a layout module, and nothing above it: the generations to RPF8 and the images are written |
| Keys | `RpfCryptoProvider` | a provider for its keys |
| Version numbers | the title-keyed registry | a row per format |
| Pointer width | none | a fork of the paging layer |

Whether RSC8 keeps RAGE's bases cannot be settled by reading, and no RSC8 file
exists here.
