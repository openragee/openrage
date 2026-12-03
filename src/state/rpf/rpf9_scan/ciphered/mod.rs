//! Opening a content-ciphered entry of a GTA VI archive: the request the archive explorer leaves,
//! the decipher on the load worker, and the view the deciphered body opens in.

use super::*;
use crate::state::rpf::Rpf9Session;

/// The payload a decrypted, inflated body opens as: a PSO or RBF through the metadata reader, text
/// as text, else its bytes under the reason none reads them. A headerless body (a compiled script, a
/// texture) is kept as bytes, never decoded as Latin-1 text the way a `.bin` path otherwise would be.
fn decrypted_payload(
    gta6: &crate::state::gta6::session::Gta6Session,
    path: &Path,
    bytes: Vec<u8>,
) -> DocPayload {
    if bytes.starts_with(b"PSIN") || bytes.starts_with(b"RBF0") {
        return DocPayload::Meta(MetaDocument::from_bytes_with(
            bytes,
            gta6.install.clone(),
            gta6.rpf9.clone(),
        ));
    }
    if crate::state::document_io::is_text(&bytes) {
        return super::gta6_data_xml::payload(path, bytes);
    }
    // A program the decompiler reads opens as its source; the listing takes one only it reads.
    if let Some(script) = crate::state::document::gta6_script::sniffed(&gta6.script, &bytes) {
        return script;
    }
    if let Some(listing) = gta6_script_view::script_payload(&bytes) {
        return listing;
    }
    let banner = crate::state::document_io::no_reader(path);
    DocPayload::Hex(HexDocument { bytes, banner })
}

/// A request to decipher a content-ciphered entry: the enciphered leaf `entry` within the archive
/// whose header is at absolute `base` in the file the synthetic body path names.
#[derive(Clone, Copy)]
pub(super) struct CipheredRequest {
    base: u64,
    entry: u32,
}

/// Requests the GTA VI archive explorer left for its content-ciphered opens, keyed by the synthetic
/// body path [`body_path`] made, taken by [`read_body`] when it opens that path. A request is a few
/// words, not the plaintext, and the decipher runs on the load worker, not the UI thread.
#[derive(Clone, Default)]
pub(in crate::state::rpf) struct CipheredCache(Arc<Mutex<BTreeMap<PathBuf, CipheredRequest>>>);

/// Keep a request to decipher the leaf `entry` of the archive at `base`, for the next open of `path`.
pub(crate) fn remember_ciphered(rpf9: &Rpf9Session, path: &Path, base: u64, entry: u32) {
    (rpf9.ciphered.0.lock())
        .unwrap_or_else(|p| p.into_inner())
        .insert(path.to_path_buf(), CipheredRequest { base, entry });
}

/// Drop any pending decrypt request remembered for `path`.
pub(crate) fn forget_ciphered(rpf9: &Rpf9Session, path: &Path) {
    (rpf9.ciphered.0.lock())
        .unwrap_or_else(|p| p.into_inner())
        .remove(path);
}

/// Take the decrypt request remembered for `path`, if any; a body opens from it once.
pub(super) fn take_ciphered(rpf9: &Rpf9Session, path: &Path) -> Option<CipheredRequest> {
    (rpf9.ciphered.0.lock())
        .unwrap_or_else(|p| p.into_inner())
        .remove(path)
}

/// Decipher and inflate the content-ciphered leaf `entry_index` of the archive whose header is at
/// `base` in the file at `archive`, loading the GTA VI key snapshot for the decipher. A test helper:
/// the open path takes the stored bytes once through [`ciphered_payload`] instead.
pub(super) mod gta6_script_view;

#[cfg(test)]
pub(crate) fn decipher_entry(
    rpf9: &Rpf9Session,
    archive: &Path,
    base: u64,
    entry_index: u32,
) -> Result<Vec<u8>, String> {
    let (keys, mut file, mount) = mount_ciphered(rpf9, archive, base)?;
    let entry = (mount.archive.entries.iter())
        .find(|e| e.index == entry_index)
        .ok_or_else(|| format!("entry {entry_index} is not in this table"))?;
    mount
        .read_entry_decrypted(&mut file, entry, &keys)
        .map_err(|e| e.to_string())
}

/// Open the content-ciphered leaf `req.entry` of the archive at `req.base` in the file at `archive`,
/// deciphering its STORED bytes once: a headerless RSC8 resource opens through the step a clear
/// body takes, so it shows in the view a clear open of it shows; everything else inflates those
/// same bytes (no second decipher) and opens by their head.
pub(super) fn ciphered_payload(
    gta6: &crate::state::gta6::session::Gta6Session,
    path: &Path,
    archive: &Path,
    req: CipheredRequest,
) -> Result<DocPayload, String> {
    let (keys, mut file, mount) = mount_ciphered(&gta6.rpf9, archive, req.base)?;
    let entry = (mount.archive.entries.iter())
        .find(|e| e.index == req.entry)
        .ok_or_else(|| format!("entry {} is not in this table", req.entry))?;
    let stored = mount
        .read_entry_deciphered_stored(&mut file, entry, &keys)
        .map_err(|e| e.to_string())?;
    if let Some(payload) = ciphered_resource(gta6, path, archive, &stored) {
        return Ok(payload);
    }
    let bytes = mount
        .inflate_deciphered_stored(&stored, entry)
        .map_err(|e| e.to_string())?;
    Ok(decrypted_payload(gta6, path, bytes))
}

/// Load the GTA VI key snapshot and mount the archive whose header is at `base` in the file at
/// `archive`, returning the keys, the open file and the mount so one open deciphers one entry.
fn mount_ciphered(
    rpf9: &Rpf9Session,
    archive: &Path,
    base: u64,
) -> Result<(std::sync::Arc<GtaViKeys>, File, Gta6Mount), String> {
    let keys = super::rpf9_table::keys(rpf9)?;
    let mut file = File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let mounted = open_at(&mut file, base, &keys).map_err(|e| e.to_string())?;
    Ok((
        keys,
        file,
        Gta6Mount {
            base,
            archive: mounted,
        },
    ))
}

/// A content-ciphered entry's deciphered STORED bytes opened as a headerless RSC8 resource of
/// `archive`, through [`body_payload`], the step a clear body takes. `None` when they are none — PSO,
/// RBF and text, whose reader's head is not a block map — so the caller inflates and opens them.
fn ciphered_resource(
    gta6: &crate::state::gta6::session::Gta6Session,
    path: &Path,
    archive: &Path,
    stored: &[u8],
) -> Option<DocPayload> {
    if !starts_stored_rpf9_resource(stored, or_io::gta6::anim::RSC8_VERSION) {
        return None;
    }
    let (find, bytes) = resource_body(stored)?;
    let Rpf9BodyKind::Zlib(Rpf9ZlibRun {
        resource: Some(_), ..
    }) = find.kind
    else {
        return None;
    };
    // No origin is recorded: the deciphered buffer's offset is 0, not the entry's place in the
    // archive, so the inspector would print a misleading `Offset 0x0`.
    body_payload(gta6, path, archive, find, bytes).ok()
}

/// [`read_rpf9_body`] over deciphered stored bytes at offset 0, trimming the trailing pad a lone
/// resource's file must not carry (the reader reports it as [`Rpf9ScanError::Lengthened`]).
fn resource_body(stored: &[u8]) -> Option<(Rpf9ScanFind, Vec<u8>)> {
    match read_rpf9_body(std::io::Cursor::new(stored), 0, BODY_LIMIT) {
        Ok(read) => Some(read),
        Err(Rpf9ScanError::Lengthened { end, .. }) => {
            let end = (end as usize).min(stored.len());
            read_rpf9_body(std::io::Cursor::new(&stored[..end]), 0, BODY_LIMIT).ok()
        }
        Err(_) => None,
    }
}
