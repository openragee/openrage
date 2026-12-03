//! What a save writes, and where its bytes go.

use super::super::document_io::{atomic_write_with_backup, serialize_payload_repairing};
use super::*;

/// A save on a worker: the file it writes, the flag that stops it before the write, and where its result arrives.
pub(in crate::state) struct SaveJob {
    pub(in crate::state) path: PathBuf,
    pub(in crate::state) cancel: or_job::Cancel,
    pub(in crate::state) receiver: Receiver<SaveResult>,
}

pub(in crate::state) enum SaveSource {
    Payload(Box<DocPayload>),
    PatchedImage(Arc<ResourceImage>),
}

impl SaveSource {
    /// The bytes it saves as, rewriting a count a resource states against its run as `repair` allows, and each count it rewrote.
    pub(in crate::state) fn into_bytes(
        self,
        rpf_mode: RpfOutputMode,
        crypto: std::sync::Arc<dyn or_io::container::RpfCryptoProvider>,
        repair: or_io::decl::Repair,
    ) -> std::result::Result<(Vec<u8>, Vec<String>), String> {
        match self {
            Self::Payload(payload) => {
                serialize_payload_repairing(&payload, rpf_mode, crypto, repair)
            }
            Self::PatchedImage(image) => image.to_resource_bytes().map(|b| (b, Vec::new())),
        }
    }
}

/// Writes a saved file: into the particles source it is the cook of when it is one, else to `path`.
pub(super) fn write_the_file(
    path: &PathBuf,
    bytes: &[u8],
    into_source: Option<&std::path::Path>,
) -> std::io::Result<()> {
    match into_source {
        Some(dir) => or_source::particles::write_back(dir, bytes).map_err(|problems| {
            std::io::Error::other(
                problems
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; "),
            )
        }),
        None => atomic_write_with_backup(path, bytes),
    }
}

/// Writes a saved file, and with a `sealed` console story save its file `1`, which states its file `0`.
pub(super) fn write_the_save(
    path: &PathBuf,
    bytes: &[u8],
    into_source: Option<&std::path::Path>,
    sealed: bool,
) -> std::result::Result<(), String> {
    write_the_file(path, bytes, into_source).map_err(|e| tr!("Write error: {e}", e = e))?;
    if sealed {
        save_destination::restate_story_meta(path, bytes)?;
    }
    Ok(())
}
