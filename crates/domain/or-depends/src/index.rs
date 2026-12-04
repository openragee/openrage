//! Everything a resolver needs of a mounted install, read once: what `depends` answers from, and the app's Uses and Placed by.
//!
//! ⚠ **One parsed tree at a time.** A retail install's `.ytyp` and `.ymap` value trees do not fit
//! in memory together, so every loop here folds into scalars and drops the tree at the end of its
//! own iteration.

use std::collections::BTreeMap;

use or_io::meta::binary::parse_meta_binary_full;
use or_io::meta::{DecodeGaps, ErrorMode, MetaInstance};
use or_world_gta5::{
    name_or_hash, ArchetypeAssetIndex, Catalogue, InstallTables, Kind, MapData, MapTypes,
    ModelContents, PlacementIndex,
};

use crate::{DependencySet, Resolver};

/// The name an archetype or asset subject hashes from: an asset path's stem,
/// so `props/prop_bench_01.ydr` asks for `prop_bench_01`.
pub fn subject_name(subject: &str) -> &str {
    let leaf = subject.rsplit(['/', '\\']).next().unwrap_or(subject);
    match leaf.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => stem,
        _ => leaf,
    }
}

/// ⚠ **Dispatch on the bytes, never on the extension.** `gtxd.meta` is XML
/// and `gtxd.ymt` is a paged binary saying the same thing, and a run that
/// fed both to the binary reader read **0** texture-dictionary parents out
/// of an install that ships them.
///
/// ⚠ **Every shipped `gtxd.meta` opens with a UTF-8 BOM**, so a sniff for a
/// leading `<` finds `0xEF` and sends XML to the binary reader — which is
/// the same 0 with a different cause.
///
/// Read with the schema the host installed: the command's, or the app's.
pub fn parse(bytes: &[u8]) -> Option<MetaInstance> {
    let schema = or_io::meta::default_library();
    let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if body.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'<') {
        return or_io::meta::instance::parser::parse_meta(schema, body).ok();
    }
    let mut diags = DecodeGaps::new(ErrorMode::Lenient);
    parse_meta_binary_full(schema, bytes, &mut diags)
        .ok()
        .map(|(inst, _)| inst)
}

/// Everything a resolver needs, built from a mount in one pass per table: what
/// `depends` answers from, and the app's Uses and Placed by.
pub struct DependencyIndex {
    pub mount: or_title::MountedGame,
    pub catalogue: Catalogue,
    pub archetypes: ArchetypeAssetIndex,
    pub tables: InstallTables,
    pub contents: ModelContents,
    /// The `.ymap` the engine would load, one logical path per leaf.
    pub maps: Vec<String>,
    pub type_files: usize,
}

impl DependencyIndex {
    /// Index the entry table, read the three metadata families, then the
    /// model bodies an entry table cannot settle, saying what each step found
    /// through `said`.
    ///
    /// ⚠ **Keyed by leaf so the winner is chosen before anything is parsed.** A
    /// retail install ships many copies of most world files and `update.rpf`
    /// replaces base-game maps wholesale, frequently with an empty stub, so
    /// reading every copy answers about files the engine never loads.
    pub fn read(mount: or_title::MountedGame, said: &mut dyn FnMut(String)) -> Self {
        let started = std::time::Instant::now();
        let mut catalogue = Catalogue::new();
        mount.for_each_entry(|facts| catalogue.index(facts));
        said(format!(
            "catalogue: {} name(s) from {} entr(ies) in {:.2}s, {} shadowed by a later pack",
            catalogue.len(),
            catalogue.entries(),
            started.elapsed().as_secs_f64(),
            catalogue.shadowed()
        ));

        // One winner per leaf, for the two families that are read as trees.
        let mut type_winners: BTreeMap<String, String> = BTreeMap::new();
        let mut map_winners: BTreeMap<String, String> = BTreeMap::new();
        let mut manifests: Vec<String> = Vec::new();
        let mut relationships: Vec<String> = Vec::new();
        mount.for_each_file(|logical, _container, leaf| {
            let lower = leaf.to_ascii_lowercase();
            if lower.ends_with(".ytyp") {
                type_winners.insert(lower, logical.to_string());
            } else if lower.ends_with(".ymap") {
                map_winners.insert(lower, logical.to_string());
            } else if lower.ends_with(".ymf") {
                manifests.push(logical.to_string());
            } else if lower.contains("gtxd")
                && (lower.ends_with(".meta") || lower.ends_with(".ymt"))
            {
                relationships.push(logical.to_string());
            }
        });

        let mut tables = InstallTables::new();
        for path in &relationships {
            let Some(bytes) = mount.vfs.open(path) else {
                continue;
            };
            let Some(root) = parse(&bytes) else { continue };
            if or_world_gta5::tables::is_txd_relationships(&root) {
                tables.add_relationships(&root);
            }
        }
        for path in &manifests {
            let Some(bytes) = mount.vfs.open(path) else {
                continue;
            };
            let Some(root) = parse(&bytes) else { continue };
            if let Some(manifest) = or_world_gta5::Manifest::new(&root) {
                tables.add_manifest(manifest);
            }
        }
        said(format!(
            "tables: {} texture-dictionary parent(s) from {} file(s), {} HD binding(s), {} map \
             group(s) with static bounds and {} interior(s) with bounds from {} manifest(s)",
            tables.relationships(),
            tables.relationship_files(),
            tables.hd_bindings(),
            tables.static_bound_groups(),
            tables.bounded_interiors().count(),
            tables.manifests()
        ));

        let mut archetypes = ArchetypeAssetIndex::new();
        let mut type_files = 0usize;
        for path in type_winners.values() {
            let Some(bytes) = mount.vfs.open(path) else {
                continue;
            };
            let Some(root) = parse(&bytes) else { continue };
            if let Some(types) = MapTypes::new(&root) {
                archetypes.add(types);
                type_files += 1;
            }
        }
        said(format!(
            "archetypes: {} from {type_files} `.ytyp` ({} redefined), {:.1} MiB held",
            archetypes.len(),
            archetypes.redefined(),
            archetypes.footprint() as f64 / (1024.0 * 1024.0)
        ));

        let started = std::time::Instant::now();
        let contents = ModelContents::read(&mount, &catalogue, &archetypes);
        said(format!(
            "bodies: {} `.ydd` and {} `.ydr` read ({} would not open) in {:.2}s",
            contents.dictionaries(),
            contents.drawables(),
            contents.unreadable(),
            started.elapsed().as_secs_f64()
        ));

        Self {
            mount,
            catalogue,
            archetypes,
            tables,
            contents,
            maps: map_winners.into_values().collect(),
            type_files,
        }
    }

    /// The archetype a name, a `0x` hash or an asset path's stem names, else
    /// the first naming it as its asset.
    pub fn archetype_of(&self, subject: &str) -> Option<u32> {
        (self.archetypes).archetype_of(name_or_hash(subject_name(subject)))
    }

    /// What `subject` uses: a `.ymap`'s static bounds, each checked against the
    /// map's streaming box, else everything the archetype
    /// [`Self::archetype_of`] finds needs.
    pub fn uses(&self, subject: &str) -> Option<DependencySet> {
        self.uses_checked(subject, &self.map_boxes_of(subject, &|| false))
    }

    /// [`Self::uses`], a map's bounds checked against `boxes`, which
    /// [`Self::map_boxes_of`] reads apart so that a caller can read them off its UI thread.
    pub fn uses_checked(&self, subject: &str, boxes: &ModelContents) -> Option<DependencySet> {
        let resolver = Resolver::new(&self.catalogue, &self.archetypes, &self.tables);
        if is_map(subject) {
            return resolver
                .reading(boxes)
                .of_map(name_or_hash(subject_name(subject)));
        }
        resolver
            .reading(&self.contents)
            .of_archetype(self.archetype_of(subject)?)
    }

    /// The boxes a map's verdicts need, until `stop` says so: its streaming box
    /// and the header box of each `.ybn` its stem names, each read from the front of its file.
    /// None for any other subject, or for a map an imap group names the bounds of.
    pub fn map_boxes_of(&self, subject: &str, stop: &dyn Fn() -> bool) -> ModelContents {
        let mut boxes = ModelContents::new();
        if is_map(subject) {
            let name = name_or_hash(subject_name(subject));
            if let Some(logical) = (self.catalogue.find(name, Kind::MapData)).map(|l| &l.logical) {
                read_map_boxes(self, &mut boxes, stop, name, logical);
            }
        }
        boxes
    }

    /// Fold each map the engine would load into `index`, one tree at a time,
    /// until `enough` is told how many were read and says so; how many were.
    pub fn place(
        &self,
        index: &mut PlacementIndex,
        mut enough: impl FnMut(usize) -> bool,
    ) -> usize {
        let mut read = 0usize;
        for path in &self.maps {
            if enough(read) {
                break;
            }
            let Some(bytes) = self.mount.vfs.open(path) else {
                continue;
            };
            let Some(root) = parse(&bytes) else { continue };
            let Some(map) = MapData::new(&root) else {
                continue;
            };
            read += 1;
            index.add(&map);
        }
        read
    }
}

pub fn is_map(subject: &str) -> bool {
    subject.to_ascii_lowercase().ends_with(".ymap")
}

/// Read a map's streaming box and the boxes of the `.ybn` its stem names into
/// `contents`, for a map no imap group names, until `stop` says so.
pub fn read_map_boxes(
    index: &DependencyIndex,
    contents: &mut ModelContents,
    stop: &dyn Fn() -> bool,
    name: u32,
    logical: &str,
) {
    let DependencyIndex {
        mount,
        catalogue,
        tables,
        ..
    } = index;
    if !tables.static_bounds_of(name).is_empty() || catalogue.stem_bounds_of(name).is_empty() {
        return;
    }
    let Some(root) = mount.vfs.open(logical).and_then(|bytes| parse(&bytes)) else {
        return;
    };
    let Some(map) = MapData::new(&root) else {
        return;
    };
    if !contents.add_map(name, map) {
        return;
    }
    for &bound in catalogue.stem_bounds_of(name) {
        if stop() {
            return;
        }
        contents.read_bound(mount, catalogue, bound);
    }
}
