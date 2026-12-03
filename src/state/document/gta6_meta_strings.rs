//! A GTA VI PSO document's own strings, deciphered with the key snapshot, naming the hash values it
//! carries; without the snapshot the document opens as it reads and says what the names need.

use std::collections::HashMap;
use std::sync::Arc;

use or_io::container::rpf::GtaViKeys;
use or_io::meta::binary::pso::string_names::{self, CategoryString};

/// What a document shows in place of the names its enciphered strings would give.
pub const STRING_NAMES_NEED_KEYS: &str =
    tr_key!("The names of this document's strings need the GTA VI key snapshot");

/// The names a document's string sections give its hash values.
#[derive(Debug, Clone, Default)]
pub struct DocumentStrings {
    names: HashMap<u32, String>,
    wide: HashMap<u64, String>,
    /// Whether the document's strings are enciphered and no key snapshot deciphers them.
    pub needs_keys: bool,
}

impl DocumentStrings {
    /// The names the PSO `bytes` give their own hash values; `keys` is loaded only to decipher them.
    pub fn of(bytes: &[u8], keys: impl FnOnce() -> Option<Arc<GtaViKeys>>) -> Self {
        let keys = if string_names::has_enciphered_strings(bytes) {
            let Some(keys) = keys().filter(|k| k.has_string_keys()) else {
                return Self {
                    needs_keys: true,
                    ..Self::default()
                };
            };
            Some(keys)
        } else {
            None
        };
        match string_names::registered_strings(bytes, keys.as_deref()) {
            Ok(strings) => Self::from_strings(strings),
            Err(e) => {
                tracing::warn!(error = %e, "the document's string sections do not read; its hash values keep no names from them");
                Self::default()
            }
        }
    }

    /// Each string under its category's 32-bit hash and the 64-bit string hash; the first wins.
    fn from_strings(strings: Vec<CategoryString>) -> Self {
        let mut out = Self::default();
        for CategoryString { category, text } in strings {
            let bytes = text.as_bytes();
            let wide = or_io::gta6::hash::name_hash64(bytes);
            out.wide.entry(wide).or_insert_with(|| text.clone());
            if let Some(hash) = string_names::category_hash(category, bytes) {
                out.names.entry(hash).or_insert(text);
            }
        }
        out
    }

    /// Whether any string names a hash value.
    pub fn has_names(&self) -> bool {
        !self.names.is_empty() || !self.wide.is_empty()
    }

    /// The document's own string `hash` names.
    pub fn name(&self, hash: u32) -> Option<&str> {
        self.names.get(&hash).map(String::as_str)
    }

    /// The document's own string the 64-bit string hash `hash` names.
    pub fn name64(&self, hash: u64) -> Option<&str> {
        self.wide.get(&hash).map(String::as_str)
    }
}

/// GTA VI's keys as every app path loads them, where they are found.
pub(crate) fn install_keys(rpf9: &crate::state::rpf::Rpf9Session) -> Option<Arc<GtaViKeys>> {
    match crate::state::rpf9_scan::rpf9_table::keys(rpf9) {
        Ok(keys) => Some(keys),
        Err(e) => {
            tracing::debug!(error = %e, "no GTA VI keys");
            None
        }
    }
}
