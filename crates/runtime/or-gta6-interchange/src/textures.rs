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

/// Write each texture of `dict` that reads into `out`, by its name.
pub fn export_dictionary(
    dict: or_io::gta6::headerless::Dictionary,
    out: &Path,
    as_dds: bool,
) -> Result<(), String> {
    use or_io::gta6::headerless::Entry;
    std::fs::create_dir_all(out).map_err(|e| format!("failed to create {}: {e}", out.display()))?;
    let (mut written, mut refused) = (0usize, 0usize);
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
                    println!("{file})");
                }
                written += 1;
            }
            Err(e) => {
                eprintln!("texture {:?}: {e}", t.name);
                refused += 1;
            }
        }
    }
    if written == 0 {
        return Err(format!(
            "no texture of this dictionary reads; {refused} do not"
        ));
    }
    println!(
        "\nExported {written} texture(s) to {}; {refused} not readable",
        out.display()
    );
    Ok(())
}
