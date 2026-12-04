//! What a search or an export of a GTA VI archive keeps: a query over a row's name, hash and kind, as `rpf9 find` takes it.

use super::gta6_archive::Gta6Entry;
use super::gta6_kinds::{CLASSES, TYPES};

/// What an entry must match; every criterion given must hold.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Query {
    /// A substring of the entry's display name, compared without ASCII case.
    pub name: Option<String>,
    /// The entry's name64, or its name32 where the value fits one.
    pub hash: Option<u64>,
    pub kind: Option<Kind>,
}

/// The kind of entry `--kind` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A nested archive, by the clear header its body begins with.
    Archive,
    /// A 24-byte row's class byte.
    Class(u8),
    /// A kind label a row's class byte or type code names.
    Label(&'static str),
}

/// A kind as `--kind` takes it: `archive`, `resource`, `media`, a class byte in hex (`0x0e`), or a
/// kind label such as `drawable` or `height map`.
pub fn parse_kind(text: &str) -> Result<Kind, String> {
    let classes = CLASSES.iter().map(|(_, l)| l.label());
    let labels = classes.chain(TYPES.iter().map(|(_, l)| l.label()));
    let label = labels.clone().find(|l| l.eq_ignore_ascii_case(text.trim()));
    match text.to_ascii_lowercase().as_str() {
        "archive" => Ok(Kind::Archive),
        "resource" => Ok(Kind::Class(0x0B)),
        "media" => Ok(Kind::Class(0xFF)),
        other => (other.strip_prefix("0x"))
            .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            .map(Kind::Class)
            .or(label.map(Kind::Label))
            .ok_or_else(|| {
                let mut known: Vec<&str> = labels.collect();
                known.sort_unstable();
                known.dedup();
                format!(
                    "--kind {text:?} is not archive, a byte like 0x0e or a kind: {}",
                    known.join(", ")
                )
            }),
    }
}

/// Whether `entry` of kind label `kind` matches every criterion `query` gives; `is_archive` is
/// whether its body begins a nested archive.
pub fn matches(query: &Query, entry: &Gta6Entry, kind: &str, is_archive: bool) -> bool {
    let name = query.name.as_ref().is_none_or(|sub| {
        entry
            .display_name()
            .to_ascii_lowercase()
            .contains(sub.as_str())
    });
    let hash = query.hash.is_none_or(|h| {
        entry.name64 == h || u32::try_from(h).is_ok_and(|h32| entry.name32 == Some(h32))
    });
    let of_kind = query.kind.is_none_or(|wanted| match wanted {
        Kind::Archive => is_archive,
        Kind::Class(byte) => entry.class == Some(byte),
        Kind::Label(label) => kind == label,
    });
    name && hash && of_kind
}
