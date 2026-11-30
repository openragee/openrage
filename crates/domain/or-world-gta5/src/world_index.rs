//! The world of a mounted GTA V install, by name and by position.
//!
//! Every map, type file, archetype and static bound the mount lists, each read from its own file
//! and held a root archive at a time, so [`refresh`] can keep the index on disk and a later start
//! reads again only the archives whose file changed. With them, what a list of the models is said
//! from and no file is opened for: how often each map places each archetype, how often the
//! interiors of each type file do, and where each model and texture file lies.
//!
//! ⚠ Every copy an archive holds is read, not only the one the mount would load: which copy wins is
//! settled when the archives are put together, last in mount order as [`crate::Catalogue`] has it,
//! so an archive that changes cannot leave the index without the copy it used to shadow.
//!
//! ⚠ A file in the folder that patches a pack ([`WorldSource::patch_of`]) lies in the title update,
//! which mounts before every pack, and is the copy the mount opens at the pack's own path: it takes
//! its place in the order right after the pack's archive, and keeps the logical path it is listed at.
//!
//! ⚠ A file of an archive the game loads no file of, and a map a pack's copy stands in for
//! ([`WorldSource::switching`]), is read and kept like any other and is the copy of no name: a
//! pack's copy of a map of the base game is another name's file, and a change set of the pack
//! says which of the two the game loads.

mod kept;
mod mounted;
mod switching;
pub(crate) mod tree;

use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};

use crate::{ArchetypeKind, MapData, MapTypes, StateGroups};
use glam::Vec3;
use or_io::meta::binary::parse_meta_binary_full;
use or_io::meta::{Diagnostics, ErrorMode, MetaInstance};
use or_title::vfs::{EntryFacts, Vfs};
use or_world::model::EVERY_HOUR;

use crate::archetype_assets::Via;
use crate::catalogue::{map_of_bound_stem, Kind};
use crate::contents::ModelContents;
use crate::tables::{stated_bounds, InstallTables, NamedBounds};

pub use kept::{refresh, Kept, KeptError, RULES, VERSION};
pub use mounted::MountedWorld;
pub use switching::{Copies, Switching};
use tree::BoxTree;

/// A box, as `(min, max)`.
pub type Span = (Vec3, Vec3);

/// Archetypes by name, each once with how often it comes, lowest name first.
pub type Counted = Vec<(u32, u32)>;

/// What tells a changed archive from the one read before: the file on disk that holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    /// Bytes.
    pub size: u64,
    /// Nanoseconds since the Unix epoch.
    pub modified: u64,
}

/// One root archive of a mount.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Archive {
    /// The device its files answer to, without the colon.
    pub device: String,
    /// Where it sits, relative to the install.
    pub container: String,
    /// `None` where no file on disk could be asked, and such an archive is read at every build.
    pub stamp: Option<Stamp>,
}

/// What an index reads a mount through: its root archives, their entries and their files.
pub trait WorldSource {
    /// What tells this mount from another install's, as the kept index states it.
    fn identity(&self) -> String;

    /// Each root archive, in mount order.
    fn archives(&self) -> Vec<Archive>;

    /// Every file of root archive `archive`, its nested archives descended, in its own order.
    fn entries(&self, archive: usize, visit: &mut dyn FnMut(&EntryFacts));

    /// The whole of the file `logical` that root archive `archive` holds.
    fn open(&self, archive: usize, logical: &str) -> Option<Vec<u8>>;

    /// The front of it, of at most `limit` bytes where the archive can read less than the whole.
    fn open_head(&self, archive: usize, logical: &str, limit: usize) -> Option<Vec<u8>>;

    /// The folder whose files the mount stacks over root archive `archive`'s on its device, as the logical path they start with (`update:/dlc_patch/pack/`); none where nothing patches it.
    fn patch_of(&self, _archive: usize) -> Option<String> {
        None
    }

    /// How the archives stand in the game, by what the mount's packs register and switch; every one on where the mount states nothing of it.
    fn switching(&self) -> Switching {
        Switching::default()
    }
}

/// What a `.ymap` states of itself; `None` in its row where the file did not read as a map.
#[derive(Debug, Clone, PartialEq)]
struct MapFacts {
    parent: u32,
    flags: u32,
    content_flags: u32,
    entities: Option<Span>,
    streaming: Option<Span>,
    /// The archetype of each interior the map places, each once, lowest first.
    interiors: Vec<u32>,
    /// Each archetype the map places and how often, its entities and its grass batches alike.
    placed: Counted,
}

#[derive(Debug, Clone, PartialEq)]
struct MapRow {
    logical: String,
    facts: Option<MapFacts>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ArchetypeRow {
    name: u32,
    kind: ArchetypeKind,
    span: Option<Span>,
    /// `bsCentre` and `bsRadius`, which mean something where `span` is stated.
    sphere: (Vec3, f32),
    lod_dist: f32,
    asset_name: u32,
    drawable_dictionary: u32,
    texture_dictionary: u32,
    /// `timeFlags`, which mean something of a time archetype.
    time_flags: u32,
}

#[derive(Debug, Clone, PartialEq)]
struct TypeFileRow {
    logical: String,
    /// `None` where the file did not read as a type file.
    archetypes: Option<Vec<ArchetypeRow>>,
    /// Each archetype the file's interiors hold among their entities and their entity sets and how often.
    inside: Counted,
}

/// What switches one map group of a manifest, as the group states it.
#[derive(Debug, Clone, PartialEq)]
struct GroupGate {
    name: u32,
    flags: u32,
    /// One bit an hour of the day, bit 0 for midnight.
    hours: u32,
    weather_types: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq)]
struct ManifestRow {
    logical: String,
    read: bool,
    groups: Vec<NamedBounds>,
    interiors: Vec<NamedBounds>,
    gates: Vec<GroupGate>,
}

#[derive(Debug, Clone, PartialEq)]
struct BoundRow {
    logical: String,
    /// `None` where no root could be read of the file.
    span: Option<Span>,
}

/// What one root archive holds of the world, each list in the archive's own order.
#[derive(Debug, Clone, PartialEq)]
struct ArchiveRows {
    archive: Archive,
    maps: Vec<MapRow>,
    type_files: Vec<TypeFileRow>,
    manifests: Vec<ManifestRow>,
    bounds: Vec<BoundRow>,
    /// The logical path of each drawable, fragment, drawable dictionary and texture dictionary.
    files: Vec<String>,
}

/// One map the mount would load.
#[derive(Debug, Clone, PartialEq)]
pub struct Map {
    /// The file's stem in lower case, which is the name the game keeps the map under.
    pub name: String,
    /// `string_hash` of [`Self::name`], which a parent and a manifest name it by.
    pub hash: u32,
    pub logical: String,
    /// The root archive that lists it, by its place in mount order, which is where [`WorldSource::open`] reads it from.
    pub archive: usize,
    /// Whether the file read as a map; every field below is empty where it did not.
    pub read: bool,
    /// The map's `parent`, zero where it has none.
    pub parent: u32,
    pub flags: u32,
    pub content_flags: u32,
    pub entities: Option<Span>,
    pub streaming: Option<Span>,
    /// The archetype of each interior the map places.
    pub interiors: Vec<u32>,
    /// Each archetype the map places and how often, its entities and its grass batches alike.
    pub placed: Counted,
}

/// One type file the mount would load.
#[derive(Debug, Clone, PartialEq)]
pub struct TypeFile {
    /// The file's stem in lower case.
    pub name: String,
    pub hash: u32,
    pub logical: String,
    /// The root archive that lists it, by its place in mount order, which is where [`WorldSource::open`] reads it from.
    pub archive: usize,
    /// Whether the file read as a type file.
    pub read: bool,
    /// How many archetypes it declares.
    pub archetypes: usize,
    /// Each archetype its interiors hold among their entities and their entity sets and how often.
    pub inside: Counted,
}

/// One archetype, as the last type file to declare it does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Archetype {
    pub name: u32,
    /// The [`TypeFile::hash`] of the file that declares it.
    pub type_file: u32,
    /// Whether the type file declares it as a base, a time or an interior archetype.
    pub kind: ArchetypeKind,
    /// `bbMin` and `bbMax`.
    pub span: Option<Span>,
    /// `bsCentre` and `bsRadius`, in metres, which mean something where [`Self::span`] is stated.
    pub sphere: (Vec3, f32),
    /// Metres.
    pub lod_dist: f32,
    /// `assetName`: the drawable or the fragment that draws it, or its entry in [`Self::drawable_dictionary`]; zero where it states none.
    pub asset_name: u32,
    /// Zero where it states none.
    pub drawable_dictionary: u32,
    /// Zero where it states none.
    pub texture_dictionary: u32,
    /// `timeFlags`, which mean something of a time archetype: one bit an hour it draws in, bit 0 for midnight.
    pub time_flags: u32,
}

impl Archetype {
    /// The hours it draws in, one bit an hour with bit 0 for midnight: every hour for one that is no time archetype.
    pub fn hours(&self) -> u32 {
        match self.kind {
            ArchetypeKind::Time => self.time_flags & EVERY_HOUR,
            ArchetypeKind::Base | ArchetypeKind::Mlo => EVERY_HOUR,
        }
    }
}

/// One `.ybn` the mount would load.
#[derive(Debug, Clone, PartialEq)]
pub struct Bound {
    /// The file's stem in lower case.
    pub name: String,
    pub hash: u32,
    pub logical: String,
    /// The root archive that lists it, by its place in mount order, which is where [`WorldSource::open`] reads it from.
    pub archive: usize,
    /// The box its header states, as the file has it.
    pub span: Option<Span>,
}

/// What carries a bound, and why the index says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Carrier {
    /// The map group or the map, or for [`Via::ManifestInterior`] the interior archetype.
    pub name: u32,
    pub via: Via,
}

/// One bound a map's collision is in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Carried<'a> {
    /// The bound's name, as the manifest or the filename gives it.
    pub name: u32,
    pub via: Via,
    /// `None` where the mount holds no such file.
    pub bound: Option<&'a Bound>,
}

/// One bound whose box holds a position, and what carries it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoundAt<'a> {
    pub bound: &'a Bound,
    pub carriers: &'a [Carrier],
}

/// Whether a kept index served a build.
#[derive(Debug)]
pub enum KeptState {
    /// None was given.
    Absent,
    /// It was of this mount as it stands: nothing was read.
    Current,
    /// It was of this install with other archives: each changed one was read again.
    Changed,
    /// It was of another install, so nothing of it was taken.
    Foreign,
    /// It could not be read, and why; every archive was read.
    Refused(KeptError),
}

/// What a build took from a kept index and what it read.
#[derive(Debug)]
pub struct Report {
    pub kept: KeptState,
    /// How many root archives the mount lists.
    pub archives: usize,
    /// The container of each archive whose entries were read, in mount order.
    pub read: Vec<String>,
    /// How many files were opened to read them; a bound read whole after its front counts twice.
    pub opened: u64,
    /// Why the index was not written back, where a write was tried and failed.
    pub not_kept: Option<std::io::Error>,
}

/// Every map, type file, archetype and bound of a mount, and what lies at a position.
#[derive(Debug)]
pub struct WorldIndex {
    identity: String,
    archives: Vec<ArchiveRows>,
    maps: Vec<Map>,
    map_by_hash: HashMap<u32, usize>,
    /// The maps a pack's copy stands in for, of a name no map of the game has: none streams, and each names the bounds of its place.
    taken_over: Vec<Map>,
    /// The streaming extents of [`Self::taken_over`], by each map's place there.
    taken_tree: BoxTree,
    type_files: Vec<TypeFile>,
    type_file_by_hash: HashMap<u32, usize>,
    archetypes: HashMap<u32, Archetype>,
    redefined: usize,
    /// By an archetype's name, the type files whose declaration of it a later one replaced, in the mount's order.
    redeclared: HashMap<u32, Vec<u32>>,
    /// The folder that patches a root archive, by the archive's place in mount order.
    patches: Vec<(usize, String)>,
    switching: Switching,
    bounds: Vec<Bound>,
    bound_by_hash: HashMap<u32, usize>,
    /// The bounds whose stem names each map, by the map's hash.
    stem_bounds: HashMap<u32, Vec<u32>>,
    tables: InstallTables,
    state_groups: StateGroups,
    carriers: HashMap<u32, Vec<Carrier>>,
    /// By a map's hash, the places in `bounds` of what it carries whose file states no box.
    boxless: HashMap<u32, Vec<u32>>,
    map_tree: BoxTree,
    bound_tree: BoxTree,
}

/// The lower-case leaf and stem of a logical path.
fn leaf_and_stem(logical: &str) -> (String, String) {
    let leaf = logical.rsplit('/').next().unwrap_or(logical);
    let leaf = leaf.to_ascii_lowercase();
    let stem = leaf
        .rsplit_once('.')
        .map_or(leaf.as_str(), |(stem, _)| stem);
    let stem = stem.to_string();
    (leaf, stem)
}

/// Where a file stands in the mount's order: its root archive, or for a file of a patch folder the last archive that folder
/// patches, and above that archive's own files; then the archive that lists it and the place of its row there.
type Rank = (usize, bool, usize, usize);

/// Whether `logical` begins with `front`, whatever the case of either.
fn begins(logical: &str, front: &str) -> bool {
    (logical.as_bytes().get(..front.len()))
        .is_some_and(|start| start.eq_ignore_ascii_case(front.as_bytes()))
}

/// What every folder of `patches` begins with, whatever its case: the folders of one title update share their device
/// and the folder the patches lie in.
fn shared_front(patches: &[(usize, String)]) -> &str {
    let Some((_, first)) = patches.first() else {
        return "";
    };
    let mut shared = first.len();
    for (_, folder) in patches {
        let same = first.bytes().zip(folder.bytes());
        let same = same.take_while(|(a, b)| a.eq_ignore_ascii_case(b));
        shared = shared.min(same.count());
    }
    // A folder is a path of the mount, which is ASCII, and a cut inside a character is no front at all.
    first.get(..shared).unwrap_or("")
}

/// The last root archive a folder of `patches` that holds `logical` patches, where `front` is their [`shared_front`]; `None` for a file of no such folder.
// ⚠ This is asked of every model and texture file a mount lists, and a title update patches tens of packs: a path that does
// not begin as every folder does is asked of none of them.
fn patched_root(patches: &[(usize, String)], front: &str, logical: &str) -> Option<usize> {
    if !begins(logical, front) {
        return None;
    }
    let patched = patches.iter().filter(|(_, folder)| begins(logical, folder));
    patched.map(|(root, _)| *root).max()
}

/// What says which files of a mount the game holds: the folder that patches a root archive, by the archive's place, and how the archives stand.
type Mount<'a> = (&'a [(usize, String)], &'a Switching);

/// Whether the game holds the file at `logical`, which the folder patching root archive `patched` holds where that is some: asked by the path its own pack names it at. With `on`, whether its archive is on.
fn held(
    archives: &[ArchiveRows],
    (patches, switching): Mount<'_>,
    (logical, patched): (&str, Option<usize>),
    on: bool,
) -> bool {
    let own = patched.and_then(|root| {
        let folders = patches.iter().filter(|(of, _)| *of == root);
        let folders = folders.map(|(_, folder)| folder.as_str());
        let rest = (folders.filter(|folder| begins(logical, folder)))
            .find_map(|folder| logical.get(folder.len()..));
        Some(format!("{}:/{}", archives.get(root)?.archive.device, rest?))
    });
    let own = own.as_deref().unwrap_or(logical);
    match on {
        true => switching.is_on(own),
        false => switching.holds(own),
    }
}

/// The rows `rows` picks of each archive that the game holds, each with its logical path, in the mount's order.
fn ranked<'a>(
    archives: &'a [ArchiveRows],
    (patches, switching): Mount<'_>,
    rows: impl Fn(&'a ArchiveRows) -> Vec<&'a str>,
) -> Vec<(Rank, &'a str)> {
    let mut all = Vec::new();
    let front = shared_front(patches);
    for (a, archive) in archives.iter().enumerate() {
        for (r, logical) in rows(archive).into_iter().enumerate() {
            let patched = patched_root(patches, front, logical);
            if !held(archives, (patches, switching), (logical, patched), false) {
                continue;
            }
            let rank = match patched {
                Some(root) => (root, true, a, r),
                None => (a, false, a, r),
            };
            all.push((rank, logical));
        }
    }
    all.sort_unstable();
    all
}

/// Each name of `names` that is not zero and how often it comes.
fn counted(names: impl Iterator<Item = u32>) -> Counted {
    let mut names: Vec<u32> = names.filter(|name| *name != 0).collect();
    names.sort_unstable();
    let mut counted = Counted::new();
    for name in names {
        match counted.last_mut() {
            Some((last, count)) if *last == name => *count += 1,
            _ => counted.push((name, 1)),
        }
    }
    counted
}

/// The archive and the row of the last copy of each leaf of `ranked`, by the leaf in lower case.
fn winners(ranked: &[(Rank, &str)]) -> HashMap<String, (usize, usize)> {
    let last = |&((_, _, a, r), logical): &(Rank, &str)| (leaf_and_stem(logical).0, (a, r));
    ranked.iter().map(last).collect()
}

/// The copy the mount would load of each file `wanted` takes by its leaf in lower case and its logical path: the leaf, the root archive that lists it and that path, by the leaf.
// ⚠ Lists every archive's entries and opens no file. The last copy of a leaf wins among the files
// `wanted` takes and no other, and an archive is asked whether or not a pack switches it on.
pub(crate) fn winning_files(
    source: &dyn WorldSource,
    wanted: &dyn Fn(&str, &str) -> bool,
) -> Vec<(String, usize, String)> {
    let listed = source.archives().len();
    let patches: Vec<(usize, String)> = (0..listed)
        .filter_map(|archive| Some((archive, source.patch_of(archive)?)))
        .collect();
    let front = shared_front(&patches);
    let mut all: Vec<(Rank, String)> = Vec::new();
    for archive in 0..listed {
        let mut row = 0;
        source.entries(archive, &mut |facts| {
            if !wanted(&facts.leaf.to_ascii_lowercase(), &facts.logical) {
                return;
            }
            let rank = match patched_root(&patches, front, &facts.logical) {
                Some(root) => (root, true, archive, row),
                None => (archive, false, archive, row),
            };
            all.push((rank, facts.logical.clone()));
            row += 1;
        });
    }
    all.sort_unstable();
    let mut last: HashMap<String, (usize, String)> = HashMap::new();
    for ((_, _, archive, _), logical) in all {
        last.insert(leaf_and_stem(&logical).0, (archive, logical));
    }
    let mut files: Vec<(String, usize, String)> = (last.into_iter())
        .map(|(leaf, (archive, logical))| (leaf, archive, logical))
        .collect();
    files.sort_unstable();
    files
}

/// A metadata file as its value tree, read as the dependency tables read one.
pub fn parse(bytes: &[u8]) -> Option<MetaInstance> {
    let mut diags = Diagnostics::new(ErrorMode::Lenient);
    parse_meta_binary_full(or_io::meta::default_library(), bytes, &mut diags)
        .ok()
        .map(|(root, _)| root)
}

/// Each archetype `map` places and how often.
// ⚠ A grass batch is a placement and no entity, and an archetype named zero names nothing: counted as the placement index
// counts them.
fn placed_by(map: &MapData<'_>) -> Counted {
    let entities = map.entities().map(|entity| entity.archetype());
    let batches = map.grass_batches().map(|batch| batch.archetype());
    counted(entities.chain(batches))
}

fn map_facts(bytes: &[u8]) -> Option<MapFacts> {
    let root = parse(bytes)?;
    let map = MapData::new(&root)?;
    let mut interiors: Vec<u32> = map
        .entities()
        .filter(|entity| entity.is_interior_instance())
        .map(|entity| entity.archetype())
        .filter(|archetype| *archetype != 0)
        .collect();
    interiors.sort_unstable();
    interiors.dedup();
    let placed = placed_by(&map);
    Some(MapFacts {
        parent: map.parent(),
        flags: map.flags(),
        content_flags: map.content_flags(),
        entities: map.stored_entities_extents(),
        streaming: map.stored_streaming_extents(),
        interiors,
        placed,
    })
}

/// The archetypes a type file declares, and each archetype its interiors hold with how often.
fn archetype_rows(bytes: &[u8]) -> Option<(Vec<ArchetypeRow>, Counted)> {
    let root = parse(bytes)?;
    let types = MapTypes::new(&root)?;
    let rows = types
        .archetypes()
        .filter(|archetype| archetype.name() != 0)
        .map(|archetype| {
            let bounds = archetype.bounds();
            ArchetypeRow {
                name: archetype.name(),
                kind: archetype.kind(),
                span: bounds.map(|bounds| (bounds.min, bounds.max)),
                sphere: bounds.map_or((Vec3::ZERO, 0.0), |bounds| (bounds.centre, bounds.radius)),
                lod_dist: archetype.lod_dist(),
                asset_name: archetype.asset_name(),
                drawable_dictionary: archetype.drawable_dictionary(),
                texture_dictionary: archetype.texture_dictionary(),
                time_flags: archetype.time_flags(),
            }
        });
    let interiors = types
        .archetypes()
        .filter_map(|archetype| archetype.interior());
    let inside = interiors.flat_map(|interior| {
        let sets = interior.entity_sets().flat_map(|set| set.entities());
        interior
            .entities()
            .chain(sets)
            .map(|entity| entity.archetype())
    });
    Some((rows.collect(), counted(inside)))
}

fn manifest_row(logical: String, bytes: Option<&[u8]>) -> ManifestRow {
    let root = bytes.and_then(parse);
    let manifest = root.as_ref().and_then(crate::Manifest::new);
    let (groups, interiors) = manifest.map(stated_bounds).unwrap_or_default();
    let gates = manifest.into_iter().flat_map(|m| m.state_groups());
    let gates = gates.map(|group| GroupGate {
        name: group.name(),
        flags: group.flags(),
        hours: group.hours_on_off(),
        weather_types: group.weather_types(),
    });
    ManifestRow {
        logical,
        read: manifest.is_some(),
        groups,
        interiors,
        gates: gates.collect(),
    }
}

/// Read what root archive `index` of `source` holds of the world, counting each file opened.
///
/// ⚠ One value tree at a time: a retail install's maps and type files do not fit in memory
/// together, so each is folded into its row and dropped before the next is opened.
fn read_archive(
    source: &dyn WorldSource,
    index: usize,
    archive: Archive,
    opened: &Cell<u64>,
) -> ArchiveRows {
    let mut wanted: Vec<(Kind, String)> = Vec::new();
    source.entries(index, &mut |facts| {
        let kind = Kind::of_leaf(&facts.leaf);
        if matches!(
            kind,
            Kind::MapData
                | Kind::MapTypes
                | Kind::Manifest
                | Kind::Bounds
                | Kind::Drawable
                | Kind::Fragment
                | Kind::DrawableDict
                | Kind::TextureDict
        ) {
            wanted.push((kind, facts.logical.clone()));
        }
    });
    let unopened = Cell::new(false);
    let whole = |logical: &str| {
        opened.set(opened.get() + 1);
        let bytes = source.open(index, logical);
        unopened.set(unopened.get() || bytes.is_none());
        bytes
    };
    let mut rows = ArchiveRows {
        archive,
        maps: Vec::new(),
        type_files: Vec::new(),
        manifests: Vec::new(),
        bounds: Vec::new(),
        files: Vec::new(),
    };
    for (kind, logical) in wanted {
        match kind {
            Kind::MapData => {
                let facts = whole(&logical).as_deref().and_then(map_facts);
                rows.maps.push(MapRow { logical, facts });
            }
            Kind::MapTypes => {
                let read = whole(&logical).as_deref().and_then(archetype_rows);
                let (archetypes, inside) = match read {
                    Some((archetypes, inside)) => (Some(archetypes), inside),
                    None => (None, Vec::new()),
                };
                rows.type_files.push(TypeFileRow {
                    logical,
                    archetypes,
                    inside,
                });
            }
            Kind::Manifest => {
                let bytes = whole(&logical);
                rows.manifests.push(manifest_row(logical, bytes.as_deref()));
            }
            Kind::Bounds => {
                let mut read = ModelContents::new();
                read.read_bound_from(
                    0,
                    || {
                        opened.set(opened.get() + 1);
                        source.open_head(index, &logical, Vfs::BOUND_FRONT)
                    },
                    || whole(&logical),
                );
                let span = read.bound_box_of(0);
                rows.bounds.push(BoundRow { logical, span });
            }
            // A model or a texture file is named and never opened.
            _ => rows.files.push(logical),
        }
    }
    // ⚠ A file the mount lists and could not open is no fact about the file: an archive held open, a failed read, a key not yet
    // loaded. Its rows say unread all the same, so the archive is kept with no stamp and the next build reads it again.
    if unopened.get() {
        rows.archive.stamp = None;
    }
    rows
}

impl WorldIndex {
    /// The index of `source`: an archive `kept` holds as the mount now has it is taken from it, and every other is read.
    pub fn build(source: &dyn WorldSource, kept: Option<Kept>) -> (Self, Report) {
        let identity = source.identity();
        let listed = source.archives();
        let mut state = KeptState::Absent;
        // ⚠ A queue: a mount can list one archive twice, and each listing takes rows of its own.
        let mut carried: HashMap<(String, String), VecDeque<ArchiveRows>> = HashMap::new();
        if let Some(kept) = kept {
            if kept.identity != identity {
                state = KeptState::Foreign;
            } else {
                state = if kept.key == kept::key_of(&identity, listed.iter()) {
                    KeptState::Current
                } else {
                    KeptState::Changed
                };
                for rows in kept.archives {
                    let at = (rows.archive.device.clone(), rows.archive.container.clone());
                    carried.entry(at).or_default().push_back(rows);
                }
            }
        }
        let opened = Cell::new(0);
        let mut read = Vec::new();
        let mut archives = Vec::with_capacity(listed.len());
        let patches: Vec<(usize, String)> = (0..listed.len())
            .filter_map(|archive| Some((archive, source.patch_of(archive)?)))
            .collect();
        for (index, archive) in listed.into_iter().enumerate() {
            let at = (archive.device.clone(), archive.container.clone());
            // ⚠ An archive with no stamp is never taken from a kept index: nothing says it stands.
            let same = (carried.get_mut(&at).and_then(VecDeque::pop_front))
                .filter(|rows| archive.stamp.is_some() && rows.archive == archive);
            archives.push(match same {
                Some(rows) => rows,
                None => {
                    read.push(archive.container.clone());
                    read_archive(source, index, archive, &opened)
                }
            });
        }
        // ⚠ The key cannot tell an archive with no stamp from itself, and it is read all the same.
        if matches!(state, KeptState::Current) && !read.is_empty() {
            state = KeptState::Changed;
        }
        let report = Report {
            kept: state,
            archives: archives.len(),
            read,
            opened: opened.get(),
            not_kept: None,
        };
        let index = Self::of_rows(identity, archives, &patches, source.switching());
        (index, report)
    }

    /// Put the archives' rows together: the copy the mount would load of each file the game holds, the tables,
    /// what carries each bound and the two trees. `patches` names the folder that patches a root archive, by its place,
    /// and `switching` how the archives stand in the game.
    fn of_rows(
        identity: String,
        archives: Vec<ArchiveRows>,
        patches: &[(usize, String)],
        switching: Switching,
    ) -> Self {
        let mount = (patches, &switching);
        let listed_maps = ranked(&archives, mount, |rows| {
            rows.maps.iter().map(|row| row.logical.as_str()).collect()
        });
        // ⚠ A map of an invalidated archive streams unless a copy stands in for it or a change set
        // invalidates it by name: the packs carry a copy of what streams by default and leave the
        // maps a script or a group lets in to the base game.
        let front = shared_front(patches);
        let on = |logical: &str| {
            let patched = patched_root(patches, front, logical);
            held(&archives, mount, (logical, patched), true)
        };
        let named: Vec<(String, bool)> = (listed_maps.iter())
            .map(|(_, logical)| (leaf_and_stem(logical).1, on(logical)))
            .collect();
        let copies = Copies::of(named.iter().map(|(name, on)| (name.as_str(), *on)));
        let streams = |(name, on): &(String, bool)| {
            !switching.invalidates_map(name) && (*on || !copies.stand_in_for(name))
        };
        let maps: Vec<(Rank, &str)> = (listed_maps.iter().zip(&named))
            .filter(|(_, named)| streams(named))
            .map(|(row, _)| *row)
            .collect();
        let type_files = ranked(&archives, mount, |rows| {
            (rows.type_files.iter().map(|row| row.logical.as_str())).collect()
        });
        let manifests = ranked(&archives, mount, |rows| {
            (rows.manifests.iter().map(|row| row.logical.as_str())).collect()
        });
        let bounds = ranked(&archives, mount, |rows| {
            rows.bounds.iter().map(|row| row.logical.as_str()).collect()
        });
        // The last copy of a leaf wins, and a file takes its winner's place in the mount's order,
        // so a later pack's type file is the one a redefined archetype is taken from.
        let (map_winner, types_winner, bound_winner) =
            (winners(&maps), winners(&type_files), winners(&bounds));
        // ⚠ Every manifest is called the same, so a patched one replaces by its path: the path under the archive's device that a
        // file of the folder patching it answers at, in lower case.
        let mut patched_manifests: HashSet<String> = HashSet::new();
        for &((root, over, ..), logical) in &manifests {
            let folder = patches.iter().find(|(patched, _)| over && *patched == root);
            if let Some((_, folder)) = folder {
                let rest = &logical[folder.len()..];
                let under = format!("{}:/{rest}", archives[root].archive.device);
                patched_manifests.insert(under.to_ascii_lowercase());
            }
        }

        let mut index = Self {
            identity,
            archives: Vec::new(),
            maps: Vec::new(),
            map_by_hash: HashMap::new(),
            taken_over: Vec::new(),
            taken_tree: BoxTree::default(),
            type_files: Vec::new(),
            type_file_by_hash: HashMap::new(),
            archetypes: HashMap::new(),
            redefined: 0,
            redeclared: HashMap::new(),
            patches: patches.to_vec(),
            switching: Switching::default(),
            bounds: Vec::new(),
            bound_by_hash: HashMap::new(),
            stem_bounds: HashMap::new(),
            tables: InstallTables::new(),
            state_groups: StateGroups::new(),
            carriers: HashMap::new(),
            boxless: HashMap::new(),
            map_tree: BoxTree::default(),
            bound_tree: BoxTree::default(),
        };
        let map_of = |a: usize, r: usize| {
            let row = &archives[a].maps[r];
            let (_, name) = leaf_and_stem(&row.logical);
            let facts = row.facts.clone();
            Map {
                hash: or_io::string_hash(name.as_bytes()),
                name,
                logical: row.logical.clone(),
                archive: a,
                read: facts.is_some(),
                parent: facts.as_ref().map_or(0, |f| f.parent),
                flags: facts.as_ref().map_or(0, |f| f.flags),
                content_flags: facts.as_ref().map_or(0, |f| f.content_flags),
                entities: facts.as_ref().and_then(|f| f.entities),
                streaming: facts.as_ref().and_then(|f| f.streaming),
                interiors: (facts.as_ref()).map_or_else(Vec::new, |f| f.interiors.clone()),
                placed: facts.map_or_else(Vec::new, |f| f.placed),
            }
        };
        for &((_, _, a, r), logical) in &maps {
            if map_winner.get(&leaf_and_stem(logical).0) != Some(&(a, r)) {
                continue;
            }
            let map = map_of(a, r);
            index.map_by_hash.insert(map.hash, index.maps.len());
            index.maps.push(map);
        }
        // ⚠ A map a pack's copy stands in for streams no more and still names the bounds of its
        // place: the packs carry the maps of a part of the world and none of its collision.
        let once_winner = winners(&listed_maps);
        for &((_, _, a, r), logical) in &listed_maps {
            let leaf = leaf_and_stem(logical).0;
            if !map_winner.contains_key(&leaf) && once_winner.get(&leaf) == Some(&(a, r)) {
                index.taken_over.push(map_of(a, r));
            }
        }
        for &((_, _, a, r), _) in &type_files {
            let row = &archives[a].type_files[r];
            let (leaf, name) = leaf_and_stem(&row.logical);
            if types_winner.get(&leaf) != Some(&(a, r)) {
                continue;
            }
            let hash = or_io::string_hash(name.as_bytes());
            for archetype in row.archetypes.iter().flatten() {
                let declared = Archetype {
                    name: archetype.name,
                    type_file: hash,
                    kind: archetype.kind,
                    span: archetype.span,
                    sphere: archetype.sphere,
                    lod_dist: archetype.lod_dist,
                    asset_name: archetype.asset_name,
                    drawable_dictionary: archetype.drawable_dictionary,
                    texture_dictionary: archetype.texture_dictionary,
                    time_flags: archetype.time_flags,
                };
                if let Some(earlier) = index.archetypes.insert(archetype.name, declared) {
                    index.redefined += 1;
                    let replaced = index.redeclared.entry(archetype.name).or_default();
                    replaced.push(earlier.type_file);
                }
            }
            (index.type_file_by_hash).insert(hash, index.type_files.len());
            index.type_files.push(TypeFile {
                name,
                hash,
                logical: row.logical.clone(),
                archive: a,
                read: row.archetypes.is_some(),
                archetypes: row.archetypes.as_ref().map_or(0, Vec::len),
                inside: row.inside.clone(),
            });
        }
        for &((_, over, a, r), _) in &manifests {
            let row = &archives[a].manifests[r];
            if !over && patched_manifests.contains(&row.logical.to_ascii_lowercase()) {
                continue;
            }
            (index.tables).add_bounds(row.groups.clone(), row.interiors.clone());
            for gate in &row.gates {
                let bounds = row.groups.iter().find(|(name, _)| *name == gate.name);
                index.state_groups.add_group(
                    gate.name,
                    (gate.flags, gate.hours),
                    gate.weather_types.clone(),
                    bounds.map(|(_, bounds)| bounds.clone()).unwrap_or_default(),
                    &row.logical,
                );
            }
        }
        for &((_, _, a, r), _) in &bounds {
            let row = &archives[a].bounds[r];
            let (leaf, name) = leaf_and_stem(&row.logical);
            if bound_winner.get(&leaf) != Some(&(a, r)) {
                continue;
            }
            let hash = or_io::string_hash(name.as_bytes());
            if let Some(map) = map_of_bound_stem(&name) {
                let map = or_io::string_hash(map.as_bytes());
                index.stem_bounds.entry(map).or_default().push(hash);
            }
            index.bound_by_hash.insert(hash, index.bounds.len());
            index.bounds.push(Bound {
                name,
                hash,
                logical: row.logical.clone(),
                archive: a,
                span: row.span,
            });
        }
        for map in &index.maps {
            index.state_groups.add_map_flags(map.hash, map.flags);
        }
        index.archives = archives;
        index.switching = switching;
        index.carry();
        index
    }

    /// Say what carries each bound, and build the two trees.
    fn carry(&mut self) {
        let mut carriers: HashMap<u32, Vec<Carrier>> = HashMap::new();
        let mut carry = |bound: u32, name: u32, via: Via| {
            carriers
                .entry(bound)
                .or_default()
                .push(Carrier { name, via });
        };
        for group in self.tables.bounded_groups() {
            for &bound in self.tables.static_bounds_of(group) {
                carry(bound, group, Via::ManifestMapDataGroup);
            }
        }
        for interior in self.tables.bounded_interiors() {
            for &bound in self.tables.interior_bounds_of(interior) {
                carry(bound, interior, Via::ManifestInterior);
            }
        }
        for map in self.maps.iter().chain(&self.taken_over) {
            for found in self.stem_bounds_of(map) {
                carry(found.name, map.hash, found.via);
            }
        }
        for list in carriers.values_mut() {
            list.sort_by_key(|carrier| carrier.name);
        }
        self.carriers = carriers;

        self.map_tree = BoxTree::build(self.maps.iter().enumerate().filter_map(|(at, map)| {
            let (min, max) = map.streaming?;
            Some((min, max, at as u32))
        }));
        self.taken_tree = BoxTree::build((0u32..).zip(&self.taken_over).filter_map(|(at, map)| {
            let (min, max) = map.streaming?;
            Some((min, max, at))
        }));
        // ⚠ Only a bound a map group or a map's stem carries is asked by position. A `.ybn` that
        // is an archetype's own collision states its box about the model's origin, and one an
        // interior alone carries about the interior's: neither box is a place in the world.
        let in_the_world = |bound: &Bound| {
            let mut carriers = self.carriers.get(&bound.hash).into_iter().flatten();
            carriers.any(|by| by.via != Via::ManifestInterior)
        };
        self.bound_tree =
            BoxTree::build(self.bounds.iter().enumerate().filter_map(|(at, bound)| {
                let (min, max) = bound.span?;
                in_the_world(bound).then_some((min, max, at as u32))
            }));
        // ⚠ A carried bound with no box the tree takes is in no column by its own word, so it is
        // kept under each map that carries it and asked where that map streams.
        let mut boxless: HashMap<u32, Vec<u32>> = HashMap::new();
        for (at, bound) in self.bounds.iter().enumerate() {
            if bound
                .span
                .is_some_and(|(min, max)| tree::is_a_box(min, max))
            {
                continue;
            }
            for carrier in self.carriers.get(&bound.hash).into_iter().flatten() {
                if !matches!(carrier.via, Via::ManifestInterior) {
                    boxless.entry(carrier.name).or_default().push(at as u32);
                }
            }
        }
        self.boxless = boxless;
    }

    /// The bounds a map's own stem names, where no manifest group names any for it.
    fn stem_bounds_of<'a>(&'a self, map: &'a Map) -> impl Iterator<Item = Carried<'a>> + 'a {
        let stated = !self.tables.static_bounds_of(map.hash).is_empty();
        let named = (self.stem_bounds.get(&map.hash)).filter(|_| !stated);
        named.into_iter().flatten().map(move |&name| {
            let bound = self.bound(name);
            let inside = bound.and_then(|b| b.span).zip(map.streaming).map(
                |((min, max), (map_min, map_max))| {
                    min.cmpge(map_min).all() && max.cmple(map_max).all()
                },
            );
            Carried {
                name,
                via: Via::MapStemConvention {
                    inside_streaming_box: inside,
                },
                bound,
            }
        })
    }

    /// Every map the mount would load, in the mount's order.
    pub fn maps(&self) -> &[Map] {
        &self.maps
    }

    /// The map whose stem hashes to `name`.
    pub fn map(&self, name: u32) -> Option<&Map> {
        self.map_by_hash.get(&name).map(|at| &self.maps[*at])
    }

    /// The place in [`Self::maps`] of the map whose stem hashes to `name`.
    pub(crate) fn place_of_map(&self, name: u32) -> Option<u32> {
        self.map_by_hash.get(&name).map(|at| *at as u32)
    }

    /// The map `map` names as its parent, where the mount holds it.
    pub fn parent_of(&self, map: &Map) -> Option<&Map> {
        (map.parent != 0).then(|| self.map(map.parent)).flatten()
    }

    /// Every type file the mount would load, in the mount's order.
    pub fn type_files(&self) -> &[TypeFile] {
        &self.type_files
    }

    /// The type file whose stem hashes to `name`.
    pub fn type_file(&self, name: u32) -> Option<&TypeFile> {
        (self.type_file_by_hash.get(&name)).map(|at| &self.type_files[*at])
    }

    /// The archetype named `name`, as the last type file to declare it does.
    pub fn archetype(&self, name: u32) -> Option<&Archetype> {
        self.archetypes.get(&name)
    }

    /// Every archetype, each name once, in no order.
    pub fn archetypes(&self) -> impl Iterator<Item = &Archetype> {
        self.archetypes.values()
    }

    /// How many archetypes the type files declare, each name once.
    pub fn archetype_count(&self) -> usize {
        self.archetypes.len()
    }

    /// How often a later type file declared an archetype an earlier one had.
    pub fn redefined(&self) -> usize {
        self.redefined
    }

    /// The type files whose declaration of the archetype `name` a later one replaced, by their [`TypeFile::hash`] in the mount's order.
    pub fn redeclared(&self, name: u32) -> &[u32] {
        self.redeclared.get(&name).map_or(&[], Vec::as_slice)
    }

    /// The device of the pack the file `logical` of root archive `archive` belongs to: that archive's, or for a file of a folder that patches a pack, that pack's.
    pub fn pack_of(&self, archive: usize, logical: &str) -> &str {
        let front = shared_front(&self.patches);
        let root = patched_root(&self.patches, front, logical).unwrap_or(archive);
        (self.archives.get(root)).map_or("", |rows| rows.archive.device.as_str())
    }

    /// Every drawable, fragment, drawable dictionary and texture dictionary the archives list that the game holds, as the root archive that lists it and its logical path, in the mount's order: the last copy of a leaf is the one the mount would load.
    pub fn files(&self) -> Vec<(usize, &str)> {
        let mount = (&self.patches[..], &self.switching);
        let files = ranked(&self.archives, mount, |rows| {
            rows.files.iter().map(String::as_str).collect()
        });
        (files.into_iter())
            .map(|((_, _, archive, _), logical)| (archive, logical))
            .collect()
    }

    /// Every `.ybn` the mount would load, in the mount's order.
    pub fn bounds(&self) -> &[Bound] {
        &self.bounds
    }

    /// The `.ybn` whose stem hashes to `name`.
    pub fn bound(&self, name: u32) -> Option<&Bound> {
        self.bound_by_hash.get(&name).map(|at| &self.bounds[*at])
    }

    /// The place in [`Self::bounds`] of the `.ybn` whose stem hashes to `name`.
    pub(crate) fn place_of_bound(&self, name: u32) -> Option<u32> {
        self.bound_by_hash.get(&name).map(|at| *at as u32)
    }

    /// How many bounds a map group, a map's stem or an interior carries.
    pub fn carried_bounds(&self) -> usize {
        self.carriers.len()
    }

    /// The manifests read, and how many of them did not read as one.
    pub fn manifests(&self) -> (usize, usize) {
        let all = self.archives.iter().flat_map(|rows| &rows.manifests);
        let (mut count, mut unread) = (0, 0);
        for manifest in all {
            count += 1;
            unread += usize::from(!manifest.read);
        }
        (count, unread)
    }

    /// The tables the manifests fill: a map group's bounds and an interior's.
    pub fn tables(&self) -> &InstallTables {
        &self.tables
    }

    /// What switches each map group of the manifests, and which maps wait to be asked for.
    // ⚠ The last manifest in mount order to state a group keeps it here, and the first keeps its
    // bounds in [`Self::tables`]: each as the module that reads it has it.
    pub fn state_groups(&self) -> &StateGroups {
        &self.state_groups
    }

    /// The bounds of the map whose stem hashes to `map`: a manifest group's, else its stem's, then its interiors'.
    pub fn bounds_of_map(&self, map: u32) -> Vec<Carried<'_>> {
        let Some(map) = self.map(map) else {
            return Vec::new();
        };
        let group = (self.tables.static_bounds_of(map.hash).iter()).map(|&name| Carried {
            name,
            via: Via::ManifestMapDataGroup,
            bound: self.bound(name),
        });
        let interiors = map.interiors.iter().flat_map(|&interior| {
            (self.tables.interior_bounds_of(interior).iter()).map(|&name| Carried {
                name,
                via: Via::ManifestInterior,
                bound: self.bound(name),
            })
        });
        group
            .chain(self.stem_bounds_of(map))
            .chain(interiors)
            .collect()
    }

    /// The maps whose streaming extents hold `at`, in the mount's order.
    pub fn maps_at(&self, at: Vec3) -> Vec<&Map> {
        let found = self.map_tree.holding(at);
        found.iter().map(|&at| &self.maps[at as usize]).collect()
    }

    /// The bounds a map group or a map's stem carries whose box holds `at`, in the mount's order.
    pub fn bounds_at(&self, at: Vec3) -> Vec<BoundAt<'_>> {
        self.carried(&self.bound_tree.holding(at))
    }

    /// The maps whose streaming extents hold `x` and `y` at any height, in the mount's order.
    pub fn maps_in_column(&self, x: f32, y: f32) -> Vec<&Map> {
        self.maps_near_column(x, y, 0.0)
    }

    /// The maps whose streaming extents come within `radius` metres of the upright line through `x` and `y`, in the mount's order.
    pub fn maps_near_column(&self, x: f32, y: f32, radius: f32) -> Vec<&Map> {
        let found = self.map_tree.in_column(x, y, radius);
        found.iter().map(|&at| &self.maps[at as usize]).collect()
    }

    /// The bounds a map group or a map's stem carries whose box holds `x` and `y` at any height, in the mount's order.
    pub fn bounds_in_column(&self, x: f32, y: f32) -> Vec<BoundAt<'_>> {
        self.bounds_near_column(x, y, 0.0)
    }

    /// The bounds a map group or a map's stem carries whose box comes within `radius` metres of the upright line through `x` and `y`, in the mount's order.
    pub fn bounds_near_column(&self, x: f32, y: f32, radius: f32) -> Vec<BoundAt<'_>> {
        self.carried(&self.bound_tree.in_column(x, y, radius))
    }

    /// The bounds whose file states no box, carried by a map whose streaming extents come within `radius` metres of the upright line through `x` and `y`, in the mount's order; a map a pack's copy stands in for carries its own still.
    pub fn boxless_bounds_near_column(&self, x: f32, y: f32, radius: f32) -> Vec<BoundAt<'_>> {
        let maps = self.map_tree.in_column(x, y, radius);
        let maps = maps.iter().map(|at| &self.maps[*at as usize]);
        // ⚠ A map a pack's copy stands in for streams no more and carries its bounds still.
        let taken = self.taken_tree.in_column(x, y, radius);
        let taken = taken.iter().map(|at| &self.taken_over[*at as usize]);
        let carried = |map: &Map| self.boxless.get(&map.hash);
        let mut found: Vec<u32> = (maps.chain(taken).filter_map(carried).flatten())
            .copied()
            .collect();
        found.sort_unstable();
        found.dedup();
        self.carried(&found)
    }

    /// The bounds a manifest names for the interiors placed by a map whose streaming extents come within `radius` metres of the upright line through `x` and `y`, in the mount's order.
    pub fn interior_bounds_near_column(&self, x: f32, y: f32, radius: f32) -> Vec<BoundAt<'_>> {
        let maps = self.map_tree.in_column(x, y, radius);
        let interiors = maps
            .iter()
            .flat_map(|at| &self.maps[*at as usize].interiors);
        let named = interiors.flat_map(|interior| self.tables.interior_bounds_of(*interior));
        let mut found: Vec<u32> = named
            .filter_map(|name| self.place_of_bound(*name))
            .collect();
        found.sort_unstable();
        found.dedup();
        self.carried(&found)
    }

    /// Each bound of `found`, by its place in [`Self::bounds`], with what carries it.
    fn carried(&self, found: &[u32]) -> Vec<BoundAt<'_>> {
        let bound_at = |&at: &u32| {
            let bound = &self.bounds[at as usize];
            let carriers = self
                .carriers
                .get(&bound.hash)
                .map_or(&[][..], Vec::as_slice);
            BoundAt { bound, carriers }
        };
        found.iter().map(bound_at).collect()
    }

    /// The root archives the index was read from, in mount order.
    pub fn archives(&self) -> impl Iterator<Item = &Archive> {
        self.archives.iter().map(|rows| &rows.archive)
    }

    /// How many copies of a map, a type file or a bound a later archive's copy replaced.
    pub fn shadowed(&self) -> usize {
        let held: usize = (self.archives.iter())
            .map(|rows| rows.maps.len() + rows.type_files.len() + rows.bounds.len())
            .sum();
        held - self.maps.len() - self.type_files.len() - self.bounds.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::placement::PlacementIndex;
    use crate::tests_support::map_placing;

    #[test]
    fn a_map_counts_each_archetype_its_entities_and_its_grass_batches_place_and_none_named_zero() {
        let hash = |name: &str| or_io::string_hash(name.as_bytes());
        // An entity and a batch of one archetype are two placements of it, and the empty name hashes to zero.
        let entities = ["prop_x", "prop_y", "prop_x", "", "grass_a"];
        let grass = ["grass_a", "grass_b", "grass_a", ""];
        assert_eq!(hash(""), 0);
        let tree = map_placing("m", &entities, &grass);
        let map = MapData::new(&tree).expect("a map");
        let placed = placed_by(&map);

        let mut wanted: Vec<(u32, u32)> = Vec::new();
        for name in entities
            .iter()
            .chain(&grass)
            .filter(|name| !name.is_empty())
        {
            match wanted.iter_mut().find(|(known, _)| *known == hash(name)) {
                Some((_, count)) => *count += 1,
                None => wanted.push((hash(name), 1)),
            }
        }
        wanted.sort_unstable();
        assert_eq!(placed, wanted, "each once, lowest name first");
        assert_eq!(wanted.len(), 4);
        // And they are the counts of the index that keeps every placement.
        let mut walked = PlacementIndex::new();
        walked.add(&map);
        for (name, count) in &placed {
            assert_eq!(walked.of(*name).len(), *count as usize);
        }
        let counted: u64 = placed.iter().map(|(_, count)| u64::from(*count)).sum();
        assert_eq!(counted + walked.nameless(), walked.seen());
        assert_eq!(walked.nameless(), 2);
    }

    #[test]
    fn a_path_is_of_the_last_root_whose_patch_folder_holds_it_whatever_its_case() {
        let patches = vec![
            (3, "update:/dlc_patch/alpha/".to_string()),
            (5, "UPDATE:/dlc_patch/beta/".to_string()),
            (7, "update:/dlc_patch/beta/".to_string()),
        ];
        let front = shared_front(&patches);
        assert_eq!(
            front, "update:/dlc_patch/",
            "what the folders share, and no more"
        );
        let root = |logical: &str| patched_root(&patches, front, logical);
        assert_eq!(root("update:/dlc_patch/alpha/levels/m.ymap"), Some(3));
        assert_eq!(root("Update:/DLC_Patch/Alpha/levels/m.ymap"), Some(3));
        assert_eq!(
            root("update:/dlc_patch/BETA/m.ymap"),
            Some(7),
            "the last root"
        );
        // A path beside the folders, one of another device, and one cut short are of no folder.
        assert_eq!(root("update:/dlc_patch/gamma/m.ymap"), None);
        assert_eq!(root("update:/dlc_patch/alpha"), None);
        assert_eq!(root("update:/x64/levels/m.ymap"), None);
        assert_eq!(root("platform:/levels/m.ymap"), None);
        assert_eq!(root(""), None);

        // Folders that share nothing are each asked, and with no folder no path is patched.
        let apart = vec![(1, "update:/a/".to_string()), (2, "other:/b/".to_string())];
        let front = shared_front(&apart);
        assert_eq!(front, "");
        assert_eq!(patched_root(&apart, front, "other:/b/m.ymap"), Some(2));
        assert_eq!(patched_root(&apart, front, "update:/a/m.ymap"), Some(1));
        assert_eq!(shared_front(&[]), "");
        assert_eq!(patched_root(&[], "", "update:/a/m.ymap"), None);
        // One folder is its own front.
        let one = &patches[..1];
        assert_eq!(shared_front(one), "update:/dlc_patch/alpha/");
        assert_eq!(
            patched_root(one, shared_front(one), "update:/dlc_patch/alpha/m.ymap"),
            Some(3)
        );
    }
}
