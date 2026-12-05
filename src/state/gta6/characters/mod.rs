//! GTA VI characters put together in the app from the kits of the build's ped catalogues: the
//! catalogues and asset lists the ped index reads, the ped models under the build's models folder,
//! and the parts an assembly reads, drawn as one figure in place of the anchor document's mesh.
//!
//! A clip played on the anchor poses every part: each is skinned to the anchor's skeleton through
//! its own, by bone name.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use glam::Mat4;
use or_io::gta6::characters::{Character, Library};
use or_io::gta6::headerless::{Resource, Skeleton};
use or_io::gta6::ped_assets::{self, drawable_word, PedAssetList, PedTextures};
use or_io::gta6::ped_catalogue::{PedCatalogue, SetMember};

use crate::state::gta6_shaders::ped_assets as index;
use crate::state::{AppState, DocumentId, Gta6Model};
use or_renderer::gta6::overrides::Part;

/// Where a build keeps the models of its peds' parts.
const MODELS_UNDER: &str = "packs/base/models/";
/// How often the loader looks whether the ped index has been read.
const LOOK: std::time::Duration = std::time::Duration::from_millis(100);
/// The folder of the configuration compositions are kept in.
const COMPOSITIONS: &str = "gta6_characters";

/// What `T` a worker hands back once it ends.
type Slot<T> = Arc<Mutex<Option<Result<T, String>>>>;

fn take<T>(slot: &Option<Slot<T>>) -> Option<Result<T, String>> {
    slot.as_ref()?
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .take()
}

/// The kits, outfits and models of one build, read once.
pub(crate) struct Loaded {
    pub root: PathBuf,
    pub catalogues: Arc<index::Index>,
    /// Each ped model under the build's models folder, by the word a state names it by.
    pub models: HashMap<u64, Gta6Model>,
    /// Every set kit, then every asset kit, an occurrence a row.
    pub rows: Vec<KitRow>,
    /// The first asset kit row of each id.
    pub by_id: HashMap<u32, usize>,
    /// Whether the rows were named with the harvested vocabulary.
    pub named: bool,
}

/// A kit as the Characters panel lists it.
#[derive(Debug, Clone)]
pub(crate) struct KitRow {
    pub id: u32,
    /// Whether it is a set kit, an outfit or a whole character, and no asset kit.
    pub set: bool,
    pub category: u32,
    pub kind: u32,
    pub ped_type: u32,
    /// Whether its `kitType` is `Character`: a preset.
    pub character: bool,
    pub name: String,
    pub category_name: String,
    /// Its name and category's, lowercase, as a search matches them.
    pub search: String,
}

/// One kit of a composition, with the state it is worn in and the tints chosen for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Member {
    pub kit: u32,
    /// 0 wears the kit's default state.
    pub state: u32,
    pub tints: Option<[u8; 3]>,
}

/// A composition as kept in the configuration folder: the kits by their name hashes alone.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Composition {
    pub version: u32,
    pub members: Vec<Member>,
    pub hide_covered: bool,
}

/// A part of an assembled character with what it is drawn from.
#[derive(Debug, Clone)]
pub(crate) struct WornPart {
    pub part: or_io::gta6::characters::CharacterPart,
    /// The row of the drawable it wears; `None` where no model of the build has its word.
    pub model: Option<Gta6Model>,
    pub textures: PedTextures,
}

/// A character `assemble_character` puts together, ready to be read and drawn.
#[derive(Debug, Clone, Default)]
pub(crate) struct AssembledCharacter {
    pub parts: Vec<WornPart>,
    pub missing: Vec<u32>,
}

/// What an assembly's parts read as, which the viewport draws on the anchor.
pub(crate) struct ReadParts {
    pub anchor: Gta6Model,
    pub parts: Vec<Part>,
    pub skeletons: Vec<Option<Skeleton>>,
    pub names: Vec<String>,
    pub dressed: BTreeMap<u64, PedTextures>,
}

/// The character the viewport shows, on the document its parts are drawn in place of.
pub(crate) struct Shown {
    pub anchor: DocumentId,
    pub parts: Arc<Vec<Part>>,
    pub skeletons: Vec<Option<Skeleton>>,
    pub names: Vec<String>,
}

/// The Characters panel's state and what its workers hand back.
pub(crate) struct CharacterSession {
    pub loaded: Option<Arc<Loaded>>,
    loading: Option<Slot<Loaded>>,
    pub load_error: Option<String>,
    pub search: String,
    /// 0 for every ped type, else the `PedType` tag value a row must hold.
    pub ped_type: u32,
    /// The character whose kits alone the list shows.
    pub preset: Option<u32>,
    preset_kits: HashSet<u32>,
    /// The row picked in the list, by its position in [`Loaded::rows`].
    pub picked: Option<usize>,
    pub members: Vec<Member>,
    pub hide_covered: bool,
    pub assembled: AssembledCharacter,
    /// Whether the members changed since they were last read and shown.
    pub changed: bool,
    reading: Option<Slot<ReadParts>>,
    pub shown: Option<Shown>,
    pub composition_name: String,
}

impl Default for CharacterSession {
    fn default() -> Self {
        Self {
            loaded: None,
            loading: None,
            load_error: None,
            search: String::new(),
            ped_type: 0,
            preset: None,
            preset_kits: HashSet::new(),
            picked: None,
            members: Vec::new(),
            hide_covered: true,
            assembled: AssembledCharacter::default(),
            changed: false,
            reading: None,
            shown: None,
            composition_name: String::new(),
        }
    }
}

impl CharacterSession {
    pub(crate) fn is_loading(&self) -> bool {
        self.loading.is_some()
    }

    pub(crate) fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    /// The positions of the rows that pass the panel's search, ped type and preset.
    pub(crate) fn shown_rows(&self, rows: &[KitRow]) -> Vec<usize> {
        let words = self.search.to_lowercase();
        let words: Vec<&str> = words.split_whitespace().collect();
        let shows = |row: &KitRow| {
            words.iter().all(|word| row.search.contains(word))
                && (self.ped_type == 0 || row.ped_type == self.ped_type)
                && (self.preset.is_none() || row.set || self.preset_kits.contains(&row.id))
        };
        (rows.iter().enumerate())
            .filter(|(_, row)| shows(row))
            .map(|(at, _)| at)
            .collect()
    }
}

/// The skeleton each part of the character shown is skinned to, while `doc` is its anchor.
pub(crate) fn skeletons_of(state: &AppState, doc: DocumentId) -> Option<&[Option<Skeleton>]> {
    let shown = state.characters.shown.as_ref()?;
    (shown.anchor == doc).then_some(shown.skeletons.as_slice())
}

/// The parts the character shown is drawn as, while `doc` is its anchor.
pub(crate) fn parts_of(state: &AppState, doc: DocumentId) -> Option<Arc<Vec<Part>>> {
    let shown = state.characters.shown.as_ref()?;
    (shown.anchor == doc).then(|| Arc::clone(&shown.parts))
}

/// The catalogues, asset lists and models [`assemble_character`] reads.
pub(crate) struct CharacterContext<'a> {
    pub catalogues: &'a [PedCatalogue],
    pub lists: &'a [PedAssetList],
    pub models: &'a HashMap<u64, Gta6Model>,
}

impl Loaded {
    pub(crate) fn context(&self) -> CharacterContext<'_> {
        CharacterContext {
            catalogues: &self.catalogues.catalogues,
            lists: &self.catalogues.lists,
            models: &self.models,
        }
    }
}

/// The character the outfits and kits `ids` put together, each part's drawable row and textures
/// found in `context`, with `hide_covered` what the outer parts cover hidden.
pub(crate) fn assemble_character(
    ids: &[u32],
    context: &CharacterContext<'_>,
    hide_covered: bool,
) -> AssembledCharacter {
    let members: Vec<Member> = (ids.iter())
        .map(|&kit| Member {
            kit,
            state: 0,
            tints: None,
        })
        .collect();
    assemble_members(&members, context, hide_covered)
}

/// [`assemble_character`] of members, each with its state and tints.
pub(crate) fn assemble_members(
    members: &[Member],
    context: &CharacterContext<'_>,
    hide_covered: bool,
) -> AssembledCharacter {
    let library = Library::new(context.catalogues);
    let named: Vec<SetMember> = (members.iter())
        .map(|m| SetMember {
            kit: m.kit,
            state: m.state,
        })
        .collect();
    let Character { parts, missing } = library.assemble_members(&named, hide_covered);
    let parts = parts.into_iter().map(|part| {
        let chosen = (members.iter())
            .find(|m| m.kit == part.kit.id)
            .and_then(|m| m.tints);
        let tints = chosen.unwrap_or(part.kit.tints);
        let palette = (part.kit.palette != 0).then_some((part.kit.palette, tints));
        let mut textures =
            ped_assets::worn_textures(part.kit.id, &part.kit.state, palette, context.lists);
        textures.layered = part.kit.layered;
        textures.cull_mask = part.cull_mask;
        // A cut drawable the build does not hold falls back to the whole one.
        let model = (context.models.get(&part.drawable()))
            .or_else(|| context.models.get(&part.kit.state.drawable))
            .cloned();
        WornPart {
            part,
            model,
            textures,
        }
    });
    AssembledCharacter {
        parts: parts.collect(),
        missing,
    }
}

/// The name of the 32-bit hash `hash`, as the vocabulary or the schema's names give it.
pub(crate) fn said(state: &AppState, hash: u32) -> String {
    crate::state::gta6_names::said32(&state.gta6.install, hash)
}

impl AppState {
    /// Start reading the kits and models of the GTA VI build set, on a worker.
    pub(crate) fn load_characters(&mut self) {
        let Some((_, root)) = crate::state::gta_vi::install(&self.prefs) else {
            return;
        };
        let root = root.clone();
        let gta6 = self.gta6.clone();
        let slot: Slot<Loaded> = Arc::default();
        let into = Arc::clone(&slot);
        self.characters.load_error = None;
        self.characters.loading = Some(slot);
        let spawned = std::thread::Builder::new()
            .name("gta6 characters".into())
            .spawn(move || {
                let loaded = load(&gta6, &root);
                *into.lock().unwrap_or_else(|p| p.into_inner()) = Some(loaded);
            });
        if let Err(error) = spawned {
            self.characters.loading = None;
            self.characters.load_error = Some(error.to_string());
        }
    }

    /// Take what the Characters workers handed back, and start reading an assembly that changed.
    pub(crate) fn poll_characters(&mut self) {
        match take(&self.characters.loading) {
            Some(Ok(loaded)) => {
                self.characters.loading = None;
                self.characters.loaded = Some(Arc::new(loaded));
            }
            Some(Err(why)) => {
                self.characters.loading = None;
                self.characters.load_error = Some(why);
            }
            None => {}
        }
        self.rename_character_rows();
        match take(&self.characters.reading) {
            Some(Ok(read)) => {
                self.characters.reading = None;
                self.show_character(read);
            }
            Some(Err(why)) => {
                self.characters.reading = None;
                self.show_error_toast(why);
            }
            None => {}
        }
        if self.characters.changed && self.characters.reading.is_none() {
            self.characters.changed = false;
            self.read_character();
        }
    }

    /// Name the rows again once the harvested vocabulary is read, where they were named without it.
    fn rename_character_rows(&mut self) {
        let Some(loaded) = &self.characters.loaded else {
            return;
        };
        if loaded.named || crate::state::gta6_names::vocabulary(&self.gta6.install).is_empty() {
            return;
        }
        let mut renamed = Loaded {
            root: loaded.root.clone(),
            catalogues: Arc::clone(&loaded.catalogues),
            models: loaded.models.clone(),
            rows: loaded.rows.clone(),
            by_id: loaded.by_id.clone(),
            named: true,
        };
        for row in &mut renamed.rows {
            name_row(&self.gta6, row);
        }
        self.characters.loaded = Some(Arc::new(renamed));
    }

    /// Have the list show only the kits the character `preset` wears; `None` shows every kit.
    pub(crate) fn set_character_preset(&mut self, preset: Option<u32>) {
        self.characters.preset = preset;
        self.characters.preset_kits.clear();
        let (Some(preset), Some(loaded)) = (preset, &self.characters.loaded) else {
            return;
        };
        let library = Library::new(&loaded.catalogues.catalogues);
        let (worn, _) = library.expand(&[preset]);
        self.characters.preset_kits = worn.into_iter().map(|(_, kit, _)| kit.id).collect();
    }

    /// Replace the members with what the kit or outfit `id` wears, or with `add` add them.
    pub(crate) fn take_character_kit(&mut self, id: u32, add: bool) {
        let Some(loaded) = self.characters.loaded.clone() else {
            return;
        };
        let hide = self.characters.hide_covered;
        let taken = assemble_character(&[id], &loaded.context(), hide);
        if !taken.missing.is_empty() {
            tracing::info!(missing = ?taken.missing, "an outfit names kits no catalogue holds");
        }
        if !add {
            self.characters.members.clear();
        }
        for worn in &taken.parts {
            let member = Member {
                kit: worn.part.kit.id,
                state: worn.part.kit.state.name,
                tints: None,
            };
            if !self.characters.members.contains(&member) {
                self.characters.members.push(member);
            }
        }
        self.reassemble_character();
    }

    /// Assemble the members again and have the viewport show them once read.
    pub(crate) fn reassemble_character(&mut self) {
        let Some(loaded) = self.characters.loaded.clone() else {
            return;
        };
        let session = &mut self.characters;
        session.assembled =
            assemble_members(&session.members, &loaded.context(), session.hide_covered);
        session.changed = true;
    }

    /// Read the parts of the assembly on a worker.
    fn read_character(&mut self) {
        let parts: Vec<WornPart> = (self.characters.assembled.parts.iter())
            .filter(|worn| !worn.part.hidden)
            .cloned()
            .collect();
        if parts.iter().all(|worn| worn.model.is_none()) {
            self.clear_character();
            return;
        }
        let slot: Slot<ReadParts> = Arc::default();
        let into = Arc::clone(&slot);
        self.characters.reading = Some(slot);
        let spawned = std::thread::Builder::new()
            .name("gta6 character parts".into())
            .spawn(move || {
                let read = read_parts(&parts);
                *into.lock().unwrap_or_else(|p| p.into_inner()) = Some(read);
            });
        if let Err(error) = spawned {
            self.characters.reading = None;
            self.show_error_toast(error.to_string());
        }
    }

    /// Open the anchor of `read` and draw its parts in place of its mesh, in front.
    fn show_character(&mut self, read: ReadParts) {
        let Some(root) = self.characters.loaded.as_ref().map(|l| l.root.clone()) else {
            return;
        };
        let anchor = match self.hold_gta6_model(&read.anchor, &root) {
            Ok(id) => id,
            Err(why) => return self.show_error_toast(why),
        };
        index::dress(&self.gta6.drawable, Some(read.dressed));
        let before = self.characters.shown.replace(Shown {
            anchor,
            parts: Arc::new(read.parts),
            skeletons: read.skeletons,
            names: read.names,
        });
        self.set_active_document(anchor);
        if let Some(before) = before {
            self.let_go(&[before.anchor]);
        }
    }

    /// Stop drawing the character, and let its anchor go.
    pub(crate) fn clear_character(&mut self) {
        if let Some(before) = self.characters.shown.take() {
            index::dress(&self.gta6.drawable, None);
            self.let_go(&[before.anchor]);
        }
    }

    /// Write the view's `picture` of the character as a PNG at `path`; false where the gate refused it, which is already said.
    pub(crate) fn save_character_picture(
        &mut self,
        path: &Path,
        picture: image::RgbaImage,
    ) -> Result<bool, String> {
        if !self.gate_permits_unasked(path) {
            return Ok(false);
        }
        picture
            .save_with_format(path, image::ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        Ok(true)
    }

    /// Write the character shown as one glTF binary at `path`, its parts on one skeleton; false where the gate refused it, which is already said.
    pub(crate) fn export_character_gltf(&mut self, path: &Path) -> Result<bool, String> {
        if !self.gate_permits_unasked(path) {
            return Ok(false);
        }
        let shown = self
            .characters
            .shown
            .as_ref()
            .ok_or(tr!("No character is shown"))?;
        let stem = path
            .file_stem()
            .map_or_else(|| "character".into(), |s| s.to_string_lossy().into_owned());
        let effect = |hash| crate::state::gta6_resource::effect_name(&self.gta6.bodies, hash);
        let texture = |key| crate::state::gta6_resource::texture_name(&self.gta6, key);
        let names = or_gta6_interchange::export::Names {
            effect: &effect,
            texture: &texture,
        };
        let mut scenes = Vec::new();
        for (part, skeleton) in shown.parts.iter().zip(&shown.skeletons) {
            let Some(drawable) = crate::state::gta6_resource::drawable_of(&part.resource, None)
            else {
                continue;
            };
            let mut scene = or_gta6_interchange::export::scene(
                drawable,
                skeleton.as_ref(),
                &stem,
                false,
                &names,
            );
            let mut textures = Vec::new();
            let keys = (drawable.shaders.iter()).flat_map(|s| s.texture_keys.iter().flatten());
            for key in keys {
                let name = texture(*key);
                if textures.iter().any(|(n, _)| *n == name) {
                    continue;
                }
                if let Some(found) =
                    crate::state::texture_resolution::resolve(self, None, None, &name)
                {
                    textures.push((name, found.texture.into_owned()));
                }
            }
            or_gta6_interchange::export::carry_images(&mut scene, &textures);
            scenes.push(scene);
        }
        let scene = or_gta6_interchange::character::merge_scenes(scenes, &stem);
        let files =
            or_interchange::gltf::write(&scene, &stem, or_interchange::gltf::Container::Glb);
        std::fs::write(path, files.primary).map_err(|e| e.to_string())?;
        Ok(true)
    }

    /// Keep the members as the composition `name` in the configuration folder.
    pub(crate) fn save_character_composition(&mut self, name: &str) -> Result<(), String> {
        let file = composition_file(name).ok_or(tr!("There is no configuration folder"))?;
        let kept = Composition {
            version: 1,
            members: self.characters.members.clone(),
            hide_covered: self.characters.hide_covered,
        };
        let text = serde_json::to_string_pretty(&kept).map_err(|e| e.to_string())?;
        (file.parent().map_or(Ok(()), std::fs::create_dir_all))
            .and_then(|()| std::fs::write(&file, text))
            .map_err(|e| e.to_string())
    }

    /// Take the composition `name` kept in the configuration folder as the members.
    pub(crate) fn load_character_composition(&mut self, name: &str) -> Result<(), String> {
        let file = composition_file(name).ok_or(tr!("There is no configuration folder"))?;
        let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
        let kept: Composition = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        self.characters.members = kept.members;
        self.characters.hide_covered = kept.hide_covered;
        self.reassemble_character();
        Ok(())
    }
}

/// The names of the compositions kept in the configuration folder, in name order.
pub(crate) fn kept_compositions() -> Vec<String> {
    let Some(folder) = crate::state::prefs::config_root().map(|root| root.join(COMPOSITIONS))
    else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = (entries.flatten())
        .filter_map(|entry| {
            let path = entry.path();
            (path.extension().is_some_and(|e| e == "json"))
                .then(|| Some(path.file_stem()?.to_string_lossy().into_owned()))
                .flatten()
        })
        .collect();
    names.sort();
    names
}

/// The file the composition `name` is kept in; `None` for a name that is no plain file name.
fn composition_file(name: &str) -> Option<PathBuf> {
    let name = name.trim();
    let plain = !name.is_empty()
        && !name.contains(['/', '\\', ':', '.'])
        && name.chars().all(|c| !c.is_control());
    plain.then_some(())?;
    let folder = crate::state::prefs::config_root()?.join(COMPOSITIONS);
    Some(folder.join(format!("{name}.json")))
}

/// The kits and models of the build at `root`: the ped index once a worker has read it, and the
/// models under [`MODELS_UNDER`].
fn load(gta6: &crate::state::gta6::session::Gta6Session, root: &Path) -> Result<Loaded, String> {
    let catalogues = loop {
        match index::under(&gta6.drawable, root) {
            Some(read) => break read,
            None => std::thread::sleep(LOOK),
        }
    };
    if catalogues.catalogues.is_empty() {
        return Err(tr!("No ped catalogue was found in this build").to_string());
    }
    // A ped's part is a dictionary of one drawable, which the walk takes as a model only while it
    // looks for kits.
    let kits = HashSet::new();
    let (models, _) =
        crate::state::gta6_models_and_kits(gta6, root, MODELS_UNDER, None, Some(&kits))?;
    let models = (models.into_iter())
        .map(|model| (drawable_word(&model.name), model))
        .collect();
    let library = Library::new(&catalogues.catalogues);
    let kit_type = or_io::string_hash(b"kitType");
    let ped_type = or_io::string_hash(b"PedType");
    let character = or_io::string_hash(b"Character");
    let first = |values: &[u32]| values.first().copied().unwrap_or(0);
    let mut rows = Vec::new();
    for (_, set) in library.every_set_kit() {
        let kind = first(set.tag(kit_type));
        rows.push(KitRow {
            id: set.id,
            set: true,
            category: 0,
            kind,
            ped_type: first(set.tag(ped_type)),
            character: kind == character,
            name: String::new(),
            category_name: String::new(),
            search: String::new(),
        });
    }
    for (catalogue, kit) in library.every_asset_kit() {
        let resolved = library.resolve(catalogue, kit, 0);
        rows.push(KitRow {
            id: kit.id,
            set: false,
            category: resolved.category,
            kind: resolved.kind(),
            ped_type: first(resolved.tag(ped_type)),
            character: false,
            name: String::new(),
            category_name: String::new(),
            search: String::new(),
        });
    }
    let named = !crate::state::gta6_names::vocabulary(&gta6.install).is_empty();
    for row in &mut rows {
        name_row(gta6, row);
    }
    drop(library);
    let mut by_id = HashMap::new();
    for (at, row) in rows.iter().enumerate().filter(|(_, row)| !row.set) {
        by_id.entry(row.id).or_insert(at);
    }
    Ok(Loaded {
        root: root.to_path_buf(),
        catalogues,
        models,
        rows,
        by_id,
        named,
    })
}

fn name_row(gta6: &crate::state::gta6::session::Gta6Session, row: &mut KitRow) {
    let said = |hash: u32| crate::state::gta6_names::said32(&gta6.install, hash);
    row.name = said(row.id);
    row.category_name = match row.category {
        0 => said(row.kind),
        category => said(category),
    };
    row.search = format!("{} {}", row.name, row.category_name).to_lowercase();
}

/// The bodies of `parts` read: each found part's drawable placed where it stands on the ped, the
/// largest the anchor its document is opened on.
pub(crate) fn read_parts(parts: &[WornPart]) -> Result<ReadParts, String> {
    let mut read = ReadParts {
        anchor: Gta6Model {
            name: String::new(),
            archive: PathBuf::new(),
            offset: 0,
        },
        parts: Vec::new(),
        skeletons: Vec::new(),
        names: Vec::new(),
        dressed: BTreeMap::new(),
    };
    let mut largest = -1.0f32;
    for worn in parts {
        let Some(model) = &worn.model else {
            continue;
        };
        let Some((skeleton, resource)) = read_drawable(model) else {
            tracing::info!(model = %model.name, "a character's part did not read");
            continue;
        };
        if let Some(drawable) = crate::state::gta6_resource::drawable_of(&resource, None) {
            let size =
                (glam::Vec3::from(drawable.box_max) - glam::Vec3::from(drawable.box_min)).length();
            if size > largest {
                largest = size;
                read.anchor = model.clone();
            }
        }
        read.dressed
            .insert(drawable_word(&model.name), worn.textures.clone());
        read.parts.push(Part {
            place: Mat4::IDENTITY,
            resource,
        });
        read.skeletons.push(skeleton);
        read.names.push(model.name.clone());
    }
    if read.parts.is_empty() {
        return Err(tr!("None of the character's parts read").to_string());
    }
    Ok(read)
}

/// The drawable `model` is, or the first its dictionary holds, with the skeleton it is skinned to.
fn read_drawable(model: &Gta6Model) -> Option<(Option<Skeleton>, Resource)> {
    let file = std::fs::File::open(&model.archive).ok()?;
    or_gta6_interchange::character::read_part_drawable(&file, model.offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_composition_names_its_kits_by_hash_and_reads_back_as_written() {
        let kept = Composition {
            version: 1,
            members: vec![Member {
                kit: 0xDEAD_BEEF,
                state: 0,
                tints: Some([1, 2, 255]),
            }],
            hide_covered: true,
        };
        let text = serde_json::to_string(&kept).expect("a composition writes");
        assert!(text.contains(&0xDEAD_BEEFu32.to_string()));
        let read: Composition = serde_json::from_str(&text).expect("and reads back");
        assert_eq!(read, kept);
        assert!(composition_file("../escape").is_none());
        assert!(composition_file("").is_none());
    }
}
