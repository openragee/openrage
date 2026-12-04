//! Names for GTA VI's data-side hash values, which hash lower-cased text: the 32-bit `atStringHash`
//! and, with the `gta6` feature, the 64-bit string hash. Schema names hash literally and are not here.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use crate::meta::binary::hash_index::{default_hash_index, HashIndex};
use crate::meta::instance::value::HashedString;

/// Longest text a document's own string may be to name a hash value.
const NAME_LEN: usize = 256;

/// The names of one hash index, each under the hashes a data value has for it.
#[derive(Debug, Default)]
pub(crate) struct Names {
    by32: HashMap<u32, String>,
    by64: HashMap<u64, String>,
}

impl Names {
    fn add(&mut self, text: &str) {
        let bytes = text.as_bytes();
        self.by32
            .entry(crate::string_hash(bytes))
            .or_insert_with(|| text.to_string());
        #[cfg(feature = "gta6")]
        self.by64
            .entry(crate::gta6::hash::name_hash64(bytes))
            .or_insert_with(|| text.to_string());
    }
}

impl Names {
    /// The names `index` carries, which [`HashIndex::data_names`] works out once for each index.
    // ⚠ Hashing every name of an index twice costs far more than reading a small document.
    pub(crate) fn of_index(index: &HashIndex) -> Self {
        // ⚠ Names that differ in case alone hash alike here, and the first added names the hash. An
        // index holds its names in an order of its own, so they are added sorted: every index that
        // holds the same spellings, and every run, takes the same one.
        let mut held: Vec<&str> = index.names().collect();
        held.sort_unstable();
        let mut names = Names::default();
        for name in held {
            names.add(name);
        }
        names
    }
}

#[derive(Debug)]
pub(crate) struct DataNames {
    /// The names of the tree's hash index, which stand before a document's own.
    tree: &'static Names,
    own: Names,
}

impl Default for DataNames {
    fn default() -> Self {
        static NONE: LazyLock<Names> = LazyLock::new(Names::default);
        Self {
            tree: &NONE,
            own: Names::default(),
        }
    }
}

impl DataNames {
    /// The names the tree's hash index carries.
    pub(crate) fn of_tree() -> Self {
        Self {
            tree: default_hash_index().data_names(),
            own: Names::default(),
        }
    }

    fn add(&mut self, text: &str) {
        let bytes = text.as_bytes();
        if !self.tree.by32.contains_key(&crate::string_hash(bytes)) {
            self.own
                .by32
                .entry(crate::string_hash(bytes))
                .or_insert_with(|| text.to_string());
        }
        #[cfg(feature = "gta6")]
        if !(self.tree.by64).contains_key(&crate::gta6::hash::name_hash64(bytes)) {
            self.own
                .by64
                .entry(crate::gta6::hash::name_hash64(bytes))
                .or_insert_with(|| text.to_string());
        }
    }

    /// A 32-bit data hash, with the name a lower-cased text gives it where one does.
    pub(crate) fn hashed(&self, hash: u32) -> HashedString {
        let name = (self.tree.by32.get(&hash)).or_else(|| self.own.by32.get(&hash));
        HashedString {
            raw: name.cloned().unwrap_or_default(),
            hash,
        }
    }

    /// A namespaced 32-bit hash (0x4D), which hashes lower-cased text mostly and the text as
    /// written for some members, so a literal name names it where no lower-cased one does.
    pub(crate) fn ns_hashed(&self, hash: u32) -> HashedString {
        let mut hashed = self.hashed(hash);
        if hashed.raw.is_empty() {
            if let Some(name) = default_hash_index().lookup(hash) {
                hashed.raw = name.to_string();
            }
        }
        hashed
    }

    pub(crate) fn name64(&self, hash: u64) -> Option<&str> {
        let name = (self.tree.by64.get(&hash)).or_else(|| self.own.by64.get(&hash));
        name.map(String::as_str)
    }

    /// Adds the texts of `unnamed` that name one of its hash values; false when none does.
    pub(crate) fn add_naming(&mut self, unnamed: &Unnamed) -> bool {
        let mut added = false;
        for text in &unnamed.texts {
            let bytes = text.as_bytes();
            #[cfg(feature = "gta6")]
            let wide = unnamed
                .wide
                .contains(&crate::gta6::hash::name_hash64(bytes));
            #[cfg(not(feature = "gta6"))]
            let wide = false;
            if wide || unnamed.narrow.contains(&crate::string_hash(bytes)) {
                self.add(text);
                added = true;
            }
        }
        added
    }
}

/// The hash values a read left without a name, and the texts it read that might name them.
#[derive(Debug, Default)]
pub(crate) struct Unnamed {
    pub(crate) narrow: HashSet<u32>,
    pub(crate) wide: HashSet<u64>,
    pub(crate) texts: Vec<String>,
}

impl Unnamed {
    pub(crate) fn text(&mut self, text: &str) {
        if !text.is_empty() && text.len() <= NAME_LEN {
            self.texts.push(text.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn of_two_names_that_differ_in_case_alone_every_index_takes_the_same() {
        // Each index holds the two in an order of its own: a map's order is its own.
        let hash = crate::string_hash(b"zqname");
        for _ in 0..16 {
            let index = HashIndex::default().with_pairs([
                (1, "zqName".to_string()),
                (2, "zqname".to_string()),
                (3, "ZQNAME".to_string()),
            ]);
            assert_eq!(index.data_names().by32[&hash], "ZQNAME");
        }
    }

    #[test]
    fn a_name_added_to_an_index_is_among_its_data_names() {
        let held = |index: &HashIndex, name: &str| {
            let hash = crate::string_hash(name.as_bytes());
            index.data_names().by32.contains_key(&hash)
        };
        let index = HashIndex::default().with_pairs([(1, "zqfirst".to_string())]);
        assert!(held(&index, "zqfirst"));
        let index = index.with_pairs([(2, "zqsecond".to_string())]);
        assert!(held(&index, "zqsecond"));
    }
}
