//! `openrage-cli rpf map-entity add|new|remove` over a GTA VI map body of an archive: entities
//! copied in, a new one of an archetype placed, or one removed, with its parent map's child count
//! and every map of the archive that names it renumbered and its extents following; each body that
//! changed written as a loose resource that `rpf scan-open` reads at offset 0.

use std::fs::File;
use std::path::Path;

use or_io::container::rpf::{Rpf9BodyKind, Rpf9Scan, Rpf9Sections, Rpf9ZlibRun};
use or_io::gta6::map::grow::lod_parent;
use or_io::gta6::map::links::{self, Links};
use or_io::gta6::map::{self, MapBody};

use or_world_gta6::edit::entities::{
    archetype_named, gta6_entity_edit, template, Gta6Archetypes, Gta6EntityEdit, Gta6Extents,
    Gta6Placement,
};

const USAGE: &str = "usage: rpf map-entity add <archive.rpf> <offset> <entity>[,<entity>...] <out_dir> [--orphan] [--offset <x,y,z>] [--limit <bytes>]\n       rpf map-entity new <archive.rpf> <offset> <archetype> <x,y,z> <out_dir> [--from <entity>] [--limit <bytes>]\n       rpf map-entity remove <archive.rpf> <offset> <entity> <out_dir> [--limit <bytes>]";

/// What a run asks of the map.
enum Request {
    Copies(Vec<usize>, bool, [f32; 3]),
    /// The archetype as typed, where it stands, and the entity whose record it starts from.
    New(String, [f32; 3], Option<usize>),
    Remove(usize),
}

pub(crate) fn cmd_map_entity(args: &[String]) -> Result<(), String> {
    let (limit, args) = crate::rpf::split_limit(args)?;
    let (orphan, args) = crate::rpf::split_flag(&args, "--orphan");
    let (shift, args) = crate::rpf::split_value(&args, "--offset")?;
    let (from, args) = crate::rpf::split_value(&args, "--from")?;
    let [verb, path, offset, what, rest @ ..] = args.as_slice() else {
        return Err(USAGE.to_string());
    };
    let request = match (verb.as_str(), rest) {
        ("add", [_]) => {
            if from.is_some() {
                return Err("--from names the record a new entity starts from; add copies the entities it is given".to_string());
            }
            let shift = (shift.as_deref().map(point)).transpose()?;
            let entities = (what.split(',').map(entity_number)).collect::<Result<Vec<_>, _>>()?;
            Request::Copies(entities, orphan, shift.unwrap_or([0.0; 3]))
        }
        ("new", [at, _]) => {
            if orphan {
                return Err("a new entity is always an orphan".to_string());
            }
            if shift.is_some() {
                return Err(
                    "--offset moves copies; new takes the position it stands at".to_string()
                );
            }
            let from = (from.as_deref().map(entity_number)).transpose()?;
            Request::New(what.clone(), point(at)?, from)
        }
        ("remove", [_]) => {
            if orphan {
                return Err("--orphan is the form of an added entity".to_string());
            }
            if shift.is_some() || from.is_some() {
                return Err("remove takes no --offset or --from".to_string());
            }
            Request::Remove(entity_number(what)?)
        }
        _ => return Err(USAGE.to_string()),
    };
    let out = rest.last().ok_or(USAGE)?;
    let offset = crate::rpf::parse_offset(offset)?;
    let file = File::open(path.as_str()).map_err(|e| format!("open({path}): {e}"))?;
    let target = body_at(&file, offset, limit)?;
    let Ok(MapBody::Data(m)) = map::open(&target.virtual_section, &target.physical) else {
        return Err(format!("the body at {offset:#X} is no CMapData that reads"));
    };
    let parent = |k: usize| -> Result<Option<u32>, String> {
        let p = lod_parent(&target, k).map_err(|e| e.to_string())?;
        Ok(p.map(|(name, _)| name))
    };
    let parents: Vec<u32> = match &request {
        Request::Copies(from, ..) => (from.iter().map(|k| parent(*k)))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten()
            .collect(),
        Request::Remove(k) => parent(*k)?.into_iter().collect(),
        Request::New(..) => Vec::new(),
    };
    let (offsets, others, archetypes) = related(&file, offset, m.name, &parents, limit)?;
    let (edit, said) = match request {
        Request::Copies(from, orphan, shift) => {
            let said = format!("{} {} copied", plural(from.len()), list(&from));
            let edit = Gta6EntityEdit::Copies {
                from,
                orphan,
                offset: shift,
            };
            (edit, said)
        }
        Request::New(typed, at, from) => {
            let (name, word, stated) = archetype_named(&typed, &m, &archetypes)?;
            let template = match from {
                Some(k) => k,
                None => template(&m, word)?,
            };
            let placement = Gta6Placement {
                position: at,
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale_xy: 1.0,
                scale_z: 1.0,
            };
            let edit = Gta6EntityEdit::New {
                template,
                name,
                word,
                at: placement,
            };
            let known = match stated {
                true => "",
                false => " (no map types body of this archive states it)",
            };
            let said = format!(
                "a new entity of the archetype {name:#010X}{known} at ({}, {}, {}) made from entity {template}'s record",
                at[0], at[1], at[2]
            );
            (edit, said)
        }
        Request::Remove(k) => (Gta6EntityEdit::Remove(k), format!("entity {k} removed")),
    };
    let done = gta6_entity_edit(&target, &others, &edit, &archetypes).map_err(|e| e.to_string())?;
    let added = match done.added.as_slice() {
        [] => String::new(),
        [k] => format!(" as entity {k}"),
        ks => format!(" as entities {}", list(ks)),
    };
    // Every body is written only once each reads back as a map.
    let mut files = vec![(offset, loose(&done.map)?)];
    for (k, body) in &done.others {
        if let Some(at) = offsets.get(*k) {
            files.push((*at, loose(body)?));
        }
    }
    std::fs::create_dir_all(out.as_str()).map_err(|e| format!("create {out}: {e}"))?;
    let extents = extents_said(done.extents);
    println!(
        "{said}{added}; {extents}; {} other maps changed",
        files.len() - 1
    );
    println!("{}", length_said(done.bytes));
    for (at, bytes) in &files {
        let to = Path::new(out.as_str()).join(format!("{at:#X}.rsc"));
        std::fs::write(&to, bytes).map_err(|e| format!("write {}: {e}", to.display()))?;
        println!("wrote {} ({} bytes)", to.display(), bytes.len());
    }
    println!("{}", archive_said(done.bytes));
    println!("This checks the maps' bytes. It does not test that GTA VI loads them.");
    Ok(())
}

fn entity_number(word: &str) -> Result<usize, String> {
    (word.trim().parse()).map_err(|_| format!("'{word}' is not an entity number"))
}

/// A position typed as `x,y,z`.
fn point(word: &str) -> Result<[f32; 3], String> {
    let not = || format!("'{word}' is not a position x,y,z");
    let parts = (word.split(',').map(|p| p.trim().parse::<f32>()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| not())?;
    match parts.as_slice() {
        &[x, y, z] if [x, y, z].iter().all(|v| v.is_finite()) => Ok([x, y, z]),
        _ => Err(not()),
    }
}

fn plural(n: usize) -> &'static str {
    match n {
        1 => "entity",
        _ => "entities",
    }
}

fn list(ks: &[usize]) -> String {
    ks.iter()
        .map(|k| k.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

fn extents_said(extents: Gta6Extents) -> &'static str {
    match extents {
        Gta6Extents::Kept => "the map's extents already hold it",
        Gta6Extents::Grown => "the map's extents grown over each entity added",
        Gta6Extents::PositionOnly => "the map's extents grown to hold each entity added, over its position alone where no map types body of the archive states its archetype's box or stream distance",
        Gta6Extents::Recomputed => "its entitiesExtents recomputed over the boxes left",
        Gta6Extents::BoxNotKnown => "its entitiesExtents kept, as no map types body of the archive holds the box of every entity left",
    }
}

/// Whether the body grew or shrank, by its two sections' bytes before and after.
fn length_said((before, after): (usize, usize)) -> String {
    match after.cmp(&before) {
        std::cmp::Ordering::Greater => format!("the body grew from {before} to {after} bytes"),
        std::cmp::Ordering::Less => format!("the body shrank from {before} to {after} bytes"),
        std::cmp::Ordering::Equal => format!("the body keeps its length of {before} bytes"),
    }
}

/// The kind of archive the body goes back in, by whether its length changed.
fn archive_said((before, after): (usize, usize)) -> &'static str {
    match before == after {
        true => "The body keeps its length: put back in its archive, it goes in a patched copy where it deflates into its row's chunks, whose table is unchanged and which no run of the game has loaded, else in a rebuilt archive, which the game refuses at mount because only its maker can sign the table.",
        false => "A patched copy keeps every length its row's chunks state, so a body that grew or shrank goes back in its archive only as a rebuilt archive, which the game refuses at mount because only its maker can sign the table.",
    }
}

fn body_at(file: &File, offset: u64, limit: u64) -> Result<Rpf9Sections, String> {
    Ok(crate::rpf::read_rpf9_sections(file, offset, limit)?.1)
}

/// Every CMapData body of the archive but the one at `skip` that names the map `name` as a parent
/// or is one of the maps `parents`, with its offset, and each archetype its map types bodies state;
/// refused where a body does not read, as it may be one.
fn related(
    file: &File,
    skip: u64,
    name: u32,
    parents: &[u32],
    limit: u64,
) -> Result<(Vec<u64>, Vec<Rpf9Sections>, Gta6Archetypes), String> {
    let cancelled = crate::jobs::on_interrupt();
    let (mut offsets, mut bodies) = (Vec::new(), Vec::new());
    let mut archetypes = Gta6Archetypes::new();
    for find in Rpf9Scan::new(file, 0..u64::MAX).map_err(|e| e.to_string())? {
        if cancelled.is_set() {
            return Err("cancelled".to_string());
        }
        let find = find.map_err(|e| e.to_string())?;
        let starts = matches!(
            find.kind,
            Rpf9BodyKind::Zlib(Rpf9ZlibRun {
                resource: Some(_),
                signature: None,
                ..
            })
        );
        if !starts || find.stored_len.is_none() || find.offset == skip {
            continue;
        }
        let at = find.offset;
        let unknown = |why: String| {
            format!("the body at {at:#X} does not read, so whether it names the map is not known: {why}")
        };
        let s = body_at(file, at, limit).map_err(unknown)?;
        let root = map::root_type(&s.virtual_section);
        if root == Some(map::C_MAP_TYPES) {
            if let Ok(MapBody::Types(t)) = map::open(&s.virtual_section, &s.physical) {
                archetypes.extend((t.archetypes.iter()).map(|a| (a.name_word, a.clone())));
            }
            continue;
        }
        if root != Some(map::C_MAP_DATA) {
            continue;
        }
        let named = match links::open(&s.virtual_section, &s.physical) {
            Ok((MapBody::Data(m), Ok(Links::Data(l)))) => {
                parents.contains(&m.name) || l.lod_parents.iter().any(|p| p.name == name)
            }
            Ok((_, Err(e))) | Err(e) => return Err(unknown(e.to_string())),
            Ok(_) => false,
        };
        if named {
            offsets.push(at);
            bodies.push(s);
        }
    }
    Ok((offsets, bodies, archetypes))
}

/// `s` as a loose resource, once it reads back as a map.
fn loose(s: &Rpf9Sections) -> Result<Vec<u8>, String> {
    let (saved, back) = crate::rpf::write_and_reread_rpf9(s)?;
    match map::open(&back.virtual_section, &back.physical) {
        Ok(MapBody::Data(_)) => Ok(saved),
        Ok(MapBody::Types(_)) => Err("the written map reads back as map types".to_string()),
        Err(e) => Err(format!("the written map does not read back: {e}")),
    }
}
