//! What the index keeps of a file besides its path: its size, its kind as Files names it, and the
//! name hash its GTA VI table states. No body is read for any of it.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{OnceLock, PoisonError, RwLock};

use or_io::container::rpf::gta6_kinds::kind_label;
use or_title::install::crawl;

use crate::state::DocumentKind;

/// The id of no kind.
const NONE: u16 = u16::MAX;

/// The class byte of a 24-byte row that holds a nested archive, which Files names by its name.
const ARCHIVE_CLASS: u8 = 0x00;

/// One file's facts, as small as the index of a whole install needs them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    size: u64,
    name64: u64,
    kind: u16,
}

impl Facts {
    /// A file the index knows only by its path.
    pub const UNKNOWN: Self = Self {
        size: u64::MAX,
        name64: 0,
        kind: NONE,
    };

    pub fn new(size: Option<u64>, kind: Option<u16>, name64: Option<u64>) -> Self {
        Self {
            size: size.unwrap_or(u64::MAX),
            name64: name64.unwrap_or(0),
            kind: kind.unwrap_or(NONE),
        }
    }

    /// The bytes it holds once read.
    pub fn size(self) -> Option<u64> {
        (self.size != u64::MAX).then_some(self.size)
    }

    /// The hash of its path its GTA VI table states.
    pub fn name64(self) -> Option<u64> {
        (self.name64 != 0).then_some(self.name64)
    }

    pub fn kind_id(self) -> Option<u16> {
        (self.kind != NONE).then_some(self.kind)
    }

    /// Its kind in the words Files shows.
    pub fn kind(self) -> Option<&'static str> {
        self.kind_id().and_then(kind_name)
    }
}

/// Every kind the index has met, each once, by its id.
#[derive(Default)]
struct Kinds {
    names: Vec<&'static str>,
    ids: HashMap<&'static str, u16>,
}

// ponytail: one process-wide table of a few hundred labels, never freed; per listing if that matters.
fn kinds() -> &'static RwLock<Kinds> {
    static KINDS: OnceLock<RwLock<Kinds>> = OnceLock::new();
    KINDS.get_or_init(Default::default)
}

/// The id of the kind named `label`, given one the first time it is met; `None` once ids run out.
pub fn kind_id(label: &str) -> Option<u16> {
    let known = (kinds().read().unwrap_or_else(PoisonError::into_inner))
        .ids
        .get(label)
        .copied();
    if known.is_some() {
        return known;
    }
    let mut kinds = kinds().write().unwrap_or_else(PoisonError::into_inner);
    if let Some(id) = kinds.ids.get(label) {
        return Some(*id);
    }
    let id = u16::try_from(kinds.names.len())
        .ok()
        .filter(|id| *id != NONE)?;
    let name: &'static str = Box::leak(Box::<str>::from(label));
    kinds.names.push(name);
    kinds.ids.insert(name, id);
    Some(id)
}

pub fn kind_name(id: u16) -> Option<&'static str> {
    let kinds = kinds().read().unwrap_or_else(PoisonError::into_inner);
    kinds.names.get(usize::from(id)).copied()
}

/// Every kind met so far, with its id.
pub fn all_kinds() -> Vec<(u16, &'static str)> {
    let kinds = kinds().read().unwrap_or_else(PoisonError::into_inner);
    (0..).zip(kinds.names.iter().copied()).collect()
}

/// The facts of a file a walk of `root` found, from its archive's table or, loose, its metadata.
pub fn of(found: &crawl::Found<'_>, root: &Path) -> Facts {
    let Some((archive, entry)) = found.entry() else {
        let size = std::fs::metadata(root.join(found.path))
            .ok()
            .map(|m| m.len());
        return Facts::new(size, kind_id(&kind_of_name(found.leaf)), None);
    };
    let row = archive.rpf9_row(entry);
    let size = match &row {
        Some(row) => Some(row.real),
        None => (archive.binary_entry(entry))
            .map(|binary| u64::from(binary.uncompressed_size))
            .or_else(|| {
                (archive.resource_entry(entry))
                    .filter(|resource| !resource.is_big_resource())
                    .map(|resource| u64::from(resource.consumed_size))
            }),
    };
    let archive_row = kind_label(Some(ARCHIVE_CLASS), None);
    let kind = match (archive.rpf9_kind(entry), &row) {
        (Some(kind), _) => Cow::Borrowed(kind.label),
        (None, Some(row)) if row.kind != archive_row => row.kind.clone(),
        _ => kind_of_name(found.leaf),
    };
    Facts::new(size, kind_id(&kind), row.map(|row| row.name64))
}

/// The kind Files names a file of no GTA VI row by: its format's noun, else its extension's.
fn kind_of_name(leaf: &str) -> Cow<'static, str> {
    if let Some(kind) = DocumentKind::from_path(Path::new(leaf)) {
        return Cow::Borrowed(kind.info().noun);
    }
    match leaf.rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() => {
            Cow::Owned(format!("{} file", ext.to_ascii_uppercase()))
        }
        _ => Cow::Borrowed(tr!("File")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_keeps_its_id_and_its_name() {
        let id = kind_id("a kind only this test names").expect("an id");
        assert_eq!(kind_id("a kind only this test names"), Some(id));
        assert_eq!(kind_name(id), Some("a kind only this test names"));
        assert!(all_kinds().contains(&(id, "a kind only this test names")));
    }

    #[test]
    fn unknown_facts_say_nothing_and_known_ones_say_what_they_hold() {
        assert_eq!(
            (
                Facts::UNKNOWN.size(),
                Facts::UNKNOWN.kind(),
                Facts::UNKNOWN.name64()
            ),
            (None, None, None)
        );
        let facts = Facts::new(Some(12), kind_id("drawable"), Some(0xABCD));
        assert_eq!(
            (facts.size(), facts.kind(), facts.name64()),
            (Some(12), Some("drawable"), Some(0xABCD))
        );
    }

    #[test]
    fn a_file_of_no_format_is_named_by_its_extension() {
        assert_eq!(kind_of_name("notes.qqz"), "QQZ file");
        assert_eq!(kind_of_name("hash_0123456789abcdef"), tr!("File"));
    }
}
