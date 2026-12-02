//! The container's outer wrapper, as a contract with one implementation.
//!
//! ⚠ **An envelope is defined by the round trip, not by the read.** Anything
//! the format preserves and does not interpret has to survive `open` →
//! `reseal`, so [`Opened`] carries a [`ResourceEnvelope::Seal`] and not just
//! the three things a reader happens to want. `meta`'s RBM path is the
//! only thing in the tree that would notice the difference — an untouched
//! `.ymt` round-trips byte-identically only because the header it was opened
//! under comes back unchanged.

use flate2::Compression;

use crate::error::{Error, Result};
use crate::Generation;

use crate::container::paging::chunk_map::DatResourceSizeInfo;

use super::builder::RSC_VIRTUAL_LEAF_SIZE;
use super::header::{
    version_nibbles, DatResourceFileHeader, DAT_RESOURCE_HEADER_SIZE, DAT_RESOURCE_MAGIC,
};
use super::versions_registry::{ResourceType, TitleId};

/// A container opened: its payload, the shape of it, and the token that puts
/// it back under the header it came out of.
#[derive(Debug, Clone)]
pub struct Opened<S> {
    /// The decompressed payload: the virtual half followed by the physical.
    pub data: Vec<u8>,
    pub virtual_size: u32,
    pub physical_size: u32,
    pub version: u32,
    pub seal: S,
}

/// Detect a container, open it, and seal a payload back into one.
pub trait ResourceEnvelope {
    /// Everything [`reseal`](ResourceEnvelope::reseal) needs that the payload
    /// does not carry.
    ///
    /// ⚠ **Opaque on purpose.** A caller that can assemble one field by field
    /// can assemble a wrong one, and the round trip is the only thing that
    /// would say so.
    type Seal: Clone;

    /// What a diagnostic calls this container.
    const NAME: &'static str;

    /// How many leading bytes [`detect`](ResourceEnvelope::detect) needs.
    const HEADER_LEN: usize;

    fn detect(bytes: &[u8]) -> bool;

    /// The header alone, without decompressing the payload behind it.
    fn peek(bytes: &[u8]) -> Result<Self::Seal>;

    fn open(bytes: &[u8]) -> Result<Opened<Self::Seal>>;

    /// Put `payload` back under the header `seal` came from.
    ///
    /// ⚠ Byte-identical for an unmodified payload. That is the contract, not
    /// an optimisation.
    fn reseal(payload: &[u8], seal: &Self::Seal, compression: Compression) -> Result<Vec<u8>>;
}

/// RAGE's RSC7 container, and the only implementation of [`ResourceEnvelope`].
pub struct Rsc7;

/// An RSC7 header, carried rather than interpreted.
///
/// The magic constant and the version-nibble arithmetic stay inside
/// `resource/`; a caller reads the version, page sizes and nibbles through it.
#[derive(Debug, Clone, PartialEq)]
pub struct Rsc7Seal(DatResourceFileHeader);

impl Rsc7Seal {
    pub fn version(&self) -> u32 {
        self.0.version
    }

    pub fn virtual_size(&self) -> u32 {
        self.0.virtual_page_size()
    }

    pub fn physical_size(&self) -> u32 {
        self.0.physical_page_size()
    }

    pub fn total_size(&self) -> u32 {
        self.0.total_size()
    }

    /// The version nibble each flag word carries, virtual then physical.
    pub fn version_nibbles(&self) -> (u8, u8) {
        (
            super::header::extract_version_nibble(self.0.info.r#virtual),
            super::header::extract_version_nibble(self.0.info.physical),
        )
    }

    pub fn validate(&self, resource_type: ResourceType) -> Result<()> {
        self.0.validate(resource_type)
    }

    /// Validate against `title`'s version table: an RSC7 header says which
    /// version wrote it and never which game did.
    pub fn validate_for(&self, title: TitleId, resource_type: ResourceType) -> Result<()> {
        self.0.validate_for(title, resource_type)
    }

    /// The header as a diagnostic renders it, label and value, so no printer
    /// has to know the flag-word bitfield.
    pub fn describe(&self) -> Vec<(&'static str, String)> {
        vec![
            ("Magic", format!("0x{:08X} ({})", self.0.magic, Rsc7::NAME)),
            (
                "Version",
                format!("{} (0x{:02X})", self.0.version, self.0.version),
            ),
            ("Virtual flags", format!("0x{:08X}", self.0.info.r#virtual)),
            ("Physical flags", format!("0x{:08X}", self.0.info.physical)),
            ("Virtual size", format!("{} bytes", self.virtual_size())),
            ("Physical size", format!("{} bytes", self.physical_size())),
        ]
    }

    /// The header's own bytes, for a caller that has to place them itself.
    ///
    /// The archive reader uses it to reattach the header an RPF entry
    /// stripped: it has bytes rather than a payload to reseal.
    pub fn header_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(DAT_RESOURCE_HEADER_SIZE);
        self.0.write_to(&mut out);
        out
    }

    /// A seal that did not come out of a file, so that the round-trip
    /// contract can be shown to refuse one.
    #[cfg(test)]
    pub(super) fn of(header: DatResourceFileHeader) -> Self {
        Self(header)
    }
}

/// A file being written for the first time, which has no header to carry.
///
/// ⚠ Distinct from [`ResourceEnvelope::reseal`] on purpose: authoring
/// *invents* a header from the sizes the packer produced, and resealing
/// reproduces one. Only the second can be byte-identical, and conflating
/// them is how RBM's gate would quietly stop holding.
pub struct Authoring<'a> {
    pub file_type: Option<ResourceType>,
    pub explicit_version: Option<u32>,
    pub generation: Generation,
    /// The bucket layout the packer produced, when there is one.
    pub virtual_sizes: Option<&'a DatResourceSizeInfo>,
    pub physical_sizes: Option<&'a DatResourceSizeInfo>,
    pub compression: Compression,
}

impl<'a> Authoring<'a> {
    pub fn new(file_type: ResourceType, compression: Compression) -> Self {
        Self {
            file_type: Some(file_type),
            explicit_version: None,
            generation: Generation::Gen8,
            virtual_sizes: None,
            physical_sizes: None,
            compression,
        }
    }

    pub fn for_version(version: u32, compression: Compression) -> Self {
        Self {
            file_type: None,
            explicit_version: Some(version),
            generation: Generation::Gen8,
            virtual_sizes: None,
            physical_sizes: None,
            compression,
        }
    }

    pub fn for_generation(mut self, generation: Generation) -> Self {
        self.generation = generation;
        self
    }

    pub fn with_sizes(
        mut self,
        virtual_sizes: &'a DatResourceSizeInfo,
        physical_sizes: Option<&'a DatResourceSizeInfo>,
    ) -> Self {
        self.virtual_sizes = Some(virtual_sizes);
        self.physical_sizes = physical_sizes;
        self
    }

    fn effective_version(&self) -> u32 {
        if let Some(version) = self.explicit_version {
            return version;
        }
        self.file_type
            .map_or(0, |ft| ft.effective_version_for(self.generation))
    }
}

impl Rsc7 {
    /// Write a new file, inventing its header from the sizes given.
    pub fn author(
        spec: Authoring<'_>,
        virtual_data: Vec<u8>,
        physical_data: Vec<u8>,
    ) -> Result<Vec<u8>> {
        let file_version = spec.effective_version();
        match spec.virtual_sizes {
            Some(virtual_sizes) => super::header::DatResourceWriter::write_with_size_info_for(
                super::header::ResourceWriteOptions {
                    file_version,
                    virtual_size_info: virtual_sizes,
                    physical_size_info: spec.physical_sizes,
                    compression: spec.compression,
                },
                virtual_data,
                physical_data,
            ),
            None => super::header::DatResourceWriter::write(
                file_version,
                virtual_data,
                physical_data,
                spec.compression,
            ),
        }
    }

    /// A 16-byte header at `version` declaring no pages at all.
    ///
    /// ⚠ **Not a file**, and [`open`](ResourceEnvelope::open) will refuse
    /// what follows it. It lets a suite hand a reader something to reject
    /// *for its version* without spelling the magic.
    pub fn bare_header(version: u32) -> Vec<u8> {
        let mut out = Vec::with_capacity(DAT_RESOURCE_HEADER_SIZE);
        DatResourceFileHeader::new(version, 0, 0).write_to(&mut out);
        out
    }

    /// Invent a seal for a payload that has no header to carry: `virtual_len`
    /// bytes in **one** virtual chunk and no physical page.
    ///
    /// ⚠ **Distinct from [`Authoring`], which produces a file.** A caller
    /// that builds its own payload and then reseals needs the header *before*
    /// it can size the payload, because the page size the header can express
    /// is what the payload has to be padded to (`meta`'s RBM synthesiser).
    ///
    /// ⚠ **The version nibbles are not decoration.** An RPF7 resource entry
    /// overwrites the 16-byte header and keeps only the two flag words, so
    /// [`header_from_entry_flags`](Rsc7::header_from_entry_flags) recovers
    /// the version from the nibbles and from nothing else — a seal that left
    /// the physical word at zero would come back out of an archive as
    /// version 0. Shipped RBM content agrees: 2,338 of 2,338 carry nibble 2
    /// in a physical word that declares no pages at all.
    pub fn invent_single_chunk_seal(version: u32, virtual_len: usize) -> Result<Rsc7Seal> {
        let len = u32::try_from(virtual_len).map_err(|_| Error::Invalid {
            what: "Invalid data".into(),
            why: format!("{virtual_len} bytes is past what an RSC7 page size can state"),
        })?;
        let (virtual_nibble, physical_nibble) = version_nibbles(version);
        let virtual_sizes = super::builder::DatResourceSizes::single_chunk(
            len,
            RSC_VIRTUAL_LEAF_SIZE,
            virtual_nibble,
        )
        .ok_or_else(|| Error::Invalid {
            what: "Invalid data".into(),
            why: format!("no single virtual chunk is large enough for {len} bytes"),
        })?;
        // A page count of zero that still carries the nibble; `size` of
        // this is zero, which is what makes the physical half absent.
        let physical_sizes = super::builder::DatResourceSizes {
            version: physical_nibble,
            ..Default::default()
        };
        Ok(Rsc7Seal(DatResourceFileHeader::new(
            version,
            virtual_sizes.to_flags()?,
            physical_sizes.to_flags()?,
        )))
    }

    /// Rebuild the header an archive entry stripped, from the two flag words
    /// the entry kept in its place.
    ///
    /// An RPF7 resource entry overwrites the 16-byte header slot with random
    /// bytes and stores the flag words in the entry itself; the version is
    /// recoverable from their nibbles and from nothing else.
    pub fn header_from_entry_flags(virtual_flags: u32, physical_flags: u32) -> Rsc7Seal {
        let version = u32::from(super::header::extract_version(
            virtual_flags,
            physical_flags,
        ));
        Rsc7Seal(DatResourceFileHeader::new(
            version,
            virtual_flags,
            physical_flags,
        ))
    }
}

impl ResourceEnvelope for Rsc7 {
    type Seal = Rsc7Seal;

    const NAME: &'static str = "RSC7";
    const HEADER_LEN: usize = DAT_RESOURCE_HEADER_SIZE;

    fn detect(bytes: &[u8]) -> bool {
        bytes.len() >= 4
            && u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) == DAT_RESOURCE_MAGIC
    }

    fn peek(bytes: &[u8]) -> Result<Rsc7Seal> {
        DatResourceFileHeader::parse(bytes).map(Rsc7Seal)
    }

    fn open(bytes: &[u8]) -> Result<Opened<Rsc7Seal>> {
        let info = super::header::DatResourceReader::read(bytes)?;
        Ok(Opened {
            virtual_size: info.header.virtual_page_size(),
            physical_size: info.header.physical_page_size(),
            version: info.header.version,
            seal: Rsc7Seal(info.header),
            data: info.data,
        })
    }

    fn reseal(payload: &[u8], seal: &Rsc7Seal, compression: Compression) -> Result<Vec<u8>> {
        let expected = seal.total_size() as usize;
        if payload.len() != expected {
            return Err(Error::Invalid {
                what: "Invalid data".into(),
                why: format!(
                    "resealing an RSC7 payload of {} byte(s) under a header that \
                     declares {expected}; a header carried from `open` describes \
                     the payload it was opened with",
                    payload.len()
                ),
            });
        }
        let compressed = super::compression::dat_compress(payload, compression)?;
        let mut out = Vec::with_capacity(DAT_RESOURCE_HEADER_SIZE + compressed.len());
        seal.0.write_to(&mut out);
        out.extend(compressed);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::resource::versions::YDR_FILE_VERSION;

    fn a_sealed_resource() -> (Vec<u8>, Vec<u8>) {
        let virtual_data = vec![0xAB; 8192];
        let bytes = super::super::header::DatResourceWriter::write(
            YDR_FILE_VERSION,
            virtual_data,
            Vec::new(),
            Compression::fast(),
        )
        .expect("authoring an RSC7 file");
        let payload = Rsc7::open(&bytes).expect("opens").data;
        (bytes, payload)
    }

    /// The property the whole `Seal` exists for.
    #[test]
    fn an_untouched_payload_reseals_under_the_header_it_opened() {
        let (bytes, _) = a_sealed_resource();
        let opened = Rsc7::open(&bytes).expect("opens");

        let back = Rsc7::reseal(&opened.data, &opened.seal, Compression::fast()).expect("reseals");

        assert_eq!(
            &back[..Rsc7::HEADER_LEN],
            &bytes[..Rsc7::HEADER_LEN],
            "the header has to come back byte for byte; RBM's identity gate is \
             the only thing downstream that would notice"
        );
        assert_eq!(
            Rsc7::open(&back).expect("reopens").data,
            opened.data,
            "and the payload with it"
        );
    }

    /// A seal built from a *different* header must not be accepted for this
    /// payload.
    #[test]
    fn a_payload_cannot_be_resealed_under_a_header_of_another_size() {
        let (bytes, _) = a_sealed_resource();
        let opened = Rsc7::open(&bytes).expect("opens");

        let smaller = Rsc7Seal::of(DatResourceFileHeader::new(YDR_FILE_VERSION, 1, 0));
        assert_ne!(smaller.total_size(), opened.seal.total_size());
        assert!(
            Rsc7::reseal(&opened.data, &smaller, Compression::fast()).is_err(),
            "a header that describes a different payload is not this payload's"
        );
    }

    /// ⚠ The nibbles are what an archive keeps when it throws the header
    /// away, so a seal that did not carry them would lose its version on the
    /// way through an RPF.
    #[test]
    fn an_invented_seal_survives_having_its_header_thrown_away() {
        let seal = Rsc7::invent_single_chunk_seal(2, 8192).expect("a page fits");
        assert_eq!(seal.version_nibbles(), (0, 2));

        let bytes = seal.header_bytes();
        let virtual_flags = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        let physical_flags = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
        let recovered = Rsc7::header_from_entry_flags(virtual_flags, physical_flags);
        assert_eq!(
            recovered, seal,
            "an RPF entry keeps only the flag words, so the version has to be in them"
        );
    }
}
