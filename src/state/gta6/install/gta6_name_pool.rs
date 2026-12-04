//! A scanned body that is a pool of names opens as its names at their offsets, as
//! `rpf scan-open` lists them; Save As still writes the body's own bytes.

use std::path::Path;

use or_io::container::rpf::{Rpf9BodyKind, Rpf9Content, Rpf9ScanFind};

use crate::state::DocPayload;

/// The names of a zlib body no reader fits, where every byte is a name's or its NUL; `None` for any other body.
pub(in crate::state) fn payload(
    path: &Path,
    find: &Rpf9ScanFind,
    bytes: &[u8],
) -> Option<DocPayload> {
    if !matches!(find.kind, Rpf9BodyKind::Zlib(run) if run.content == Rpf9Content::Other) {
        return None;
    }
    let names = or_io::gta6::audio::name_pool::listing(bytes)?;
    Some(crate::state::document_io::text_payload(
        path,
        names.into_bytes(),
    ))
}
