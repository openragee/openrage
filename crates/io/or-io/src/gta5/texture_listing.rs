//! A `.ytd` at whichever target its RSC7 version names, as the reports list its textures and as pictures of them.

use std::path::Path;

use super::formats::target_of_path;
use super::gen8::GrcTexture;
use super::gen9::GrcTextureG9;
use super::{File as _, PgDictionary};
use crate::codec::texture::{decode_level, save_png, TextureSource};
use crate::error::Error;

/// A `.ytd` at the layout its RSC7 version names.
pub enum Listing {
    Legacy(PgDictionary<GrcTexture>),
    Enhanced(PgDictionary<GrcTextureG9>),
}

/// A texture as the reports list it, from either target.
pub struct Listed<'a> {
    pub name: &'a str,
    pub width: u16,
    pub height: u16,
    pub mip_count: u8,
    pub cut_mip_levels: u8,
    pub pixels: &'a dyn TextureSource,
}

impl Listing {
    pub fn read(path: &Path) -> Result<Self, String> {
        let data =
            std::fs::read(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        Self::from_bytes(path, &data)
            .map_err(|e| format!("failed to parse {}: {e}", path.display()))
    }

    pub fn from_bytes(path: &Path, data: &[u8]) -> Result<Self, Error> {
        if target_of_path(path, data).is_gen9() {
            PgDictionary::<GrcTextureG9>::from_bytes(data).map(Self::Enhanced)
        } else {
            PgDictionary::<GrcTexture>::from_bytes(data).map(Self::Legacy)
        }
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        match self {
            Self::Legacy(dict) => dict.to_bytes(),
            Self::Enhanced(dict) => dict.to_bytes(),
        }
    }

    pub fn textures(&self) -> Vec<Listed<'_>> {
        match self {
            Self::Legacy(dict) => dict
                .entries
                .iter()
                .flatten()
                .map(|t| Listed {
                    name: &t.name,
                    width: t.width,
                    height: t.height,
                    mip_count: t.mip_count,
                    cut_mip_levels: t.cut_mip_levels,
                    pixels: &**t,
                })
                .collect(),
            Self::Enhanced(dict) => dict
                .entries
                .iter()
                .flatten()
                .map(|t| Listed {
                    name: &t.name,
                    width: t.width,
                    height: t.height,
                    mip_count: t.mip_levels,
                    cut_mip_levels: 0,
                    pixels: &**t,
                })
                .collect(),
        }
    }
}

/// The first level of each texture of the dictionary `bytes`, called `name`, as a PNG in `out_dir`: what `texture export` writes with no option, for a caller that holds the bytes. Returns the bytes it wrote; a texture that does not decode is left out, as the command leaves it.
pub fn export_pngs(name: &str, bytes: &[u8], out_dir: &Path) -> Result<u64, String> {
    let listing = Listing::from_bytes(Path::new(name), bytes)
        .map_err(|e| format!("failed to parse {name}: {e}"))?;
    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create {}: {e}", out_dir.display()))?;
    let mut written = 0;
    for texture in listing.textures() {
        let Ok(image) = decode_level(texture.pixels, 0) else {
            continue;
        };
        let path = out_dir.join(format!("{}.png", sanitize(texture.name)));
        save_png(&path, &image).map_err(|e| format!("{}: {e}", path.display()))?;
        written += std::fs::metadata(&path).map_or(0, |m| m.len());
    }
    if written == 0 {
        return Err(format!("{name} holds no texture that decodes"));
    }
    Ok(written)
}

pub fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "unnamed".to_string()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_safe_filenames() {
        assert_eq!(sanitize("body_diff"), "body_diff");
        assert_eq!(sanitize("props/wall 01"), "props_wall_01");
        assert_eq!(sanitize(""), "unnamed");
    }
}
