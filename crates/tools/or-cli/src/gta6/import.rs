//! `rpf scan-import`: a scanned or loose GTA VI drawable's geometries replaced from a glTF mesh,
//! as `mesh import` replaces a GTA V drawable's, written as a loose resource that `rpf scan-open`
//! reads at offset 0.

use std::fs;
use std::path::Path;

use or_gta6_interchange::import::{drawable_of, replace_gta6_mesh_with};

const USAGE: &str =
    "usage: rpf scan-import <archive.rpf|file> <offset> <mesh.glb|mesh.gltf> <out> \
                     [--entry <code>] [--limit <bytes>] [--fill-missing]";

pub(crate) fn cmd_scan_import(args: &[String]) -> Result<(), String> {
    let (fill_missing, args) = crate::rpf::split_flag(args, "--fill-missing");
    let (limit, args) = crate::rpf::split_limit(&args)?;
    let (entry, args) = crate::rpf::split_value(&args, "--entry")?;
    let entry = entry
        .map(|word| {
            let code = crate::rpf::parse_offset(&word)?;
            u32::try_from(code).map_err(|_| format!("{word} is not a 32-bit entry code"))
        })
        .transpose()?;
    let [path, offset, mesh, out] = args.as_slice() else {
        return Err(USAGE.to_string());
    };
    let offset = crate::rpf::parse_offset(offset)?;
    if crate::navmesh_edit::same_file(path, out) {
        return Err(format!("the output is the input {path}: name another file"));
    }
    let (find, sections) = crate::rpf::open_rpf9_sections(path, offset, limit)?;
    let role = crate::rpf::rpf9_role(&find)
        .ok_or_else(|| format!("the body at {offset:#X} is no headerless GTA VI resource"))?;
    let source = fs::read(mesh).map_err(|e| format!("read({mesh}): {e}"))?;
    let scene = or_interchange::gltf::read::load(Path::new(mesh), &source)
        .map_err(|e| format!("{mesh} is not a mesh this can read: {e}"))?;
    let (written, lines) = replace_gta6_mesh_with(&sections, role, entry, &scene, fill_missing)?;
    // The file is written only once it reads back as the drawable it was made from.
    let (saved, back) = crate::rpf::write_and_reread_rpf9(&written)?;
    drawable_of(&back, role, entry)?;
    fs::write(out, &saved).map_err(|e| format!("write({out}): {e}"))?;
    println!(
        "{path} at {offset:#X} + {mesh} -> {out} ({} bytes)",
        saved.len()
    );
    for line in lines {
        println!("  {line}");
    }
    for held in &scene.dropped {
        println!("  not carried: {held}");
    }
    println!("This checks the body's bytes. It does not test that GTA VI loads them.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_output_that_is_the_input_archive_is_refused_and_leaves_it_whole() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let archive = dir.path().join("game.rpf");
        fs::write(&archive, b"an archive").expect("written");
        let path = archive.to_string_lossy().into_owned();
        let args = [path.as_str(), "0x1010", "mesh.glb", path.as_str()].map(String::from);
        let refused = cmd_scan_import(&args).expect_err("refused");
        assert!(refused.contains("is the input"), "{refused}");
        assert_eq!(fs::read(&archive).expect("read"), b"an archive");
    }
}
