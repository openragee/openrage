//! `model replace --geometry`: one geometry of a loose GTA VI model replaced from one glTF mesh
//! primitive, written to a new loose resource, with which kind of archive putting it back makes.

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use or_io::gta6::headerless::{Drawable, GeometryAt};

use or_gta6_interchange::import::drawable_of;
use or_gta6_interchange::import::geometry::{replace_gta6_geometry, GeometryReplace};

pub(super) const USAGE: &str = "usage: openrage-cli model replace <resource> --geometry <N|L/M/G> \
--from <mesh.glb|mesh.gltf> --out <new file> [--entry <code>] [--primitive <K>] [--fill-missing] \
[--limit <bytes>]";

/// What every write of this form says of the archive its file goes back into.
pub(super) const ARCHIVE: &str = "Put back with rpf9 patch --entry <its path> --with <this file>, \
it is a patched copy only where the body fits the entry's chunks, which a geometry larger than \
it was rarely does, and rpf9 fits says which before anything is written. A patched copy keeps \
every table byte-identical and no check read in the game's code rejects it, but no run of the \
game was made with one, so whether the game loads it is not known. Where it does not fit, rpf9 \
replace writes a rebuilt archive, which the game refuses because only its maker can sign the \
table it changes.";

/// Which geometry `--geometry` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Named {
    /// Its place among every geometry of the drawable in level order.
    Place(usize),
    At(GeometryAt),
}

/// A `model replace --geometry` command line, read.
#[derive(Debug)]
pub(super) struct Options {
    resource: PathBuf,
    mesh: PathBuf,
    out: PathBuf,
    named: Named,
    entry: Option<u32>,
    primitive: Option<usize>,
    fill_missing: bool,
    limit: u64,
}

fn named(word: &str) -> Result<Named, String> {
    let bad = || format!("--geometry takes N or L/M/G, not {word}");
    let parts: Vec<usize> = (word.split('/').map(str::parse::<usize>))
        .collect::<Result<_, _>>()
        .map_err(|_| bad())?;
    match parts.as_slice() {
        [place] => Ok(Named::Place(*place)),
        [level, model, geometry] => Ok(Named::At(GeometryAt {
            level: *level,
            model: *model,
            geometry: *geometry,
        })),
        _ => Err(bad()),
    }
}

pub(super) fn options(args: &[String]) -> Result<Options, String> {
    let (fill_missing, args) = crate::rpf::split_flag(args, "--fill-missing");
    let (limit, args) = crate::rpf::split_limit(&args)?;
    let (entry, args) = crate::rpf::split_value(&args, "--entry")?;
    let (geometry, args) = crate::rpf::split_value(&args, "--geometry")?;
    let (mesh, args) = crate::rpf::split_value(&args, "--from")?;
    let (primitive, args) = crate::rpf::split_value(&args, "--primitive")?;
    let (out, args) = crate::rpf::split_value(&args, "--out")?;
    let [resource] = args.as_slice() else {
        return Err("name one resource; the glTF follows --from".into());
    };
    if resource.starts_with("--") {
        return Err(format!(
            "{resource} is no option of model replace --geometry"
        ));
    }
    let named = named(&geometry.ok_or("--geometry names the geometry replaced")?)?;
    let mesh = mesh.ok_or("--from names the glTF whose primitive replaces it")?;
    let out = out.ok_or("--out names the new file the resource is written to")?;
    let entry = entry
        .map(|word| {
            let code = crate::rpf::parse_offset(&word)?;
            u32::try_from(code).map_err(|_| format!("{word} is not a 32-bit entry code"))
        })
        .transpose()?;
    let primitive = (primitive.map(|word| word.parse::<usize>()).transpose())
        .map_err(|_| "--primitive takes the number of a primitive of the glTF".to_string())?;
    Ok(Options {
        resource: PathBuf::from(resource),
        mesh: PathBuf::from(mesh),
        out: PathBuf::from(out),
        named,
        entry,
        primitive,
        fill_missing,
        limit,
    })
}

/// Geometry `n` of `d` counted over its levels and models in order.
fn at_place(d: &Drawable, n: usize) -> Option<GeometryAt> {
    let mut left = n;
    for (level, models) in d.levels.iter().enumerate() {
        for (model, m) in models.iter().flatten().enumerate() {
            if left < m.geometries.len() {
                return Some(GeometryAt {
                    level,
                    model,
                    geometry: left,
                });
            }
            left -= m.geometries.len();
        }
    }
    None
}

/// The resource `o` names with one geometry replaced, written to `o.out`; its lines.
pub(super) fn replace(o: &Options) -> Result<Vec<String>, String> {
    let (resource, out) = (o.resource.to_string_lossy(), o.out.to_string_lossy());
    if crate::navmesh_edit::same_file(&resource, &out) {
        return Err(format!(
            "the output is the input {resource}: name a new file"
        ));
    }
    let file = fs::File::open(&o.resource).map_err(|e| format!("open({resource}): {e}"))?;
    let size = file.metadata().map_or(0, |m| m.len());
    let (find, sections) = crate::rpf::read_rpf9_sections(&file, 0, o.limit)?;
    let role = crate::rpf::rpf9_role(&find)
        .ok_or(format!("{resource} is no headerless GTA VI resource"))?;
    let at = match o.named {
        Named::At(at) => at,
        Named::Place(n) => {
            let d = drawable_of(&sections, role, o.entry)?;
            at_place(&d, n).ok_or(format!("the drawable holds no geometry {n}"))?
        }
    };
    let mesh = o.mesh.to_string_lossy();
    let source = fs::read(&o.mesh).map_err(|e| format!("read({mesh}): {e}"))?;
    let scene = or_interchange::gltf::read::load(o.mesh.as_path(), &source)
        .map_err(|e| format!("{mesh} is not a mesh this can read: {e}"))?;
    let how = GeometryReplace {
        entry: o.entry,
        at,
        primitive: o.primitive,
        fill_missing: o.fill_missing,
    };
    let (written, mut lines) = replace_gta6_geometry(&sections, role, &scene, &how)?;
    // The file is written only once it reads back as the drawable it was made from.
    let (saved, back) = crate::rpf::write_and_reread_rpf9(&written)?;
    drawable_of(&back, role, o.entry)?;
    fs::write(&o.out, &saved).map_err(|e| format!("write({out}): {e}"))?;
    lines.insert(
        0,
        format!(
            "{resource} + {mesh} -> {out}: {} bytes, against {} as read",
            saved.len(),
            size
        ),
    );
    lines.extend((scene.dropped.iter()).map(|held| format!("not carried: {held}")));
    lines.push("This checks the resource's bytes. It does not test that GTA VI loads them.".into());
    lines.push(ARCHIVE.into());
    Ok(lines)
}

pub(super) fn run(args: &[String]) -> ExitCode {
    let options = match options(args) {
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
