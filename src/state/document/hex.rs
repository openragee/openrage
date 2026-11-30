//! A file no reader opens, kept as its bytes for a read-only hex view.

/// Leading bytes OpenRage recognises, and what each names.
const MAGICS: &[(&[u8], &str)] = &[
    (b"RSC7", "RAGE resource"),
    (b"7FPR", "RPF7 archive"),
    (b"PSIN", "PSO metadata"),
    (b"RBF0", "RBF0 metadata"),
    (b"ADAT", "AWC audio container"),
    (b"TADA", "AWC audio container (big-endian)"),
    (b"KB2", "Bink 2 video"),
    (b"BIK", "Bink video"),
    (b"DDS ", "DDS texture"),
    (b"GFX", "Scaleform GFX movie"),
    (b"CFX", "Scaleform GFX movie (compressed)"),
    (b"2TXG", "GXT2 text table"),
    (b"rgxe", "FXC shader effect"),
    (b"FWS", "SWF movie"),
    (b"CWS", "SWF movie (compressed)"),
    (b"\x89PNG", "PNG image"),
    (b"OggS", "Ogg stream"),
    (b"RIFF", "RIFF container"),
    (b"PK\x03\x04", "ZIP archive"),
    (b"MZ", "Windows executable"),
];

/// Bytes per row of the view.
const HEX_ROW: usize = 16;

#[derive(Debug, Clone)]
pub struct HexDocument {
    pub bytes: Vec<u8>,
    /// Why no richer view opened this file.
    pub banner: String,
}

impl HexDocument {
    /// What the file's leading bytes name, when OpenRage knows them.
    pub fn magic(&self) -> Option<&'static str> {
        MAGICS
            .iter()
            .find(|(magic, _)| self.bytes.starts_with(magic))
            .map(|(_, name)| *name)
    }

    pub fn rows(&self) -> usize {
        self.bytes.len().div_ceil(HEX_ROW)
    }

    /// Row `i` as offset, hex and printable columns.
    pub fn row(&self, i: usize) -> String {
        let start = (i * HEX_ROW).min(self.bytes.len());
        let end = (start + HEX_ROW).min(self.bytes.len());
        crate::state::entry_preview::hex_line(start, &self.bytes[start..end])
    }
}
