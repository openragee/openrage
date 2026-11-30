//! The texture dictionaries the game's sky and its water draw from: the stars and the face of the moon, the ripples and the foam.

use std::sync::Arc;

use or_io::container::{RpfArchive, RpfCryptoProvider};

use crate::{ArchiveDevice, GtaInstall, Vfs};

/// The archive of an install that holds the textures the sky draws from.
pub const SKY_TEXTURES_ARCHIVE: &str = "x64a.rpf";

/// The dictionary in it, by its path in the archive.
pub const SKY_TEXTURES_FILE: &str = "textures/skydome.ytd";

/// The dictionary of the shader library, in the same archive, which holds the water's ripples and its foam among the maps every effect shares.
pub const WATER_TEXTURES_FILE: &str = "textures/graphics.ytd";

/// The bytes of the install's `skydome.ytd`; `None` where the install has no such archive or file.
pub fn read_sky_textures(
    install: &GtaInstall,
    crypto: Arc<dyn RpfCryptoProvider>,
) -> Option<Vec<u8>> {
    read_textures_files(install, crypto, &[SKY_TEXTURES_FILE]).remove(0)
}

/// The bytes of the install's `graphics.ytd`; `None` where the install has no such archive or file.
pub fn read_water_textures(
    install: &GtaInstall,
    crypto: Arc<dyn RpfCryptoProvider>,
) -> Option<Vec<u8>> {
    read_textures_files(install, crypto, &[WATER_TEXTURES_FILE]).remove(0)
}

/// The bytes of each of `files` in the archive of textures, which is opened once; `None` for one it lacks, and for all where the install has no such archive.
pub fn read_textures_files(
    install: &GtaInstall,
    crypto: Arc<dyn RpfCryptoProvider>,
    files: &[&str],
) -> Vec<Option<Vec<u8>>> {
    let Ok(archive) = RpfArchive::open_with(install.root.join(SKY_TEXTURES_ARCHIVE), crypto) else {
        return vec![None; files.len()];
    };
    let mut vfs = Vfs::new();
    vfs.mount("textures:", Arc::new(ArchiveDevice::new(Arc::new(archive))));
    files
        .iter()
        .map(|file| vfs.open(&format!("textures:/{file}")))
        .collect()
}
