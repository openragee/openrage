//! A DLC pack built of a folder as `dlc create` and the app's Create DLC pack… build it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use or_io::container::rpf::{NoOpCryptoProvider, RpfEncryption};

use super::{build_pack_with, DlcPackSpec, PackDocuments, PackFile};

/// The pack `dlc create` builds of `src`: every file under it, at its path there.
pub fn dlc_pack_of_folder(src: &Path, name: &str) -> Result<DlcPackSpec, String> {
    let mut spec = DlcPackSpec::new(name);
    for path in walk(src) {
        let rel = path
            .strip_prefix(src)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        spec.files.push(PackFile::new(rel, path));
    }
    Ok(spec)
}

/// Why `dlc create` refuses to build `spec` with `encryption`, in its words; empty when it builds it.
pub fn dlc_refusals(spec: &DlcPackSpec, encryption: RpfEncryption) -> Vec<String> {
    let mut refused = spec.problems();
    if encryption != RpfEncryption::Open {
        refused.push(ONLY_OPEN.to_string());
    }
    refused
}

/// Build `spec` as `<out_root>/<name>/dlc.rpf`, as `dlc create` does, telling `go_on` the bytes written; a `false` stops it.
///
/// ⚠ The app's Create DLC pack… builds through this too, so a folder packs
/// the same from either.
pub fn create_dlc_pack(
    spec: &DlcPackSpec,
    out_root: &Path,
    encryption: RpfEncryption,
    go_on: &mut dyn FnMut(u64) -> bool,
) -> Result<(PathBuf, PackDocuments), String> {
    // ⚠ Encrypting needs keys this command does not take, so anything but
    // `open` is refused here rather than written wrong. A pack in a `mods`
    // folder does not need encryption.
    if encryption != RpfEncryption::Open {
        return Err(ONLY_OPEN.into());
    }
    let out = out_root.join(&spec.name).join("dlc.rpf");
    let docs = build_pack_with(
        spec,
        &out,
        encryption,
        Arc::new(NoOpCryptoProvider::new()),
        go_on,
    )
    .map_err(|e| e.to_string())?;
    Ok((out, docs))
}

const ONLY_OPEN: &str = "only an open, unencrypted archive is built; a pack the game loads from \
                         dlcpacks does not need an encrypted one";

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}
