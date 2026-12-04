//! `gta6 character`: the outfits and kits of a GTA VI build's ped catalogues, and a character
//! assembled from them, its parts printed and, with `--gltf`, written as one glTF on one skeleton.
//!
//! ⚠ Only a catalogue or model whose path names it is read: the always-loaded catalogue and the
//! streamed ones under `character_kits`, the models under `packs/base/models/`, so an archive whose
//! names do not resolve yields none.

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use or_interchange::{Bone, Object, Scene};
use or_io::container::rpf::gta6_kinds::kind_label;
use or_io::container::rpf::{
    read_rpf9_body, Gta6Mount, GtaViKeys, NameResolver, Rpf9BodyKind, Rpf9Sections, Rpf9ZlibRun,
    RPF9_SLOT,
};
use or_io::gta6::characters::{Character, Library};
use or_io::gta6::headerless::{self, Entry, Resource, Skeleton};
use or_io::gta6::names::Vocabulary;
use or_io::gta6::ped_assets::drawable_word;
use or_io::gta6::ped_catalogue::{self, PedCatalogue};
use or_io::meta::binary::hash_index::default_hash_index;

/// The most a body inflates to before it is passed over.
const MOST_BODY: u64 = 256 << 20;
/// The deepest nesting of archives walked.
const MOST_NESTED: usize = 8;
/// What a catalogue's path holds.
const CATALOGUES: &str = "character_kit";
/// Where a build keeps the models of its peds' parts.
const MODELS_UNDER: &str = "packs/base/models/";

const USAGE: &str = "\
usage:
  openrage-cli gta6 character list <install-dir|archive.rpf> [--kits] [--filter <text>] [--json] [--keys <snapshot>] [--exe <game.exe>] [--names <dir>]
      (every outfit and character of the build's ped catalogues, a line each: its name, kitType, PedType and how many kits it wears; with --kits every asset kit too, with its category; --filter keeps the rows whose names hold the text)
  openrage-cli gta6 character assemble <install-dir|archive.rpf> <outfit|kit>... [--show-covered] [--json] [--gltf <out.glb>] [--keys <snapshot>] [--exe <game.exe>] [--names <dir>]
      (the character the outfits and kits put together, a name or 0x and its hash each: every part with its category, kit, state, drawable, maps, palette and tints, layer and whether what the other parts cover hides it, values taken up each kit's template chain; --show-covered hides nothing; --gltf writes the parts found, hidden ones left out, as one glTF binary on one skeleton)
      (by default the archive packs.rpf at the root of an install is read, else every archive)";

#[derive(Default)]
struct Options {
    keys: Option<PathBuf>,
    exe: Option<PathBuf>,
    names: Option<PathBuf>,
    gltf: Option<PathBuf>,
    filter: Option<String>,
    kits: bool,
    json: bool,
    show_covered: bool,
}

/// `gta6 character list|assemble`.
pub(crate) fn run(args: &[String]) -> ExitCode {
    let Some((verb, rest)) = args.split_first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let mut options = Options::default();
    let mut words: Vec<&str> = Vec::new();
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        let value = |it: &mut std::slice::Iter<'_, String>| it.next().cloned();
        match arg.as_str() {
            "--json" => options.json = true,
            "--kits" => options.kits = true,
            "--show-covered" => options.show_covered = true,
            "--keys" | "--exe" | "--names" | "--gltf" | "--filter" => {
                let Some(v) = value(&mut it) else {
                    return usage(&format!("{arg} needs a value"));
                };
                match arg.as_str() {
                    "--keys" => options.keys = Some(PathBuf::from(v)),
                    "--exe" => options.exe = Some(PathBuf::from(v)),
                    "--names" => options.names = Some(PathBuf::from(v)),
                    "--gltf" => options.gltf = Some(PathBuf::from(v)),
                    _ => options.filter = Some(v),
                }
            }
            other if other.starts_with("--") => return usage(&format!("unknown option {other}")),
            other => words.push(other),
        }
    }
    let done = match (verb.as_str(), words.as_slice()) {
        ("list", [root]) => list(Path::new(root), &options),
        ("assemble", [root, ids @ ..]) if !ids.is_empty() => {
            assemble(Path::new(root), ids, &options)
        }
        _ => return usage(&format!("`gta6 character {verb}` takes other arguments")),
    };
    match done {
        Ok(said) => {
            println!("{said}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn usage(msg: &str) -> ExitCode {
    eprintln!("Error: {msg}");
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

/// A model of a ped's part: its name, archive and where its body starts.
struct Model {
    name: String,
    archive: PathBuf,
    offset: u64,
}

/// What a walk of a build found.
#[derive(Default)]
struct Found {
    catalogues: Vec<PedCatalogue>,
    models: HashMap<u64, Model>,
    refused: usize,
}

/// The catalogues and models of the build or archive at `root`.
fn read_build(root: &Path, options: &Options) -> Result<Found, String> {
    let keys = crate::gta6::keys::load(options.keys.as_deref(), options.exe.as_deref())?;
    let resolver = crate::rpf::rpf9::load_resolver(options.names.as_deref());
    let packs = root.join("packs.rpf");
    let archives = match (root.is_file(), packs.is_file()) {
        (true, _) => vec![root.to_path_buf()],
        (false, true) => vec![packs],
        (false, false) => or_title::install::gta6_files::list(root).archive_paths(),
    };
    let mut found = Found::default();
    for path in archives {
        let Ok(mut file) = File::open(&path) else {
            found.refused += 1;
            continue;
        };
        let Ok(mut mount) = Gta6Mount::open_root(&mut file, &keys) else {
            found.refused += 1;
            continue;
        };
        mount.archive.resolve_names(&resolver);
        let mut walk = Walk {
            file: &mut file,
            archive: &path,
            keys: &keys,
            resolver: &resolver,
            found: &mut found,
        };
        walk.mount(&mount, "", 0);
    }
    if found.catalogues.is_empty() {
        return Err(format!(
            "no ped catalogue under {}; {} archive(s) or table(s) did not open",
            root.display(),
            found.refused
        ));
    }
    Ok(found)
}

struct Walk<'a> {
    file: &'a mut File,
    archive: &'a Path,
    keys: &'a GtaViKeys,
    resolver: &'a NameResolver,
    found: &'a mut Found,
}

impl Walk<'_> {
    fn mount(&mut self, mount: &Gta6Mount, folder: &str, depth: usize) {
        let extras = mount.archive.entry_extras();
        for (at, entry) in mount.archive.entries.iter().enumerate() {
            let name = entry.display_name();
            let path = match folder {
                "" => name.clone(),
                folder => format!("{folder}/{name}"),
            };
            let wanted = path.contains(CATALOGUES)
                || path.starts_with(MODELS_UNDER)
                || MODELS_UNDER.starts_with(&path)
                || "packs/base/data/".starts_with(&path);
            let headerless = extras.get(at).and_then(|extra| extra.nested);
            let Some(row) = headerless else {
                if !wanted {
                    continue;
                }
                let nested = entry.class.is_some()
                    && depth < MOST_NESTED
                    && matches!(mount.entry_begins_archive(&mut *self.file, entry), Ok(true));
                if nested {
                    match mount.open_nested(&mut *self.file, entry, self.keys) {
                        Ok(mut child) => {
                            child.archive.resolve_names(self.resolver);
                            self.mount(&child, &path, depth + 1);
                        }
                        Err(_) => self.found.refused += 1,
                    }
                } else if path.contains(CATALOGUES) {
                    // The always-loaded catalogue is a PSO body in a 24-byte row.
                    let read = mount.read_entry_decrypted(&mut *self.file, entry, self.keys);
                    let catalogue = (read.ok())
                        .filter(|bytes| ped_catalogue::is_pso_catalogue(bytes))
                        .and_then(|bytes| {
                            let schema = crate::meta::schema();
                            or_io::meta::binary::parse_meta_binary(schema, &bytes).ok()
                        })
                        .and_then(|tree| ped_catalogue::read_tree(&tree).ok());
                    self.found.catalogues.extend(catalogue);
                }
                continue;
            };
            let plain = entry.cipher.is_none() && entry.stored.is_none();
            let Some(start) = mount.absolute_start(entry).filter(|_| plain) else {
                continue;
            };
            let at = start + RPF9_SLOT;
            let kind = kind_label(entry.class, Some(row.resource_type));
            if path.contains(CATALOGUES) && kind == "headerless metadata" {
                let read = read_rpf9_body(&mut *self.file, at, MOST_BODY).ok();
                let sections = read.and_then(|(find, bytes)| Rpf9Sections::of(&find, &bytes));
                let catalogue = sections
                    .filter(|s| ped_catalogue::is_ped_catalogue(&s.virtual_section))
                    .and_then(|s| ped_catalogue::open(&s.virtual_section, &s.physical).ok());
                self.found.catalogues.extend(catalogue);
                continue;
            }
            let model = matches!(
                kind.as_ref(),
                "drawable" | "fragment" | "drawable dictionary"
            );
            let leaf = path.rsplit('/').next().unwrap_or(&path);
            if !model || !path.starts_with(MODELS_UNDER) || leaf.contains('+') {
                continue;
            }
            (self.found.models)
                .entry(drawable_word(leaf))
                .or_insert_with(|| Model {
                    name: leaf.to_string(),
                    archive: self.archive.to_path_buf(),
                    offset: at,
                });
        }
    }
}

/// A 32-bit hash by the name the vocabulary keeps, else by the one the schema's names give it.
fn said32(vocabulary: &Vocabulary, hash: u32) -> String {
    match (hash, vocabulary.name32(hash)) {
        (0, _) => "none".to_string(),
        (_, Some(name)) => name.to_string(),
        (_, None) => default_hash_index().name_or_literal(hash),
    }
}

fn said64(vocabulary: &Vocabulary, word: u64) -> String {
    match (word, vocabulary.name64(word)) {
        (0, _) => "none".to_string(),
        (_, Some(name)) => name.to_string(),
        (_, None) => format!("hash_{word:016X}"),
    }
}

/// The hash a kit is asked for by: `0x` or `hash_` and its digits, else its name hashed.
fn kit_id(text: &str) -> u32 {
    let digits = (text.strip_prefix("0x"))
        .or_else(|| text.strip_prefix("hash_"))
        .and_then(|hex| u32::from_str_radix(hex, 16).ok());
    digits.unwrap_or_else(|| or_io::string_hash(text.as_bytes()))
}

fn list(root: &Path, options: &Options) -> Result<String, String> {
    let found = read_build(root, options)?;
    let vocabulary = crate::gta6::names::vocabulary();
    let name = |hash| said32(vocabulary, hash);
    let library = Library::new(&found.catalogues);
    let (kit_type, ped_type) = (
        or_io::string_hash(b"kitType"),
        or_io::string_hash(b"PedType"),
    );
    let first = |values: &[u32]| values.first().copied().unwrap_or(0);
    let filter = options.filter.as_deref().map(str::to_lowercase);
    let keep = |row: &[String]| {
        (filter.as_deref()).is_none_or(|f| row.iter().any(|v| v.to_lowercase().contains(f)))
    };
    let mut rows: Vec<Vec<String>> = Vec::new();
    for (_, set) in library.every_set_kit() {
        let (worn, _) = library.expand(&[set.id]);
        let row = vec![
            "outfit".to_string(),
            name(set.id),
            name(first(set.tag(kit_type))),
            name(first(set.tag(ped_type))),
            worn.len().to_string(),
        ];
        if keep(&row) {
            rows.push(row);
        }
    }
    if options.kits {
        for (at, kit) in library.every_asset_kit() {
            let resolved = library.resolve(at, kit, 0);
            let row = vec![
                "kit".to_string(),
                name(kit.id),
                name(resolved.kind()),
                name(first(resolved.tag(ped_type))),
                name(resolved.category),
            ];
            if keep(&row) {
                rows.push(row);
            }
        }
    }
    if options.json {
        let rows: Vec<serde_json::Value> = (rows.iter())
            .map(|r| {
                serde_json::json!({
                    "what": r[0], "name": r[1], "kitType": r[2], "PedType": r[3],
                    "kitsOrCategory": r[4],
                })
            })
            .collect();
        return serde_json::to_string_pretty(&rows).map_err(|e| e.to_string());
    }
    let mut out = vec!["what\tname\tkitType\tPedType\tkits_or_category".to_string()];
    out.extend(rows.iter().map(|r| r.join("\t")));
    out.push(format!(
        "{} row(s) from {} catalogue(s)",
        rows.len(),
        found.catalogues.len()
    ));
    Ok(out.join("\n"))
}

fn assemble(root: &Path, ids: &[&str], options: &Options) -> Result<String, String> {
    let found = read_build(root, options)?;
    let vocabulary = crate::gta6::names::vocabulary();
    let name = |hash| said32(vocabulary, hash);
    let word = |w| said64(vocabulary, w);
    let library = Library::new(&found.catalogues);
    let ids: Vec<u32> = ids.iter().map(|text| kit_id(text)).collect();
    let Character { parts, missing } = library.assemble(&ids, !options.show_covered);
    if parts.is_empty() {
        return Err("no kit of the build is named by what was asked for".into());
    }
    let mut written = None;
    if let Some(out) = &options.gltf {
        let stem = (out.file_stem()).map_or_else(|| "character".into(), |s| s.to_string_lossy());
        let mut scenes = Vec::new();
        for part in parts.iter().filter(|p| !p.hidden) {
            let model = (found.models.get(&part.drawable()))
                .or_else(|| found.models.get(&part.kit.state.drawable));
            let Some(model) = model else { continue };
            let read = File::open(&model.archive)
                .ok()
                .and_then(|file| read_part_drawable(&file, model.offset));
            let Some((skeleton, resource)) = read else {
                continue;
            };
            if let Resource::Drawable(drawable) = &resource {
                scenes.push(part_scene(drawable, skeleton.as_ref(), &stem));
            }
        }
        let count = scenes.len();
        let scene = merge_scenes(scenes, &stem);
        let files =
            or_interchange::gltf::write(&scene, &stem, or_interchange::gltf::Container::Glb);
        std::fs::write(out, files.primary).map_err(|e| format!("{}: {e}", out.display()))?;
        written = Some((out.clone(), count));
    }
    let model_of = |part: &or_io::gta6::characters::CharacterPart| {
        (found.models.get(&part.drawable())).map_or_else(|| "none".to_string(), |m| m.name.clone())
    };
    if options.json {
        let parts: Vec<serde_json::Value> = (parts.iter())
            .map(|p| {
                let s = &p.kit.state;
                serde_json::json!({
                    "kit": name(p.kit.id),
                    "kitHash": p.kit.id,
                    "template": name(p.kit.template),
                    "category": name(p.kit.category),
                    "kitType": name(p.kit.kind()),
                    "state": name(s.name),
                    "drawable": word(p.drawable()),
                    "model": model_of(p),
                    "albedo": word(s.albedo),
                    "normal": word(s.normal),
                    "material": word(s.material),
                    "palette": name(p.kit.palette),
                    "tints": p.kit.tints,
                    "layer": name(s.cull_group),
                    "hidden": p.hidden,
                })
            })
            .collect();
        let missing: Vec<String> = missing.iter().map(|h| name(*h)).collect();
        let out = serde_json::json!({ "parts": parts, "missing": missing });
        return serde_json::to_string_pretty(&out).map_err(|e| e.to_string());
    }
    let mut out = vec![
        "category\tkit\tstate\tdrawable\tmodel\talbedo\tpalette\ttints\tlayer\thidden".to_string(),
    ];
    for p in &parts {
        let s = &p.kit.state;
        out.push(format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:?}\t{}\t{}",
            name(p.kit.category),
            name(p.kit.id),
            name(s.name),
            word(p.drawable()),
            model_of(p),
            word(s.albedo),
            name(p.kit.palette),
            p.kit.tints,
            name(s.cull_group),
            p.hidden,
        ));
    }
    for hash in &missing {
        out.push(format!("no kit {} in the build", name(*hash)));
    }
    if let Some((path, count)) = written {
        out.push(format!("{count} part(s) written to {}", path.display()));
    }
    Ok(out.join("\n"))
}

/// A part's scene: its effects by hash, its textures by the names its own name gives them.
fn part_scene(
    drawable: &or_io::gta6::headerless::Drawable,
    skeleton: Option<&Skeleton>,
    stem: &str,
) -> Scene {
    let keys = (drawable.shaders.iter())
        .flat_map(|s| s.texture_keys.iter().flatten().copied())
        .collect();
    let textures = or_io::gta6::texture_names::name_keys([drawable.name.as_str()], &keys);
    let texture = |key: u64| {
        (textures.get(&key)).map_or_else(
            || format!("hash_{key:016X}"),
            |(n, _)| n.to_ascii_lowercase(),
        )
    };
    let effect = |hash: u32| format!("hash_{hash:08X}");
    let names = super::export::Names {
        effect: &effect,
        texture: &texture,
    };
    super::export::scene(drawable, skeleton, stem, false, &names)
}

/// The drawable the GTA VI body at `offset` of `file` is, or the first its dictionary holds, with
/// the skeleton it is skinned to.
pub fn read_part_drawable(file: &File, offset: u64) -> Option<(Option<Skeleton>, Resource)> {
    let (find, bytes) = read_rpf9_body(file, offset, MOST_BODY).ok()?;
    let Rpf9BodyKind::Zlib(Rpf9ZlibRun {
        resource: Some(resource),
        signature: Some(signature),
        ..
    }) = find.kind
    else {
        return None;
    };
    let (virtual_section, physical) = resource.sections(&bytes);
    match headerless::read(signature, virtual_section, Some(physical)).ok()? {
        Resource::Dictionary(dictionary) => {
            let skeletons =
                headerless::read_dictionary_skeletons(virtual_section).unwrap_or_default();
            (dictionary.entries.into_iter()).find_map(|(code, entry)| match entry {
                Ok(Entry::Drawable(mut drawable)) => {
                    let skeleton =
                        (skeletons.iter()).find_map(|(c, s)| (*c == code).then(|| s.clone()));
                    if let Some(skeleton) = &skeleton {
                        drawable.extra_skeletons.insert(0, skeleton.clone());
                    }
                    Some((skeleton, Resource::Drawable(*drawable)))
                }
                _ => None,
            })
        }
        Resource::Drawable(mut drawable) => {
            let skeleton = headerless::read_skeleton(virtual_section, false)
                .ok()
                .flatten();
            if let Some(skeleton) = &skeleton {
                drawable.extra_skeletons.insert(0, skeleton.clone());
            }
            Some((skeleton, Resource::Drawable(drawable)))
        }
        _ => None,
    }
}

/// `parts`, each a part's scene, as one scene named `stem`: one object whose skeleton holds every
/// bone of the parts' skeletons once, by name, each vertex's joints moved onto it, and the parts'
/// materials and images pooled.
pub fn merge_scenes(parts: Vec<Scene>, stem: &str) -> Scene {
    let mut out = Scene {
        name: stem.to_string(),
        ..Scene::default()
    };
    let mut bones: Vec<Bone> = Vec::new();
    let mut meshes = Vec::new();
    for part in parts {
        let (materials_before, images_before) = (out.materials.len(), out.images.len());
        let own = (part.objects.first()).map_or_else(String::new, |o| o.name.clone());
        for mut material in part.materials {
            material.name = format!("{own}_{}", material.name);
            material.base_colour = material.base_colour.map(|i| i + images_before);
            material.normal = material.normal.map(|i| i + images_before);
            for binding in &mut material.textures {
                binding.image = binding.image.map(|i| i + images_before);
            }
            out.materials.push(material);
        }
        out.images.extend(part.images);
        for object in part.objects {
            // Each bone of the part's skeleton, by its index there, at its index in the merged one.
            let mut moved: Vec<usize> = Vec::with_capacity(object.bones.len());
            for bone in &object.bones {
                let at = match bones.iter().position(|b| b.name == bone.name) {
                    Some(at) => at,
                    None => {
                        bones.push(Bone {
                            parent: bone.parent.and_then(|p| moved.get(p).copied()),
                            ..bone.clone()
                        });
                        bones.len() - 1
                    }
                };
                moved.push(at);
            }
            for mut mesh in object.meshes {
                for primitive in &mut mesh.primitives {
                    primitive.material = primitive.material.map(|i| i + materials_before);
                    for joints in &mut primitive.joints {
                        for joint in joints.iter_mut() {
                            let to = moved.get(usize::from(*joint)).copied().unwrap_or(0);
                            *joint = u16::try_from(to).unwrap_or(0);
                        }
                    }
                }
                meshes.push(mesh);
            }
        }
        let report = part.report;
        out.report.geometries += report.geometries;
        out.report.geometries_without_positions += report.geometries_without_positions;
        out.report.influences_outside_the_palette += report.influences_outside_the_palette;
        (out.report.textures_not_carried).extend(report.textures_not_carried);
        (out.report.textures_not_decoded).extend(report.textures_not_decoded);
    }
    out.report.textures_not_carried.sort();
    out.report.textures_not_carried.dedup();
    out.objects = vec![Object {
        name: stem.to_string(),
        meshes,
        bones,
    }];
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use or_interchange::{Mesh, Primitive};

    fn bone(name: &str, parent: Option<usize>) -> Bone {
        Bone {
            name: name.into(),
            parent,
            ..Bone::default()
        }
    }

    fn part(bones: Vec<Bone>, joint: u16) -> Scene {
        Scene {
            objects: vec![Object {
                name: "part".into(),
                meshes: vec![Mesh {
                    name: "m".into(),
                    lod: Default::default(),
                    primitives: vec![Primitive {
                        material: Some(0),
                        joints: vec![[joint, 0, 0, 0]],
                        ..Primitive::default()
                    }],
                }],
                bones,
            }],
            materials: vec![Default::default()],
            ..Scene::default()
        }
    }

    #[test]
    fn merged_parts_share_one_skeleton_by_bone_name() {
        let head = part(vec![bone("root", None), bone("neck", Some(0))], 1);
        let feet = part(
            vec![
                bone("root", None),
                bone("foot", Some(0)),
                bone("neck", Some(0)),
            ],
            2,
        );

        let merged = merge_scenes(vec![head, feet], "character");

        let object = &merged.objects[0];
        let names: Vec<&str> = object.bones.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["root", "neck", "foot"]);
        assert_eq!(object.bones[2].parent, Some(0));
        let joints: Vec<u16> = (object.meshes.iter())
            .map(|m| m.primitives[0].joints[0][0])
            .collect();
        assert_eq!(joints, [1, 1], "both parts' neck is the one neck bone");
        let materials: Vec<Option<usize>> = (object.meshes.iter())
            .map(|m| m.primitives[0].material)
            .collect();
        assert_eq!(materials, [Some(0), Some(1)]);
    }
}
