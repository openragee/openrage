//! A `_manifest.ymf` for the maps a pack ships, made from manifests the game ships.
//!
//! ⚠ **A manifest is not made from nothing.** No schema in the tree declares
//! its classes, so the document is typed by the type tables of the manifests
//! it is handed, and each entry is a copy of the one they state for a map of
//! that name, with the type files stated or derived. A map none of them
//! states takes the shape of an entry they hold, the type files the
//! derivation gives and the flags [`interior_flags`] gives; one that needs
//! no type file gets no entry, as no manifest of the game states a map
//! without one, and the caller is told its name.
//!
//! ⚠ The flags of an entry are a set of bits whose enum a shipped type table
//! names. The table written here names none, as for every PSO document the
//! synthesiser lays out, and the bits are kept.

use std::collections::{BTreeMap, BTreeSet};

use or_io::meta::binary::hash_index::with_public_names_only;
use or_io::meta::binary::{parse_meta_binary_full, type_tables, MetaLayout};
use or_io::meta::{
    canonical, write_meta_binary, BinaryFormat, Diagnostics, MetaError, MetaInstance,
    SchemaLibrary, Value,
};

use crate::field;
use crate::keys;
use crate::manifest::{hashes, Manifest, StatedDependencies};

/// The member of an entry that holds its flags, by the number it is stored under.
// ⚠ Apart from `keys`: the public table of names lacks it, so a document read with no schema spells it by its hash.
pub const MANIFEST_FLAGS: u32 = or_io::hash::literal_string_hash(b"manifestFlags");

/// The bit of an entry's flags that says what it states is an interior's.
pub const INTERIOR_DATA: u32 = 1;

/// The flags of the entry for a map that places `entities` entities, `interiors` of them interiors.
pub fn interior_flags(entities: usize, interiors: usize) -> u32 {
    // ⚠ Measured on the manifests of two installs, and declared by no schema here: the bit is set on every entry whose map places
    // interiors and nothing else, and on no other, a map that places an interior beside other entities among them
    // (`what_the_flags_of_a_manifest_entry_follow`).
    if interiors > 0 && interiors == entities {
        INTERIOR_DATA
    } else {
        0
    }
}

/// One map a manifest is asked to state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wanted {
    /// The map's own name, which an entry states it by.
    pub name: u32,
    /// Whether the entry the game states for it is kept whole, as for a map taken from the game, whose derived list may differ from the stated one.
    pub keep_stated: bool,
    /// The type files the derivation says it needs, the resident ones left out.
    pub needs: BTreeSet<u32>,
    /// Whether the derivation left an archetype the map places unresolved, so `needs` is added to the type files the game states and never replaces them.
    pub incomplete: bool,
    /// How many entities the map places, and how many of them are interiors: what the flags of an entry no manifest states are derived from.
    pub entities: usize,
    pub interiors: usize,
}

/// A manifest that was written, and what it states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Built {
    pub bytes: Vec<u8>,
    /// The type files it states for each map it states, as it reads back.
    pub stated: BTreeMap<u32, BTreeSet<u32>>,
    /// The maps whose entry is the one the game states, kept whole.
    pub kept: BTreeSet<u32>,
    /// The maps no manifest handed in states, whose entry is derived: the type files they need, under [`interior_flags`].
    pub derived: BTreeSet<u32>,
    /// The maps it states nothing for, since no manifest handed in states a map of that name and none holds an entry to shape one by.
    pub unstated: BTreeSet<u32>,
    /// The maps it states nothing for, since no manifest handed in states them and they need no type file.
    pub needless: BTreeSet<u32>,
    /// The maps it states nothing for though a manifest handed in states them: one stated by pairs of a map and a type file alone, that needs no type file to pair it with.
    pub pairless: BTreeSet<u32>,
    /// The maps two manifests handed in state differently. ⚠ Their entry is taken in the order the manifests are handed in, which is no order the game mounts them in.
    pub disagreeing: BTreeSet<u32>,
    /// The maps a manifest handed in states whose entry keeps flags that say other of interiors than [`interior_flags`] gives for what the map places.
    pub flags_differ: BTreeSet<u32>,
}

/// Why no manifest was written.
#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    #[error("no manifest of the game was handed in, and a manifest is typed by one")]
    NoDonor,
    /// The first number of this and the next two is which of the manifests handed in it is, from one.
    #[error("it does not read as a metadata document: {1}")]
    Unreadable(usize, String),
    #[error("it is a {1} document, and a manifest is written from a PSO one, the container the game ships its manifests in")]
    NotPso(usize, &'static str),
    #[error("it is no manifest: its root is `{1}`")]
    NotAManifest(usize, String),
    #[error("no manifest handed in states any of the {0} map(s), and no entry is derived for one: it needs no type file, or no manifest handed in holds an entry to shape one by")]
    NoEntry(usize),
    #[error("the manifests handed in state {0} map(s) only by pairs of a map and a type file, and none of those maps needs a type file, so there is no pair to write")]
    NoPair(usize),
    #[error("the first manifest handed in has no list of the kind `{0}` to put an entry in")]
    NoList(&'static str),
    #[error(
        "the manifest that was written reads back stating other than what it was made to state"
    )]
    ReadsBackDifferent,
    #[error(transparent)]
    Meta(#[from] MetaError),
}

/// Write a manifest stating `maps`, typed by `kept` and taking each entry from them.
pub fn build(kept: &[&[u8]], maps: &[Wanted]) -> Result<Built, BuildError> {
    // ⚠ Named from the public table alone, so the bytes are a function of `kept` and `maps` whatever schema the host installed.
    with_public_names_only(|| build_named(kept, maps))
}

fn build_named(kept: &[&[u8]], maps: &[Wanted]) -> Result<Built, BuildError> {
    if kept.is_empty() {
        return Err(BuildError::NoDonor);
    }
    let empty = SchemaLibrary::default();
    let mut donors: Vec<(MetaInstance, MetaLayout)> = Vec::with_capacity(kept.len());
    for (at, bytes) in kept.iter().enumerate() {
        donors.push(donor(bytes, at + 1)?);
    }
    let roots: Vec<&MetaInstance> = donors.iter().map(|(root, _)| root).collect();
    let tree = tree_of(&roots, maps)?;

    let mut tables = SchemaLibrary::default();
    for (_, layout) in &donors {
        type_tables::fill(&mut tables, &type_tables::of_layout(layout));
    }
    let typed = type_tables::extend(&empty, &tables);
    let layout = canonical::layout_for(&typed, &tree.root, BinaryFormat::Pso, None)?;
    let bytes = write_meta_binary(BinaryFormat::Pso, Some(&layout), &tree.root)?;

    // ⚠ A file the readers refuse, or read as stating something else, would ship as a manifest the game misreads.
    let (back, _) = parse_meta_binary_full(&empty, &bytes, &mut Diagnostics::strict())?;
    let stated = stated_by(&back);
    if stated != stated_by(&tree.root) {
        return Err(BuildError::ReadsBackDifferent);
    }
    Ok(Built {
        bytes,
        stated,
        kept: tree.kept,
        derived: tree.derived,
        unstated: tree.unstated,
        needless: tree.needless,
        pairless: tree.pairless,
        disagreeing: tree.disagreeing,
        flags_differ: tree.flags_differ,
    })
}

/// The type files the manifest in `bytes` states for each map, refused when it is not one a manifest can be written from.
pub fn stated_in(bytes: &[u8]) -> Result<BTreeMap<u32, BTreeSet<u32>>, BuildError> {
    with_public_names_only(|| Ok(stated_by(&donor(bytes, 1)?.0)))
}

/// A manifest handed in as the `at`th, read with no schema: its tree, and the layout whose type table types a copy of its entries.
fn donor(bytes: &[u8], at: usize) -> Result<(MetaInstance, MetaLayout), BuildError> {
    let mut diagnostics = Diagnostics::lenient();
    let (root, layout) = parse_meta_binary_full(&SchemaLibrary::default(), bytes, &mut diagnostics)
        .map_err(|e| BuildError::Unreadable(at, e.to_string()))?;
    if layout.format != BinaryFormat::Pso {
        return Err(BuildError::NotPso(at, layout.format.label()));
    }
    if Manifest::new(&root).is_none() {
        return Err(BuildError::NotAManifest(at, root.type_name.clone()));
    }
    // ⚠ A reader told to go on reads past a member it cannot decode and leaves it empty, and an entry copied from that would state less than the game's.
    if let Some(gap) = diagnostics.gaps().first() {
        return Err(BuildError::Unreadable(at, gap.to_string()));
    }
    Ok((root, layout))
}

/// The type files a manifest's two pairings state for each map.
fn stated_by(root: &MetaInstance) -> BTreeMap<u32, BTreeSet<u32>> {
    let mut stated = StatedDependencies::new();
    if let Some(manifest) = Manifest::new(root) {
        stated.add(manifest);
    }
    stated
        .names()
        .map(|map| (map, stated.of(map).cloned().unwrap_or_default()))
        .collect()
}

/// The value tree of a manifest, before it is typed and encoded.
#[derive(Debug, Clone)]
pub struct Tree {
    pub root: MetaInstance,
    pub kept: BTreeSet<u32>,
    pub derived: BTreeSet<u32>,
    pub unstated: BTreeSet<u32>,
    pub needless: BTreeSet<u32>,
    pub pairless: BTreeSet<u32>,
    pub disagreeing: BTreeSet<u32>,
    pub flags_differ: BTreeSet<u32>,
}

/// The tree of a manifest stating `maps`: the first of `kept` with every list emptied, then an entry for each map that one of `kept` states or that needs a type file.
pub fn tree_of(kept: &[&MetaInstance], maps: &[Wanted]) -> Result<Tree, BuildError> {
    let Some(first) = kept.first() else {
        return Err(BuildError::NoDonor);
    };
    // ⚠ Several maps of one name are one map, whose needs are joined: a map is spread over more than one file and an entry is for the map.
    let mut wanted: BTreeMap<u32, Asked> = BTreeMap::new();
    for map in maps {
        let slot = wanted.entry(map.name).or_default();
        slot.keep_stated |= map.keep_stated;
        slot.incomplete |= map.incomplete;
        slot.needs.extend(map.needs.iter().copied());
        slot.entities += map.entities;
        slot.interiors += map.interiors;
    }
    // ⚠ One pass over what is kept, so the work is the entries and the maps and never their product. An entry a later manifest
    // states as an earlier one does is one entry: an update of the game restates the entries of the pack it patches, and both are
    // kept of one install. What one manifest states twice is kept twice, as it states it.
    let mut disagreeing: BTreeSet<u32> = BTreeSet::new();
    let mut stating = |key: u32| {
        let mut by_map: BTreeMap<u32, Vec<(usize, &MetaInstance)>> = BTreeMap::new();
        for (at, root) in kept.iter().enumerate() {
            for entry in field::structs_at(root, key) {
                let Some(name) = field::hash_at(entry, keys::IMAP_NAME) else {
                    continue;
                };
                if !wanted.contains_key(&name) {
                    continue;
                }
                let held = by_map.entry(name).or_default();
                if !(held.iter()).any(|(from, earlier)| *from != at && *earlier == entry) {
                    held.push((at, entry));
                }
            }
        }
        // What two manifests state of one map and not alike is a disagreement, whatever order they are handed in.
        disagreeing.extend(
            (by_map.iter())
                .filter(|(_, held)| held.iter().any(|(from, _)| *from != held[0].0))
                .map(|(name, _)| *name),
        );
        by_map
            .into_iter()
            .map(|(name, held)| {
                let entries: Vec<&MetaInstance> = held.into_iter().map(|(_, e)| e).collect();
                (name, entries)
            })
            .collect::<BTreeMap<u32, Vec<&MetaInstance>>>()
    };
    let (groups, pairs) = (
        stating(keys::IMAP_DEPENDENCIES_2),
        stating(keys::IMAP_DEPENDENCIES),
    );

    // The entry a map none of `kept` states is shaped by: the first any of them holds.
    let shape = (kept.iter())
        .flat_map(|root| field::structs_at(root, keys::IMAP_DEPENDENCIES_2))
        .next();
    let (mut grouped, mut flat) = (Vec::new(), Vec::new());
    let (mut kept_whole, mut unstated) = (BTreeSet::new(), BTreeSet::new());
    let (mut derived, mut needless) = (BTreeSet::new(), BTreeSet::new());
    let mut pairless = BTreeSet::new();
    let mut flags_differ = BTreeSet::new();
    for (&name, asked) in &wanted {
        let in_groups = groups.get(&name).map_or(&[][..], Vec::as_slice);
        let in_pairs = pairs.get(&name).map_or(&[][..], Vec::as_slice);
        if in_groups.is_empty() && in_pairs.is_empty() {
            // ⚠ No manifest of the game states a map without a type file, so one that needs none is left out and never stated bare.
            if asked.needs.is_empty() {
                needless.insert(name);
            } else if let Some(entry) = shape.and_then(|like| derived_entry(like, name, asked)) {
                derived.insert(name);
                grouped.push(entry);
            } else {
                unstated.insert(name);
            }
            continue;
        }
        // ⚠ The flags a manifest states are kept, every bit of them: where the bit of an interior's map no longer follows what the
        // map places, the caller is told and nothing is derived over what the game states.
        let written = match asked.keep_stated {
            true => in_groups,
            false => &in_groups[..in_groups.len().min(1)],
        };
        let follows = interior_flags(asked.entities, asked.interiors);
        let stated = written.iter().filter_map(|entry| flags_stated(entry));
        if stated
            .into_iter()
            .any(|flags| flags & INTERIOR_DATA != follows)
        {
            flags_differ.insert(name);
        }
        if asked.keep_stated {
            kept_whole.insert(name);
            grouped.extend(in_groups.iter().map(|entry| (*entry).clone()));
            flat.extend(in_pairs.iter().map(|entry| (*entry).clone()));
            continue;
        }
        let mut types = asked.needs.clone();
        if asked.incomplete {
            // ⚠ A type file the streamer is not told to load is a model that does not appear, so a list known to be short adds to the stated one.
            types.extend(
                in_groups
                    .iter()
                    .flat_map(|entry| hashes(entry, keys::ITYP_DEP_ARRAY)),
            );
            types.extend(
                in_pairs
                    .iter()
                    .filter_map(|entry| field::hash_at(entry, keys::ITYP_NAME)),
            );
        }
        if let Some(like) = in_groups.first() {
            let mut entry = (*like).clone();
            if let Some(Value::Array(stated)) = field::get_mut(&mut entry, keys::ITYP_DEP_ARRAY) {
                let spelled = stated.first().cloned();
                *stated = (types.iter())
                    .map(|hash| hash_like(spelled.as_ref(), *hash))
                    .collect();
            }
            grouped.push(entry);
        } else if let Some(like) = in_pairs.first() {
            // ⚠ A pair is a map and a type file, so a map that needs none has no pair to state it by.
            if types.is_empty() {
                pairless.insert(name);
            }
            for hash in &types {
                let mut pair = (*like).clone();
                set_hash(&mut pair, keys::ITYP_NAME, *hash);
                flat.push(pair);
            }
        }
    }
    if grouped.is_empty() && flat.is_empty() {
        return Err(match pairless.len() {
            0 => BuildError::NoEntry(wanted.len()),
            stated => BuildError::NoPair(stated),
        });
    }

    let mut root = (*first).clone();
    for (_, value) in &mut root.fields {
        if let Value::Array(items) = value {
            items.clear();
        }
    }
    for (key, name, items) in [
        (keys::IMAP_DEPENDENCIES_2, "imapDependencies_2", grouped),
        (keys::IMAP_DEPENDENCIES, "imapDependencies", flat),
    ] {
        if items.is_empty() {
            continue;
        }
        match field::get_mut(&mut root, key) {
            Some(Value::Array(slot)) => {
                *slot = items
                    .into_iter()
                    .map(|entry| Value::Struct(Box::new(entry)))
                    .collect();
            }
            _ => return Err(BuildError::NoList(name)),
        }
    }
    Ok(Tree {
        root,
        kept: kept_whole,
        derived,
        unstated,
        needless,
        pairless,
        disagreeing,
        flags_differ,
    })
}

/// The flags an entry states, none where it states none or spells them in a way this does not read.
fn flags_stated(entry: &MetaInstance) -> Option<u32> {
    match field::get(entry, MANIFEST_FLAGS)? {
        Value::UInt(held) => u32::try_from(*held).ok(),
        Value::Int(held) => u32::try_from(*held).ok(),
        Value::Bitset { bits, .. } => u32::try_from(*bits).ok(),
        _ => None,
    }
}

/// What the maps of one name ask of their entry, joined.
#[derive(Default)]
struct Asked {
    keep_stated: bool,
    incomplete: bool,
    needs: BTreeSet<u32>,
    entities: usize,
    interiors: usize,
}

/// An entry for the map `name` that no manifest states, shaped like `like`: its name, the type files it needs and the flags derived; none when `like` holds another member, or spells one of the three in a way this does not write.
fn derived_entry(like: &MetaInstance, name: u32, asked: &Asked) -> Option<MetaInstance> {
    // ⚠ A member beside the three written here would be the statement of the map `like` is for, copied to another.
    if like.fields.len() != 3 || !like.extras.is_empty() {
        return None;
    }
    let mut entry = like.clone();
    match field::get_mut(&mut entry, keys::IMAP_NAME)? {
        Value::Hash(held) => *held = or_io::meta::instance::value::HashedString::from_hash(name),
        Value::UInt(held) => *held = u64::from(name),
        _ => return None,
    }
    let flags = interior_flags(asked.entities, asked.interiors);
    match field::get_mut(&mut entry, MANIFEST_FLAGS)? {
        Value::UInt(held) => *held = u64::from(flags),
        Value::Int(held) => *held = i64::from(flags),
        Value::Bitset { bits, .. } => *bits = u128::from(flags),
        _ => return None,
    }
    let Value::Array(stated) = field::get_mut(&mut entry, keys::ITYP_DEP_ARRAY)? else {
        return None;
    };
    let spelled = stated.first().cloned();
    *stated = (asked.needs.iter())
        .map(|hash| hash_like(spelled.as_ref(), *hash))
        .collect();
    Some(entry)
}

/// A hash spelled the way `like` spells one, so an entry's new member is the kind of value its type table declares.
fn hash_like(like: Option<&Value>, hash: u32) -> Value {
    match like {
        Some(Value::UInt(_)) => Value::UInt(u64::from(hash)),
        _ => Value::Hash(or_io::meta::instance::value::HashedString::from_hash(hash)),
    }
}

fn set_hash(inst: &mut MetaInstance, key: u32, hash: u32) {
    match field::get_mut(inst, key) {
        Some(Value::Hash(held)) => {
            held.hash = hash;
            held.raw.clear();
        }
        Some(Value::UInt(held)) => *held = u64::from(hash),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use or_io::meta::build_library;
    use or_io::meta::instance::value::HashedString;

    /// The classes of a manifest with the members this crate reads, for a document made here: no file of the game is in it.
    const PSC: &str = r#"<?xml version="1.0"?>
<ParserSchema>
  <structdef type="CImapDependency">
    <string name="imapName" type="atHashString"/>
    <string name="itypName" type="atHashString"/>
  </structdef>
  <structdef type="CImapDependencies">
    <string name="imapName" type="atHashString"/>
    <u32 name="manifestFlags"/>
    <array name="itypDepArray" type="atArray"><string type="atHashString"/></array>
  </structdef>
  <structdef type="CPackFileMetaData">
    <array name="imapDependencies" type="atArray"><struct type="CImapDependency"/></array>
    <array name="imapDependencies_2" type="atArray"><struct type="CImapDependencies"/></array>
  </structdef>
</ParserSchema>"#;

    fn hash(name: &str) -> u32 {
        or_io::string_hash(name.as_bytes())
    }

    fn library() -> SchemaLibrary {
        build_library([("inline.psc", PSC.as_bytes())]).expect("the schema parses")
    }

    /// The flags member as a document spells it: the public table of names lacks it, so it is its hash.
    fn flags_member() -> String {
        format!("hash_{:08X}", MANIFEST_FLAGS)
    }

    fn grouped(map: &str, flags: u32, types: &[&str]) -> Value {
        let mut entry = MetaInstance::new("CImapDependencies");
        entry.set("imapName", Value::Hash(HashedString::new(map)));
        entry.set(flags_member(), Value::UInt(u64::from(flags)));
        entry.set(
            "itypDepArray",
            Value::Array(
                (types.iter())
                    .map(|t| Value::Hash(HashedString::new(*t)))
                    .collect(),
            ),
        );
        Value::Struct(Box::new(entry))
    }

    fn manifest(pairs: Vec<Value>, groups: Vec<Value>) -> MetaInstance {
        let mut root = MetaInstance::new("CPackFileMetaData");
        root.set("imapDependencies", Value::Array(pairs));
        root.set("imapDependencies_2", Value::Array(groups));
        root
    }

    /// ⚠ Named from the public table alone, as `flags_member` is: a schema another test of the process installed would name the member, and the writer would look for it under that name.
    fn encoded(root: &MetaInstance) -> Vec<u8> {
        with_public_names_only(|| {
            let layout = canonical::layout_for(&library(), root, BinaryFormat::Pso, None)
                .expect("the manifest lays out");
            write_meta_binary(BinaryFormat::Pso, Some(&layout), root).expect("the manifest encodes")
        })
    }

    fn wanted(name: &str, keep_stated: bool, needs: &[&str]) -> Wanted {
        Wanted {
            name: hash(name),
            keep_stated,
            needs: needs.iter().map(|t| hash(t)).collect(),
            ..Wanted::default()
        }
    }

    fn flags_of(bytes: &[u8], map: &str) -> Vec<u32> {
        let (root, _) = parse_meta_binary_full(
            &SchemaLibrary::default(),
            bytes,
            &mut Diagnostics::lenient(),
        )
        .expect("the manifest reads");
        field::structs_at(&root, keys::IMAP_DEPENDENCIES_2)
            .filter(|e| field::hash_at(e, keys::IMAP_NAME) == Some(hash(map)))
            .filter_map(|e| field::u32_at(e, MANIFEST_FLAGS))
            .collect()
    }

    /// A map made from nothing that places `entities` entities, `interiors` of them interiors.
    fn made(name: &str, needs: &[&str], entities: usize, interiors: usize) -> Wanted {
        Wanted {
            entities,
            interiors,
            ..wanted(name, false, needs)
        }
    }

    #[test]
    fn a_map_a_kept_manifest_states_keeps_its_flags_and_is_named_where_they_no_longer_follow_what_it_places(
    ) {
        // The game states `shop` as an interior's map and `yard` as none; the pack's shop now places a chair beside its interior,
        // and its yard two interiors and nothing else.
        let donor = encoded(&manifest(
            Vec::new(),
            vec![
                grouped("shop", INTERIOR_DATA, &["t_shop"]),
                grouped("yard", 4, &["t_yard"]),
                grouped("quay", 4 | INTERIOR_DATA, &["t_quay"]),
            ],
        ));
        for keep_stated in [false, true] {
            let kept = |name: &str, needs: &[&str], entities: usize, interiors: usize| Wanted {
                keep_stated,
                ..made(name, needs, entities, interiors)
            };
            let built = build(
                &[&donor],
                &[
                    kept("shop", &["t_shop"], 3, 1),
                    kept("yard", &["t_yard"], 2, 2),
                    kept("quay", &["t_quay"], 1, 1),
                ],
            )
            .expect("the manifest is written");
            // The flags the game states are kept, as every bit of them is.
            assert_eq!(flags_of(&built.bytes, "shop"), [INTERIOR_DATA]);
            assert_eq!(flags_of(&built.bytes, "yard"), [4]);
            assert_eq!(flags_of(&built.bytes, "quay"), [4 | INTERIOR_DATA]);
            assert_eq!(
                built.flags_differ,
                BTreeSet::from([hash("shop"), hash("yard")]),
                "kept whole: {keep_stated}"
            );
        }
    }
}
