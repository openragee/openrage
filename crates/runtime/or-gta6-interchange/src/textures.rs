//! A GTA VI texture as pictures on disk: one file, a cube's faces, or an array's slices, as PNG or DDS.

use std::path::Path;

use or_io::codec::texture::{decode_level, save_png, to_dds};
use or_io::gta6::ttpf::Texture;

/// A cube's faces in the order a pack stores them, D3D's.
const FACES: [&str; 6] = ["px", "nx", "py", "ny", "pz", "nz"];

/// Write `texture` into `out_dir` as `<stem>.png` or `.dds`, a cube's faces, in their stored
/// order, and an array's or a volume's slices as files of their own; a line for each file
/// written, open for what the caller says of the texture before it closes the bracket.
pub fn write_faces(
    out_dir: &Path,
    stem: &str,
    texture: Texture,
    cube: bool,
    as_dds: bool,
) -> Result<Vec<String>, String> {
    let extension = if as_dds { "dds" } else { "png" };
    let faces: Vec<(String, Texture)> = match texture.faces {
        1 => vec![(format!("{stem}.{extension}"), texture)],
        faces => (0..faces)
            .filter_map(|f| {
                // A cube array's slices run cube after cube, six faces each.
                let face = FACES[f as usize % 6];
                let name = match (cube, faces) {
                    (true, 6) => face.to_string(),
                    (true, _) => format!("{}_{face}", f / 6),
                    _ => f.to_string(),
                };
                Some((format!("{stem}_{name}.{extension}"), texture.face(f)?))
            })
            .collect(),
    };
    let mut written = Vec::new();
    for (name, face) in faces {
        let path = out_dir.join(name);
        if as_dds {
            to_dds(&face).and_then(|dds| dds.save(&path))
        } else {
            decode_level(&face, 0).and_then(|image| save_png(&path, &image))
        }
        .map_err(|e| format!("{}: {e}", path.display()))?;
        written.push(format!(
            "{}  ({}x{} {}, {} mip(s)",
            path.display(),
            face.width,
            face.height,
            face.format.name(),
            face.levels
        ));
    }
    Ok(written)
}

/// What [`export_dictionary`] wrote and what it refused.
#[derive(Debug, Default)]
pub struct Exported {
    /// The textures written.
    pub textures: usize,
    /// A line for each file written: its path, size, format and mips.
    pub files: Vec<String>,
    /// Each texture that does not read, by its name, with why.
    pub refused: Vec<(String, String)>,
}

/// Write each texture of `dict` that reads into `out`, by its name.
pub fn export_dictionary(
    dict: or_io::gta6::headerless::Dictionary,
    out: &Path,
    as_dds: bool,
) -> Result<Exported, String> {
    use or_io::gta6::headerless::Entry;
    std::fs::create_dir_all(out).map_err(|e| format!("failed to create {}: {e}", out.display()))?;
    let mut exported = Exported::default();
    let mut taken = std::collections::HashSet::new();
    for (_, entry) in dict.entries {
        let Ok(Entry::Texture(t)) = entry else {
            continue;
        };
        match t.texture {
            Ok(texture) => {
                // A name is the file's stem only where it names no folder.
                let named: String = (t.name.chars())
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || "_-.".contains(c) {
                            c
                        } else {
                            '_'
                        }
                    })
                    .collect();
                // Two names may make one stem, and a folder may not tell case apart.
                let (mut stem, mut n) = (named.clone(), 1);
                while !taken.insert(stem.to_ascii_lowercase()) {
                    n += 1;
                    stem = format!("{named}_{n}");
                }
                for file in write_faces(out, &stem, texture, t.dimension == 2, as_dds)? {
                    exported.files.push(format!("{file})"));
                }
                exported.textures += 1;
            }
            Err(e) => exported.refused.push((t.name, e.to_string())),
        }
    }
    if exported.textures == 0 {
        return Err(format!(
            "no texture of this dictionary reads; {} do not",
            exported.refused.len()
        ));
    }
    Ok(exported)
}

#[cfg(test)]
mod tests {
    use super::*;
    use or_io::gta6::headerless::{Dictionary, DictionaryTexture, Entry, HeaderlessError};
    use or_io::gta6::ttpf::Format;

    fn entry(
        name: &str,
        texture: Result<Texture, HeaderlessError>,
    ) -> (u32, Result<Entry, HeaderlessError>) {
        let texture = DictionaryTexture {
            name: name.to_string(),
            width: 4,
            height: 4,
            depth: 1,
            dimension: 1,
            format: 28,
            mip_levels: 1,
            pixels_at: 0,
            pixels_len: 64,
            texture,
        };
        (0, Ok(Entry::Texture(texture)))
    }

    #[test]
    fn a_dictionary_export_returns_the_files_written_and_the_textures_refused() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let good = Texture {
            width: 4,
            height: 4,
            format: Format::of_dxgi(28).expect("RGBA8 is measured"),
            levels: 1,
            faces: 1,
            pixels: vec![0x80; 64],
        };
        let refusal = HeaderlessError::Null {
            what: "texture pixels",
            at: 0x18,
        };
        let why = refusal.to_string();
        let dict = Dictionary {
            entries: vec![entry("good", Ok(good)), entry("bad", Err(refusal))],
        };
        let exported = export_dictionary(dict, dir.path(), false).expect("one texture reads");
        assert_eq!(exported.textures, 1);
        assert_eq!(exported.files.len(), 1, "{:?}", exported.files);
        assert!(
            exported.files[0].ends_with("good.png  (4x4 R8G8B8A8Unorm, 1 mip(s))"),
            "{:?}",
            exported.files
        );
        assert!(dir.path().join("good.png").is_file());
        assert_eq!(exported.refused, vec![("bad".to_string(), why)]);
    }
}
