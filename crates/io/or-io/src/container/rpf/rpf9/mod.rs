//! The header of RPF9, GTA VI's archive generation: 64 bytes in the clear, which state the platform
//! the archive was built for, before an enciphered table of contents and names blob.

#[cfg(feature = "gta6")]
pub mod gta6_archive;
#[cfg(feature = "gta6")]
pub mod gta6_chunk_table;
#[cfg(feature = "gta6")]
pub mod gta6_container_write;
#[cfg(feature = "gta6")]
pub mod gta6_content;
#[cfg(feature = "gta6")]
pub mod gta6_dependencies;
#[cfg(feature = "gta6")]
pub mod gta6_extract;
#[cfg(feature = "gta6")]
pub mod gta6_form_h;
#[cfg(feature = "gta6")]
pub mod gta6_image;
#[cfg(feature = "gta6")]
pub mod gta6_keygate;
#[cfg(feature = "gta6")]
pub mod gta6_kinds;
#[cfg(feature = "gta6")]
pub mod gta6_mount;
#[cfg(feature = "gta6")]
pub mod gta6_navigation_rows;
#[cfg(feature = "gta6")]
pub mod gta6_out_name;
#[cfg(feature = "gta6")]
pub mod gta6_patch;
#[cfg(feature = "gta6")]
pub mod gta6_query;
#[cfg(feature = "gta6")]
pub mod gta6_rpf;
#[cfg(feature = "gta6")]
pub mod gta6_strings;
#[cfg(feature = "gta6")]
pub mod gta6_write;
#[cfg(feature = "gta6")]
mod rpf9_first_entry;
#[cfg(feature = "gta6")]
pub mod rpf9_grow;
#[cfg(feature = "gta6")]
pub mod rpf9_scan;
#[cfg(feature = "gta6")]
pub mod rpf9_toc;
#[cfg(feature = "gta6")]
pub mod rpf9_write;

#[cfg(feature = "gta6")]
pub use rpf9_first_entry::rpf9_first_entry_end;

#[cfg(feature = "gta6")]
use crate::bytes::le;

#[cfg(feature = "gta6")]
use crate::error::{Error, Result};
#[cfg(feature = "gta6")]
use crate::gta6::platform::PlatformFacts;

/// The bytes `9FPR`.
pub const RPF9_MAGIC: u32 = 0x5250_4639;
#[cfg(feature = "gta6")]
pub const RPF9_HEADER_SIZE: usize = 64;

/// The platform stated by an RPF9 archive's header byte at `0x19`, if `path` starts with `RPF9`.
#[cfg(feature = "gta6")]
pub fn rpf9_platform_of(path: &std::path::Path) -> Option<crate::platform::Platform> {
    let mut head = [0u8; 0x1A];
    std::fs::File::open(path)
        .and_then(|mut file| std::io::Read::read_exact(&mut file, &mut head))
        .ok()?;
    if u32::from_le_bytes(head[..4].try_into().ok()?) != RPF9_MAGIC {
        return None;
    }
    crate::platform::Platform::from_letter(head[0x19])
}

/// The plaintext head of an RPF9 archive: the fields whose role was measured, and the 64 bytes as read.
#[cfg(feature = "gta6")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rpf9Header {
    /// The table's end; the first entry starts there, or one page on when that page is zero.
    pub toc_end: u32,
    /// The offset of the table's index, its last part, which runs to `toc_end`.
    pub index_offset: u32,
    /// The size of the encrypted names blob, which is the last thing in the archive.
    pub names_size: u32,
    /// 4 to 8; 4 puts parts B and C at 0x10 and 0x150, every value but 6 0x140 apart.
    pub layout: u8,
    /// Where the table's third part starts, counted from byte 0x40 of the header.
    pub part_c_offset: u32,
    /// 1 to 8; at 1 the index holds the entry rows alone; what higher kinds add is not known.
    pub index_kind: u16,
    /// Entries in the archive; an archive nested in it is one entry.
    pub entry_count: u32,
    /// Bytes in one entry index of the table.
    pub index_width: u8,
    /// Where the table's second part starts, counted from byte 0x40 of the header.
    pub part_b_offset: u32,
    /// Eight bytes that differ in every archive measured; what they are is not known.
    pub per_archive: [u8; 8],
    /// The build-platform letter the header states at `0x19`: `z` on Xbox Series, `p` on
    /// PlayStation 5. It is the first letter the archive's `#dr`/`#td` extensions resolve to.
    pub platform: u8,
    /// The header as read, including every word whose role is not known.
    pub raw: [u8; RPF9_HEADER_SIZE],
}

#[cfg(feature = "gta6")]
impl Rpf9Header {
    /// The header at the start of `bytes`, refused when it is short, not RPF9's, or breaks a rule
    /// every header measured holds.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let header = Self::parse_unchecked(bytes)?;
        match header.broken_rule() {
            None => Ok(header),
            Some(why) => Err(Error::Invalid {
                what: "an RPF9 header".into(),
                why,
            }),
        }
    }

    /// The header at the start of `bytes`, refused only when it is short or not RPF9's.
    pub fn parse_unchecked(bytes: &[u8]) -> Result<Self> {
        let raw: [u8; RPF9_HEADER_SIZE] = bytes
            .get(..RPF9_HEADER_SIZE)
            .and_then(|head| head.try_into().ok())
            .ok_or(Error::DataTooSmall {
                expected: RPF9_HEADER_SIZE,
                actual: bytes.len(),
            })?;
        let magic = le::read_u32(&raw);
        if magic != RPF9_MAGIC {
            return Err(Error::RpfBadMagic { found: magic });
        }
        let mut per_archive = [0u8; 8];
        per_archive.copy_from_slice(&raw[0x10..0x18]);
        Ok(Self {
            toc_end: le::read_u32(&raw[0x04..]),
            index_offset: le::read_u32(&raw[0x08..]),
            names_size: le::read_u32(&raw[0x0C..]),
            layout: raw[0x1A],
            part_c_offset: le::read_u32(&raw[0x1C..]),
            index_kind: le::read_u16(&raw[0x22..]),
            entry_count: le::read_u32(&raw[0x24..]),
            index_width: raw[0x2C],
            part_b_offset: le::read_u32(&raw[0x30..]),
            per_archive,
            platform: raw[0x19],
            raw,
        })
    }

    /// The facts of the platform the header's letter states, refused for one no build was measured on.
    pub fn facts(&self) -> Result<&'static PlatformFacts> {
        PlatformFacts::of_letter(self.platform)
    }

    /// The first rule this header breaks of those every RPF9 header measured holds.
    pub fn broken_rule(&self) -> Option<String> {
        let raw = &self.raw;
        for (at, want) in [(0x18, 0), (0x1B, 0), (0x2D, 0x0F), (0x2F, 0)] {
            if raw[at] != want {
                return Some(format!(
                    "byte {at:#04X} is {:#04X}, where every header measured holds {want:#04X}",
                    raw[at]
                ));
            }
        }
        // 0x19 is the build-platform letter, and 0x2E differs by platform with it.
        let facts = match self.facts() {
            Ok(facts) => facts,
            Err(e) => return Some(format!("byte 0x19: {e}")),
        };
        if raw[0x2E] != facts.header_word {
            return Some(format!(
                "byte 0x2E is {:#04X}, where a header of {}, which the letter at 0x19 states, holds {:#04X}",
                raw[0x2E],
                facts.platform.label(),
                facts.header_word
            ));
        }
        if raw[0x34..].iter().any(|b| *b != 0) {
            return Some("bytes 0x34 to 0x3F are not zero".into());
        }
        let words = [
            ("the table's end", self.toc_end),
            ("the index offset", self.index_offset),
            ("the names size", self.names_size),
            ("part B's offset", self.part_b_offset),
            ("part C's offset", self.part_c_offset),
        ];
        if let Some((name, word)) = words.iter().find(|(_, w)| w % 16 != 0) {
            return Some(format!("{name}, {word:#X}, is not a multiple of 16"));
        }
        if !(4..=8).contains(&self.layout) {
            return Some(format!(
                "the layout byte at 0x1A is {}, not 4 to 8",
                self.layout
            ));
        }
        let (b, c) = (self.part_b_offset, self.part_c_offset);
        if (self.layout == 4) != ((c, b) == (0x150, 0x10)) {
            return Some(format!(
                "layout {} with parts B and C at {b:#X} and {c:#X}: layout 4, and it alone, puts them at 0x10 and 0x150",
                self.layout
            ));
        }
        if self.layout != 6 && c.checked_sub(b) != Some(0x140) {
            return Some(format!(
                "parts B and C at {b:#X} and {c:#X} are not 0x140 apart, as under every layout but 6"
            ));
        }
        if b > c
            || !(0x40 + u64::from(c)..u64::from(self.toc_end))
                .contains(&u64::from(self.index_offset))
        {
            return Some(format!(
                "the table's parts are out of order: B at {b:#X}, C at {c:#X}, the index at {:#X}, the end at {:#X}",
                self.index_offset, self.toc_end
            ));
        }
        let word_20 = le::read_u16(&raw[0x20..]);
        if !(3..=13).contains(&word_20) {
            return Some(format!("the u16 at 0x20 is {word_20}, outside 3 to 13"));
        }
        if !(1..=8).contains(&self.index_kind) {
            return Some(format!(
                "the index kind at 0x22 is {}, outside 1 to 8",
                self.index_kind
            ));
        }
        let width = match self.entry_count {
            0 => return Some("the header states no entry".into()),
            1..=0xFF => 1,
            0x100..=0xFFFF => 2,
            n => return Some(format!("{n} entries, more than a 2-byte index holds")),
        };
        if self.index_width != width {
            return Some(format!(
                "{} entries with {}-byte entry indices, where the count takes {width}",
                self.entry_count, self.index_width
            ));
        }
        let rows = u64::from(self.entry_count) * (8 + u64::from(width));
        let index = u64::from(self.toc_end - self.index_offset);
        if (self.index_kind == 1 && index != rows.next_multiple_of(16))
            || (self.index_kind > 1 && index <= rows)
        {
            return Some(format!(
                "an index of {index} bytes for {rows} bytes of entry rows under index kind {}: kind 1 holds the rows alone, a higher kind more",
                self.index_kind
            ));
        }
        let on_grid = b >= 0x180 && (b - 0x10) % 0x170 == 0;
        if matches!(self.layout, 5 | 6) && self.index_kind >= 4 && !on_grid {
            return Some(format!(
                "layout {} with index kind {} and part B at {b:#X}, not 0x10 plus a whole number of 0x170",
                self.layout, self.index_kind
            ));
        }
        if self.layout == 7 && (self.index_kind != 7 || on_grid) {
            return Some(format!(
                "layout 7 with index kind {} and part B at {b:#X}: layout 7 holds kind 7 and a part B off the 0x170 grid",
                self.index_kind
            ));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::rpf::RpfArchive;

    const TOC_END: u32 = 0x1A0;
    const NAMES: u32 = 0x30;
    const ENTRIES: u32 = 1;
    const WIDTH: u8 = 1;
    const PER_ARCHIVE: [u8; 8] = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];

    /// A head with every field set to hold every measured rule, filler in the word at 0x28
    /// whose role is not known, and the bytes that would follow it: a table up to `TOC_END`
    /// and a names blob at the end.
    fn archive() -> Vec<u8> {
        let mut bytes: Vec<u8> = (0..TOC_END + NAMES).map(|i| (i * 37 + 11) as u8).collect();
        bytes[0x18..0x40].fill(0);
        bytes[0x19] = 0x7A;
        le::write_u16(&mut bytes[0x20..], 5);
        le::write_u32(&mut bytes[0x28..], 0x1234_5678);
        bytes[0x2D] = 0x0F;
        bytes[0x2E] = 0x09;
        le::write_u32(&mut bytes[0x00..], RPF9_MAGIC);
        le::write_u32(&mut bytes[0x04..], TOC_END);
        le::write_u32(&mut bytes[0x08..], INDEX);
        le::write_u32(&mut bytes[0x0C..], NAMES);
        bytes[0x10..0x18].copy_from_slice(&PER_ARCHIVE);
        bytes[0x1A] = LAYOUT;
        le::write_u32(&mut bytes[0x1C..], PART_C);
        le::write_u16(&mut bytes[0x22..], INDEX_KIND);
        le::write_u32(&mut bytes[0x24..], ENTRIES);
        bytes[0x2C] = WIDTH;
        le::write_u32(&mut bytes[0x30..], PART_B);
        bytes
    }

    const INDEX: u32 = 0x190;
    const LAYOUT: u8 = 4;
    const PART_C: u32 = 0x150;
    const INDEX_KIND: u16 = 1;
    const PART_B: u32 = 0x10;

    #[test]
    fn a_header_that_mixes_two_platforms_or_states_an_unmeasured_one_is_refused_by_name() {
        let why = |letter: u8, word: u8| {
            let mut bytes = archive();
            bytes[0x19] = letter;
            bytes[0x2E] = word;
            match Rpf9Header::parse(&bytes) {
                Err(Error::Invalid { why, .. }) => why,
                other => panic!("letter {letter:#04X} with {word:#04X} gave {other:?}"),
            }
        };
        // Each platform's letter with the other's byte.
        let mixed = why(b'p', 0x09);
        assert!(
            mixed.contains("0x2E") && mixed.contains("PlayStation 5"),
            "{mixed}"
        );
        let mixed = why(b'z', 0x07);
        assert!(
            mixed.contains("0x2E") && mixed.contains("Xbox Series"),
            "{mixed}"
        );
        // A platform OpenRage knows and no GTA VI build was measured on.
        let pc = why(b'y', 0x09);
        assert!(pc.contains("0x19") && pc.contains("PC"), "{pc}");
        // The lenient read still gives the header, for a scan to say what it found.
        let mut bytes = archive();
        bytes[0x19] = b'y';
        assert!(Rpf9Header::parse_unchecked(&bytes)
            .unwrap()
            .facts()
            .is_err());
    }

    #[test]
    fn a_header_that_breaks_a_measured_rule_is_refused_naming_the_rule() {
        let u16_at = |at: usize, v: u16| move |b: &mut Vec<u8>| le::write_u16(&mut b[at..], v);
        let u32_at = |at: usize, v: u32| move |b: &mut Vec<u8>| le::write_u32(&mut b[at..], v);
        let byte_at = |at: usize, v: u8| move |b: &mut Vec<u8>| b[at] = v;
        type Break = Box<dyn Fn(&mut Vec<u8>)>;
        let breaks: Vec<(Break, &str)> = vec![
            (Box::new(byte_at(0x18, 1)), "0x18"),
            // 0x19 is the platform letter now; a byte that is no RAGE letter is what's refused.
            (Box::new(byte_at(0x19, 0xFF)), "0x19"),
            (Box::new(byte_at(0x1B, 1)), "0x1B"),
            (Box::new(byte_at(0x2D, 0x0E)), "0x2D"),
            (Box::new(byte_at(0x2E, 0x08)), "0x2E"),
            (Box::new(byte_at(0x2F, 1)), "0x2F"),
            (Box::new(byte_at(0x3F, 1)), "0x34 to 0x3F"),
            (Box::new(u32_at(0x0C, NAMES + 8)), "names size"),
            (Box::new(byte_at(0x1A, 3)), "0x1A"),
            (Box::new(byte_at(0x1A, 9)), "0x1A"),
            (Box::new(byte_at(0x1A, 5)), "layout 4, and it alone"),
            (Box::new(u32_at(0x30, 0x20)), "layout 4, and it alone"),
            (Box::new(u32_at(0x08, 0x180)), "out of order"),
            (Box::new(u32_at(0x08, TOC_END)), "out of order"),
            (Box::new(u16_at(0x20, 2)), "0x20"),
            (Box::new(u16_at(0x20, 14)), "0x20"),
            (Box::new(u16_at(0x22, 0)), "0x22"),
            (Box::new(u16_at(0x22, 9)), "0x22"),
            (Box::new(u32_at(0x24, 0)), "no entry"),
            (Box::new(u32_at(0x24, 0x1_0000)), "2-byte index"),
            (Box::new(byte_at(0x2C, 2)), "entry indices"),
            (Box::new(u32_at(0x24, 2)), "index kind 1"),
            // Two rows of 9 bytes fill the 16-byte index past its end: no room for more.
            (
                Box::new(|b: &mut Vec<u8>| {
                    le::write_u16(&mut b[0x22..], 2);
                    le::write_u32(&mut b[0x24..], 2);
                }),
                "index kind 2",
            ),
        ];
        for (break_it, named) in breaks {
            let mut bytes = archive();
            break_it(&mut bytes);
            match Rpf9Header::parse(&bytes) {
                Err(Error::Invalid { what, why }) => {
                    assert_eq!(what, "an RPF9 header");
                    assert!(why.contains(named), "`{why}` does not name `{named}`");
                }
                other => panic!("a head that breaks `{named}` gave {other:?}"),
            }
        }
    }

    #[test]
    fn an_archive_is_refused_as_rpf9_with_its_table_encrypted() {
        let text = Error::Rpf9TocEncrypted.to_string();
        for word in ["RPF9", "GTA VI", "encrypted", "no key"] {
            assert!(text.contains(word), "`{text}` lacks `{word}`");
        }
        // `from_bytes` hands the open no key session, so an RPF9 table is refused as encrypted
        // before any attempt to decipher it.
        let err = RpfArchive::from_bytes(archive()).expect_err("a filler table opens as RPF9");
        assert!(matches!(err, Error::Rpf9TocEncrypted), "{err:?}");
    }
}
