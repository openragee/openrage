//! RAGE `.nametable`: the plaintext names for a sibling `.dat` that stores
//! only their hashes.

use crate::error::{Error, Result};

/// An entry that is not a name, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub index: usize,
    pub reason: String,
}

/// What a `.nametable` held.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NameTable {
    /// The names, in file order.
    ///
    /// ⚠ The order is the file's and is preserved on write, because a `.dat`
    /// addresses its name table by index as well as by hash.
    pub names: Vec<String>,
    pub skipped: Vec<Skipped>,
}

/// Read a `.nametable`.
///
/// ⚠ **One bad entry is a bad entry; mostly-bad entries are not a name
/// table.** Retail ships at least one table with a newline inside a name —
/// `HS4_IGUARD4\n_PVG` in `dlchei4_game.dat151.nametable`, 1 of that file's
/// 1,057 entries — and refusing the file over it throws away the other 1,056.
/// Refusing nothing would accept a `.dat` handed to the wrong reader, so the
/// line is drawn at which outcome is in the majority.
pub fn parse(bytes: &[u8]) -> Result<NameTable> {
    let mut table = NameTable::default();
    for (index, field) in bytes.split(|b| *b == 0).enumerate() {
        if field.is_empty() {
            continue;
        }
        match check(field) {
            Ok(name) => table.names.push(name.to_string()),
            Err(reason) => table.skipped.push(Skipped { index, reason }),
        }
    }

    if !table.skipped.is_empty() && table.skipped.len() >= table.names.len() {
        return Err(Error::Invalid {
            what: "Invalid data".into(),
            why: format!(
                "{} of {} entries are not names (first: {}); this is not a name table",
                table.skipped.len(),
                table.skipped.len() + table.names.len(),
                table.skipped[0].reason
            ),
        });
    }
    Ok(table)
}

fn check(field: &[u8]) -> std::result::Result<&str, String> {
    let name = std::str::from_utf8(field).map_err(|e| format!("not UTF-8: {e}"))?;
    match name.bytes().find(|b| *b < 0x20 || *b == 0x7F) {
        Some(bad) => Err(format!(
            "control byte 0x{bad:02X} in {}",
            name.escape_debug()
        )),
        None => Ok(name),
    }
}

/// Write names back in the game's own shape: NUL after every name, including
/// the last.
pub fn write<S: AsRef<str>>(names: &[S]) -> Vec<u8> {
    let mut out = Vec::new();
    for name in names {
        out.extend_from_slice(name.as_ref().as_bytes());
        out.push(0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first bytes of `x64/audio/dlcbeach_game.dat150.nametable` from a
    /// retail Legacy install, truncated at a name boundary.
    const REAL_PREFIX: &[u8] = b"AUDIO_ITEM_SNSPISTOL\0BIFTA\0BIFTA_ENGINE\0KALAHARI\0";

    #[test]
    fn a_real_name_table_parses_to_its_names() {
        let table = parse(REAL_PREFIX).expect("parse");
        assert_eq!(
            table.names,
            vec!["AUDIO_ITEM_SNSPISTOL", "BIFTA", "BIFTA_ENGINE", "KALAHARI"]
        );
        assert!(table.skipped.is_empty());
    }
}
