//! `model replace`: a loose GTA VI model's geometries replaced from a glTF, each kept in its
//! drawable's vertex layout, skeleton and material slot, and written to a new loose resource.

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use or_gta6_interchange::import::drawable_of;
use or_gta6_interchange::model::{replace_gta6_model, ModelLods, ModelReplace};

mod geometry;

const USAGE: &str =
    "usage: openrage-cli model replace <resource> <mesh.glb|mesh.gltf> --out <new file> \
[--entry <code>] [--lods left|replaced] [--fill-missing] [--limit <bytes>]";

/// What every write of this verb says of the file it wrote.
const STRUCTURAL: &str = "The resource is a structural result written to a new file: an archive \
that carries it has a table only the game's maker can sign, so the game refuses that archive.";

pub(crate) fn run(args: &[String]) -> ExitCode {
    match args.split_first() {
        Some((verb, rest)) if verb == "replace" && rest.iter().any(|a| a == "--geometry") => {
            geometry::run(rest)
        }
        Some((verb, rest)) if verb == "replace" => {
            let options = match options(rest) {
                Ok(options) => options,
                Err(why) => {
                    eprintln!("Error: {why}");
                    eprintln!("{USAGE}");
                    return ExitCode::from(2);
                }
            };
            match replace(&options) {
                Ok(lines) => {
                    for line in lines {
                        println!("{line}");
                    }
                    ExitCode::SUCCESS
                }
                Err(why) => {
                    eprintln!("Error: {why}");
                    ExitCode::from(1)
                }
            }
        }
        Some((word, _)) if matches!(word.as_str(), "-h" | "--help" | "help") => {
            eprintln!("{USAGE}");
            eprintln!("{}", geometry::USAGE);
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// A `model replace` command line, read.
struct Options {
    resource: PathBuf,
    mesh: PathBuf,
    out: PathBuf,
    how: ModelReplace,
    limit: u64,
}

fn options(args: &[String]) -> Result<Options, String> {
    let (fill_missing, args) = crate::rpf::split_flag(args, "--fill-missing");
    let (limit, args) = crate::rpf::split_limit(&args)?;
    let (entry, args) = crate::rpf::split_value(&args, "--entry")?;
    let (lods, args) = crate::rpf::split_value(&args, "--lods")?;
    let (out, args) = crate::rpf::split_value(&args, "--out")?;
    let [resource, mesh] = args.as_slice() else {
        return Err("name one resource and one glTF".into());
    };
    if let Some(flag) = [resource, mesh].into_iter().find(|a| a.starts_with("--")) {
        return Err(format!("{flag} is no option of model replace"));
    }
    let out = out.ok_or("--out names the new file the resource is written to")?;
    let entry = entry
        .map(|word| {
            let code = crate::rpf::parse_offset(&word)?;
            u32::try_from(code).map_err(|_| format!("{word} is not a 32-bit entry code"))
        })
        .transpose()?;
    let lods = match lods.as_deref() {
        None | Some("left") => ModelLods::Left,
        Some("replaced") => ModelLods::Replaced,
        Some(other) => return Err(format!("--lods takes left or replaced, not {other}")),
    };
    Ok(Options {
        resource: PathBuf::from(resource),
        mesh: PathBuf::from(mesh),
        out: PathBuf::from(out),
        how: ModelReplace {
            entry,
            fill_missing,
            lods,
        },
        limit,
    })
}

/// The resource `o` names with its model replaced from the glTF, written to `o.out`; its lines.
fn replace(o: &Options) -> Result<Vec<String>, String> {
    let (resource, out) = (o.resource.to_string_lossy(), o.out.to_string_lossy());
    if crate::navmesh_edit::same_file(&resource, &out) {
        return Err(format!(
            "the output is the input {resource}: name a new file"
        ));
    }
    let (find, sections) = crate::rpf::open_rpf9_sections(&resource, 0, o.limit)?;
    let role = crate::rpf::rpf9_role(&find)
        .ok_or(format!("{resource} is no headerless GTA VI resource"))?;
    let mesh = o.mesh.to_string_lossy();
    let source = fs::read(&o.mesh).map_err(|e| format!("read({mesh}): {e}"))?;
    let scene = or_interchange::gltf::read::load(o.mesh.as_path(), &source)
        .map_err(|e| format!("{mesh} is not a mesh this can read: {e}"))?;
    let (written, mut lines) = replace_gta6_model(&sections, role, &scene, &o.how)?;
    // The file is written only once it reads back as the drawable it was made from.
    let (saved, back) = crate::rpf::write_and_reread_rpf9(&written)?;
    drawable_of(&back, role, o.how.entry)?;
    fs::write(&o.out, &saved).map_err(|e| format!("write({out}): {e}"))?;
    lines.insert(
        0,
        format!("{resource} + {mesh} -> {out} ({} bytes)", saved.len()),
    );
    lines.extend(
        scene
            .dropped
            .iter()
            .map(|held| format!("not carried: {held}")),
    );
    lines.push("This checks the resource's bytes. It does not test that GTA VI loads them.".into());
    lines.push(STRUCTURAL.into());
    Ok(lines)
}

#[cfg(test)]
mod tests;
