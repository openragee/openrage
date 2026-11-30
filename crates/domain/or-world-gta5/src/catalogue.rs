//! Turning a name into a file.
//!
//! Every reference in this crate is a `string_hash` of a name with no
//! extension and no path: an archetype's `textureDictionary` is the number
//! `prop_wood` hashes to, and the file is whichever `.ytd` in the mount has
//! that stem. This is the table that says which.

use std::collections::HashMap;

use or_title::vfs::EntryFacts;

/// Which family a file belongs to, by extension.
///
/// ⚠ A model and its textures routinely share a stem — `v_int_1.ydd` beside
/// `v_int_1.ytd` — so an index keyed on the name alone resolves a texture
/// dictionary to a drawable dictionary and reports the wrong file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Drawable,
    Fragment,
    DrawableDict,
    TextureDict,
    Bounds,
    BoundsDict,
    ClipDict,
    MapData,
    MapTypes,
    Manifest,
    Other,
}

impl Kind {
    pub const ALL: &'static [Kind] = &[
        Kind::Drawable,
        Kind::Fragment,
        Kind::DrawableDict,
        Kind::TextureDict,
        Kind::Bounds,
        Kind::BoundsDict,
        Kind::ClipDict,
        Kind::MapData,
        Kind::MapTypes,
        Kind::Manifest,
        Kind::Other,
    ];

    pub fn of_extension(ext: &str) -> Self {
        match ext {
            "ydr" => Kind::Drawable,
            "yft" => Kind::Fragment,
            "ydd" => Kind::DrawableDict,
            "ytd" => Kind::TextureDict,
            "ybn" => Kind::Bounds,
            "ybd" => Kind::BoundsDict,
            "ycd" => Kind::ClipDict,
            "ymap" => Kind::MapData,
            "ytyp" => Kind::MapTypes,
            "ymf" => Kind::Manifest,
            _ => Kind::Other,
        }
    }

    pub fn extension(&self) -> &'static str {
        match self {
            Kind::Drawable => "ydr",
            Kind::Fragment => "yft",
            Kind::DrawableDict => "ydd",
            Kind::TextureDict => "ytd",
            Kind::Bounds => "ybn",
            Kind::BoundsDict => "ybd",
            Kind::ClipDict => "ycd",
            Kind::MapData => "ymap",
            Kind::MapTypes => "ytyp",
            Kind::Manifest => "ymf",
            Kind::Other => "",
        }
    }

    pub fn of_leaf(leaf: &str) -> Self {
        match leaf.rsplit_once('.') {
            Some((_, ext)) => Kind::of_extension(&ext.to_ascii_lowercase()),
            None => Kind::Other,
        }
    }
}

/// A file the mount holds, addressed the way a reference addresses it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Located {
    pub logical: String,
    pub stem: String,
    pub kind: Kind,
    pub size: u32,
}

/// Every file in a mount, by the hash of its stem and its kind.
#[derive(Debug, Default, Clone)]
pub struct Catalogue {
    by_name: HashMap<(u32, Kind), Located>,
    /// Each `.ybn` whose stem names a map, keyed by that map's name.
    by_map_stem: HashMap<u32, Vec<u32>>,
    entries: u64,
    indexed: u64,
    /// How often a later entry replaced an earlier one under the same key.
    shadowed: u64,
}

impl Catalogue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Index every entry a mount enumerates.
    ///
    /// ⚠ Last wins, which is the mount's own overlay order: a DLC pack
    /// shipping `prop_x.ydr` replaces the base game's, and an index fed in
    /// enumeration order resolves the name to the copy the engine loads.
    /// [`Self::shadowed`] counts the replacements, so a mount fed twice shows.
    pub fn index(&mut self, facts: &EntryFacts) {
        self.entries += 1;
        let kind = Kind::of_leaf(&facts.leaf);
        if kind == Kind::Other {
            return;
        }
        let Some((stem, _)) = facts.leaf.rsplit_once('.') else {
            return;
        };
        let stem = stem.to_ascii_lowercase();
        // ⚠ `string_hash`, not `literal_string_hash`. The reference side is
        // an `archetypeName` or a `textureDictionary`, and those are the
        // case-folding flavour; hashing a stem the other way resolves
        // nothing and looks like an install with no textures in it.
        let hash = or_io::string_hash(stem.as_bytes());
        let map = (kind == Kind::Bounds)
            .then(|| map_of_bound_stem(&stem))
            .flatten()
            .map(|map| or_io::string_hash(map.as_bytes()));
        let located = Located {
            logical: facts.logical.clone(),
            stem,
            kind,
            size: facts.size,
        };
        if self.by_name.insert((hash, kind), located).is_some() {
            self.shadowed += 1;
        } else {
            self.indexed += 1;
            if let Some(map) = map {
                self.by_map_stem.entry(map).or_default().push(hash);
            }
        }
    }

    /// The `.ybn` named `<map>_N`, `hi@<map>_N` or `ma@<map>_N`, by stem hash.
    pub fn stem_bounds_of(&self, map: u32) -> &[u32] {
        self.by_map_stem.get(&map).map_or(&[], Vec::as_slice)
    }

    pub fn find(&self, name: u32, kind: Kind) -> Option<&Located> {
        self.by_name.get(&(name, kind))
    }

    pub fn find_named(&self, name: &str, kind: Kind) -> Option<&Located> {
        self.find(or_io::string_hash(name.as_bytes()), kind)
    }

    /// The first of `kinds` this name resolves under.
    ///
    /// ⚠ Order is the caller's claim about precedence, not a fact about the
    /// install: a stem can exist as both a `.ydr` and a `.yft` and only the
    /// archetype's `assetType` says which one is meant.
    pub fn find_any(&self, name: u32, kinds: &[Kind]) -> Option<&Located> {
        kinds.iter().find_map(|k| self.find(name, *k))
    }

    /// Every file of one kind.
    pub fn of_kind(&self, kind: Kind) -> impl Iterator<Item = &Located> {
        self.by_name
            .iter()
            .filter(move |((_, k), _)| *k == kind)
            .map(|(_, located)| located)
    }

    pub fn count_of(&self, kind: Kind) -> usize {
        self.by_name.keys().filter(|(_, k)| *k == kind).count()
    }

    /// Entries seen, including the ones no kind claimed.
    pub fn entries(&self) -> u64 {
        self.entries
    }

    /// Distinct `(name, kind)` pairs held.
    pub fn len(&self) -> usize {
        self.by_name.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }

    pub fn indexed(&self) -> u64 {
        self.indexed
    }

    pub fn shadowed(&self) -> u64 {
        self.shadowed
    }
}

/// The map a static bound's stem names: `<map>_N`, with an optional `hi@` or `ma@`.
pub(crate) fn map_of_bound_stem(stem: &str) -> Option<&str> {
    let (map, n) = area_of(stem).rsplit_once('_')?;
    (!map.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then_some(map)
}

/// What comes before the name of an area in the name of a version of its collision; the third version has the name alone.
pub const VERSION_PREFIXES: [&str; 2] = ["hi@", "ma@"];

/// The area a bound's file is a version of the collision of: its name without `hi@` or `ma@`.
pub fn area_of(name: &str) -> &str {
    VERSION_PREFIXES
        .iter()
        .find_map(|prefix| name.strip_prefix(prefix))
        .unwrap_or(name)
}
