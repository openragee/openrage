# GTA VI characters

How OpenRage puts a GTA VI character together from the outfit kits of a build's ped catalogues, draws it in the viewport, and writes it as a picture or a glTF, and what it does not do yet.

## Kits, templates and outfits

A character is a list of kits read from the build's ped catalogues (`crates/io/or-io/src/gta6/ped_catalogue/mod.rs`): the always-loaded catalogue, a PSO body, and the streamed per-character catalogues, headerless resources. An asset kit names its template, category, palette and three tints, and states, each with four 64-bit words (drawable, albedo, normal, material), further assets, a layer and hide masks. A set kit names kits and the state of each, and a member can be another set.

`crates/io/or-io/src/gta6/characters/mod.rs` holds the rules, on plain data:

- **Template chain.** A kit takes every value it leaves empty, every tag key and, in the state worn, every word, further asset, layer and hide mask key from the nearest kit up its template chain that states it. A kit that picks no tint row (all three 255) takes its template's tints. A chain that loops ends before the kit it would repeat. A kit with no state named wears `Base` where its chain states it, else the first state the chain states.
- **Outfit expansion.** A set's members are expanded in place, nested sets included, and a set that names one being expanded is skipped. ⚠ A kit id can occur in more than one catalogue with other states: every occurrence is kept, and the one worn is the one whose chain states the member's state, preferring the set's own catalogue; collapsing kits into a map by id wears the wrong state.
- **Hide masks.** Each part's layer is covered by the union of the masks every other part applies to it. A part covered in every region is hidden; one covered in part wears its cut drawable where its state names one, and the mask goes to the Shaded pass. "Hide what clothes cover" turns this off.

The unit tests beside the module build catalogues by hand and check each rule.

## The Characters panel

The Characters panel (`src/ui/panels/gta6_characters.rs`) is a tab beside the Gallery on the Model screen, and draws only a sentence until a GTA VI build is set. Read the kits starts a worker that waits for the ped index of the build (the catalogues and asset lists Shaded already reads) and finds the ped models under the build's models folder; the list then shows every outfit and every asset kit, each occurrence a row.

- Search matches a kit's name and its category's; the ped type and the preset filters keep the kits of one sex, or the kits a chosen character wears.
- Assemble replaces the character with the outfit or kit picked, Add adds it. Each part lists its kit and category, whether it is covered or cut, Swap for another kit of its category, its three tints where its kit has a palette, and Remove.
- The parts are read on a worker and drawn as one figure: the largest part's model opens as a tab, and the viewport draws every part in place of its mesh, in Solid, Material and Shaded, each part's textures from the asset lists as the ped photographs take them (`src/state/gta6/characters/mod.rs`).
- A clip played in the Animation workspace on the anchor's tab poses every part: each part's geometries are skinned to the anchor's skeleton through the part's own skeleton, bone by bone name, as `merge_scenes` joins them for the glTF (`skinned_parts` in `src/render/gta6_drawable/mod.rs`). A geometry whose bones the anchor's skeleton does not hold, or an ancestor of them, stays at bind pose.
- Save PNG writes the viewport's last frame. Export glTF writes the parts drawn as one glTF binary, each part's scene from the GTA VI export merged onto one skeleton by bone name, with the textures an open pack holds.
- Save keeps the kits as JSON under `gta6_characters` in the configuration folder, by their hashes and states and chosen tints, never game bytes; Load takes one back.

`assemble_character` takes plain kit or outfit ids and the build's catalogues, asset lists and models, so another screen can put a character together without the panel: the GTA VI cutscenes panel puts each character of a cutscene's cast together with it and poses it by its clip in the World view ([Cutscene_Playback.md](Cutscene_Playback.md)).

## Command

`openrage-cli gta6 character list <install>` prints every outfit and character, with `--kits` every asset kit too, and `gta6 character assemble <install> <outfit|kit>...` prints each part, its values taken up its chain, as text or with `--json` as JSON; `--gltf <out.glb>` writes the parts found as one glTF on one skeleton (`crates/tools/or-cli/src/gta6/character.rs`). A kit is named by its name or by `0x` and its hash. Only catalogues and models whose archive paths name them are read, so an archive whose names do not resolve yields none.

## What is not done

- A clip poses the parts only on the anchor's own tab, and only by the anchor's skeleton: a part skinned to a bone that skeleton lacks follows that bone's nearest ancestor it holds. The posed character was not checked on screen against a build.
- Skin under clothes is hidden only where the catalogue's hide masks say so; the body is not stitched into one seamless mesh, and the head's shape tags and extra assets are not applied.
- Hair and beards draw as the meshes their kits name; the strand hair the ped photographs build is not drawn here.
- The panel, the viewport drawing, the picture, the glTF and the command were written without a run against a build: none of them was checked on the Xbox Series or PlayStation 5 build, and the reading of the always-loaded PSO catalogue through the generic catalogue reader is untested.
